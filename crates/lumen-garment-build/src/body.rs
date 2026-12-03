//! Body surface extraction and cross-sections (design §3.3).
//!
//! The body GLB is censused (S0-style census), its body parts are
//! extracted in world space with their skinning, and sections
//! are cut as exact triangle/plane segment sets. Segments are
//! classified by interpolated skinning (dominant joint class
//! at the segment), because estate bodies are fused surfaces:
//! at bust height Lux's section is a single silhouette loop
//! whose torso arc must be separated from the arm spans by
//! skinning, not by loop topology (record §1.1b). Loops are
//! assembled from classified segments by chaining, with chord
//! closure across excluded spans and hull bridging across
//! disjoint loops — the closure kind is recorded per ring.

use std::collections::HashMap;

use serde_json::Value;
use crate::mesh::geom::{self, PrimitiveData};
use crate::mesh::glb::GlbDocument;

use crate::canonical::sha256_hex;
use crate::error::{GwbError, GwbResult};

pub const CLASS_TORSO: usize = 0;
pub const CLASS_ARM_L: usize = 1;
pub const CLASS_ARM_R: usize = 2;
pub const CLASS_LEG_L: usize = 3;
pub const CLASS_LEG_R: usize = 4;
pub const CLASS_OTHER: usize = 5;
pub const CLASS_COUNT: usize = 6;

pub fn joint_class(joint_name: &str) -> usize {
    let name = joint_name.rsplit(':').next().unwrap_or(joint_name);
    if name.starts_with("LeftArm")
        || name.starts_with("LeftForeArm")
        || name.starts_with("LeftHand")
        || name.starts_with("LeftShoulder")
    {
        CLASS_ARM_L
    } else if name.starts_with("RightArm")
        || name.starts_with("RightForeArm")
        || name.starts_with("RightHand")
        || name.starts_with("RightShoulder")
    {
        CLASS_ARM_R
    } else if name.starts_with("LeftUpLeg")
        || name.starts_with("LeftLeg")
        || name.starts_with("LeftFoot")
        || name.starts_with("LeftToe")
    {
        CLASS_LEG_L
    } else if name.starts_with("RightUpLeg")
        || name.starts_with("RightLeg")
        || name.starts_with("RightFoot")
        || name.starts_with("RightToe")
    {
        CLASS_LEG_R
    } else if name.starts_with("LeftBreast")
        || name.starts_with("RightBreast")
        || name.starts_with("Breast")
    {
        CLASS_TORSO
    } else if matches!(
        name,
        "Hips"
            | "Spine"
            | "Spine1"
            | "Spine2"
            | "Neck"
            | "Head"
            | "HeadTop_End"
            | "LeftEye"
            | "RightEye"
    ) {
        CLASS_TORSO
    } else {
        CLASS_OTHER
    }
}

/// The body surface the builder drafts on: world-space
/// geometry of the body parts, concatenated, with skinning.
pub struct BodySurface {
    pub positions: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    /// Per-vertex skinning mass per class (CLASS_COUNT wide).
    pub class_mass: Vec<[f64; CLASS_COUNT]>,
    /// Per-vertex source part index (into `part_names`):
    /// the concatenated surface keeps part provenance so
    /// section assembly can fall back to part identity when
    /// skinning-class filtering fragments a part's own loop
    /// (E2E-17: shoulder-blend skinning on a split-part
    /// chassis cut Alma's torso loop at the bust apex band).
    pub vertex_part: Vec<u32>,
    pub joint_names: Vec<String>,
    /// World positions of the skin's joint nodes.
    pub joint_positions: Vec<[f64; 3]>,
    pub inverse_bind_matrices: Vec<[f32; 16]>,
    pub skeleton_root: Option<usize>,
    /// The source GLB's JSON, retained for export (the
    /// garment GLB references this skeleton verbatim).
    pub glb_json: Value,
    pub file_sha256: String,
    pub part_names: Vec<String>,
    /// Per-part (index_start, index_count) ranges into
    /// `indices`, in `part_names` order. Each part is one
    /// closed-ish shell; signed clearance is only meaningful
    /// per shell (a point inside shell A can sit a millimetre
    /// from shell B's surface in a junction wedge, and a
    /// global closest-triangle sign would call it clear).
    pub part_index_ranges: Vec<(usize, usize)>,
    pub vertex_count_total: usize,
}

