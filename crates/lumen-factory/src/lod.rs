//! Automatic LOD chain export and single-material mobile bake.
//!
//! Contract summary:
//! - LOD chain: every part of a [`BaseMesh`] is decimated
//!   independently to `ceil(LOD1_RATIO * triangles)` for LOD1 and
//!   `ceil(LOD2_RATIO * triangles)` for LOD2, always from the LOD0
//!   original (never LOD1 -> LOD2).
//! - Decimation is a clean-room quadric-error edge collapse:
//!   per-vertex quadrics accumulated area-weighted from incident
//!   triangle planes; edges sit in a lazy priority queue keyed by
//!   collapse cost (the merged pair's quadric evaluated at the
//!   retained endpoint; the cheaper endpoint is retained); a
//!   collapse removes the triangles on the edge and any triangle
//!   made degenerate by it. Positions never move: the retained
//!   endpoint keeps its exact position.
//! - Skinning rule (winner-vertex): the surviving vertex keeps its
//!   own joints, weights, and uv verbatim; the collapsed vertex's
//!   influences are dropped with it (no blending). This works
//!   unchanged for static (zero-weight) and skinned meshes, and
//!   surviving weight sums are preserved exactly. Normals are
//!   recomputed as area-weighted face-normal averages after
//!   decimation.
//! - Provenance: every original vertex maps through the collapse
//!   chain to its final surviving vertex. The error report is the
//!   mean / max distance between an original vertex position and
//!   its representative's original position, divided by the LOD0
//!   bounding-box diagonal, as a percent. Computed from the real
//!   provenance map, never estimated.
//! - Mobile bake: all parts merge into one part named `mobile`
//!   (grid pack: parts in construction order into a
//!   `ceil(sqrt(n))`-column grid of atlas cells; each part's UV
//!   bounding box is normalized into its cell; the source albedo
//!   region for that bbox is resampled with a triangle filter into
//!   the cell of a fresh atlas). Atlas size is 1024 or 2048 only,
//!   fail-closed otherwise. The merged part written through
//!   `write_glb_with_texture` yields exactly one primitive / one
//!   material / one draw. Named skip: with no source texture
//!   supplied, the atlas is left white and only the UV repack and
//!   merge apply.
//! - Decimated and merged meshes carry an empty `head_masks`: the
//!   masks are aligned with the original head vertices and no
//!   longer align after vertices are dropped or merged.

#![forbid(unsafe_code)]

use std::cmp::Ordering;
use std::collections::{BTreeSet, BinaryHeap};
use std::io::Cursor;

use image::{DynamicImage, GenericImageView, ImageFormat, RgbaImage};

use crate::FactoryError;
use crate::base::{BaseMesh, MeshPart, Vertex};

/// Triangle-count ratio targeted by the first LOD level.
pub const LOD1_RATIO: f64 = 0.5;
/// Triangle-count ratio targeted by the second LOD level.
pub const LOD2_RATIO: f64 = 0.25;

/// A symmetric 4x4 quadric stored as its 10 unique entries:
/// `[q00, q01, q02, q03, q11, q12, q13, q22, q23, q33]`.
type Quadric = [f64; 10];

fn quadric_add(a: &Quadric, b: &Quadric) -> Quadric {
    let mut out = [0.0f64; 10];
    for i in 0..10 {
        out[i] = a[i] + b[i];
    }
    out
}

fn quadric_eval(q: &Quadric, p: [f32; 3]) -> f64 {
    let x = f64::from(p[0]);
    let y = f64::from(p[1]);
    let z = f64::from(p[2]);
    // v^T Q v with v = (x, y, z, 1).
    x * (q[0] * x + q[1] * y + q[2] * z + q[3])
        + y * (q[1] * x + q[4] * y + q[5] * z + q[6])
        + z * (q[2] * x + q[5] * y + q[7] * z + q[8])
        + (q[3] * x + q[6] * y + q[8] * z + q[9])
}

/// Cost of collapsing the edge `(a, b)`: the merged quadric
/// evaluated at the cheaper of the two endpoints.
fn edge_cost(quadrics: &[Quadric], vertices: &[Vertex], a: usize, b: usize) -> f64 {
    let merged = quadric_add(&quadrics[a], &quadrics[b]);
    let cost_a = quadric_eval(&merged, vertices[a].position);
    let cost_b = quadric_eval(&merged, vertices[b].position);
    cost_a.min(cost_b)
}

