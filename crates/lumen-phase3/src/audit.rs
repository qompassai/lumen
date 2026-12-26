//! Static mesh audit for the lumen Phase 3 mesh core:
//! the two Gate A1 checks the core did not carry —
//! coplanar-surface (Z-fighting) detection and
//! floating-island detection.
//!
//! Clean-room: written from the technique description
//! alone. Two surfaces on (nearly) one plane whose areas
//! overlap cannot be separated by a depth buffer and
//! flicker; a connected component that is not the main
//! body and touches no ground is an unsupported island.
//! No third-party implementation was read.
//!
//! Lumen's own shape: candidate pairs come from a sort
//! and sweep over bounding boxes (no hash buckets),
//! components come from an explicit
//! stack walk over a vertex→faces adjacency table, and
//! refusals are the crate's plain `String` errors. All
//! output lists are in index order by construction.

use std::collections::BTreeMap;

use crate::mesh::MeshDoc;

/// Audit tunables, in the mesh's own units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AuditConfig {
    /// Max distance from a vertex to the other surface's
    /// plane for the pair to count as coplanar.
    pub plane_eps: f32,
    /// Min absolute normal dot product for two surfaces
    /// to count as lying on parallel planes.
    pub normal_cos: f32,
    /// Min projected overlap area for a pair to count
    /// (edge/point contact is not an overlap).
    pub min_overlap_area: f32,
    /// A component whose lowest vertex (Y-up, this
    /// crate's convention) sits at or below this height
    /// counts as grounded.
    pub ground_eps: f32,
}

impl Default for AuditConfig {
    fn default() -> Self {
        AuditConfig {
            plane_eps: 1.0e-4,
            normal_cos: 0.999,
            min_overlap_area: 1.0e-8,
            ground_eps: 1.0e-4,
        }
    }
}

/// A coplanar face pair with its measured separation
/// and projected overlap area.
#[derive(Debug, Clone, PartialEq)]
pub struct CoplanarPair {
    pub face_a: usize,
    pub face_b: usize,
    pub separation: f32,
    pub overlap_area: f32,
}

/// A disconnected component that is not the principal
/// component and does not rest on the ground plane.
#[derive(Debug, Clone, PartialEq)]
pub struct FloatingIsland {
    pub first_face: usize,
    pub face_count: usize,
    pub vertex_count: usize,
    pub min_y: f32,
}

/// The audit report. An empty report is a measured zero
/// — credible only with the planted-defect gate tests
/// that prove each check fires on a known defect.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MeshAudit {
    pub coplanar_pairs: Vec<CoplanarPair>,
    pub floating_islands: Vec<FloatingIsland>,
}

impl MeshAudit {
    pub fn is_clean(&self) -> bool {
        self.coplanar_pairs.is_empty() && self.floating_islands.is_empty()
    }
}

struct PlaneTri {
    face: usize,
    v: [[f32; 3]; 3],
    n: [f32; 3],
    d: f32,
}