impl BodySurface {
    /// Load and census a body GLB. `body_meshes` optionally
    /// names the meshes that are body surface; the default
    /// rule takes meshes whose name contains "Body", else all.
    /// Refuses GWB-BODY-SKELETON when the GLB carries no skin.
    pub fn load(bytes: &[u8], body_meshes: Option<&[String]>) -> GwbResult<BodySurface> {
        let file_sha256 = sha256_hex(bytes);
        // S0 census: fail-closed intake (internal census).
        let _frozen = crate::mesh::census::intake(bytes, "body-glb", "garment-build")
            .map_err(|e| GwbError::new("GWB-CENSUS", format!("S0 census refused body GLB: {e}")))?;
        let doc = GlbDocument::parse(bytes)
            .map_err(|e| GwbError::new("GWB-CENSUS", format!("body GLB parse: {e}")))?;
        let skins = doc
            .json
            .get("skins")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if skins.is_empty() {
            return Err(GwbError::new(
                "GWB-BODY-SKELETON",
                "body GLB carries no skin: the garment cannot reference a skeleton \
                 or receive transferred weights from it"
                    .to_string(),
            ));
        }
        let skin = geom::extract_skin(&doc, 0)
            .map_err(|e| GwbError::new("GWB-BODY-SKELETON", format!("skin extract: {e}")))?;
        let node_world = geom::node_world_transforms(&doc)
            .map_err(|e| GwbError::new("GWB-CENSUS", format!("node transforms: {e}")))?;
        let nodes = doc
            .json
            .get("nodes")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let node_name = |idx: usize| -> String {
            nodes
                .get(idx)
                .and_then(|n| n.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        let joint_names: Vec<String> = skin.joint_nodes.iter().map(|&j| node_name(j)).collect();
        let joint_positions: Vec<[f64; 3]> = skin
            .joint_nodes
            .iter()
            .map(|&j| {
                let m = node_world
                    .get(j)
                    .map(|info| info.world)
                    .unwrap_or([0.0; 16]);
                [m[12] as f64, m[13] as f64, m[14] as f64]
            })
            .collect();
        // mesh index -> world matrix (first node carrying it).
        let mut mesh_world: HashMap<usize, [f32; 16]> = HashMap::new();
        for (ni, node) in nodes.iter().enumerate() {
            if let Some(mesh_idx) = node.get("mesh").and_then(Value::as_u64) {
                if let Some(info) = node_world.get(ni) {
                    mesh_world.entry(mesh_idx as usize).or_insert(info.world);
                }
            }
        }
        let parts = geom::extract_parts(&doc)
            .map_err(|e| GwbError::new("GWB-CENSUS", format!("part extract: {e}")))?;
        let selected: Vec<&geom::MeshPart> = match body_meshes {
            Some(names) => parts
                .iter()
                .filter(|p| {
                    names.iter().any(|n| {
                        p.name == *n
                            || p.name.starts_with(&format!("{n}#"))
                            || p.name.starts_with(&format!("{n}["))
                    })
                })
                .collect(),
            None => {
                let body: Vec<&geom::MeshPart> = parts
                    .iter()
                    .filter(|p| p.name.contains("Body"))
                    .collect();
                if body.is_empty() {
                    parts.iter().collect()
                } else {
                    body
                }
            }
        };
        if selected.is_empty() {
            return Err(GwbError::new(
                "GWB-CENSUS",
                "body GLB: no body parts selected".to_string(),
            ));
        }
        let mut surface = BodySurface {
            positions: Vec::new(),
            indices: Vec::new(),
            joints: Vec::new(),
            weights: Vec::new(),
            class_mass: Vec::new(),
            vertex_part: Vec::new(),
            joint_names,
            joint_positions,
            inverse_bind_matrices: skin.inverse_bind.clone(),
            skeleton_root: skins[0]
                .get("skeleton")
                .and_then(Value::as_u64)
                .map(|s| s as usize),
            glb_json: doc.json.clone(),
            file_sha256,
            part_names: selected.iter().map(|p| p.name.clone()).collect(),
            part_index_ranges: Vec::new(),
            vertex_count_total: 0,
        };
        let joint_class_of: Vec<usize> = surface
            .joint_names
            .iter()
            .map(|n| joint_class(n))
            .collect();
        for (part_idx, part) in selected.iter().enumerate() {
            let data: &PrimitiveData = &part.data;
            let world = mesh_world
                .get(&part.mesh_index)
                .copied()
                .unwrap_or(IDENTITY16);
            let base = surface.positions.len() as u32;
            for (vi, pos) in data.positions.iter().enumerate() {
                let wp = geom::transform_point(&world, *pos);
                surface.positions.push(wp);
                let (jrow, wrow) = match (&data.joints, &data.weights) {
                    (Some(j), Some(w)) => (j[vi], w[vi]),
                    _ => ([0, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]),
                };
                surface.joints.push(jrow);
                surface.weights.push(wrow);
                let mut mass = [0.0f64; CLASS_COUNT];
                for k in 0..4 {
                    let j = jrow[k] as usize;
                    if j < joint_class_of.len() {
                        mass[joint_class_of[j]] += wrow[k] as f64;
                    } else {
                        mass[CLASS_OTHER] += wrow[k] as f64;
                    }
                }
                surface.class_mass.push(mass);
                surface.vertex_part.push(part_idx as u32);
            }
            let index_start = surface.indices.len();
            surface
                .indices
                .extend(data.indices.iter().map(|i| i + base));
            surface
                .part_index_ranges
                .push((index_start, data.indices.len()));
            surface.vertex_count_total += data.positions.len();
        }
        Ok(surface)
    }

    /// World position of a named joint (exact node name, with
    /// or without the mixamorig: prefix).
    pub fn joint_position(&self, name: &str) -> Option<[f64; 3]> {
        self.joint_names
            .iter()
            .position(|n| n == name || n.rsplit(':').next() == Some(name))
            .map(|i| self.joint_positions[i])
    }

    /// The concatenated body as a primitive (the S3
    /// transfer base).
    pub fn as_primitive(&self) -> PrimitiveData {
        PrimitiveData {
            positions: self.positions.clone(),
            normals: None,
            uvs: None,
            indices: self.indices.clone(),
            joints: Some(self.joints.clone()),
            weights: Some(self.weights.clone()),
            morph_names: Vec::new(),
            morph_positions: Vec::new(),
        }
    }
}

const IDENTITY16: [f32; 16] = [
    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
];

/// A plane in 3D: points satisfy dot(p - origin, normal) = 0.
#[derive(Debug, Clone, Copy)]
pub struct Plane {
    pub origin: [f64; 3],
    pub normal: [f64; 3],
}

/// A 2D frame in a plane: ring points are expressed as
/// centre + u*a + v*b; angles measure atan2(a, b) (front —
/// the +b direction — is angle 0, back is pi).
#[derive(Debug, Clone, Copy)]
pub struct RingFrame {
    pub centre: [f64; 3],
    pub u: [f64; 3],
    pub v: [f64; 3],
}

impl RingFrame {
    pub fn to_2d(&self, p: [f64; 3]) -> [f64; 2] {
        let d = sub(p, self.centre);
        [dot(d, self.u), dot(d, self.v)]
    }
    pub fn to_3d(&self, p: [f64; 2]) -> [f64; 3] {
        [
            self.centre[0] + self.u[0] * p[0] + self.v[0] * p[1],
            self.centre[1] + self.u[1] * p[0] + self.v[1] * p[1],
            self.centre[2] + self.u[2] * p[0] + self.v[2] * p[1],
        ]
    }
}

/// One section segment with its interpolated class mass.
#[derive(Debug, Clone)]
pub struct Segment {
    pub a: [f64; 3],
    pub b: [f64; 3],
    pub cls: [f64; CLASS_COUNT],
    /// Source part of the segment's triangle (vertex_part of
    /// its first vertex; a triangle never spans parts).
    pub part: u32,
}

/// Exact triangle/plane section segments of the body
/// surface, in deterministic (index) order.
pub fn plane_segments(body: &BodySurface, plane: &Plane) -> Vec<Segment> {
    let mut out = Vec::new();
    let pos = &body.positions;
    let dist = |p: [f32; 3]| -> f64 {
        (p[0] as f64 - plane.origin[0]) * plane.normal[0]
            + (p[1] as f64 - plane.origin[1]) * plane.normal[1]
            + (p[2] as f64 - plane.origin[2]) * plane.normal[2]
    };
    for tri in body.indices.chunks_exact(3) {
        let idx = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
        let d = [
            dist(pos[idx[0]]),
            dist(pos[idx[1]]),
            dist(pos[idx[2]]),
        ];
        let mut pts: Vec<([f64; 3], [f64; CLASS_COUNT])> = Vec::new();
        for e in 0..3 {
            let (i, j) = (idx[e], idx[(e + 1) % 3]);
            let (di, dj) = (d[e], d[(e + 1) % 3]);
            if (di < 0.0) != (dj < 0.0) {
                let t = di / (di - dj);
                let p = [
                    pos[i][0] as f64 + (pos[j][0] as f64 - pos[i][0] as f64) * t,
                    pos[i][1] as f64 + (pos[j][1] as f64 - pos[i][1] as f64) * t,
                    pos[i][2] as f64 + (pos[j][2] as f64 - pos[i][2] as f64) * t,
                ];
                let mut cls = [0.0f64; CLASS_COUNT];
                for c in 0..CLASS_COUNT {
                    cls[c] = body.class_mass[i][c] + (body.class_mass[j][c] - body.class_mass[i][c]) * t;
                }
                pts.push((p, cls));
            }
        }
        if pts.len() == 2 {
            // Drop sub-micron slivers: when a section plane
            // grazes a vertex ring, one triangle of each quad
            // emits a degenerate segment that carries no shape
            // and fragments chaining.
            let d = sub(pts[1].0, pts[0].0);
            if dot(d, d) < 1e-14 {
                continue;
            }
            let cls = [
                (pts[0].1[0] + pts[1].1[0]) / 2.0,
                (pts[0].1[1] + pts[1].1[1]) / 2.0,
                (pts[0].1[2] + pts[1].1[2]) / 2.0,
                (pts[0].1[3] + pts[1].1[3]) / 2.0,
                (pts[0].1[4] + pts[1].1[4]) / 2.0,
                (pts[0].1[5] + pts[1].1[5]) / 2.0,
            ];
            out.push(Segment {
                a: pts[0].0,
                b: pts[1].0,
                cls,
                part: body.vertex_part.get(idx[0]).copied().unwrap_or(0),
            });
        }
    }
    out
}

/// Chain a section's segments into the ring's polylines.
///
/// Stage 1 is the estate's standing method: keep segments
/// whose class mass in `classes` is at least half, then chain.
/// When stage 1 would leave `assemble_loop` to its chord merge
/// (no single closed loop, not exactly one closed chain that is
/// also the longest, and not all chains closed), the class
/// filter has fragmented the region's own loop rather than
/// separated neighbouring regions — proven on Alma's chassis
/// (E2E-17): at the bust apex band the torso surface is skinned
/// ~1/3 Spine / ~1/3 LeftShoulder / ~1/3 RightShoulder, so the
/// >= 0.5 torso test drops the loop's side arcs (66 of 130
/// segments at z 1.385) and the chord merge then fabricates a
/// 1.3493 m perimeter from the fragments plus the areola/nipple
/// island chains, against the torso part's true closed loop of
/// 0.9401 m. The fallback therefore re-chains the DOMINANT
/// part's unfiltered segments (the part contributing the most
/// class-kept segments): part identity is exact on split-part
/// bodies, where skinning class is only a heuristic. The
/// fallback fires only when that part's own section is exactly
/// one closed loop plus sub-0.015 m fragments (the fragment bar
/// drafting already uses); otherwise stage 1 stands unchanged.
/// Hull assembly (all chains closed) is a sanctioned closure
/// and never triggers the fallback.
pub fn section_chains(segments: &[Segment], classes: &[usize]) -> Vec<Polyline> {
    let filtered = filter_classes(segments, classes);
    let chains = chain_segments(&filtered);
    let chain_per = |c: &Polyline| -> f64 {
        let mut total: f64 = c
            .points
            .windows(2)
            .map(|w| sub(w[1], w[0]))
            .map(|d| dot(d, d).sqrt())
            .sum();
        if c.closed && c.points.len() > 1 {
            let d = sub(c.points[0], *c.points.last().unwrap());
            total += dot(d, d).sqrt();
        }
        total
    };
    let closed: Vec<&Polyline> = chains.iter().filter(|c| c.closed).collect();
    let stage1_assembles = chains.len() == 1 && chains[0].closed
        || closed.len() == 1
            && (chain_per(closed[0])
                - chains.iter().map(|c| chain_per(c)).fold(0.0f64, f64::max))
            .abs()
                < 1e-12
        || !chains.is_empty() && chains.iter().all(|c| c.closed);
    if stage1_assembles || chains.is_empty() {
        return chains;
    }
    // Dominant part by class-kept segment count.
    let mut counts: HashMap<u32, usize> = HashMap::new();
    for s in &filtered {
        *counts.entry(s.part).or_default() += 1;
    }
    let Some((&dominant, _)) = counts.iter().max_by_key(|(_, &n)| n) else {
        return chains;
    };
    let part_segments: Vec<Segment> = segments
        .iter()
        .filter(|s| s.part == dominant)
        .cloned()
        .collect();
    let part_chains = chain_segments(&part_segments);
    let part_closed: Vec<&Polyline> = part_chains.iter().filter(|c| c.closed).collect();
    if part_closed.len() == 1
        && part_chains
            .iter()
            .filter(|c| !c.closed)
            .all(|c| chain_per(c) < 0.015)
    {
        return vec![part_closed[0].clone()];
    }
    chains
}

/// Keep segments whose class mass in `classes` is at least
/// half — the segment belongs to the panel's region.
pub fn filter_classes(segments: &[Segment], classes: &[usize]) -> Vec<Segment> {
    segments
        .iter()
        .filter(|s| classes.iter().map(|&c| s.cls[c]).sum::<f64>() >= 0.5)
        .cloned()
        .collect()
}

fn weld_key(p: [f64; 3]) -> (i64, i64, i64) {
    (
        (p[0] / 0.0001).round() as i64,
        (p[1] / 0.0001).round() as i64,
        (p[2] / 0.0001).round() as i64,
    )
}

/// A chained polyline of section points.
#[derive(Debug, Clone)]
pub struct Polyline {
    pub points: Vec<[f64; 3]>,
    pub closed: bool,
}

/// Chain segments into polylines by endpoint welding on the
/// 1e-4 m grid, in deterministic order.
pub fn chain_segments(segments: &[Segment]) -> Vec<Polyline> {
    let mut by_key: HashMap<(i64, i64, i64), Vec<(usize, u8)>> = HashMap::new();
    for (i, s) in segments.iter().enumerate() {
        by_key.entry(weld_key(s.a)).or_default().push((i, 0));
        by_key.entry(weld_key(s.b)).or_default().push((i, 1));
    }
    for list in by_key.values_mut() {
        list.sort();
    }
    let mut used = vec![false; segments.len()];
    let mut out = Vec::new();
    for start in 0..segments.len() {
        if used[start] {
            continue;
        }
        used[start] = true;
        let mut points = vec![segments[start].a, segments[start].b];
        // Extend from the tail, then from the head.
        for tail in 0..2 {
            loop {
                let end = if tail == 0 {
                    *points.last().unwrap()
                } else {
                    points[0]
                };
                let key = weld_key(end);
                let next = by_key.get(&key).and_then(|list| {
                    list.iter()
                        .find(|&&(si, _)| !used[si])
                        .map(|&(si, end)| (si, end))
                });
                let Some((si, end)) = next else { break };
                used[si] = true;
                let seg = &segments[si];
                let far = if end == 0 { seg.b } else { seg.a };
                if tail == 0 {
                    points.push(far);
                } else {
                    points.insert(0, far);
                }
            }
        }
        let closed = points.len() > 2 && weld_key(points[0]) == weld_key(*points.last().unwrap());
        if closed {
            points.pop();
        }
        out.push(Polyline { points, closed });
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closure {
    Single,
    Chord,
    /// A chord-closure ring whose joins were replaced by
    /// armhole dips (drafting: the ring terminates at an
    /// armhole boundary instead of closing across the arm
    /// root). Assigned by the draft's armhole stage, never by
    /// section assembly.
    Armhole,
    /// Convex hull bridging disjoint loops (a silhouette
    /// approximation: the bridge spans air between loops).
    Hull,
    /// Convex hull that coincides with the largest loop
    /// because every other loop is contained inside it —
    /// exact, not an approximation.
    HullContained,
}

impl Closure {
    pub fn as_str(&self) -> &'static str {
        match self {
            Closure::Single => "single",
            Closure::Chord => "chord",
            Closure::Armhole => "armhole",
            Closure::Hull => "hull",
            Closure::HullContained => "hull-contained",
        }
    }
}

/// Point-in-polygon (ray casting; boundary counts as in).
fn point_in_polygon(p: [f64; 2], poly: &[[f64; 2]]) -> bool {
    let mut inside = false;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        // Boundary check.
        let ab = [b[0] - a[0], b[1] - a[1]];
        let ap = [p[0] - a[0], p[1] - a[1]];
        let len2 = ab[0] * ab[0] + ab[1] * ab[1];
        if len2 > 0.0 {
            let t = ((ap[0] * ab[0] + ap[1] * ab[1]) / len2).clamp(0.0, 1.0);
            let q = [a[0] + ab[0] * t, a[1] + ab[1] * t];
            if dist(p, q) < 1e-9 {
                return true;
            }
        }
        if (a[1] > p[1]) != (b[1] > p[1]) {
            let x = a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1]);
            if p[0] < x {
                inside = !inside;
            }
        }
    }
    inside
}