/// Lazy priority-queue entry: cheapest cost pops first; ties break
/// on the (smaller, larger) endpoint pair for determinism.
#[derive(Clone, Copy, Debug, PartialEq)]
struct QueueEntry {
    cost: f64,
    a: usize,
    b: usize,
}

impl Eq for QueueEntry {}

impl Ord for QueueEntry {
    fn cmp(&self, other: &Self) -> Ordering {
        // BinaryHeap is a max-heap: reverse the cost comparison so
        // the cheapest entry pops first.
        other
            .cost
            .total_cmp(&self.cost)
            .then_with(|| other.a.cmp(&self.a))
            .then_with(|| other.b.cmp(&self.b))
    }
}

impl PartialOrd for QueueEntry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Push an edge onto the lazy queue with its current collapse cost.
fn push_edge(
    heap: &mut BinaryHeap<QueueEntry>,
    quadrics: &[Quadric],
    vertices: &[Vertex],
    a: usize,
    b: usize,
) {
    if a == b {
        return;
    }
    let (lo, hi) = if a < b { (a, b) } else { (b, a) };
    heap.push(QueueEntry {
        cost: edge_cost(quadrics, vertices, lo, hi),
        a: lo,
        b: hi,
    });
}

/// One part after decimation, with its provenance map.
#[derive(Clone, Debug, PartialEq)]
pub struct DecimatedPart {
    /// The decimated part (surviving vertices in original order).
    pub part: MeshPart,
    /// `provenance[original_index] = index into part.vertices` of
    /// the final surviving representative of that original vertex.
    pub provenance: Vec<usize>,
}

/// Per-part LOD report: triangle counts and provenance error.
#[derive(Clone, Debug, PartialEq)]
pub struct LodPartReport {
    /// Part name.
    pub name: String,
    /// LOD0 (original) triangle count.
    pub lod0_triangles: usize,
    /// LOD1 triangle count after decimation.
    pub lod1_triangles: usize,
    /// LOD2 triangle count after decimation.
    pub lod2_triangles: usize,
    /// LOD1 mean provenance error, percent of the LOD0 bbox diagonal.
    pub lod1_mean_error_percent: f64,
    /// LOD1 max provenance error, percent of the LOD0 bbox diagonal.
    pub lod1_max_error_percent: f64,
    /// LOD2 mean provenance error, percent of the LOD0 bbox diagonal.
    pub lod2_mean_error_percent: f64,
    /// LOD2 max provenance error, percent of the LOD0 bbox diagonal.
    pub lod2_max_error_percent: f64,
}

/// A full LOD chain for one mesh: both decimated meshes plus the
/// per-part report.
#[derive(Clone, Debug, PartialEq)]
pub struct LodChain {
    /// The mesh with every part decimated to [`LOD1_RATIO`].
    pub lod1: BaseMesh,
    /// The mesh with every part decimated to [`LOD2_RATIO`].
    pub lod2: BaseMesh,
    /// Per-part counts and provenance errors, in construction order.
    pub reports: Vec<LodPartReport>,
}

/// Target triangle count for `ratio`: `ceil(ratio * triangles)`.
pub fn target_triangles(triangles: usize, ratio: f64) -> usize {
    (ratio * triangles as f64).ceil() as usize
}

fn validate_part(part: &MeshPart) -> Result<(), FactoryError> {
    if !part.indices.len().is_multiple_of(3) {
        return Err(FactoryError::MeshInvalid(format!(
            "part {} index count {} is not a multiple of 3",
            part.name,
            part.indices.len()
        )));
    }
    for vertex in &part.vertices {
        if !vertex.position.iter().all(|v| v.is_finite()) {
            return Err(FactoryError::MeshInvalid(format!(
                "part {} has a non-finite vertex position",
                part.name
            )));
        }
    }
    for &index in &part.indices {
        if usize::try_from(index).map_or(true, |i| i >= part.vertices.len()) {
            return Err(FactoryError::MeshInvalid(format!(
                "part {} index {index} out of range",
                part.name
            )));
        }
    }
    Ok(())
}

