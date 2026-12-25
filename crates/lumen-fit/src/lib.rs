//! lumen-fit — character-fitting instruments for the factory route.
//!
//! Clean-room implementations of the operations SK-0687
//! (`game-3d-fit-character-anatomy`) calls for:
//! two-direction surface agreement (`agree`), band section profiles
//! (`sections`), morph projected-area sweeps (`sweep`), bounded
//! least-squares proposal steps (`propose`), and guarded foundry-spec
//! reads/writes with optimistic-concurrency expected values
//! (`spec_get` / `spec_set` / `spec_hash`), and the reference-fit
//! gap instrument (`refgap`): forward+reverse p95/max/RMS gaps
//! with the density caveat carried in the result type.
//!
//! Every function is a pure function of its inputs; every report is
//! deterministic JSON. Distances are reported in millimetres.

pub mod refgap;
pub mod sheet;

use serde::Serialize;
use std::collections::BTreeMap;
use std::fmt;

#[derive(Debug)]
pub struct FitError(pub String);

impl fmt::Display for FitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}
impl std::error::Error for FitError {}

type R<T> = Result<T, FitError>;

fn err<T>(msg: impl Into<String>) -> R<T> {
    Err(FitError(msg.into()))
}

// ---------------------------------------------------------------- model

#[derive(Debug, Clone)]
pub struct TargetData {
    pub name: String,
    pub deltas: Vec<[f32; 3]>,
}

#[derive(Debug, Clone)]
pub struct MeshData {
    pub name: String,
    /// World-space positions.
    pub positions: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
    pub targets: Vec<TargetData>,
}

#[derive(Debug, Clone)]
pub struct Model {
    pub meshes: Vec<MeshData>,
}

type Mat4 = [[f32; 4]; 4];

fn mat_mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [[0.0f32; 4]; 4];
    for c in 0..4 {
        for r in 0..4 {
            out[c][r] =
                a[0][r] * b[c][0] + a[1][r] * b[c][1] + a[2][r] * b[c][2] + a[3][r] * b[c][3];
        }
    }
    out
}

fn mat_apply(m: &Mat4, p: [f32; 3]) -> [f32; 3] {
    let (x, y, z) = (p[0], p[1], p[2]);
    [
        m[0][0] * x + m[1][0] * y + m[2][0] * z + m[3][0],
        m[0][1] * x + m[1][1] * y + m[2][1] * z + m[3][1],
        m[0][2] * x + m[1][2] * y + m[2][2] * z + m[3][2],
    ]
}

const IDENTITY: Mat4 = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

