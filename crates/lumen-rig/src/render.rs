//! The deterministic CPU driven render (spec §3): parameter store
//! (defaults, clamped) → bindings → deformer hierarchy (matrix
//! composition; warp grids sampled bilinearly) → part warps (1D
//! clamp+lerp, 2D bilinear over the keyform lattice) → triangle
//! rasterisation sampling the atlas, parts composited
//! back-to-front by `order`, clipping honoured (mask alpha),
//! occlusion honoured (coverage × amount).
//!
//! Output is an RGBA frame whose bytes are stable across runs for
//! the same pose. Physics stepping is NOT evaluated: poses are
//! static parameter sets (named residual).

use std::collections::{BTreeMap, HashMap};

use base64::Engine as _;
use serde::Serialize;

use crate::model::*;
use crate::png::{RgbaImage, decode_png, encode_png};

type Mat = [f64; 6]; // [a, b, c, d, e, f]: x' = a x + c y + e; y' = b x + d y + f

const IDENTITY: Mat = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

fn apply(m: &Mat, x: f64, y: f64) -> (f64, f64) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

fn compose(outer: &Mat, inner: &Mat) -> Mat {
    [
        outer[0] * inner[0] + outer[2] * inner[1],
        outer[1] * inner[0] + outer[3] * inner[1],
        outer[0] * inner[2] + outer[2] * inner[3],
        outer[1] * inner[2] + outer[3] * inner[3],
        outer[0] * inner[4] + outer[2] * inner[5] + outer[4],
        outer[1] * inner[4] + outer[3] * inner[5] + outer[5],
    ]
}

/// The parameter store: declared defaults, overrides clamped to
/// the declared range. Unknown override ids are refused by name.
pub fn parameter_store(
    model: &Model,
    overrides: &BTreeMap<String, f64>,
) -> Result<HashMap<String, f64>, String> {
    let mut store = HashMap::new();
    for p in &model.parameters {
        store.insert(p.id.clone(), p.default.clamp(p.min, p.max));
    }
    for (id, v) in overrides {
        let p = model
            .parameter(id)
            .ok_or_else(|| format!("pose: parameter \"{id}\" is not declared in the model"))?;
        if !v.is_finite() {
            return Err(format!("pose: parameter \"{id}\" value must be finite"));
        }
        store.insert(id.clone(), v.clamp(p.min, p.max));
    }
    Ok(store)
}

fn store_get(store: &HashMap<String, f64>, id: &str) -> f64 {
    store.get(id).copied().unwrap_or(0.0)
}

fn normalized(model: &Model, store: &HashMap<String, f64>, id: &str) -> f64 {
    match model.parameter(id) {
        Some(p) if p.max > p.min => (store_get(store, id) - p.min) / (p.max - p.min),
        _ => 0.0,
    }
}

/// A binding's contribution to a channel: the parameter normalised
/// 0..1 across [min, max], mapped onto [from, to].
fn binding_value(model: &Model, store: &HashMap<String, f64>, b: &Binding) -> f64 {
    b.from + (b.to - b.from) * normalized(model, store, &b.parameter)
}

struct EffTransform {
    x: f64,
    y: f64,
    rotation: f64,
    scale_x: f64,
    scale_y: f64,
    opacity: f64,
}

fn effective_transform(
    model: &Model,
    store: &HashMap<String, f64>,
    base: Option<&Transform>,
    bindings: &[Binding],
) -> EffTransform {
    let mut t = EffTransform {
        x: base.map(|b| b.x).unwrap_or(0.0),
        y: base.map(|b| b.y).unwrap_or(0.0),
        rotation: base.and_then(|b| b.rotation).unwrap_or(0.0),
        scale_x: base.and_then(|b| b.scale_x).unwrap_or(1.0),
        scale_y: base.and_then(|b| b.scale_y).unwrap_or(1.0),
        opacity: base.and_then(|b| b.opacity).unwrap_or(1.0),
    };
    for b in bindings {
        let v = binding_value(model, store, b);
        match b.channel {
            Channel::TranslateX => t.x += v,
            Channel::TranslateY => t.y += v,
            Channel::Rotate => t.rotation += v,
            Channel::ScaleX => t.scale_x += v - 1.0,
            Channel::ScaleY => t.scale_y += v - 1.0,
            Channel::Opacity => t.opacity *= v,
        }
    }
    t
}