/// Decimate one part to at most `target` triangles by quadric-error
/// edge collapse. See the module contract for the exact rules.
pub fn decimate_part(part: &MeshPart, target: usize) -> Result<DecimatedPart, FactoryError> {
    validate_part(part)?;
    let vertex_count = part.vertices.len();
    let mut triangles: Vec<[usize; 3]> = part
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|chunk| [chunk[0] as usize, chunk[1] as usize, chunk[2] as usize])
        .collect();
    let mut tri_alive = vec![true; triangles.len()];
    let mut tri_count = triangles.len();

    // Per-vertex quadrics, area-weighted from incident planes.
    let mut quadrics: Vec<Quadric> = vec![[0.0; 10]; vertex_count];
    // Vertex -> incident live triangle indices.
    let mut vert_tris: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); vertex_count];
    for (tri_idx, tri) in triangles.iter().enumerate() {
        for &v in tri {
            vert_tris[v].insert(tri_idx);
        }
        let [a, b, c] = *tri;
        let pa = part.vertices[a].position;
        let pb = part.vertices[b].position;
        let pc = part.vertices[c].position;
        let ab = [
            f64::from(pb[0] - pa[0]),
            f64::from(pb[1] - pa[1]),
            f64::from(pb[2] - pa[2]),
        ];
        let ac = [
            f64::from(pc[0] - pa[0]),
            f64::from(pc[1] - pa[1]),
            f64::from(pc[2] - pa[2]),
        ];
        let cross = [
            ab[1] * ac[2] - ab[2] * ac[1],
            ab[2] * ac[0] - ab[0] * ac[2],
            ab[0] * ac[1] - ab[1] * ac[0],
        ];
        let twice_area = (cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2]).sqrt();
        if twice_area <= 0.0 {
            continue;
        }
        let area = 0.5 * twice_area;
        let n = [
            cross[0] / twice_area,
            cross[1] / twice_area,
            cross[2] / twice_area,
        ];
        let d = -(n[0] * f64::from(pa[0]) + n[1] * f64::from(pa[1]) + n[2] * f64::from(pa[2]));
        let plane = [n[0], n[1], n[2], d];
        let mut contribution = [0.0f64; 10];
        // Outer product plane * plane^T, upper triangle, area-weighted.
        let idx = [
            (0, 0),
            (0, 1),
            (0, 2),
            (0, 3),
            (1, 1),
            (1, 2),
            (1, 3),
            (2, 2),
            (2, 3),
            (3, 3),
        ];
        for (slot, &(r, c)) in idx.iter().enumerate() {
            contribution[slot] = area * plane[r] * plane[c];
        }
        for &v in tri {
            quadrics[v] = quadric_add(&quadrics[v], &contribution);
        }
    }

    let mut alive = vec![true; vertex_count];
    // rep[original] = current surviving original index.
    let mut rep: Vec<usize> = (0..vertex_count).collect();
    // members[survivor] = original indices it currently represents.
    let mut members: Vec<Vec<usize>> = (0..vertex_count).map(|i| vec![i]).collect();

    let mut heap: BinaryHeap<QueueEntry> = BinaryHeap::new();
    let mut initial_edges: BTreeSet<(usize, usize)> = BTreeSet::new();
    for tri in &triangles {
        for (x, y) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            initial_edges.insert(if x < y { (x, y) } else { (y, x) });
        }
    }
    for (a, b) in initial_edges {
        push_edge(&mut heap, &quadrics, &part.vertices, a, b);
    }

    while tri_count > target {
        let Some(entry) = heap.pop() else { break };
        let (a, b) = (entry.a, entry.b);
        if !alive[a] || !alive[b] {
            continue;
        }
        // Lazy validation: the edge must still exist on a live triangle.
        let edge_live = vert_tris[a]
            .iter()
            .any(|&t| tri_alive[t] && (triangles[t].contains(&a) && triangles[t].contains(&b)));
        if !edge_live {
            continue;
        }
        // Retain the cheaper endpoint under the merged quadric.
        let merged = quadric_add(&quadrics[a], &quadrics[b]);
        let cost_a = quadric_eval(&merged, part.vertices[a].position);
        let cost_b = quadric_eval(&merged, part.vertices[b].position);
        let (winner, loser) = if cost_b < cost_a { (b, a) } else { (a, b) };

        quadrics[winner] = merged;
        alive[loser] = false;
        let loser_members = std::mem::take(&mut members[loser]);
        for &original in &loser_members {
            rep[original] = winner;
        }
        members[winner].extend(loser_members);

        // Collapse: triangles on the edge die; triangles touching
        // only the loser are remapped to the winner and die if the
        // remap makes them degenerate.
        let incident: Vec<usize> = vert_tris[loser].iter().copied().collect();
        for tri_idx in incident {
            if !tri_alive[tri_idx] {
                continue;
            }
            let tri = triangles[tri_idx];
            for &v in &tri {
                vert_tris[v].remove(&tri_idx);
            }
            if tri.contains(&winner) {
                tri_alive[tri_idx] = false;
                tri_count -= 1;
                continue;
            }
            let remapped = [
                if tri[0] == loser { winner } else { tri[0] },
                if tri[1] == loser { winner } else { tri[1] },
                if tri[2] == loser { winner } else { tri[2] },
            ];
            if remapped[0] == remapped[1]
                || remapped[1] == remapped[2]
                || remapped[0] == remapped[2]
            {
                tri_alive[tri_idx] = false;
                tri_count -= 1;
                continue;
            }
            triangles[tri_idx] = remapped;
            for &v in &remapped {
                vert_tris[v].insert(tri_idx);
            }
        }
        vert_tris[loser].clear();

        // Push the winner's current edges with fresh costs.
        let mut new_edges: BTreeSet<(usize, usize)> = BTreeSet::new();
        for &tri_idx in &vert_tris[winner] {
            let tri = triangles[tri_idx];
            for &v in &tri {
                if v != winner {
                    new_edges.insert(if winner < v { (winner, v) } else { (v, winner) });
                }
            }
        }
        for (x, y) in new_edges {
            push_edge(&mut heap, &quadrics, &part.vertices, x, y);
        }
    }

    // Surviving vertices keep original order; winner-vertex rule:
    // position, joints, weights, and uv are the survivor's own,
    // verbatim. Only normals are recomputed below.
    let mut new_index = vec![usize::MAX; vertex_count];
    let mut out_vertices: Vec<Vertex> = Vec::new();
    for (original, &is_alive) in alive.iter().enumerate() {
        if is_alive {
            new_index[original] = out_vertices.len();
            out_vertices.push(part.vertices[original]);
        }
    }
    let mut out_indices: Vec<u32> = Vec::new();
    for (tri_idx, tri) in triangles.iter().enumerate() {
        if tri_alive[tri_idx] {
            for &v in tri {
                out_indices.push(new_index[v] as u32);
            }
        }
    }
    let provenance: Vec<usize> = rep.iter().map(|&survivor| new_index[survivor]).collect();

    // Recompute normals: area-weighted face-normal averages.
    let mut sums = vec![[0.0f64; 3]; out_vertices.len()];
    for tri in out_indices.as_chunks::<3>().0 {
        let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        let pa = out_vertices[a].position;
        let pb = out_vertices[b].position;
        let pc = out_vertices[c].position;
        let ab = [
            f64::from(pb[0] - pa[0]),
            f64::from(pb[1] - pa[1]),
            f64::from(pb[2] - pa[2]),
        ];
        let ac = [
            f64::from(pc[0] - pa[0]),
            f64::from(pc[1] - pa[1]),
            f64::from(pc[2] - pa[2]),
        ];
        let cross = [
            ab[1] * ac[2] - ab[2] * ac[1],
            ab[2] * ac[0] - ab[0] * ac[2],
            ab[0] * ac[1] - ab[1] * ac[0],
        ];
        for v in [a, b, c] {
            sums[v][0] += cross[0];
            sums[v][1] += cross[1];
            sums[v][2] += cross[2];
        }
    }
    for (vertex, sum) in out_vertices.iter_mut().zip(sums.iter()) {
        let len = (sum[0] * sum[0] + sum[1] * sum[1] + sum[2] * sum[2]).sqrt();
        if len > 0.0 {
            vertex.normal = [
                (sum[0] / len) as f32,
                (sum[1] / len) as f32,
                (sum[2] / len) as f32,
            ];
        }
    }

    Ok(DecimatedPart {
        part: MeshPart {
            indices: out_indices,
            name: part.name.clone(),
            vertices: out_vertices,
        },
        provenance,
    })
}