/// Assemble one ring loop (2D, frame coords) from chained
/// polylines: a single closed loop is used as-is; several
/// closed loops are bridged by their convex hull; open chains
/// are merged in angular order and closed with chords.
pub fn assemble_loop(
    chains: &[Polyline],
    frame: &RingFrame,
) -> Option<(Vec<[f64; 2]>, Closure)> {
    assemble_loop_traced(chains, frame).map(|(pts, closure, _)| (pts, closure))
}

/// `assemble_loop` with the chord joins traced: for a
/// chord-merged loop, the third element lists the join
/// segments (pairs of consecutive loop points, in loop order)
/// that are chords between chains rather than body surface —
/// the segments the armhole drafting stage replaces. Empty
/// for every other closure.
pub fn assemble_loop_traced(
    chains: &[Polyline],
    frame: &RingFrame,
) -> Option<(Vec<[f64; 2]>, Closure, Vec<([f64; 2], [f64; 2])>)> {
    if chains.is_empty() {
        return None;
    }
    if chains.len() == 1 && chains[0].closed {
        let pts: Vec<[f64; 2]> = chains[0].points.iter().map(|p| frame.to_2d(*p)).collect();
        return Some((pts, Closure::Single, Vec::new()));
    }
    // One closed chain that is also the longest chain: it is
    // the region's own loop, and the remaining open chains
    // are neighbouring regions bleeding into this class
    // filter (weight-paint blend on a fused body). Prefer
    // the closed loop alone over a chord merge that would
    // wrap the neighbours in.
    {
        let closed: Vec<&Polyline> = chains.iter().filter(|c| c.closed).collect();
        if closed.len() == 1 {
            let chain_per = |c: &Polyline| -> f64 {
                c.points
                    .windows(2)
                    .map(|w| sub(w[1], w[0]))
                    .map(|d| dot(d, d).sqrt())
                    .sum::<f64>()
                    + if c.closed {
                        let d = sub(c.points[0], *c.points.last().unwrap());
                        dot(d, d).sqrt()
                    } else {
                        0.0
                    }
            };
            let longest = chains.iter().map(|c| chain_per(c)).fold(0.0f64, f64::max);
            if (chain_per(closed[0]) - longest).abs() < 1e-12 {
                let pts: Vec<[f64; 2]> =
                    closed[0].points.iter().map(|p| frame.to_2d(*p)).collect();
                return Some((pts, Closure::Single, Vec::new()));
            }
        }
    }
    if chains.iter().all(|c| c.closed) {
        let loops: Vec<Vec<[f64; 2]>> = chains
            .iter()
            .map(|c| c.points.iter().map(|p| frame.to_2d(*p)).collect())
            .collect();
        let all: Vec<[f64; 2]> = loops.iter().flatten().copied().collect();
        let hull = convex_hull(&all);
        if hull.len() >= 3 {
            // Exact case: the hull is the largest loop itself
            // because every other loop is contained in it.
            let largest = loops
                .iter()
                .max_by(|a, b| {
                    perimeter(a)
                        .partial_cmp(&perimeter(b))
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .unwrap();
            let contained = (perimeter(&hull) - perimeter(largest)).abs() <= 1e-6
                && loops
                    .iter()
                    .filter(|l| !std::ptr::eq(*l, largest))
                    .all(|l| l.iter().all(|p| point_in_polygon(*p, largest)));
            return Some((
                hull,
                if contained {
                    Closure::HullContained
                } else {
                    Closure::Hull
                },
                Vec::new(),
            ));
        }
        return None;
    }
    // Chord merge: order chains by the angle of their
    // centroid around the section centroid (the section is
    // star-shaped, so angular order is the loop's order),
    // orient each toward the previous chain's tail, and
    // concatenate; the joins are chords.
    let centre2 = {
        let mut c = [0.0, 0.0];
        let mut n = 0usize;
        for ch in chains {
            for p in &ch.points {
                let q = frame.to_2d(*p);
                c[0] += q[0];
                c[1] += q[1];
                n += 1;
            }
        }
        [c[0] / n.max(1) as f64, c[1] / n.max(1) as f64]
    };
    let mut items: Vec<(f64, Vec<[f64; 2]>)> = chains
        .iter()
        .map(|c| {
            let pts: Vec<[f64; 2]> = c.points.iter().map(|p| frame.to_2d(*p)).collect();
            let cen = centroid(&pts);
            (
                (cen[1] - centre2[1]).atan2(cen[0] - centre2[0]),
                pts,
            )
        })
        .collect();
    items.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut loop_pts: Vec<[f64; 2]> = Vec::new();
    let mut joins: Vec<([f64; 2], [f64; 2])> = Vec::new();
    for (_, mut pts) in items {
        if let Some(last) = loop_pts.last() {
            let d_start = dist2(*last, pts[0]);
            let d_end = dist2(*last, *pts.last().unwrap());
            if d_end < d_start {
                pts.reverse();
            }
        }
        let tail = loop_pts.last().copied();
        let mut head: Option<[f64; 2]> = None;
        for p in pts {
            if loop_pts.last().map(|l| dist2(*l, p) > 1e-12).unwrap_or(true) {
                if head.is_none() {
                    head = Some(p);
                }
                loop_pts.push(p);
            }
        }
        if let (Some(t), Some(h)) = (tail, head) {
            joins.push((t, h));
        }
    }
    if loop_pts.len() >= 3 {
        // The closing segment (last chain's tail back to the
        // first chain's head) is also a chord join.
        if joins.len() >= 1 {
            joins.push((*loop_pts.last().unwrap(), loop_pts[0]));
        }
        Some((loop_pts, Closure::Chord, joins))
    } else {
        None
    }
}

/// The walk order `resample_ring` uses: the loop rotated to
/// start at the point closest to the seam angle (back, theta
/// = pi) and, if needed, reversed so theta decreases along
/// the walk. Exposed so the draft can map loop features
/// (chord joins) into resampled-ring index space.
pub fn ring_walk_order(loop_pts: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let cen = centroid(loop_pts);
    let angle = |p: [f64; 2]| (p[0] - cen[0]).atan2(p[1] - cen[1]);
    let mut start = 0usize;
    let mut best = f64::MAX;
    for (i, p) in loop_pts.iter().enumerate() {
        let d = (angle(*p) - std::f64::consts::PI).abs();
        let d = d.min(2.0 * std::f64::consts::PI - d);
        if d < best {
            best = d;
            start = i;
        }
    }
    let theta0 = angle(loop_pts[start]);
    let next = loop_pts[(start + 1) % loop_pts.len()];
    let mut theta_next = angle(next);
    while theta_next > theta0 + 0.5 {
        theta_next -= 2.0 * std::f64::consts::PI;
    }
    while theta_next < theta0 - std::f64::consts::PI - 0.5 {
        theta_next += 2.0 * std::f64::consts::PI;
    }
    let forward = theta_next < theta0;
    let mut ordered: Vec<[f64; 2]> = Vec::with_capacity(loop_pts.len());
    for k in 0..loop_pts.len() {
        let idx = if forward {
            (start + k) % loop_pts.len()
        } else {
            (start + loop_pts.len() - k) % loop_pts.len()
        };
        ordered.push(loop_pts[idx]);
    }
    ordered
}

/// Monotone-chain convex hull, CCW in (u, v) coords,
/// deterministic on the sorted point order.
pub fn convex_hull(points: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let mut pts: Vec<[f64; 2]> = points.to_vec();
    pts.sort_by(|a, b| {
        a[0].partial_cmp(&b[0])
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a[1].partial_cmp(&b[1]).unwrap_or(std::cmp::Ordering::Equal))
    });
    pts.dedup_by(|a, b| dist2(*a, *b) < 1e-12);
    if pts.len() < 3 {
        return pts;
    }
    let cross = |o: [f64; 2], a: [f64; 2], b: [f64; 2]| {
        (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
    };
    let mut lower: Vec<[f64; 2]> = Vec::new();
    for p in &pts {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], *p) <= 0.0 {
            lower.pop();
        }
        lower.push(*p);
    }
    let mut upper: Vec<[f64; 2]> = Vec::new();
    for p in pts.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], *p) <= 0.0 {
            upper.pop();
        }
        upper.push(*p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

pub fn centroid(points: &[[f64; 2]]) -> [f64; 2] {
    let mut c = [0.0, 0.0];
    for p in points {
        c[0] += p[0];
        c[1] += p[1];
    }
    let n = points.len().max(1) as f64;
    [c[0] / n, c[1] / n]
}

/// Perimeter of a closed 2D polygon.
pub fn perimeter(points: &[[f64; 2]]) -> f64 {
    let mut total = 0.0;
    for i in 0..points.len() {
        let a = points[i];
        let b = points[(i + 1) % points.len()];
        total += ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
    }
    total
}

/// Resample a closed loop to exactly `n` points by arc
/// length. Vertex 0 sits at the seam angle (back, theta =
/// pi); the walk proceeds in the direction of decreasing
/// theta (back -> +u side -> front -> -u side -> back),
/// matching the arc-slice parameterization.
pub fn resample_ring(loop_pts: &[[f64; 2]], n: usize) -> Vec<[f64; 2]> {
    resample_closed(&ring_walk_order(loop_pts), n)
}

/// Perimeter of an open 2D polyline.
pub fn perimeter_open(points: &[[f64; 2]]) -> f64 {
    let mut total = 0.0;
    for i in 0..points.len().saturating_sub(1) {
        total += dist(points[i], points[i + 1]);
    }
    total
}

/// Resample a closed polyline (points in walk order, last
/// connects back to first) to `n` points by arc length.
pub fn resample_closed(ordered: &[[f64; 2]], n: usize) -> Vec<[f64; 2]> {
    let m = ordered.len();
    // Cumulative arc length at each vertex (cum[m] = total).
    let mut cum = vec![0.0f64; m + 1];
    for i in 0..m {
        cum[i + 1] = cum[i] + dist(ordered[i], ordered[(i + 1) % m]);
    }
    let total = cum[m];
    let mut out = Vec::with_capacity(n);
    let mut seg = 0usize;
    for k in 0..n {
        let s = total * k as f64 / n as f64;
        while seg + 1 <= m && cum[seg + 1] < s {
            seg += 1;
        }
        if seg >= m {
            out.push(ordered[0]);
            continue;
        }
        let a = ordered[seg];
        let b = ordered[(seg + 1) % m];
        let l = cum[seg + 1] - cum[seg];
        let t = if l > 0.0 { (s - cum[seg]) / l } else { 0.0 };
        out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
    }
    out
}

/// Resample an open polyline to `k` points by arc length,
/// endpoints included.
pub fn resample_open(ordered: &[[f64; 2]], k: usize) -> Vec<[f64; 2]> {
    if k == 0 {
        return Vec::new();
    }
    if k == 1 {
        return vec![ordered[0]];
    }
    let mut total = 0.0;
    for i in 0..ordered.len() - 1 {
        total += dist(ordered[i], ordered[i + 1]);
    }
    let mut out = Vec::with_capacity(k);
    let mut seg = 0usize;
    let mut seg_start_s = 0.0f64;
    for j in 0..k {
        let s = total * j as f64 / (k - 1) as f64;
        while seg + 1 < ordered.len() {
            let l = dist(ordered[seg], ordered[seg + 1]);
            if seg_start_s + l >= s {
                let t = if l > 0.0 { (s - seg_start_s) / l } else { 0.0 };
                let a = ordered[seg];
                let b = ordered[seg + 1];
                out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
                break;
            }
            seg_start_s += l;
            seg += 1;
        }
        if out.len() == j {
            out.push(*ordered.last().unwrap());
        }
    }
    out
}

/// The arc position (arc length from vertex 0 along the
/// resampled ring, in walk order) at which the ring crosses
/// the ray from the ring centroid in direction `theta`
/// (atan2(u, v) convention: the direction is
/// (sin theta, cos theta) in (u, v) coords). Found by the
/// segment whose endpoints bracket the ray (2D cross product
/// sign change) with the crossing on the ray's side — no
/// angle unwrapping, so the seam angle (theta = pi, at
/// vertex 0) is not a special case.
pub fn arc_position_at_angle(ring: &[[f64; 2]], theta: f64) -> f64 {
    let cen = centroid(ring);
    let dir = [theta.sin(), theta.cos()];
    let cross = |p: [f64; 2]| {
        let d = [p[0] - cen[0], p[1] - cen[1]];
        dir[0] * d[1] - dir[1] * d[0]
    };
    let mut s = 0.0f64;
    for i in 0..ring.len() {
        let a = ring[i];
        let b = ring[(i + 1) % ring.len()];
        let seg = dist(a, b);
        let (ca, cb) = (cross(a), cross(b));
        if (ca < 0.0 && cb >= 0.0) || (ca >= 0.0 && cb < 0.0) {
            let frac = if (cb - ca).abs() > 1e-15 {
                ca / (ca - cb)
            } else {
                0.0
            };
            let p = [a[0] + (b[0] - a[0]) * frac, a[1] + (b[1] - a[1]) * frac];
            let along = (p[0] - cen[0]) * dir[0] + (p[1] - cen[1]) * dir[1];
            if along > 0.0 {
                return s + seg * frac.clamp(0.0, 1.0);
            }
        }
        s += seg;
    }
    s
}

/// Slice the arc window [centre_s - width/2, centre_s +
/// width/2] (cyclic) out of a closed ring polyline and
/// resample it to `k` points.
pub fn slice_arc(ring: &[[f64; 2]], centre_s: f64, width: f64, k: usize) -> Vec<[f64; 2]> {
    let total = perimeter(ring);
    let start = {
        let mut s = (centre_s - width / 2.0) % total;
        if s < 0.0 {
            s += total;
        }
        s
    };
    // Build the window polyline by walking the ring from
    // `start` for `width` of arc length.
    let point_at = |s_target: f64| -> [f64; 2] {
        let mut s = s_target % total;
        if s < 0.0 {
            s += total;
        }
        let mut acc = 0.0f64;
        for i in 0..ring.len() {
            let a = ring[i];
            let b = ring[(i + 1) % ring.len()];
            let l = dist(a, b);
            if acc + l >= s {
                let t = if l > 0.0 { (s - acc) / l } else { 0.0 };
                return [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
            }
            acc += l;
        }
        ring[0]
    };
    // Sample the window densely (every ring vertex inside it
    // plus the interpolated ends), then resample to k. The
    // vertices are collected with their arc position relative
    // to the window start and emitted in arc order — index
    // order is not arc order when the window wraps the seam.
    let mut inside: Vec<(f64, [f64; 2])> = Vec::new();
    let mut acc = 0.0f64;
    for i in 0..ring.len() {
        let l = dist(ring[i], ring[(i + 1) % ring.len()]);
        let vertex_s = acc + l;
        // Vertex (i+1) sits at arc position vertex_s.
        let rel = {
            let mut r = vertex_s - start;
            r %= total;
            if r < 0.0 {
                r += total;
            }
            r
        };
        if rel > 0.0 && rel < width {
            inside.push((rel, ring[(i + 1) % ring.len()]));
        }
        acc += l;
    }
    inside.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut window: Vec<[f64; 2]> = Vec::with_capacity(inside.len() + 2);
    window.push(point_at(start));
    window.extend(inside.iter().map(|(_, p)| *p));
    window.push(point_at(start + width));
    resample_open(&window, k)
}

/// Offset ring points outward along their in-plane normals
/// by `clearance`. `closed` rings wrap; open arcs use
/// one-sided differences at the ends.
pub fn offset_ring(points: &[[f64; 2]], clearance: f64, closed: bool) -> Vec<[f64; 2]> {
    let cen = centroid(points);
    let n = points.len();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let prev = if closed {
            points[(i + n - 1) % n]
        } else {
            points[i.saturating_sub(1)]
        };
        let next = if closed {
            points[(i + 1) % n]
        } else {
            points[(i + 1).min(n - 1)]
        };
        let t = [next[0] - prev[0], next[1] - prev[1]];
        let len = (t[0] * t[0] + t[1] * t[1]).sqrt();
        let mut normal = if len > 0.0 {
            [t[1] / len, -t[0] / len]
        } else {
            [1.0, 0.0]
        };
        let radial = [points[i][0] - cen[0], points[i][1] - cen[1]];
        if normal[0] * radial[0] + normal[1] * radial[1] < 0.0 {
            normal = [-normal[0], -normal[1]];
        }
        out.push([
            points[i][0] + normal[0] * clearance,
            points[i][1] + normal[1] * clearance,
        ]);
    }
    out
}

pub fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt()
}