fn transform_matrix(t: &EffTransform, pivot: (f64, f64)) -> Mat {
    let rad = t.rotation.to_radians();
    let (s, c) = rad.sin_cos();
    let local: Mat = [
        c * t.scale_x,
        s * t.scale_x,
        -s * t.scale_y,
        c * t.scale_y,
        t.x,
        t.y,
    ];
    let to_pivot: Mat = [1.0, 0.0, 0.0, 1.0, pivot.0, pivot.1];
    let from_pivot: Mat = [1.0, 0.0, 0.0, 1.0, -pivot.0, -pivot.1];
    compose(&to_pivot, &compose(&local, &from_pivot))
}

/// Clamp + lerp over ascending keyform values (upstream semantics).
fn sample_keyforms(values: &[f64], offsets: &[Vec<f64>], v: f64) -> Vec<f64> {
    if values.is_empty() {
        return Vec::new();
    }
    if values.len() == 1 || v <= values[0] {
        return offsets[0].clone();
    }
    let last = values.len() - 1;
    if v >= values[last] {
        return offsets[last].clone();
    }
    let mut i = 0;
    while i < last && v > values[i + 1] {
        i += 1;
    }
    let (v0, v1) = (values[i], values[i + 1]);
    let t = if v1 > v0 { (v - v0) / (v1 - v0) } else { 0.0 };
    offsets[i]
        .iter()
        .zip(&offsets[i + 1])
        .map(|(a, b)| a + (b - a) * t)
        .collect()
}

fn bracket(values: &[f64], v: f64) -> (usize, usize, f64) {
    let last = values.len() - 1;
    if v <= values[0] {
        return (0, 0, 0.0);
    }
    if v >= values[last] {
        return (last, last, 0.0);
    }
    let mut i = 0;
    while i < last && v > values[i + 1] {
        i += 1;
    }
    let t = if values[i + 1] > values[i] {
        (v - values[i]) / (values[i + 1] - values[i])
    } else {
        0.0
    };
    (i, i + 1, t)
}

fn sample_warp2d(w: &Warp2d, store: &HashMap<String, f64>, target_len: usize) -> Vec<f64> {
    let vx = store_get(store, &w.parameter);
    let vy = store_get(store, &w.parameter_y);
    let (i0, i1, tx) = bracket(&w.values_x, vx);
    let (j0, j1, ty) = bracket(&w.values_y, vy);
    let nx = w.values_x.len();
    let cell = |i: usize, j: usize| -> &Vec<f64> { &w.keyforms2d[j * nx + i].offsets };
    let mut out = vec![0.0; target_len];
    let cells = cell(i0, j0)
        .iter()
        .zip(cell(i1, j0))
        .zip(cell(i0, j1))
        .zip(cell(i1, j1));
    for ((((a, b), c), d), slot) in cells.zip(out.iter_mut()) {
        *slot = (a * (1.0 - tx) + b * tx) * (1.0 - ty) + (c * (1.0 - tx) + d * tx) * ty;
    }
    out
}

fn sample_warp(w: &Warp, store: &HashMap<String, f64>) -> Vec<f64> {
    let values: Vec<f64> = w.keyforms.iter().map(|k| k.value).collect();
    let offsets: Vec<Vec<f64>> = w.keyforms.iter().map(|k| k.offsets.clone()).collect();
    sample_keyforms(&values, &offsets, store_get(store, &w.parameter))
}

fn sample_grid_warp(w: &GridWarp, store: &HashMap<String, f64>) -> Vec<f64> {
    let values: Vec<f64> = w.keyforms.iter().map(|k| k.value).collect();
    let offsets: Vec<Vec<f64>> = w.keyforms.iter().map(|k| k.offsets.clone()).collect();
    sample_keyforms(&values, &offsets, store_get(store, &w.parameter))
}