/// Mean / max provenance error of a decimation, as a percent of
/// the original part's bounding-box diagonal.
pub fn provenance_error_percent(original: &MeshPart, decimated: &DecimatedPart) -> (f64, f64) {
    if original.vertices.is_empty() {
        return (0.0, 0.0);
    }
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for vertex in &original.vertices {
        for axis in 0..3 {
            min[axis] = min[axis].min(f64::from(vertex.position[axis]));
            max[axis] = max[axis].max(f64::from(vertex.position[axis]));
        }
    }
    let diagonal =
        ((max[0] - min[0]).powi(2) + (max[1] - min[1]).powi(2) + (max[2] - min[2]).powi(2)).sqrt();
    if diagonal <= 0.0 {
        return (0.0, 0.0);
    }
    let mut total = 0.0f64;
    let mut peak = 0.0f64;
    for (original_idx, vertex) in original.vertices.iter().enumerate() {
        let representative = decimated.part.vertices[decimated.provenance[original_idx]].position;
        let dist = ((f64::from(vertex.position[0]) - f64::from(representative[0])).powi(2)
            + (f64::from(vertex.position[1]) - f64::from(representative[1])).powi(2)
            + (f64::from(vertex.position[2]) - f64::from(representative[2])).powi(2))
        .sqrt();
        total += dist;
        peak = peak.max(dist);
    }
    let mean = total / original.vertices.len() as f64;
    (mean / diagonal * 100.0, peak / diagonal * 100.0)
}