fn delta(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Fan-triangulate; zero-area fans are dropped (they
/// belong to the degenerate-face check, and carry no
/// plane).
fn plane_tris(doc: &MeshDoc) -> Result<Vec<PlaneTri>, String> {
    let nv = doc.positions.len();
    let mut out = Vec::new();
    for (fi, face) in doc.faces.iter().enumerate() {
        if face.iter().any(|&i| (i as usize) >= nv) {
            return Err(format!(
                "AuditIndexOutOfRange: face {fi} reaches past {nv} vertices"
            ));
        }
        if face.len() < 3 {
            continue;
        }
        let a = doc.positions[face[0] as usize];
        for k in 1..face.len() - 1 {
            let b = doc.positions[face[k] as usize];
            let c = doc.positions[face[k + 1] as usize];
            let cr = cross3(delta(b, a), delta(c, a));
            let l = dot3(cr, cr).sqrt();
            if l == 0.0 {
                continue;
            }
            let n = [cr[0] / l, cr[1] / l, cr[2] / l];
            out.push(PlaneTri {
                face: fi,
                v: [a, b, c],
                n,
                d: dot3(n, a),
            });
        }
    }
    Ok(out)
}

/// 2D overlap area of two triangles on a shared plane,
/// projected along the normal's dominant axis and
/// measured by clipping one triangle against the
/// other's edges. Zero when the interiors are disjoint
/// or touch only at an edge or point.
fn overlap_on_plane(a: &PlaneTri, b: &PlaneTri) -> f32 {
    let drop = if a.n[0].abs() >= a.n[1].abs() && a.n[0].abs() >= a.n[2].abs() {
        0
    } else if a.n[1].abs() >= a.n[2].abs() {
        1
    } else {
        2
    };
    let flat = |p: [f32; 3]| -> [f32; 2] {
        match drop {
            0 => [p[1], p[2]],
            1 => [p[0], p[2]],
            _ => [p[0], p[1]],
        }
    };
    let clip_tri: Vec<[f32; 2]> = a.v.iter().map(|&p| flat(p)).collect();
    let mut subject: Vec<[f32; 2]> = b.v.iter().map(|&p| flat(p)).collect();
    // Winding sign of the clip triangle in projection.
    let (p0, p1, p2) = (clip_tri[0], clip_tri[1], clip_tri[2]);
    let wind = (p1[0] - p0[0]) * (p2[1] - p0[1]) - (p2[0] - p0[0]) * (p1[1] - p0[1]);
    if wind == 0.0 {
        return 0.0;
    }
    let sgn = wind.signum();
    for e in 0..3 {
        let s = clip_tri[e];
        let t = clip_tri[(e + 1) % 3];
        let ex = t[0] - s[0];
        let ey = t[1] - s[1];
        let inside = |pt: [f32; 2]| -> f32 { sgn * (ex * (pt[1] - s[1]) - ey * (pt[0] - s[0])) };
        let mut clipped: Vec<[f32; 2]> = Vec::with_capacity(subject.len() + 1);
        if subject.is_empty() {
            break;
        }
        let mut prev = subject[subject.len() - 1];
        let mut prev_in = inside(prev);
        for &cur in &subject {
            let cur_in = inside(cur);
            if cur_in >= 0.0 && prev_in < 0.0 {
                let f = prev_in / (prev_in - cur_in);
                clipped.push([
                    prev[0] + f * (cur[0] - prev[0]),
                    prev[1] + f * (cur[1] - prev[1]),
                ]);
            }
            if cur_in >= 0.0 {
                clipped.push(cur);
            } else if prev_in >= 0.0 {
                let f = prev_in / (prev_in - cur_in);
                clipped.push([
                    prev[0] + f * (cur[0] - prev[0]),
                    prev[1] + f * (cur[1] - prev[1]),
                ]);
            }
            prev = cur;
            prev_in = cur_in;
        }
        subject = clipped;
    }
    if subject.len() < 3 {
        return 0.0;
    }
    let mut twice = 0.0f32;
    for i in 0..subject.len() {
        let p = subject[i];
        let q = subject[(i + 1) % subject.len()];
        twice += p[0] * q[1] - q[0] * p[1];
    }
    (0.5 * twice).abs()
}

/// Candidate generation by an axis sweep: sort the
/// triangles by their bounding box's minimum X and walk
/// a sliding window of boxes whose X ranges still
/// overlap. Boxes are grown by `plane_eps` on every
/// axis first: two triangles whose interiors overlap on
/// a shared plane have overlapping boxes, and a pair
/// within the separation tolerance has boxes that
/// overlap once grown — so the sweep misses no passing
/// pair; the plane, separation and area tests decide.
fn coplanar_pairs(tris: &[PlaneTri], cfg: &AuditConfig) -> Vec<CoplanarPair> {
    let bounds: Vec<([f32; 3], [f32; 3])> = tris
        .iter()
        .map(|t| {
            let mut lo = t.v[0];
            let mut hi = t.v[0];
            for p in &t.v[1..] {
                for k in 0..3 {
                    lo[k] = lo[k].min(p[k]);
                    hi[k] = hi[k].max(p[k]);
                }
            }
            for k in 0..3 {
                lo[k] -= cfg.plane_eps;
                hi[k] += cfg.plane_eps;
            }
            (lo, hi)
        })
        .collect();
    let mut order: Vec<usize> = (0..tris.len()).collect();
    order.sort_by(|&x, &y| {
        bounds[x].0[0]
            .partial_cmp(&bounds[y].0[0])
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(x.cmp(&y))
    });
    let mut best: BTreeMap<(usize, usize), (f32, f32)> = BTreeMap::new();
    for w in 0..order.len() {
        let a = &tris[order[w]];
        let (alo, ahi) = bounds[order[w]];
        let mut u = w + 1;
        while u < order.len() {
            let (blo, bhi) = bounds[order[u]];
            if blo[0] > ahi[0] {
                break;
            }
            u += 1;
            if blo[1] > ahi[1] || bhi[1] < alo[1] || blo[2] > ahi[2] || bhi[2] < alo[2] {
                continue;
            }
            let b = &tris[order[u - 1]];
            {
                if a.face == b.face {
                    continue;
                }
                if dot3(a.n, b.n).abs() < cfg.normal_cos {
                    continue;
                }
                let mut sep = 0.0f32;
                for p in &b.v {
                    sep = sep.max((dot3(a.n, *p) - a.d).abs());
                }
                for p in &a.v {
                    sep = sep.max((dot3(b.n, *p) - b.d).abs());
                }
                if sep > cfg.plane_eps {
                    continue;
                }
                let area = overlap_on_plane(a, b);
                if area <= cfg.min_overlap_area {
                    continue;
                }
                let key = if a.face < b.face {
                    (a.face, b.face)
                } else {
                    (b.face, a.face)
                };
                let slot = best.entry(key).or_insert((0.0, f32::MAX));
                if area > slot.0 || (area == slot.0 && sep < slot.1) {
                    *slot = (area, sep);
                }
            }
        }
    }
    best.into_iter()
        .map(
            |((face_a, face_b), (overlap_area, separation))| CoplanarPair {
                face_a,
                face_b,
                separation,
                overlap_area,
            },
        )
        .collect()
}

/// Connected components by shared vertices, found with
/// an explicit stack over the vertex→faces adjacency.
/// The principal component (most faces, then lowest
/// first face) is the body; any other component whose
/// lowest vertex clears the ground plane is floating.
fn floating_islands(doc: &MeshDoc, cfg: &AuditConfig) -> Vec<FloatingIsland> {
    let nf = doc.faces.len();
    if nf == 0 {
        return Vec::new();
    }
    let mut faces_of_vertex: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for (fi, face) in doc.faces.iter().enumerate() {
        for &v in face {
            faces_of_vertex.entry(v).or_default().push(fi);
        }
    }
    let mut seen = vec![false; nf];
    struct Comp {
        first_face: usize,
        faces: usize,
        verts: Vec<u32>,
        min_y: f32,
    }
    let mut comps: Vec<Comp> = Vec::new();
    for start in 0..nf {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        let mut stack = vec![start];
        let mut comp = Comp {
            first_face: start,
            faces: 0,
            verts: Vec::new(),
            min_y: f32::MAX,
        };
        while let Some(fi) = stack.pop() {
            comp.faces += 1;
            for &v in &doc.faces[fi] {
                comp.verts.push(v);
                let y = doc.positions[v as usize][1];
                if y < comp.min_y {
                    comp.min_y = y;
                }
                if let Some(others) = faces_of_vertex.get(&v) {
                    for &of in others {
                        if !seen[of] {
                            seen[of] = true;
                            stack.push(of);
                        }
                    }
                }
            }
        }
        comp.verts.sort_unstable();
        comp.verts.dedup();
        comps.push(comp);
    }
    if comps.len() <= 1 {
        return Vec::new();
    }
    let mut principal = 0usize;
    for (i, c) in comps.iter().enumerate() {
        if c.faces > comps[principal].faces
            || (c.faces == comps[principal].faces && c.first_face < comps[principal].first_face)
        {
            principal = i;
        }
    }
    comps
        .into_iter()
        .enumerate()
        .filter(|(i, c)| *i != principal && c.min_y > cfg.ground_eps)
        .map(|(_, c)| FloatingIsland {
            first_face: c.first_face,
            face_count: c.faces,
            vertex_count: c.verts.len(),
            min_y: c.min_y,
        })
        .collect()
}

/// Run the audit over the document's active level.
pub fn audit_mesh(doc: &MeshDoc, cfg: &AuditConfig) -> Result<MeshAudit, String> {
    if !(cfg.plane_eps > 0.0) || !(cfg.ground_eps >= 0.0) {
        return Err("AuditBadEpsilon: plane_eps must be > 0, ground_eps >= 0".to_string());
    }
    let tris = plane_tris(doc)?;
    Ok(MeshAudit {
        coplanar_pairs: coplanar_pairs(&tris, cfg),
        floating_islands: floating_islands(doc, cfg),
    })
}