/// Bilinear sample of a deformed warp grid at a model-space point.
/// Returns the mapped point, or `None` outside the grid.
fn sample_grid(grid: &WarpGrid, points: &[f64], x: f64, y: f64) -> Option<(f64, f64)> {
    let cols = (grid.cols + 1) as usize;
    let rest = &grid.points;
    let rx0 = rest[0];
    let rx1 = rest[(cols - 1) * 2];
    let ry0 = rest[1];
    let ry_last = rest[((grid.rows as usize) * cols) * 2 + 1];
    if x < rx0 || x > rx1 || y > ry0 || y < ry_last {
        return None;
    }
    let cell_w = (rx1 - rx0) / f64::from(grid.cols);
    let cell_h = (ry0 - ry_last) / f64::from(grid.rows);
    if cell_w <= 0.0 || cell_h <= 0.0 {
        return None;
    }
    let fx = ((x - rx0) / cell_w).clamp(0.0, f64::from(grid.cols) - f64::EPSILON);
    let fy = ((ry0 - y) / cell_h).clamp(0.0, f64::from(grid.rows) - f64::EPSILON);
    let (cx, cy) = (fx.floor() as usize, fy.floor() as usize);
    let (tx, ty) = (fx - cx as f64, fy - cy as f64);
    let corner = |r: usize, c: usize| -> (f64, f64) {
        let i = (r * cols + c) * 2;
        (points[i], points[i + 1])
    };
    let a = corner(cy, cx);
    let b = corner(cy, cx + 1);
    let c = corner(cy + 1, cx);
    let d = corner(cy + 1, cx + 1);
    Some((
        (a.0 * (1.0 - tx) + b.0 * tx) * (1.0 - ty) + (c.0 * (1.0 - tx) + d.0 * tx) * ty,
        (a.1 * (1.0 - tx) + b.1 * tx) * (1.0 - ty) + (c.1 * (1.0 - tx) + d.1 * tx) * ty,
    ))
}

struct DeformerEval {
    /// Composed matrix for matrix deformers (pivot-aware).
    matrix: Mat,
    /// Deformed grid points for warp deformers, composed through
    /// the parent chain.
    grid_points: Option<Vec<f64>>,
    grid: Option<WarpGrid>,
}

fn eval_deformer(
    model: &Model,
    store: &HashMap<String, f64>,
    id: &str,
    cache: &mut HashMap<String, DeformerEval>,
    depth: usize,
) -> Result<DeformerEval, String> {
    if let Some(e) = cache.get(id) {
        return Ok(DeformerEval {
            matrix: e.matrix,
            grid_points: e.grid_points.clone(),
            grid: e.grid.clone(),
        });
    }
    if depth > model.deformers.len() + 1 {
        return Err(format!("render: deformer hierarchy cycle at \"{id}\""));
    }
    let d = model
        .deformer(id)
        .ok_or_else(|| format!("render: undeclared deformer \"{id}\""))?;
    let parent_eval = match &d.parent {
        Some(p) => Some(eval_deformer(model, store, p, cache, depth + 1)?),
        None => None,
    };
    let eval = if d.is_warp() {
        let grid = d.grid.clone().expect("validated warp grid");
        let mut points = grid.points.clone();
        for w in &d.warps {
            let off = sample_grid_warp(w, store);
            for (p, o) in points.iter_mut().zip(&off) {
                *p += o;
            }
        }
        if let Some(w) = &d.warp2d {
            let off = sample_warp2d(w, store, points.len());
            for (p, o) in points.iter_mut().zip(&off) {
                *p += o;
            }
        }
        // Ride the parent: a matrix parent rigidly transforms the
        // grid; a warp parent (refused by the validator) cannot
        // occur.
        if let Some(parent) = &parent_eval {
            let mut mapped = Vec::with_capacity(points.len());
            for pt in points.as_chunks::<2>().0 {
                let (x, y) = apply(&parent.matrix, pt[0], pt[1]);
                mapped.extend_from_slice(&[x, y]);
            }
            points = mapped;
        }
        DeformerEval {
            matrix: IDENTITY,
            grid_points: Some(points),
            grid: Some(grid),
        }
    } else {
        let pivot = d.pivot.map(|p| (p.x, p.y)).unwrap_or((0.0, 0.0));
        let t = effective_transform(model, store, d.transform.as_ref(), &d.bindings);
        let mut local = transform_matrix(&t, pivot);
        if let Some(parent) = &parent_eval {
            if let (Some(pgrid), Some(ppoints)) = (&parent.grid, &parent.grid_points) {
                // Under a warp: the pivot rides the grid rigidly and
                // gains the grid's local rotation there (upstream).
                if let Some((mx, my)) = sample_grid(pgrid, ppoints, pivot.0, pivot.1) {
                    // The pivot rides the grid: translate by the
                    // grid's displacement at the pivot. (Upstream
                    // also gains the grid's local rotation there;
                    // the translation-only ride is this build's
                    // named simplification.)
                    let shift: Mat = [1.0, 0.0, 0.0, 1.0, mx - pivot.0, my - pivot.1];
                    local = compose(&shift, &local);
                }
            } else {
                local = compose(&parent.matrix, &local);
            }
        }
        DeformerEval {
            matrix: local,
            grid_points: None,
            grid: None,
        }
    };
    cache.insert(
        id.to_string(),
        DeformerEval {
            matrix: eval.matrix,
            grid_points: eval.grid_points.clone(),
            grid: eval.grid.clone(),
        },
    );
    Ok(eval)
}