/// Build the full LOD chain for `mesh`: LOD1 and LOD2, each
/// decimated independently from LOD0, plus the per-part report.
pub fn build_lod_chain(mesh: &BaseMesh) -> Result<LodChain, FactoryError> {
    let mut lod1_parts = Vec::with_capacity(mesh.parts.len());
    let mut lod2_parts = Vec::with_capacity(mesh.parts.len());
    let mut reports = Vec::with_capacity(mesh.parts.len());
    for part in &mesh.parts {
        let triangles = part.indices.len() / 3;
        let decimated1 = decimate_part(part, target_triangles(triangles, LOD1_RATIO))?;
        let decimated2 = decimate_part(part, target_triangles(triangles, LOD2_RATIO))?;
        let (lod1_mean, lod1_max) = provenance_error_percent(part, &decimated1);
        let (lod2_mean, lod2_max) = provenance_error_percent(part, &decimated2);
        reports.push(LodPartReport {
            name: part.name.clone(),
            lod0_triangles: triangles,
            lod1_triangles: decimated1.part.indices.len() / 3,
            lod2_triangles: decimated2.part.indices.len() / 3,
            lod1_mean_error_percent: lod1_mean,
            lod1_max_error_percent: lod1_max,
            lod2_mean_error_percent: lod2_mean,
            lod2_max_error_percent: lod2_max,
        });
        lod1_parts.push(decimated1.part);
        lod2_parts.push(decimated2.part);
    }
    Ok(LodChain {
        lod1: BaseMesh {
            head_masks: Vec::new(),
            joints: mesh.joints.clone(),
            parts: lod1_parts,
        },
        lod2: BaseMesh {
            head_masks: Vec::new(),
            joints: mesh.joints.clone(),
            parts: lod2_parts,
        },
        reports,
    })
}

/// The mobile bake result: the merged single-part mesh and the
/// baked atlas PNG bytes.
#[derive(Clone, Debug, PartialEq)]
pub struct MobileBake {
    /// Atlas edge length in pixels (1024 or 2048).
    pub atlas_size: u32,
    /// The baked atlas, PNG-encoded.
    pub atlas_png: Vec<u8>,
    /// Material / draw count before the bake (= part count).
    pub materials_before: usize,
    /// Material / draw count after the bake (always 1).
    pub materials_after: usize,
    /// The merged mesh: one part named `mobile`.
    pub mesh: BaseMesh,
}