pub fn dist2(a: [f64; 2], b: [f64; 2]) -> f64 {
    (b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)
}

pub fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn normalize(a: [f64; 3]) -> [f64; 3] {
    let l = dot(a, a).sqrt();
    if l > 0.0 {
        [a[0] / l, a[1] / l, a[2] / l]
    } else {
        a
    }
}

/// Closest point on a triangle to a point, and the distance
/// (Ericson's closest-point-on-triangle, region cases in
/// fixed order — the same region logic as the build stage's
/// signed-measurement copy, returning the point itself).
pub fn point_triangle_closest(p: [f64; 3], t: [[f64; 3]; 3]) -> ([f64; 3], f64) {
    let (a, b, c) = (t[0], t[1], t[2]);
    let ab = sub(b, a);
    let ac = sub(c, a);
    let ap = sub(p, a);
    let d1 = dot(ab, ap);
    let d2 = dot(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, dot(ap, ap).sqrt());
    }
    let bp = sub(p, b);
    let d3 = dot(ab, bp);
    let d4 = dot(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, dot(bp, bp).sqrt());
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        let q = [
            a[0] + ab[0] * v,
            a[1] + ab[1] * v,
            a[2] + ab[2] * v,
        ];
        return (q, dot(sub(p, q), sub(p, q)).sqrt());
    }
    let cp = sub(p, c);
    let d5 = dot(ab, cp);
    let d6 = dot(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, dot(cp, cp).sqrt());
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        let q = [
            a[0] + ac[0] * w,
            a[1] + ac[1] * w,
            a[2] + ac[2] * w,
        ];
        return (q, dot(sub(p, q), sub(p, q)).sqrt());
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        let bc = sub(c, b);
        let q = [
            b[0] + bc[0] * w,
            b[1] + bc[1] * w,
            b[2] + bc[2] * w,
        ];
        return (q, dot(sub(p, q), sub(p, q)).sqrt());
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    let q = [
        a[0] + ab[0] * v + ac[0] * w,
        a[1] + ab[1] * v + ac[1] * w,
        a[2] + ab[2] * v + ac[2] * w,
    ];
    (q, dot(sub(p, q), sub(p, q)).sqrt())
}