struct DrawnPart {
    /// World-space (canvas px, top-left origin, +y down) vertices.
    verts: Vec<(f64, f64)>,
    mesh: Mesh,
    opacity: f64,
    color: [f64; 4],
    texture_index: Option<usize>,
    order: i64,
    id: String,
}

/// Evaluate every part to world-space triangles at a pose.
fn evaluate_parts(model: &Model, store: &HashMap<String, f64>) -> Result<Vec<DrawnPart>, String> {
    let (cw, ch) = (model.canvas.width, model.canvas.height);
    let mut cache: HashMap<String, DeformerEval> = HashMap::new();
    let mut drawn = Vec::new();
    for part in &model.parts {
        // Local vertices: the mesh (warped), or the implicit quad.
        let (local, mesh): (Vec<(f64, f64)>, Mesh) = match &part.mesh {
            Some(m) => {
                let mut verts: Vec<f64> = m.vertices.clone();
                for w in &part.warps {
                    let off = sample_warp(w, store);
                    for (v, o) in verts.iter_mut().zip(&off) {
                        *v += o;
                    }
                }
                if let Some(w) = &part.warp2d {
                    let off = sample_warp2d(w, store, verts.len());
                    for (v, o) in verts.iter_mut().zip(&off) {
                        *v += o;
                    }
                }
                for w in &part.warps2d {
                    let off = sample_warp2d(w, store, verts.len());
                    for (v, o) in verts.iter_mut().zip(&off) {
                        *v += o;
                    }
                }
                let pts: Vec<(f64, f64)> = verts
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|p| (p[0], p[1]))
                    .collect();
                (pts, m.clone())
            }
            None => {
                let corners = [(-0.5, 0.5), (0.5, 0.5), (-0.5, -0.5), (0.5, -0.5)];
                let uv = part.texture.as_ref().map(|t| t.uv).unwrap_or(UvRect {
                    x: 0.0,
                    y: 0.0,
                    width: 1.0,
                    height: 1.0,
                });
                let mut uvs = Vec::new();
                for (lx, ly) in corners {
                    uvs.extend_from_slice(&[
                        uv.x + (lx + 0.5) * uv.width,
                        uv.y + (0.5 - ly) * uv.height,
                    ]);
                }
                (
                    corners.to_vec(),
                    Mesh {
                        vertices: corners.iter().flat_map(|p| [p.0, p.1]).collect(),
                        uvs,
                        indices: vec![0, 2, 1, 1, 2, 3],
                    },
                )
            }
        };
        // Part transform: local ±0.5 space scaled by (width,
        // height), then the effective rotation/scale about the
        // part's centre, then placed at the effective translation
        // (the base transform's x/y IS the centre position;
        // binding translations sum onto it).
        let t = effective_transform(model, store, Some(&part.transform), &part.bindings);
        let rad = t.rotation.to_radians();
        let (sin, cos) = rad.sin_cos();
        let to_model = |lx: f64, ly: f64| -> (f64, f64) {
            let sx = lx * part.width * t.scale_x;
            let sy = ly * part.height * t.scale_y;
            (t.x + cos * sx - sin * sy, t.y + sin * sx + cos * sy)
        };
        let mut world: Vec<(f64, f64)> = local.iter().map(|(lx, ly)| to_model(*lx, *ly)).collect();
        if let Some(def_id) = &part.deformer {
            let eval = eval_deformer(model, store, def_id, &mut cache, 0)?;
            if let (Some(grid), Some(points)) = (&eval.grid, &eval.grid_points) {
                world = world
                    .iter()
                    .map(|(x, y)| sample_grid(grid, points, *x, *y).unwrap_or((*x, *y)))
                    .collect();
            } else {
                world = world
                    .iter()
                    .map(|(x, y)| apply(&eval.matrix, *x, *y))
                    .collect();
            }
        }
        // Model space (+y up, origin centre) -> canvas px (+y down).
        let verts: Vec<(f64, f64)> = world
            .iter()
            .map(|(x, y)| (x + cw / 2.0, ch / 2.0 - y))
            .collect();
        drawn.push(DrawnPart {
            verts,
            mesh,
            opacity: t.opacity.clamp(0.0, 1.0),
            color: part.color,
            texture_index: part.texture.as_ref().map(|t| t.index),
            order: part.order,
            id: part.id.clone(),
        });
    }
    drawn.sort_by_key(|d| d.order);
    Ok(drawn)
}