/// Merge all parts of `mesh` into one `mobile` part with a grid
/// pack UV repack and a baked atlas. See the module contract.
pub fn bake_mobile(
    mesh: &BaseMesh,
    atlas_size: u32,
    source_png: Option<&[u8]>,
) -> Result<MobileBake, FactoryError> {
    if atlas_size != 1024 && atlas_size != 2048 {
        return Err(FactoryError::BadParam(format!(
            "atlas size {atlas_size} not allowed; only 1024 or 2048"
        )));
    }
    if mesh.parts.is_empty() {
        return Err(FactoryError::MeshInvalid(
            "mobile bake needs at least one part".to_string(),
        ));
    }
    for part in &mesh.parts {
        validate_part(part)?;
    }
    let part_count = mesh.parts.len();
    let cols = (part_count as f64).sqrt().ceil() as usize;
    let rows = part_count.div_ceil(cols);
    let cell_w = atlas_size / cols as u32;
    let cell_h = atlas_size / rows as u32;

    let source: Option<DynamicImage> = match source_png {
        Some(bytes) => Some(
            image::load_from_memory(bytes)
                .map_err(|e| FactoryError::BadParam(format!("source texture unreadable: {e}")))?,
        ),
        None => None,
    };
    let mut atlas =
        RgbaImage::from_pixel(atlas_size, atlas_size, image::Rgba([255, 255, 255, 255]));

    let mut merged_vertices: Vec<Vertex> = Vec::new();
    let mut merged_indices: Vec<u32> = Vec::new();
    for (part_idx, part) in mesh.parts.iter().enumerate() {
        // UV bounding box of this part.
        let mut uv_min = [f32::INFINITY; 2];
        let mut uv_max = [f32::NEG_INFINITY; 2];
        for vertex in &part.vertices {
            for axis in 0..2 {
                uv_min[axis] = uv_min[axis].min(vertex.uv[axis]);
                uv_max[axis] = uv_max[axis].max(vertex.uv[axis]);
            }
        }
        if part.vertices.is_empty() {
            uv_min = [0.0, 0.0];
            uv_max = [0.0, 0.0];
        }
        let uv_span = [
            (uv_max[0] - uv_min[0]).max(0.0),
            (uv_max[1] - uv_min[1]).max(0.0),
        ];
        let cell_x = (part_idx % cols) as f32 / cols as f32;
        let cell_y = (part_idx / cols) as f32 / rows as f32;

        // Resample the source region for this bbox into the cell.
        if let Some(source_image) = &source {
            let (src_w, src_h) = source_image.dimensions();
            let x0 = (uv_min[0].clamp(0.0, 1.0) * src_w as f32).floor() as u32;
            let y0 = (uv_min[1].clamp(0.0, 1.0) * src_h as f32).floor() as u32;
            let x1 = (uv_max[0].clamp(0.0, 1.0) * src_w as f32)
                .ceil()
                .max(x0 as f32 + 1.0) as u32;
            let y1 = (uv_max[1].clamp(0.0, 1.0) * src_h as f32)
                .ceil()
                .max(y0 as f32 + 1.0) as u32;
            let x1 = x1.min(src_w);
            let y1 = y1.min(src_h);
            if x1 > x0 && y1 > y0 && cell_w > 0 && cell_h > 0 {
                let region = source_image.crop_imm(x0, y0, x1 - x0, y1 - y0);
                let resized =
                    region.resize_exact(cell_w, cell_h, image::imageops::FilterType::Triangle);
                let dst_x = (part_idx % cols) as u32 * cell_w;
                let dst_y = (part_idx / cols) as u32 * cell_h;
                image::imageops::overlay(
                    &mut atlas,
                    &resized.to_rgba8(),
                    i64::from(dst_x),
                    i64::from(dst_y),
                );
            }
        }

        let offset = merged_vertices.len() as u32;
        for vertex in &part.vertices {
            let mut out = *vertex;
            for axis in 0..2 {
                let normalized = if uv_span[axis] > 0.0 {
                    (vertex.uv[axis] - uv_min[axis]) / uv_span[axis]
                } else {
                    0.5
                };
                let cells = if axis == 0 { cols } else { rows } as f32;
                let origin = if axis == 0 { cell_x } else { cell_y };
                out.uv[axis] = origin + normalized / cells;
            }
            merged_vertices.push(out);
        }
        merged_indices.extend(part.indices.iter().map(|i| i + offset));
    }

    let mut png_bytes: Vec<u8> = Vec::new();
    DynamicImage::ImageRgba8(atlas)
        .write_to(&mut Cursor::new(&mut png_bytes), ImageFormat::Png)
        .map_err(|e| FactoryError::Io(format!("atlas png encode failed: {e}")))?;

    Ok(MobileBake {
        atlas_size,
        atlas_png: png_bytes,
        materials_before: part_count,
        materials_after: 1,
        mesh: BaseMesh {
            head_masks: Vec::new(),
            joints: mesh.joints.clone(),
            parts: vec![MeshPart {
                indices: merged_indices,
                name: "mobile".to_string(),
                vertices: merged_vertices,
            }],
        },
    })
}