/// Morph target names per mesh index, read from the document's own
/// JSON (the gltf crate's typed extras are Void under import_slice).
fn target_names_by_mesh(bytes: &[u8]) -> Vec<Vec<String>> {
    let json_bytes: Option<Vec<u8>> = if bytes.len() > 20 && &bytes[0..4] == b"glTF" {
        let jlen = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        bytes.get(20..20 + jlen).map(|s| s.to_vec())
    } else {
        Some(bytes.to_vec())
    };
    let Some(jb) = json_bytes else {
        return Vec::new();
    };
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(&jb) else {
        return Vec::new();
    };
    let Some(meshes) = v.get("meshes").and_then(|m| m.as_array()) else {
        return Vec::new();
    };
    meshes
        .iter()
        .map(|m| {
            m.get("extras")
                .and_then(|e| e.get("targetNames"))
                .and_then(|t| t.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|s| s.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default()
        })
        .collect()
}

/// Load a GLB/glTF model: world-space positions, indices, morph targets.
pub fn load_model(bytes: &[u8]) -> R<Model> {
    let names_by_mesh = target_names_by_mesh(bytes);
    let (doc, buffers, _images) =
        gltf::import_slice(bytes).map_err(|e| FitError(format!("glTF import failed: {e}")))?;
    // node world transforms
    let mut world: Vec<Option<Mat4>> = vec![None; doc.nodes().len()];
    fn walk(node: gltf::Node<'_>, parent: &Mat4, world: &mut Vec<Option<Mat4>>) {
        let local: Mat4 = node.transform().matrix();
        let m = mat_mul(parent, &local);
        world[node.index()] = Some(m);
        for child in node.children() {
            walk(child, &m, world);
        }
    }
    for scene in doc.scenes() {
        for node in scene.nodes() {
            walk(node, &IDENTITY, &mut world);
        }
    }

    let mut meshes = Vec::new();
    for node in doc.nodes() {
        let Some(mesh) = node.mesh() else { continue };
        let m4 = world[node.index()].unwrap_or(IDENTITY);
        // morph target names live in mesh extras as targetNames
        let target_names: Vec<String> =
            names_by_mesh.get(mesh.index()).cloned().unwrap_or_default();
        for prim in mesh.primitives() {
            let reader = prim.reader(|b| Some(&buffers[b.index()]));
            let raw_pos: Vec<[f32; 3]> = reader
                .read_positions()
                .ok_or_else(|| {
                    FitError(format!(
                        "mesh {} primitive lacks POSITION",
                        mesh.name().unwrap_or("?")
                    ))
                })?
                .collect();
            let positions: Vec<[f32; 3]> = raw_pos.iter().map(|p| mat_apply(&m4, *p)).collect();
            let indices: Vec<u32> = match reader.read_indices() {
                Some(idx) => idx.into_u32().collect(),
                None => (0..positions.len() as u32).collect(),
            };
            let mut targets = Vec::new();
            for (i, t) in prim.morph_targets().enumerate() {
                let Some(tp) = t.positions() else { continue };
                let deltas = read_accessor_vec3(&doc, &buffers, tp)?;
                let name = target_names
                    .get(i)
                    .cloned()
                    .unwrap_or_else(|| format!("target_{i}"));
                targets.push(TargetData { name, deltas });
            }
            meshes.push(MeshData {
                name: mesh.name().unwrap_or("unnamed").to_owned(),
                positions,
                indices,
                targets,
            });
        }
    }
    if meshes.is_empty() {
        return err("model carries no mesh primitives");
    }
    Ok(Model { meshes })
}

fn read_accessor_vec3(
    doc: &gltf::Document,
    buffers: &[gltf::buffer::Data],
    acc: gltf::Accessor<'_>,
) -> R<Vec<[f32; 3]>> {
    let _ = doc;
    // base values: an accessor without a buffer view is zero-filled
    let mut out = vec![[0.0f32; 3]; acc.count()];
    if let Some(view) = acc.view() {
        let buf = &buffers[view.buffer().index()];
        let start = view.offset() + acc.offset();
        let stride = view.stride().unwrap_or(12);
        for (i, slot) in out.iter_mut().enumerate() {
            let off = start + i * stride;
            let b = buf
                .get(off..off + 12)
                .ok_or_else(|| FitError("accessor overruns buffer".into()))?;
            *slot = [
                f32::from_le_bytes(b[0..4].try_into().unwrap()),
                f32::from_le_bytes(b[4..8].try_into().unwrap()),
                f32::from_le_bytes(b[8..12].try_into().unwrap()),
            ];
        }
    }
    // sparse overlay: named indices carry replacement values
    if let Some(sparse) = acc.sparse() {
        let idx = sparse.indices();
        let idx_view = idx.view();
        let ibuf = &buffers[idx_view.buffer().index()];
        let istart = idx_view.offset() + idx.offset();
        let icount = sparse.count();
        let mut indices = Vec::with_capacity(icount);
        for i in 0..icount {
            let v = match idx.index_type() {
                gltf::accessor::sparse::IndexType::U8 => {
                    let off = istart + i;
                    *ibuf
                        .get(off)
                        .ok_or_else(|| FitError("sparse index overruns buffer".into()))?
                        as u32
                }
                gltf::accessor::sparse::IndexType::U16 => {
                    let off = istart + i * 2;
                    let b = ibuf
                        .get(off..off + 2)
                        .ok_or_else(|| FitError("sparse index overruns buffer".into()))?;
                    u16::from_le_bytes(b.try_into().unwrap()) as u32
                }
                gltf::accessor::sparse::IndexType::U32 => {
                    let off = istart + i * 4;
                    let b = ibuf
                        .get(off..off + 4)
                        .ok_or_else(|| FitError("sparse index overruns buffer".into()))?;
                    u32::from_le_bytes(b.try_into().unwrap())
                }
            };
            indices.push(v);
        }
        // sparse values are tightly packed vec3 in their own view
        let vals = sparse.values();
        let vview = vals.view();
        let vbuf = &buffers[vview.buffer().index()];
        let vstart = vview.offset() + vals.offset();
        for (k, ix) in indices.iter().enumerate() {
            let off = vstart + k * 12;
            let b = vbuf
                .get(off..off + 12)
                .ok_or_else(|| FitError("sparse value overruns buffer".into()))?;
            out[*ix as usize] = [
                f32::from_le_bytes(b[0..4].try_into().unwrap()),
                f32::from_le_bytes(b[4..8].try_into().unwrap()),
                f32::from_le_bytes(b[8..12].try_into().unwrap()),
            ];
        }
    }
    Ok(out)
}

impl Model {
    pub fn triangle_count(&self) -> usize {
        self.meshes.iter().map(|m| m.indices.len() / 3).sum()
    }
    /// All triangles as (a, b, c) world positions.
    pub fn triangles(&self) -> Vec<[[f32; 3]; 3]> {
        self.triangles_in(None)
    }

    /// Triangles of meshes whose name contains `filter` (all when None).
    pub fn triangles_in(&self, filter: Option<&str>) -> Vec<[[f32; 3]; 3]> {
        let mut out = Vec::new();
        for m in &self.meshes {
            if let Some(f) = filter
                && !m.name.contains(f)
            {
                continue;
            }
            for t in m.indices.as_chunks::<3>().0 {
                out.push([
                    m.positions[t[0] as usize],
                    m.positions[t[1] as usize],
                    m.positions[t[2] as usize],
                ]);
            }
        }
        out
    }
}

// ---------------------------------------------------------------- BVH

struct Bvh {
    tris: Vec<[[f32; 3]; 3]>,
    nodes: Vec<BvhNode>,
}

struct BvhNode {
    min: [f32; 3],
    max: [f32; 3],
    left: Option<usize>,
    right: Option<usize>,
    start: usize,
    count: usize,
}

impl Bvh {
    fn build(mut tris: Vec<[[f32; 3]; 3]>) -> Bvh {
        let mut nodes = Vec::new();
        let n = tris.len();
        build_node(&mut tris, 0, n, &mut nodes);
        Bvh { tris, nodes }
    }
    fn nearest(&self, p: [f32; 3]) -> f32 {
        let mut best = f32::INFINITY;
        self.query(0, p, &mut best);
        best.sqrt()
    }
    fn query(&self, ni: usize, p: [f32; 3], best: &mut f32) {
        let node = &self.nodes[ni];
        if aabb_dist2(node.min, node.max, p) > *best {
            return;
        }
        if node.count > 0 {
            for tri in &self.tris[node.start..node.start + node.count] {
                let d2 = point_tri_dist2(p, *tri);
                if d2 < *best {
                    *best = d2;
                }
            }
            return;
        }
        if let (Some(l), Some(r)) = (node.left, node.right) {
            // visit nearer child first
            let dl = aabb_dist2(self.nodes[l].min, self.nodes[l].max, p);
            let dr = aabb_dist2(self.nodes[r].min, self.nodes[r].max, p);
            if dl < dr {
                self.query(l, p, best);
                self.query(r, p, best);
            } else {
                self.query(r, p, best);
                self.query(l, p, best);
            }
        }
    }
}

fn build_node(
    tris: &mut Vec<[[f32; 3]; 3]>,
    start: usize,
    end: usize,
    nodes: &mut Vec<BvhNode>,
) -> usize {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for t in &tris[start..end] {
        for v in t {
            for a in 0..3 {
                min[a] = min[a].min(v[a]);
                max[a] = max[a].max(v[a]);
            }
        }
    }
    let idx = nodes.len();
    nodes.push(BvhNode {
        min,
        max,
        left: None,
        right: None,
        start,
        count: 0,
    });
    let count = end - start;
    if count <= 16 {
        nodes[idx].count = count;
        return idx;
    }
    let mut axis = 0;
    let mut best_extent = 0.0f32;
    for a in 0..3 {
        let e = max[a] - min[a];
        if e > best_extent {
            best_extent = e;
            axis = a;
        }
    }
    let mid = start + count / 2;
    tris[start..end].select_nth_unstable_by(mid - start, |a, b| {
        centroid(a)[axis]
            .partial_cmp(&centroid(b)[axis])
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let l = build_node(tris, start, mid, nodes);
    let r = build_node(tris, mid, end, nodes);
    nodes[idx].left = Some(l);
    nodes[idx].right = Some(r);
    idx
}

fn centroid(t: &[[f32; 3]; 3]) -> [f32; 3] {
    [
        (t[0][0] + t[1][0] + t[2][0]) / 3.0,
        (t[0][1] + t[1][1] + t[2][1]) / 3.0,
        (t[0][2] + t[1][2] + t[2][2]) / 3.0,
    ]
}

fn aabb_dist2(min: [f32; 3], max: [f32; 3], p: [f32; 3]) -> f32 {
    let mut d = 0.0f32;
    for a in 0..3 {
        let v = if p[a] < min[a] {
            min[a] - p[a]
        } else if p[a] > max[a] {
            p[a] - max[a]
        } else {
            0.0
        };
        d += v * v;
    }
    d
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn norm2(a: [f32; 3]) -> f32 {
    dot(a, a)
}

/// Squared distance from point to triangle (Ericson, RTCD 5.1.5).
fn point_tri_dist2(p: [f32; 3], t: [[f32; 3]; 3]) -> f32 {
    let (a, b, c) = (t[0], t[1], t[2]);
    let ab = sub(b, a);
    let ac = sub(c, a);
    let ap = sub(p, a);
    let d1 = dot(ab, ap);
    let d2 = dot(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return norm2(ap);
    }
    let bp = sub(p, b);
    let d3 = dot(ab, bp);
    let d4 = dot(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return norm2(bp);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        let q = [a[0] + v * ab[0], a[1] + v * ab[1], a[2] + v * ab[2]];
        return norm2(sub(p, q));
    }
    let cp = sub(p, c);
    let d5 = dot(ab, cp);
    let d6 = dot(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return norm2(cp);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        let q = [a[0] + w * ac[0], a[1] + w * ac[1], a[2] + w * ac[2]];
        return norm2(sub(p, q));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        let bc = sub(c, b);
        let q = [b[0] + w * bc[0], b[1] + w * bc[1], b[2] + w * bc[2]];
        return norm2(sub(p, q));
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    let q = [
        a[0] + ab[0] * v + ac[0] * w,
        a[1] + ab[1] * v + ac[1] * w,
        a[2] + ab[2] * v + ac[2] * w,
    ];
    norm2(sub(p, q))
}

// ---------------------------------------------------------------- agree

#[derive(Debug, Serialize)]
pub struct DistStats {
    pub samples: usize,
    pub mean_mm: f64,
    pub p90_mm: f64,
    pub max_mm: f64,
}

fn stats(mut d: Vec<f32>) -> DistStats {
    d.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = d.len();
    let mean = if n == 0 {
        0.0
    } else {
        d.iter().map(|v| *v as f64).sum::<f64>() / n as f64
    };
    let p90 = if n == 0 {
        0.0
    } else {
        d[((0.9 * n as f64).ceil() as usize).min(n) - 1] as f64
    };
    let max = d.last().copied().unwrap_or(0.0) as f64;
    DistStats {
        samples: n,
        mean_mm: mean * 1000.0,
        p90_mm: p90 * 1000.0,
        max_mm: max * 1000.0,
    }
}

#[derive(Debug, Serialize)]
pub struct AgreeRegion {
    pub region: String,
    /// samples on the model measured against the reference surface
    pub to_reference: DistStats,
    /// samples on the reference measured against the model surface (the reverse-gap direction)
    pub from_reference: DistStats,
}

#[derive(Debug, Serialize)]
pub struct AgreeReport {
    pub operation: &'static str,
    pub model_triangles: usize,
    pub reference_triangles: usize,
    pub whole: AgreeRegion,
    pub regions: Vec<AgreeRegion>,
}

/// Deterministic sample set for a mesh: every vertex + every triangle centroid.
pub(crate) fn mesh_samples(m: &MeshData) -> Vec<[f32; 3]> {
    let mut out = Vec::with_capacity(m.positions.len() + m.indices.len() / 3);
    out.extend_from_slice(&m.positions);
    for t in m.indices.as_chunks::<3>().0 {
        out.push(centroid(&[
            m.positions[t[0] as usize],
            m.positions[t[1] as usize],
            m.positions[t[2] as usize],
        ]));
    }
    out
}

/// Two-direction surface agreement between a model and a reference.
/// Regions are the artefacts' own mesh names (the build record's part
/// decomposition); distances are always against the whole other model.
pub fn agree(model: &Model, reference: &Model) -> AgreeReport {
    let model_bvh = Bvh::build(model.triangles());
    let ref_bvh = Bvh::build(reference.triangles());

    let mut whole_to: Vec<f32> = Vec::new();
    let mut whole_from: Vec<f32> = Vec::new();
    let mut by_region: BTreeMap<String, (Vec<f32>, Vec<f32>)> = BTreeMap::new();

    for m in &model.meshes {
        let entry = by_region.entry(m.name.clone()).or_default();
        for p in mesh_samples(m) {
            let d = ref_bvh.nearest(p);
            entry.0.push(d);
            whole_to.push(d);
        }
    }
    for m in &reference.meshes {
        let entry = by_region.entry(m.name.clone()).or_default();
        for p in mesh_samples(m) {
            let d = model_bvh.nearest(p);
            entry.1.push(d);
            whole_from.push(d);
        }
    }

    let regions = by_region
        .into_iter()
        .map(|(name, (to, from))| AgreeRegion {
            region: name,
            to_reference: stats(to),
            from_reference: stats(from),
        })
        .collect();
    AgreeReport {
        operation: "agree",
        model_triangles: model.triangle_count(),
        reference_triangles: reference.triangle_count(),
        whole: AgreeRegion {
            region: "whole".into(),
            to_reference: stats(whole_to),
            from_reference: stats(whole_from),
        },
        regions,
    }
}

// ---------------------------------------------------------------- sections

#[derive(Debug, Serialize)]
pub struct SectionRow {
    pub height_mm: f64,
    pub width_mm: f64,
    pub depth_mm: f64,
    /// perimeter of the convex hull of the section points — the tape
    /// measure around the scoped geometry at this height
    pub circumference_mm: f64,
    pub segments: usize,
}

#[derive(Debug, Serialize)]
pub struct SectionProfile {
    pub rows: Vec<SectionRow>,
    /// height (mm, model frame) of the widest section in the band
    pub peak_height_mm: f64,
    pub peak_width_mm: f64,
    /// circumference (mm) at the peak-height row
    pub peak_circumference_mm: f64,
    /// height (mm) of the greatest circumference in the band
    pub peak_circumference_height_mm: f64,
}

/// Perimeter of the convex hull of XZ points (monotone chain).
fn hull_perimeter(pts: &[[f32; 3]]) -> f64 {
    let mut p: Vec<(f64, f64)> = pts.iter().map(|q| (q[0] as f64, q[2] as f64)).collect();
    p.sort_by(|a, b| {
        a.0.partial_cmp(&b.0)
            .unwrap()
            .then(a.1.partial_cmp(&b.1).unwrap())
    });
    p.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9);
    if p.len() < 3 {
        return 0.0;
    }
    let cross = |o: (f64, f64), a: (f64, f64), b: (f64, f64)| {
        (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
    };
    let mut lower: Vec<(f64, f64)> = Vec::new();
    for &q in &p {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], q) <= 0.0 {
            lower.pop();
        }
        lower.push(q);
    }
    let mut upper: Vec<(f64, f64)> = Vec::new();
    for &q in p.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], q) <= 0.0 {
            upper.pop();
        }
        upper.push(q);
    }
    let mut hull = lower;
    hull.extend_from_slice(&upper[1..upper.len().saturating_sub(1)]);
    let mut per = 0.0f64;
    for i in 0..hull.len() {
        let a = hull[i];
        let b = hull[(i + 1) % hull.len()];
        per += ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt();
    }
    per * 1000.0
}