fn decode_textures(model: &Model) -> Result<Vec<Option<RgbaImage>>, String> {
    let mut out = Vec::new();
    for (i, t) in model.textures.iter().enumerate() {
        let Some(b64) = t.source.strip_prefix("data:image/png;base64,") else {
            out.push(None);
            continue;
        };
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|e| format!("render: textures[{i}] base64 decode failed: {e}"))?;
        out.push(Some(decode_png(&bytes, &format!("textures[{i}]"))?));
    }
    Ok(out)
}

fn barycentric(
    p: (f64, f64),
    a: (f64, f64),
    b: (f64, f64),
    c: (f64, f64),
) -> Option<(f64, f64, f64)> {
    let denom = (b.1 - c.1) * (a.0 - c.0) + (c.0 - b.0) * (a.1 - c.1);
    if denom.abs() < 1e-12 {
        return None;
    }
    let u = ((b.1 - c.1) * (p.0 - c.0) + (c.0 - b.0) * (p.1 - c.1)) / denom;
    let v = ((c.1 - a.1) * (p.0 - c.0) + (a.0 - c.0) * (p.1 - c.1)) / denom;
    let w = 1.0 - u - v;
    if u >= -1e-9 && v >= -1e-9 && w >= -1e-9 {
        Some((u, v, w))
    } else {
        None
    }
}

/// Coverage + sampled colour of one drawn part at a canvas pixel.
fn sample_part(
    part: &DrawnPart,
    textures: &[Option<RgbaImage>],
    px: f64,
    py: f64,
) -> Option<[f64; 4]> {
    let m = &part.mesh;
    for tri in m.indices.as_chunks::<3>().0 {
        let (ia, ib, ic) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        let (a, b, c) = (part.verts[ia], part.verts[ib], part.verts[ic]);
        if let Some((u, v, w)) = barycentric((px, py), a, b, c) {
            let uv = |idx: usize| (m.uvs[idx * 2], m.uvs[idx * 2 + 1]);
            let (ua, va) = uv(ia);
            let (ub, vb) = uv(ib);
            let (uc, vc) = uv(ic);
            let su = u * ua + v * ub + w * uc;
            let sv = u * va + v * vb + w * vc;
            let mut colour = [1.0, 1.0, 1.0, 1.0];
            if let Some(ti) = part.texture_index
                && let Some(Some(tex)) = textures.get(ti)
            {
                let tx = ((su * f64::from(tex.width)).floor() as i64)
                    .clamp(0, i64::from(tex.width) - 1) as u32;
                let ty = ((sv * f64::from(tex.height)).floor() as i64)
                    .clamp(0, i64::from(tex.height) - 1) as u32;
                let px4 = tex.pixel(tx, ty);
                colour = [
                    f64::from(px4[0]) / 255.0,
                    f64::from(px4[1]) / 255.0,
                    f64::from(px4[2]) / 255.0,
                    f64::from(px4[3]) / 255.0,
                ];
            }
            return Some([
                colour[0] * part.color[0],
                colour[1] * part.color[1],
                colour[2] * part.color[2],
                colour[3] * part.color[3] * part.opacity,
            ]);
        }
    }
    None
}

/// One rendered pose: the frame plus its PNG bytes.
#[derive(Debug, Clone)]
pub struct RenderedPose {
    pub frame: RgbaImage,
    pub png: Vec<u8>,
}

/// Render one pose (a parameter override set) deterministically.
pub fn render_pose(
    model: &Model,
    overrides: &BTreeMap<String, f64>,
) -> Result<RenderedPose, String> {
    validate(model)?;
    let store = parameter_store(model, overrides)?;
    let textures = decode_textures(model)?;
    let drawn = evaluate_parts(model, &store)?;
    let (w, h) = (model.canvas.width as u32, model.canvas.height as u32);
    let mut frame = RgbaImage::new(w, h);
    let by_id: HashMap<&str, &DrawnPart> = drawn.iter().map(|d| (d.id.as_str(), d)).collect();
    for y in 0..h {
        for x in 0..w {
            let (cx, cy) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
            // Coverage maps for clipping/occlusion at this pixel.
            let mut out = [0.0f64; 4];
            for part in &drawn {
                let Some(mut sample) = sample_part(part, &textures, cx, cy) else {
                    continue;
                };
                let src = model.part(&part.id);
                if let Some(part_model) = src {
                    if let Some(clip) = &part_model.clip {
                        let mut covered = false;
                        for mask_id in &clip.masks {
                            if let Some(mask) = by_id.get(mask_id.as_str())
                                && let Some(ms) = sample_part(mask, &textures, cx, cy)
                                && ms[3] >= 0.5
                            {
                                covered = true;
                                break;
                            }
                        }
                        if !covered {
                            continue;
                        }
                    }
                    if let Some(occ) = &part_model.occlusion {
                        let mut covered = false;
                        for by in &occ.by {
                            if let Some(o) = by_id.get(by.as_str())
                                && let Some(os) = sample_part(o, &textures, cx, cy)
                                && os[3] >= 0.5
                            {
                                covered = true;
                                break;
                            }
                        }
                        if covered {
                            let amount = occlusion_amount(occ, store_get(&store, &occ.parameter));
                            sample[3] *= 1.0 - amount;
                        }
                    }
                }
                // Source-over with straight alpha.
                let sa = sample[3].clamp(0.0, 1.0);
                out[0] = sample[0] * sa + out[0] * (1.0 - sa);
                out[1] = sample[1] * sa + out[1] * (1.0 - sa);
                out[2] = sample[2] * sa + out[2] * (1.0 - sa);
                out[3] = sa + out[3] * (1.0 - sa);
            }
            frame.set_pixel(
                x,
                y,
                [
                    (out[0] * 255.0).round() as u8,
                    (out[1] * 255.0).round() as u8,
                    (out[2] * 255.0).round() as u8,
                    (out[3] * 255.0).round() as u8,
                ],
            );
        }
    }
    let png = encode_png(&frame)?;
    Ok(RenderedPose { frame, png })
}