/// Horizontal (constant-Y) section profile of a model across a height
/// band. Width = X extent of the section, depth = Z extent.
pub fn sections(
    model: &Model,
    y0: f32,
    y1: f32,
    step: f32,
    mesh_filter: Option<&str>,
) -> R<SectionProfile> {
    if step <= 0.0 || y1 < y0 {
        return err("sections: bad band or step");
    }
    let tris = model.triangles_in(mesh_filter);
    if tris.is_empty() {
        return err("sections: no triangles in scope (mesh filter matched nothing)");
    }
    let mut rows = Vec::new();
    let mut h = y0;
    while h <= y1 + 1e-6 {
        let mut pts: Vec<[f32; 3]> = Vec::new();
        for t in &tris {
            // collect crossings of the plane y=h with the triangle edges
            let mut cross_pts: Vec<[f32; 3]> = Vec::new();
            for e in 0..3 {
                let a = t[e];
                let b = t[(e + 1) % 3];
                let (da, db) = (a[1] - h, b[1] - h);
                if (da <= 0.0 && db > 0.0) || (db <= 0.0 && da > 0.0) {
                    let s = da / (da - db);
                    cross_pts.push([a[0] + s * (b[0] - a[0]), h, a[2] + s * (b[2] - a[2])]);
                }
            }
            if cross_pts.len() == 2 {
                pts.push(cross_pts[0]);
                pts.push(cross_pts[1]);
            }
        }
        let (w, d) = if pts.is_empty() {
            (0.0, 0.0)
        } else {
            let (mut x0, mut x1, mut z0, mut z1) = (
                f32::INFINITY,
                f32::NEG_INFINITY,
                f32::INFINITY,
                f32::NEG_INFINITY,
            );
            for p in &pts {
                x0 = x0.min(p[0]);
                x1 = x1.max(p[0]);
                z0 = z0.min(p[2]);
                z1 = z1.max(p[2]);
            }
            (x1 - x0, z1 - z0)
        };
        rows.push(SectionRow {
            height_mm: h as f64 * 1000.0,
            width_mm: w as f64 * 1000.0,
            depth_mm: d as f64 * 1000.0,
            circumference_mm: hull_perimeter(&pts),
            segments: pts.len() / 2,
        });
        h += step;
    }
    let peak = rows
        .iter()
        .max_by(|a, b| {
            a.width_mm
                .partial_cmp(&b.width_mm)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .ok_or_else(|| FitError("sections: empty band".into()))?;
    let cpeak = rows
        .iter()
        .max_by(|a, b| {
            a.circumference_mm
                .partial_cmp(&b.circumference_mm)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .ok_or_else(|| FitError("sections: empty band".into()))?;
    Ok(SectionProfile {
        peak_height_mm: peak.height_mm,
        peak_width_mm: peak.width_mm,
        peak_circumference_mm: peak.circumference_mm,
        peak_circumference_height_mm: cpeak.height_mm,
        rows,
    })
}

// ---------------------------------------------------------------- sweep

#[derive(Debug, Serialize)]
pub struct SweepReport {
    pub operation: &'static str,
    pub target: String,
    pub mesh_filter: String,
    pub steps: usize,
    pub swept_triangles: usize,
    /// total unsigned projected (XY) area per step, mm^2
    pub area_mm2: Vec<f64>,
    /// total true 3D surface area per step, mm^2
    pub surface_area_mm2: Vec<f64>,
    /// triangles whose projected orientation flipped vs rest, per step
    /// (non-degenerate rest projections only)
    pub flipped: Vec<usize>,
    /// triangles whose 3D normal reversed vs rest, per step — under a
    /// linear morph blend this requires folding through zero area
    pub normal_reversed: Vec<usize>,
    pub collapse: bool,
    pub reversal: bool,
    pub flagged: bool,
}

/// Projected-area sweep of one morph target over the primitives that
/// carry it (optionally restricted to meshes whose name contains
/// `mesh_filter`). Mirrors the humanoit sweep contract: collapse =
/// swept surface's projected area falls below 25% of rest; reversal =
/// any swept triangle's projected orientation flips vs rest.
pub fn sweep(model: &Model, target_name: &str, mesh_filter: &str, steps: usize) -> R<SweepReport> {
    if steps < 2 {
        return err("sweep: steps must be >= 2");
    }
    // gather (base tri, delta tri) for swept primitives
    let mut base: Vec<[[f32; 3]; 3]> = Vec::new();
    let mut delta: Vec<[[f32; 3]; 3]> = Vec::new();
    for m in &model.meshes {
        if !mesh_filter.is_empty() && !m.name.to_lowercase().contains(&mesh_filter.to_lowercase()) {
            continue;
        }
        let Some(t) = m.targets.iter().find(|t| t.name == target_name) else {
            continue;
        };
        if t.deltas.len() != m.positions.len() {
            return err(format!(
                "sweep: target {target_name} on {} has {} deltas for {} positions",
                m.name,
                t.deltas.len(),
                m.positions.len()
            ));
        }
        for tri in m.indices.as_chunks::<3>().0 {
            let mut bt = [[0.0f32; 3]; 3];
            let mut dt = [[0.0f32; 3]; 3];
            for (k, vi) in tri.iter().enumerate() {
                bt[k] = m.positions[*vi as usize];
                dt[k] = t.deltas[*vi as usize];
            }
            base.push(bt);
            delta.push(dt);
        }
    }
    if base.is_empty() {
        return err(format!(
            "sweep: setup failure — no primitive carries target {target_name} under filter '{mesh_filter}'"
        ));
    }
    let signed = |t: &[[f32; 3]; 3]| -> f64 {
        0.5 * ((t[1][0] - t[0][0]) as f64 * (t[2][1] - t[0][1]) as f64
            - (t[2][0] - t[0][0]) as f64 * (t[1][1] - t[0][1]) as f64)
    };
    let normal = |t: &[[f32; 3]; 3]| -> [f64; 3] {
        let u = [
            (t[1][0] - t[0][0]) as f64,
            (t[1][1] - t[0][1]) as f64,
            (t[1][2] - t[0][2]) as f64,
        ];
        let v = [
            (t[2][0] - t[0][0]) as f64,
            (t[2][1] - t[0][1]) as f64,
            (t[2][2] - t[0][2]) as f64,
        ];
        [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ]
    };
    // A projected-winding flip is only evidence for triangles whose rest
    // projection is non-degenerate: a near-edge-on triangle flips its
    // projected sign under any perturbation without folding. Floor:
    // 0.01 mm^2 of projected area in model units squared (1e-8 m^2).
    const PROJ_FLOOR: f64 = 1.0e-8;
    let rest_signs: Vec<f64> = base.iter().map(signed).collect();
    let rest_normals: Vec<[f64; 3]> = base.iter().map(normal).collect();
    let mut areas = Vec::with_capacity(steps);
    let mut surface_areas = Vec::with_capacity(steps);
    let mut flipped = Vec::with_capacity(steps);
    let mut normal_reversed = Vec::with_capacity(steps);
    for i in 0..steps {
        let w = i as f32 / (steps - 1) as f32;
        let mut total = 0.0f64;
        let mut surf = 0.0f64;
        let mut flips = 0usize;
        let mut revs = 0usize;
        for (j, bt) in base.iter().enumerate() {
            let mut dt = [[0.0f32; 3]; 3];
            for k in 0..3 {
                dt[k] = [
                    bt[k][0] + w * delta[j][k][0],
                    bt[k][1] + w * delta[j][k][1],
                    bt[k][2] + w * delta[j][k][2],
                ];
            }
            let s = signed(&dt);
            total += s.abs();
            let n = normal(&dt);
            surf += 0.5 * (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            if rest_signs[j].abs() > PROJ_FLOOR
                && s.abs() > PROJ_FLOOR
                && s.signum() != rest_signs[j].signum()
            {
                flips += 1;
            }
            // a morph is a linear blend: a triangle's 3D normal can only
            // reverse by passing through zero area — a true fold-through
            let rn = &rest_normals[j];
            let rl = (rn[0] * rn[0] + rn[1] * rn[1] + rn[2] * rn[2]).sqrt();
            let nl = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            if rl > 0.0 && nl > 0.0 && (rn[0] * n[0] + rn[1] * n[1] + rn[2] * n[2]) < 0.0 {
                revs += 1;
            }
        }
        areas.push(total * 1.0e6);
        surface_areas.push(surf * 1.0e6);
        flipped.push(flips);
        normal_reversed.push(revs);
    }
    let rest = areas[0];
    let min_area = areas.iter().copied().fold(f64::INFINITY, f64::min);
    let collapse = rest > 0.0 && min_area < 0.25 * rest;
    // The flag rests on the projection-free signals: a normal reversal
    // under a linear blend is a fold-through, and collapse is collapse.
    // Projected flips alone are view-dependent (a jaw rotating past
    // edge-on flips its XY winding without folding) — reported, not gated.
    let reversal = normal_reversed.iter().any(|f| *f > 0);
    Ok(SweepReport {
        operation: "sweep",
        target: target_name.into(),
        mesh_filter: mesh_filter.into(),
        steps,
        swept_triangles: base.len(),
        area_mm2: areas,
        surface_area_mm2: surface_areas,
        flipped,
        normal_reversed,
        collapse,
        reversal,
        flagged: collapse || reversal,
    })
}

// ---------------------------------------------------------------- propose

#[derive(Debug, serde::Deserialize)]
pub struct ProposeInput {
    /// desired change per feature (mm)
    pub target: BTreeMap<String, f64>,
    /// measurement repeatability (mm): predicted gains below this are noise
    pub repeatability_mm: f64,
    pub params: Vec<ProposeParam>,
}

#[derive(Debug, serde::Deserialize)]
pub struct ProposeParam {
    pub name: String,
    /// measured feature change per unit of this parameter
    pub response: BTreeMap<String, f64>,
    /// maximum absolute step allowed for this parameter
    pub max_step: f64,
}

#[derive(Debug, Serialize)]
pub struct ProposeReport {
    pub operation: &'static str,
    /// bounded step per parameter (0 for no-response parameters)
    pub step: BTreeMap<String, f64>,
    pub clamped: Vec<String>,
    pub no_response: Vec<String>,
    /// predicted feature values after the step
    pub predicted: BTreeMap<String, f64>,
    /// predicted residual norm (mm) before / after
    pub residual_before_mm: f64,
    pub residual_after_mm: f64,
    /// true when the predicted improvement is below repeatability
    pub below_repeatability: bool,
}

/// Bounded least-squares proposal: solve R x ~= target by normal
/// equations, clamp each step to its bound, flag no-response
/// parameters and below-repeatability predictions. Deterministic.
pub fn propose(input: &ProposeInput) -> R<ProposeReport> {
    let features: Vec<String> = input.target.keys().cloned().collect();
    let nf = features.len();
    let np = input.params.len();
    if nf == 0 || np == 0 {
        return err("propose: empty target or params");
    }
    // response matrix R (nf x np)
    let r: Vec<Vec<f64>> = features
        .iter()
        .map(|f| {
            input
                .params
                .iter()
                .map(|p| p.response.get(f).copied().unwrap_or(0.0))
                .collect()
        })
        .collect();
    let t: Vec<f64> = features.iter().map(|f| input.target[f]).collect();

    let mut no_response = Vec::new();
    for (j, p) in input.params.iter().enumerate() {
        if (0..nf).all(|i| r[i][j].abs() < 1e-9) {
            no_response.push(p.name.clone());
        }
    }

    // normal equations A = R^T R + 1e-9 I, b = R^T t
    let mut a = vec![vec![0.0f64; np]; np];
    let mut b = vec![0.0f64; np];
    for i in 0..np {
        for j in 0..np {
            a[i][j] = (0..nf).map(|k| r[k][i] * r[k][j]).sum();
        }
        a[i][i] += 1e-9;
        b[i] = (0..nf).map(|k| r[k][i] * t[k]).sum::<f64>();
    }
    // gaussian elimination with partial pivot
    let mut x = vec![0.0f64; np];
    let mut m: Vec<Vec<f64>> = a
        .iter()
        .zip(b.iter())
        .map(|(row, bi)| {
            let mut v = row.clone();
            v.push(*bi);
            v
        })
        .collect();
    for col in 0..np {
        let mut piv = col;
        for row in col + 1..np {
            if m[row][col].abs() > m[piv][col].abs() {
                piv = row;
            }
        }
        m.swap(col, piv);
        let d = m[col][col];
        if d.abs() < 1e-12 {
            continue;
        }
        for row in 0..np {
            if row != col {
                let f = m[row][col] / d;
                for k in col..=np {
                    m[row][k] -= f * m[col][k];
                }
            }
        }
    }
    for i in 0..np {
        x[i] = if m[i][i].abs() < 1e-12 {
            0.0
        } else {
            m[i][np] / m[i][i]
        };
    }

    let mut step = BTreeMap::new();
    let mut clamped = Vec::new();
    for (j, p) in input.params.iter().enumerate() {
        let mut v = x[j];
        if no_response.contains(&p.name) {
            v = 0.0;
        }
        if v.abs() > p.max_step {
            clamped.push(p.name.clone());
            v = v.signum() * p.max_step;
        }
        step.insert(p.name.clone(), v);
    }
    let mut predicted = BTreeMap::new();
    let mut res_after = 0.0f64;
    for (i, f) in features.iter().enumerate() {
        let v: f64 = (0..np).map(|j| r[i][j] * step[&input.params[j].name]).sum();
        predicted.insert(f.clone(), v);
        res_after += (t[i] - v) * (t[i] - v);
    }
    let res_before: f64 = t.iter().map(|v| v * v).sum::<f64>().sqrt();
    let res_after = res_after.sqrt();
    Ok(ProposeReport {
        operation: "propose",
        step,
        clamped,
        no_response,
        predicted,
        residual_before_mm: res_before,
        residual_after_mm: res_after,
        below_repeatability: (res_before - res_after) < input.repeatability_mm,
    })
}

// ---------------------------------------------------------------- spec ops

fn spec_path_get<'a>(v: &'a serde_json::Value, path: &str) -> R<&'a serde_json::Value> {
    let mut cur = v;
    for key in path.split('.') {
        cur = cur
            .get(key)
            .ok_or_else(|| FitError(format!("spec path {path} missing at '{key}'")))?;
    }
    Ok(cur)
}

/// Read one value from a foundry spec by dotted path.
pub fn spec_get(spec: &serde_json::Value, path: &str) -> R<serde_json::Value> {
    Ok(spec_path_get(spec, path)?.clone())
}

/// Guarded spec write: the current value must equal `expected`
/// (optimistic concurrency — a mismatch refuses and the caller must
/// not write), numeric writes may be bounded by min/max. Returns the
/// updated document; the caller writes it and verifies by hash.
pub fn spec_set(
    spec: &serde_json::Value,
    path: &str,
    expected: &serde_json::Value,
    new_value: &serde_json::Value,
    min: Option<f64>,
    max: Option<f64>,
) -> R<serde_json::Value> {
    let cur = spec_path_get(spec, path)?;
    if cur != expected {
        return err(format!(
            "spec-set refused: {path} is {cur}, expected {expected} — batch rejected, re-read and reconsider"
        ));
    }
    if let Some(n) = new_value.as_f64() {
        if let Some(lo) = min
            && n < lo
        {
            return err(format!("spec-set refused: {path} = {n} below limit {lo}"));
        }
        if let Some(hi) = max
            && n > hi
        {
            return err(format!("spec-set refused: {path} = {n} above limit {hi}"));
        }
    }
    let mut out = spec.clone();
    let keys: Vec<&str> = path.split('.').collect();
    let mut node = &mut out;
    for key in &keys[..keys.len() - 1] {
        node = node
            .get_mut(*key)
            .ok_or_else(|| FitError(format!("spec path {path} missing at '{key}'")))?;
    }
    node[keys[keys.len() - 1]] = new_value.clone();
    Ok(out)
}

/// Canonical hash of a spec document: SHA-256 over its canonical JSON
/// serialisation (object keys sorted recursively — serde_json::Value
/// stores objects in a BTreeMap, so serialisation is canonical).
/// This is the fit crate's checkpoint identity; it is NOT the Prima
/// programme's canonical body hash, which applies its own field
/// selection rules — the two are never interchangeable.
pub fn spec_hash(spec: &serde_json::Value) -> String {
    sha256_hex(serde_json::to_string(spec).unwrap_or_default().as_bytes())
}

/// SHA-256 of a byte string, hex — the checkpoint identity.
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    let mut h = sha2::Sha256::new();
    h.update(bytes);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}