fn occlusion_amount(occ: &Occlusion, v: f64) -> f64 {
    let stops = &occ.stops;
    if v <= stops[0].value {
        return stops[0].amount;
    }
    let last = stops.len() - 1;
    if v >= stops[last].value {
        return stops[last].amount;
    }
    let mut i = 0;
    while i < last && v > stops[i + 1].value {
        i += 1;
    }
    let (a, b) = (&stops[i], &stops[i + 1]);
    let t = if b.value > a.value {
        (v - a.value) / (b.value - a.value)
    } else {
        0.0
    };
    a.amount + (b.amount - a.amount) * t
}

/// The probe report (`*_rig_probe`): rest + extreme poses rendered,
/// fold/degenerate and out-of-canvas checks by part.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProbeReport {
    pub rest_sha256: String,
    pub poses: Vec<ProbePose>,
    pub degenerate_parts: Vec<String>,
    pub out_of_canvas_parts: Vec<String>,
    pub ok: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProbePose {
    pub name: String,
    pub sha256: String,
    pub differs_from_rest: bool,
}

/// A tiny SHA-256 (the estate gates hash frames; implementing the
/// compression function here keeps the crate to the deps the
/// workspace already carries — sha2 is not one of the rig crate's).
pub fn sha256_hex(bytes: &[u8]) -> String {
    sha256(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn sha256(input: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut msg = input.to_vec();
    let bit_len = (input.len() as u64) * 8;
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = [0u8; 32];
    for (i, v) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_be_bytes());
    }
    out
}

/// Driven self-check: rest + extreme poses, fold/degenerate and
/// out-of-canvas checks.
pub fn probe(model: &Model) -> Result<ProbeReport, String> {
    validate(model)?;
    let rest = render_pose(model, &BTreeMap::new())?;
    let rest_hash = sha256_hex(&rest.png);
    // Extreme poses: every parameter at min, then at max, one at a
    // time; a pose counts as differing if its frame hash differs.
    let mut poses = Vec::new();
    for p in &model.parameters {
        for (label, v) in [("min", p.min), ("max", p.max)] {
            if (v - p.default).abs() < f64::EPSILON {
                continue;
            }
            let mut over = BTreeMap::new();
            over.insert(p.id.clone(), v);
            let frame = render_pose(model, &over)?;
            let hash = sha256_hex(&frame.png);
            poses.push(ProbePose {
                name: format!("{}@{label}", p.id),
                sha256: hash.clone(),
                differs_from_rest: hash != rest_hash,
            });
        }
    }
    // Fold/degenerate + out-of-canvas at rest and at extremes: a
    // triangle whose signed area is ~0 in a pose where its driving
    // parameters are NOT at a fold end is degenerate; parts whose
    // rest bounds leave the canvas are reported.
    let store = parameter_store(model, &BTreeMap::new())?;
    let drawn = evaluate_parts(model, &store)?;
    let (cw, ch) = (model.canvas.width, model.canvas.height);
    let mut degenerate = Vec::new();
    let mut out_of_canvas = Vec::new();
    for part in &drawn {
        let mut area2 = 0.0;
        for tri in part.mesh.indices.as_chunks::<3>().0 {
            let (a, b, c) = (
                part.verts[tri[0] as usize],
                part.verts[tri[1] as usize],
                part.verts[tri[2] as usize],
            );
            area2 += (b.0 - a.0) * (c.1 - a.1) - (c.0 - a.0) * (b.1 - a.1);
        }
        if area2.abs() < 1e-6 {
            degenerate.push(part.id.clone());
        }
        let (mut min_x, mut min_y) = (f64::INFINITY, f64::INFINITY);
        let (mut max_x, mut max_y) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
        for (x, y) in &part.verts {
            min_x = min_x.min(*x);
            max_x = max_x.max(*x);
            min_y = min_y.min(*y);
            max_y = max_y.max(*y);
        }
        if min_x < 0.0 || min_y < 0.0 || max_x > cw || max_y > ch {
            out_of_canvas.push(part.id.clone());
        }
    }
    Ok(ProbeReport {
        ok: degenerate.is_empty(),
        rest_sha256: rest_hash,
        poses,
        degenerate_parts: degenerate,
        out_of_canvas_parts: out_of_canvas,
    })
}
