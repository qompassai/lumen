//! Step 3 (SPEC SS5/SS6): bounded repair set, retopo, UV —
//! lumen's own implementation on the Phase 2 command stack.
//!
//! Determinism (SS3.3 applied): every scan is in index order,
//! every tie is broken by the lowest index, no hash-map
//! iteration influences geometry, ordering, or accumulation
//! (maps are lookup-only; ordered maps/sets are iterated).
//! Whole-document commands (SS2.2.2): mesh.retopo.project,
//! mesh.retopo.commit, mesh.uv.unwrap, mesh.uv.pack,
//! mesh.repair.make_manifold — exempt from the interactive
//! bar, never from determinism.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use crate::mesh::{
    GenericDelta, MeshCommand, MeshDoc, MeshEditor, RepairCommand, RetopoCommand, UvCommand,
};

type V3 = [f32; 3];
fn sub(a: V3, b: V3) -> V3 { [a[0] - b[0], a[1] - b[1], a[2] - b[2]] }
fn add(a: V3, b: V3) -> V3 { [a[0] + b[0], a[1] + b[1], a[2] + b[2]] }
fn mul(a: V3, s: f32) -> V3 { [a[0] * s, a[1] * s, a[2] * s] }
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn dot(a: V3, b: V3) -> f32 { a[0] * b[0] + a[1] * b[1] + a[2] * b[2] }
fn len(a: V3) -> f32 { dot(a, a).sqrt() }
fn norm(a: V3) -> V3 { let l = len(a); if l > 0.0 { mul(a, 1.0 / l) } else { [0.0; 3] } }
fn dist(a: V3, b: V3) -> f32 { len(sub(a, b)) }

/// Face area (quad = two triangles 0-1-2, 0-2-3).
pub fn face_area(pos: &[V3], f: &[u32]) -> f32 {
    let p = |i: usize| pos[f[i] as usize];
    let tri = |a: V3, b: V3, c: V3| 0.5 * len(cross(sub(b, a), sub(c, a)));
    if f.len() == 3 { tri(p(0), p(1), p(2)) } else { tri(p(0), p(1), p(2)) + tri(p(0), p(2), p(3)) }
}
/// Edge -> face indices, built in face-index order (ordered map).
pub fn edge_faces(faces: &[Vec<u32>]) -> BTreeMap<(u32, u32), Vec<usize>> {
    let mut m: BTreeMap<(u32, u32), Vec<usize>> = BTreeMap::new();
    for (fi, f) in faces.iter().enumerate() {
        for k in 0..f.len() {
            let (a, b) = (f[k], f[(k + 1) % f.len()]);
            m.entry(if a < b { (a, b) } else { (b, a) }).or_default().push(fi);
        }
    }
    m
}
/// The SS8(b) head vertex cap of record: commit's
/// default budget when the payload names none.
pub const HEAD_MAX_VERTS: usize = 8_000;

/// Shape census of a mesh (gate SS8(b) checks, by name).
#[derive(Debug, Clone, PartialEq)]
pub struct ShapeCensus {
    pub verts: usize,
    pub faces: usize,
    pub quads: usize,
    pub quad_ratio: f32,
    pub non_manifold_edges: usize,
    pub boundary_edges: usize,
    pub degenerate_faces: usize,
}
pub fn shape_census(doc: &MeshDoc) -> ShapeCensus {
    let ef = edge_faces(&doc.faces);
    let mut nm = 0; let mut bd = 0;
    for v in ef.values() { if v.len() > 2 { nm += 1; } if v.len() == 1 { bd += 1; } }
    let quads = doc.faces.iter().filter(|f| f.len() == 4).count();
    let degen = doc.faces.iter().filter(|f| {
        let mut s: Vec<u32> = f.iter().copied().collect(); s.sort_unstable();
        s.windows(2).any(|w| w[0] == w[1]) || face_area(&doc.positions, f) <= 1e-12
    }).count();
    ShapeCensus { verts: doc.positions.len(), faces: doc.faces.len(), quads,
        quad_ratio: if doc.faces.is_empty() { 0.0 } else { quads as f32 / doc.faces.len() as f32 },
        non_manifold_edges: nm, boundary_edges: bd, degenerate_faces: degen }
}
fn vertex_normals_calc(doc: &MeshDoc) -> Vec<V3> {
    let mut acc = vec![[0.0f32; 3]; doc.positions.len()];
    for f in &doc.faces {
        let p0 = doc.positions[f[0] as usize];
        let c = cross(sub(doc.positions[f[1] as usize], p0), sub(doc.positions[f[2] as usize], p0));
        for &v in f { let a = &mut acc[v as usize]; *a = add(*a, c); }
    }
    acc.iter().map(|a| norm(*a)).collect()
}
fn neighbours_calc(doc: &MeshDoc) -> Vec<Vec<u32>> {
    let mut nb: Vec<BTreeSet<u32>> = (0..doc.positions.len()).map(|_| BTreeSet::new()).collect();
    for f in &doc.faces {
        for k in 0..f.len() {
            let (a, b) = (f[k] as usize, f[(k + 1) % f.len()] as usize);
            nb[a].insert(b as u32); nb[b].insert(a as u32);
        }
    }
    nb.into_iter().map(|s| s.into_iter().collect()).collect()
}

// ---------------------------------------------------------------- repair

fn check_epsilon(eps: f32) -> Result<(), String> {
    if !eps.is_finite() || eps < 0.0 {
        return Err(format!("RepairBadEpsilon: epsilon {eps} must be finite and >= 0"));
    }
    Ok(())
}
/// Merge vertices grouped by quantised position (eps = 0 is
/// exact bit equality). Survivor = lowest index in the group;
/// the new buffer holds survivors in index order; faces are
/// re-indexed and faces collapsing to repeated indices drop.
fn merge_impl(doc: &mut MeshDoc, eps: f32) -> Result<(), String> {
    check_epsilon(eps)?;
    let n = doc.positions.len();
    let key = |p: V3| -> (i64, i64, i64) {
        if eps == 0.0 {
            (p[0].to_bits() as i32 as i64, p[1].to_bits() as i32 as i64, p[2].to_bits() as i32 as i64)
        } else {
            ((p[0] / eps).round() as i64, (p[1] / eps).round() as i64, (p[2] / eps).round() as i64)
        }
    };
    let mut rep: HashMap<(i64, i64, i64), u32> = HashMap::new();
    let mut map = vec![0u32; n];
    let mut keep: Vec<u32> = Vec::new();
    for i in 0..n {
        let k = key(doc.positions[i]);
        match rep.get(&k) {
            Some(&r) => { map[i] = r; }
            None => { rep.insert(k, i as u32); map[i] = i as u32; keep.push(i as u32); }
        }
    }
    let new_index: HashMap<u32, u32> = keep.iter().enumerate().map(|(ni, &old)| (old, ni as u32)).collect();
    let remap = |v: u32| new_index[&map[v as usize]];
    doc.positions = keep.iter().map(|&i| doc.positions[i as usize]).collect();
    doc.uv = keep.iter().map(|&i| doc.uv[i as usize]).collect();
    doc.mask = keep.iter().map(|&i| doc.mask[i as usize]).collect();
    doc.skin_bones = keep.iter().map(|&i| doc.skin_bones[i as usize]).collect();
    doc.skin_weights = keep.iter().map(|&i| doc.skin_weights[i as usize]).collect();
    let mut faces: Vec<Vec<u32>> = Vec::with_capacity(doc.faces.len());
    for f in &doc.faces {
        let nf: Vec<u32> = f.iter().map(|&v| remap(v)).collect();
        let mut s = nf.clone(); s.sort_unstable();
        if s.windows(2).any(|w| w[0] == w[1]) { continue; }
        faces.push(nf);
    }
    doc.faces = faces;
    doc.seams.clear();
    doc.rebuild_all();
    Ok(())
}

pub fn apply_repair(ed: &mut MeshEditor, rc: &RepairCommand) -> Result<GenericDelta, String> {
    let mut d = GenericDelta::new(MeshCommand::Repair(rc.clone()));
    d.before_doc = Some(Box::new(ed.doc.clone()));
    let doc = &mut ed.doc;
    match rc {
        RepairCommand::MergeDuplicates { epsilon } => merge_impl(doc, *epsilon)?,
        RepairCommand::Weld { epsilon } => {
            // In this document model faces always index the one
            // vertex buffer, so the unwelded defect shape IS a
            // duplicate-vertex set whose faces reference the
            // duplicates; weld = merge + re-index (merge_impl).
            merge_impl(doc, *epsilon)?;
        }
        RepairCommand::FillHoles { max_loop } => {
            if *max_loop < 3 || *max_loop > 1_000_000 {
                return Err(format!("FillHolesBadBound: max_loop {max_loop} outside [3, 1000000]"));
            }
            fill_holes_impl(doc, *max_loop)?;
        }
        RepairCommand::RemoveDegenerate { epsilon } => {
            check_epsilon(*epsilon)?;
            doc.faces.retain(|f| {
                let mut s = f.clone(); s.sort_unstable();
                !s.windows(2).any(|w| w[0] == w[1]) && face_area(&doc.positions, f) >= *epsilon
            });
            doc.rebuild_all();
        }
        RepairCommand::FixNormals => {
            let ef = edge_faces(&doc.faces);
            let bad = ef.values().filter(|v| v.len() != 2).count();
            if bad > 0 {
                return Err(format!(
                    "FixNormalsNonManifoldInput: {bad} edge(s) do not have exactly 2 faces — that is mesh.repair.make_manifold's job"));
            }
            doc.build_caches(); // recomputes area-weighted normals, face-index order
            doc.refresh_digest();
        }
        RepairCommand::MakeManifold => make_manifold_impl(doc)?,
    }
    Ok(d)
}

fn fill_holes_impl(doc: &mut MeshDoc, max_loop: usize) -> Result<(), String> {
    // Directed boundary edges, in loop-discovery order (faces in
    // index order, edges cyclic). An undirected edge with one
    // face contributes its directed form from that face.
    let ef = edge_faces(&doc.faces);
    let mut directed: Vec<(u32, u32)> = Vec::new();
    for (fi, f) in doc.faces.iter().enumerate() {
        let _ = fi;
        for k in 0..f.len() {
            let (a, b) = (f[k], f[(k + 1) % f.len()]);
            let key = if a < b { (a, b) } else { (b, a) };
            if ef[&key].len() == 1 { directed.push((a, b)); }
        }
    }
    let mut next: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for (a, b) in &directed { next.entry(*a).or_default().push(*b); }
    for v in next.values_mut() { v.sort_unstable(); }
    let mut used: BTreeSet<(u32, u32)> = BTreeSet::new();
    let mut loops: Vec<Vec<u32>> = Vec::new();
    for (a, b) in &directed {
        if used.contains(&(*a, *b)) { continue; }
        let mut lp = vec![*a];
        let mut cur = *b;
        used.insert((*a, *b));
        while cur != *a {
            lp.push(cur);
            let cands = next.get(&cur).cloned().unwrap_or_default();
            let mut advanced = false;
            for c in cands {
                if !used.contains(&(cur, c)) { used.insert((cur, c)); cur = c; advanced = true; break; }
            }
            if !advanced { return Err("FillHolesOpenLoop: boundary walk did not close".into()); }
            if lp.len() > max_loop {
                return Err(format!("FillHolesLoopTooLarge: loop of {} verts exceeds bound {max_loop}", lp.len()));
            }
        }
        if lp.len() > max_loop {
            return Err(format!("FillHolesLoopTooLarge: loop of {} verts exceeds bound {max_loop}", lp.len()));
        }
        if lp.len() >= 3 { loops.push(lp); }
    }
    for lp in loops {
        let mut c = [0.0f32; 3];
        for &v in &lp { let p = doc.positions[v as usize]; c = [c[0] + p[0] / lp.len() as f32, c[1] + p[1] / lp.len() as f32, c[2] + p[2] / lp.len() as f32]; }
        let ci = doc.positions.len() as u32;
        doc.positions.push(c);
        doc.uv.push([0.0, 0.0]);
        doc.mask.push(0.0);
        doc.skin_bones.push(if lp.is_empty() { [0; 4] } else { doc.skin_bones[lp[0] as usize] });
        doc.skin_weights.push([1.0, 0.0, 0.0, 0.0]);
        // Fan: the boundary edge (a,b) is traversed by its one
        // face as a->b, so the fan face traverses it b->a.
        for k in 0..lp.len() {
            let (a, b) = (lp[k], lp[(k + 1) % lp.len()]);
            doc.faces.push(vec![ci, b, a]);
        }
    }
    doc.rebuild_all();
    Ok(())
}

fn make_manifold_impl(doc: &mut MeshDoc) -> Result<(), String> {
    // Split non-manifold edges (>2 faces) by duplicating the
    // edge's vertices for the 3rd and later faces, in index
    // order, until every edge has at most 2 faces; then split
    // non-manifold vertices (disconnected face fans) likewise.
    // Boundary edges (1 face) are manifold-with-boundary and
    // are left as they are (named in the ledger).
    let dup_vert = |doc: &mut MeshDoc, v: u32| -> u32 {
        let i = v as usize;
        doc.positions.push(doc.positions[i]);
        doc.uv.push(doc.uv[i]);
        doc.mask.push(doc.mask[i]);
        doc.skin_bones.push(doc.skin_bones[i]);
        doc.skin_weights.push(doc.skin_weights[i]);
        (doc.positions.len() - 1) as u32
    };
    let bound = doc.faces.len() * 4 + 16;
    for _ in 0..bound {
        let ef = edge_faces(&doc.faces);
        let bad = ef.iter().find(|(_, v)| v.len() > 2).map(|(e, v)| (*e, v.clone()));
        let Some(((a, b), flist)) = bad else { break };
        let fi = flist[2];
        let (na, nb) = (dup_vert(doc, a), dup_vert(doc, b));
        for v in doc.faces[fi].iter_mut() {
            if *v == a { *v = na; } else if *v == b { *v = nb; }
        }
    }
    for _ in 0..bound {
        // Find a vertex whose incident faces form >1 fan.
        let mut vert_faces: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
        for (fi, f) in doc.faces.iter().enumerate() { for &v in f { vert_faces.entry(v).or_default().push(fi); } }
        let ef = edge_faces(&doc.faces);
        let mut split: Option<(u32, Vec<usize>)> = None;
        'outer: for (v, flist) in &vert_faces {
            if flist.len() < 2 { continue; }
            // Fans: faces connected via an edge that contains v.
            let mut fans: Vec<Vec<usize>> = Vec::new();
            let mut assigned: BTreeSet<usize> = BTreeSet::new();
            for &f0 in flist {
                if assigned.contains(&f0) { continue; }
                let mut fan = vec![f0]; assigned.insert(f0);
                let mut qi = 0;
                while qi < fan.len() {
                    let f = fan[qi]; qi += 1;
                    for k in 0..doc.faces[f].len() {
                        let (x, y) = (doc.faces[f][k], doc.faces[f][(k + 1) % doc.faces[f].len()]);
                        if x != *v && y != *v { continue; }
                        let key = if x < y { (x, y) } else { (y, x) };
                        if let Some(fs) = ef.get(&key) {
                            for &g in fs { if g != f && flist.contains(&g) && !assigned.contains(&g) { assigned.insert(g); fan.push(g); } }
                        }
                    }
                }
                fans.push(fan);
            }
            if fans.len() > 1 { split = Some((*v, fans[1].clone())); break 'outer; }
        }
        let Some((v, fan)) = split else { break };
        let nv = dup_vert(doc, v);
        for fi in fan { for x in doc.faces[fi].iter_mut() { if *x == v { *x = nv; } } }
    }
    doc.rebuild_all();
    Ok(())
}

// ---------------------------------------------------------------- retopo

/// Closest point on a triangle (Ericson, RTCD SS5.1.5).
fn closest_point_triangle(p: V3, a: V3, b: V3, c: V3) -> V3 {
    let ab = sub(b, a); let ac = sub(c, a); let ap = sub(p, a);
    let d1 = dot(ab, ap); let d2 = dot(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 { return a; }
    let bp = sub(p, b); let d3 = dot(ab, bp); let d4 = dot(ac, bp);
    if d3 >= 0.0 && d4 <= d3 { return b; }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3); return add(a, mul(ab, v));
    }
    let cp = sub(p, c); let d5 = dot(ab, cp); let d6 = dot(ac, cp);
    if d6 >= 0.0 && d5 <= d6 { return c; }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6); return add(a, mul(ac, w));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return add(b, mul(sub(c, b), w));
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom; let w = vc * denom;
    add(a, add(mul(ab, v), mul(ac, w)))
}
/// Deterministic closest point on the source surface: faces in
/// index order (quads as tris 0-1-2 then 0-2-3), a strictly
/// smaller distance wins, so ties keep the lowest face index.
pub fn project_point(source: &MeshDoc, p: V3) -> V3 {
    let mut best = f32::MAX; let mut best_p = p;
    for f in &source.faces {
        let tris: [(usize, usize, usize); 2] = if f.len() == 3 {
            [(0, 1, 2), (0, 0, 0)]
        } else { [(0, 1, 2), (0, 2, 3)] };
        let ntris = if f.len() == 3 { 1 } else { 2 };
        for t in tris.iter().take(ntris) {
            let cp = closest_point_triangle(p, source.positions[f[t.0] as usize],
                source.positions[f[t.1] as usize], source.positions[f[t.2] as usize]);
            let d = dist(p, cp);
            if d < best { best = d; best_p = cp; }
        }
    }
    best_p
}
/// A face is degenerate under the commit census's own
/// predicate: a repeated index, or area <= 1e-12.
fn face_is_degenerate(doc: &MeshDoc, f: &[u32]) -> bool {
    let mut s: Vec<u32> = f.to_vec(); s.sort_unstable();
    s.windows(2).any(|w| w[0] == w[1]) || face_area(&doc.positions, f) <= 1e-12
}
/// Merge vertex `drop` into vertex `keep` (keep < drop is
/// NOT required; the caller picks the survivor): faces
/// are re-indexed, a face's repeated indices dedupe in
/// order, faces falling below 3 indices drop, and the
/// dropped vertex leaves every per-vertex buffer.
fn collapse_edge(doc: &mut MeshDoc, keep: u32, drop: u32) {
    let mut faces: Vec<Vec<u32>> = Vec::with_capacity(doc.faces.len());
    for f in &doc.faces {
        let mut nf: Vec<u32> = Vec::with_capacity(f.len());
        for &v in f {
            let m = if v == drop { keep } else { v };
            if !nf.contains(&m) { nf.push(m); }
        }
        if nf.len() >= 3 { faces.push(nf); }
    }
    let remap = |v: u32| if v < drop { v } else { v - 1 };
    for f in &mut faces { for v in f.iter_mut() { *v = remap(*v); } }
    doc.positions.remove(drop as usize);
    doc.uv.remove(drop as usize);
    doc.mask.remove(drop as usize);
    doc.skin_bones.remove(drop as usize);
    doc.skin_weights.remove(drop as usize);
    doc.faces = faces;
}
/// A degenerate face carries a near-zero edge when two
/// of its corners sit on (nearly) the same point — a
/// repeated index, or a cyclic edge shorter than 1e-4.
/// Those are the coincidence clusters: patch vertices
/// that projected onto one source point.
fn face_has_near_zero_edge(doc: &MeshDoc, f: &[u32]) -> bool {
    let mut s: Vec<u32> = f.to_vec(); s.sort_unstable();
    if s.windows(2).any(|w| w[0] == w[1]) { return true; }
    (0..f.len()).any(|k| {
        let (a, b) = (f[k], f[(k + 1) % f.len()]);
        a != b && dist(doc.positions[a as usize], doc.positions[b as usize]) < 1e-4
    })
}
/// Post-projection cleanup. The closest-point projection
/// is many-to-one wherever a patch cell covers a source
/// feature smaller than the cell — a convex vertex, a
/// sharp edge — so whole cells land on one point or one
/// line and read as zero-area faces at commit (at
/// full-body scale: 848 of the body's faces). Two
/// classes, two cures:
///
/// Coincidence clusters (a degenerate face carrying a
/// near-zero edge): the face spans no surface, so it is
/// EXCISED — the face is removed and every vertex stays.
/// The first cure contracted these faces away like the
/// slivers, and the contraction deleted the wrap's
/// oversampled members in the fold regions: on the
/// full-body subject 61 of the 63 spine-dominant
/// vertices the cleanup removed were cluster members at
/// edge length ~0 with skinning identical to their
/// survivors, and removing them re-weighted the spine
/// dominant set's centroid and moved its +30 reading by
/// +0.129 (the groove-fold charge, 2026-12-27; replay
/// attribution in the battery record). A zero-area face
/// carries no surface, so excising it loses nothing
/// geometric, and the vertices it leaves behind stay in
/// their neighbouring faces.
///
/// Slivers (degenerate, every edge >= 1e-4: distinct
/// corners stretched along a source edge): excising one
/// would open the sheet along that edge, so these still
/// CONTRACT — take the first degenerate face in index
/// order and collapse one of its edges into the lower
/// vertex index, cluster-internal edges first, then the
/// shortest, until no degenerate face remains. The
/// collapses are index-topological: two sheets that
/// merely share a position never merge — a position
/// weld does merge them and reads NonManifoldEdges at
/// commit instead (measured: 79 non-manifold edges on
/// this body). Excision runs first each round and
/// cannot bias any vertex set (it touches no vertex);
/// a contraction can cascade a neighbour into a fresh
/// cluster face, which the next round excises on the
/// same rule.
///
/// Fails closed if a degenerate face has no collapsible
/// edge, rather than emitting an unclean target.
fn clean_degenerates(doc: &mut MeshDoc) -> Result<(), String> {
    let mut collapses = 0usize;
    let mut changed = false;
    let max_rounds = doc.positions.len() + doc.faces.len();
    let mut rounds = 0usize;
    loop {
        rounds += 1;
        if rounds > max_rounds {
            return Err("RetopoProjectionUnclean: degenerate cleanup did not converge".into());
        }
        let degen: Vec<bool> = doc.faces.iter().map(|f| face_is_degenerate(doc, f)).collect();
        if !degen.iter().any(|&d| d) { break; }
        // Excision first: every degenerate face carrying
        // a near-zero edge leaves, vertices untouched.
        // Removing a face cannot make another face
        // degenerate, so the whole class goes in one pass.
        let excise: Vec<bool> = doc.faces.iter().zip(&degen)
            .map(|(f, &d)| d && face_has_near_zero_edge(doc, f)).collect();
        if excise.iter().any(|&e| e) {
            let mut i = 0usize;
            doc.faces.retain(|_| { let e = excise[i]; i += 1; !e });
            changed = true;
            continue;
        }
        // Rebuilt every round: a collapse re-indexes
        // the whole document.
        let ef = edge_faces(&doc.faces);
        // Vertex neighbours (share a face), for the
        // link condition; and vertex -> incident faces,
        // for the cascade check.
        let mut nb: Vec<std::collections::BTreeSet<u32>> =
            (0..doc.positions.len()).map(|_| std::collections::BTreeSet::new()).collect();
        let mut vf: Vec<Vec<usize>> = vec![Vec::new(); doc.positions.len()];
        for (fi, f) in doc.faces.iter().enumerate() {
            for &v in f {
                vf[v as usize].push(fi);
                for &u in f {
                    if u != v { nb[v as usize].insert(u); }
                }
            }
        }
        // First degenerate face (index order) with an
        // edge that passes the link condition; the
        // face's edges are tried in preference order —
        // cluster-internal first, then shortest, ties
        // by the lowest vertex pair.
        let mut target: Option<(u32, u32)> = None;
        'faces: for (fi, f) in doc.faces.iter().enumerate() {
            if !degen[fi] { continue; }
            let mut cands: Vec<(bool, bool, u32, u32, u32)> = Vec::new();
            for k in 0..f.len() {
                let (a, b) = (f[k], f[(k + 1) % f.len()]);
                if a == b { continue; }
                let (lo, hi) = if a < b { (a, b) } else { (b, a) };
                let internal = ef.get(&(lo, hi)).map_or(false, |fs| {
                    fs.iter().any(|&g| g != fi && degen[g])
                });
                // Cascade check: would merging hi into
                // lo make any OTHER face of hi degenerate
                // (or drop it)? Prefer collapses that do
                // not — each cascade costs another vertex
                // (measured: ~144 of them on this body,
                // the whole margin under the SS7 band
                // floor).
                let cascades = vf[hi as usize].iter().any(|&g| {
                    if g == fi || degen[g] { return false; }
                    let gf = &doc.faces[g];
                    let mut nf: Vec<u32> = Vec::with_capacity(gf.len());
                    for &v in gf {
                        let m = if v == hi { lo } else { v };
                        if !nf.contains(&m) { nf.push(m); }
                    }
                    if nf.len() < 3 { return true; }
                    face_area(&doc.positions, &nf) <= 1e-12
                });
                let d = dist(doc.positions[lo as usize], doc.positions[hi as usize]);
                cands.push((!internal, cascades, d.to_bits(), lo, hi));
            }
            cands.sort_unstable();
            cands.dedup();
            for &(_, _, _, lo, hi) in &cands {
                // Link condition: every common neighbour
                // of the endpoints must already share a
                // face with the edge itself. Collapsing
                // past a common neighbour outside the
                // edge's faces welds two distinct edges
                // into one and manufactures a non-manifold
                // edge (measured: exactly 1 on this body
                // without the guard).
                let mut mates: std::collections::BTreeSet<u32> = std::collections::BTreeSet::new();
                if let Some(fs) = ef.get(&(lo, hi)) {
                    for &g in fs {
                        for &v in &doc.faces[g] {
                            if v != lo && v != hi { mates.insert(v); }
                        }
                    }
                }
                let common = &nb[lo as usize] & &nb[hi as usize];
                if common.is_subset(&mates) {
                    target = Some((lo, hi));
                    break 'faces;
                }
            }
        }
        let Some((keep, drop)) = target else {
            return Err("RetopoProjectionUnclean: no degenerate face has a link-safe collapsible edge".into());
        };
        collapse_edge(doc, keep, drop);
        collapses += 1;
        changed = true;
        if collapses > doc.positions.len() {
            return Err("RetopoProjectionUnclean: degenerate cleanup did not converge".into());
        }
    }
    if changed {
        doc.seams.clear();
        // Fail closed rather than emit a target the
        // commit would refuse on a different leg.
        let c = shape_census(doc);
        if c.degenerate_faces > 0 || c.non_manifold_edges > 0 {
            return Err(format!(
                "RetopoProjectionUnclean: cleanup left {} degenerate faces / {} non-manifold edges",
                c.degenerate_faces, c.non_manifold_edges
            ));
        }
    }
    Ok(())
}
fn project_doc(source: &MeshDoc, target: &mut MeshDoc) -> Result<(), String> {
    project_positions(source, target);
    clean_degenerates(target)?;
    target.rebuild_all();
    Ok(())
}
/// Projection without the cleanup: relax's trailing
/// step. Relax is an intermediate op — its smoothing
/// is defined over the patch's full vertex set, and
/// cleaning mid-chain would change the set the
/// remaining chain steps (and the final Project's own
/// cleanup) see. The cleanup belongs to the Project
/// op, the wrap's finishing step; every sanctioned
/// chain (head gate, full-body battery) ends its
/// geometry there.
fn project_positions(source: &MeshDoc, target: &mut MeshDoc) {
    for i in 0..target.positions.len() {
        target.positions[i] = project_point(source, target.positions[i]);
    }
    target.rebuild_all();
}
fn empty_doc() -> MeshDoc {
    MeshDoc::new(Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new())
        .expect("empty doc is well-formed")
}
fn session_mut<'a>(ed: &'a mut MeshEditor) -> Result<&'a mut crate::mesh::RetopoSession, String> {
    ed.retopo.as_mut().map(|b| &mut **b).ok_or_else(|| "RetopoNoSession: mesh.retopo.begin first".to_string())
}

pub fn apply_retopo(ed: &mut MeshEditor, rc: &RetopoCommand) -> Result<GenericDelta, String> {
    let mut d = GenericDelta::new(MeshCommand::Retopo(rc.clone()));
    match rc {
        RetopoCommand::Begin { source_name } => {
            if source_name.is_empty() {
                return Err("RetopoBadSourceName: source_name must be non-empty".into());
            }
            if ed.retopo.is_some() {
                return Err("RetopoSessionAlreadyOpen: commit or undo the open session first".into());
            }
            d.before_retopo = Some(None);
            let source = ed.doc.clone();
            ed.retopo = Some(Box::new(crate::mesh::RetopoSession {
                source_name: source_name.clone(), source, target: empty_doc(),
            }));
        }
        RetopoCommand::Project => {
            d.before_retopo = Some(ed.retopo.clone());
            let s = session_mut(ed)?;
            if s.target.positions.is_empty() { return Err("RetopoTargetEmpty: project needs a target".into()); }
            let source = s.source.clone();
            project_doc(&source, &mut s.target)?;
        }
        RetopoCommand::QuadPatch { seed, rows, cols, span_u, span_v } => {
            if *rows == 0 || *cols == 0 || *rows > 512 || *cols > 512 {
                return Err(format!("RetopoBadPatchDensity: rows {rows} cols {cols} outside [1, 512]"));
            }
            if !span_u.is_finite() || !span_v.is_finite() || *span_u <= 0.0 || *span_v <= 0.0
                || *span_u > 2.0 * std::f32::consts::PI + 0.01 || *span_v > std::f32::consts::PI + 0.01 {
                return Err(format!("RetopoBadPatchSpan: span_u {span_u} span_v {span_v}"));
            }
            if !seed.iter().all(|c| c.is_finite()) {
                return Err("RetopoBadSeed: seed must be finite".into());
            }
            d.before_retopo = Some(ed.retopo.clone());
            let s = session_mut(ed)?;
            quad_patch_impl(s, *seed, *rows as usize, *cols as usize, *span_u, *span_v)?;
        }
        RetopoCommand::QuadExtend { rows } => {
            if *rows == 0 || *rows > 512 {
                return Err(format!("RetopoBadExtendRows: rows {rows} outside [1, 512]"));
            }
            d.before_retopo = Some(ed.retopo.clone());
            let s = session_mut(ed)?;
            if s.target.positions.is_empty() { return Err("RetopoTargetEmpty: quad_extend needs a target".into()); }
            for _ in 0..*rows { quad_extend_row(s)?; }
            s.target.rebuild_all();
        }
        RetopoCommand::Relax { iterations } => {
            if *iterations == 0 || *iterations > 10_000 {
                return Err(format!("RetopoBadRelaxIterations: {iterations} outside [1, 10000]"));
            }
            d.before_retopo = Some(ed.retopo.clone());
            let s = session_mut(ed)?;
            if s.target.positions.is_empty() { return Err("RetopoTargetEmpty: relax needs a target".into()); }
            relax_impl(s, *iterations as usize);
        }
        RetopoCommand::Commit { max_verts } => {
            d.before_retopo = Some(ed.retopo.clone());
            d.before_doc = Some(Box::new(ed.doc.clone()));
            let s = session_mut(ed)?;
            if s.target.positions.is_empty() { return Err("RetopoTargetEmpty: commit needs a target".into()); }
            let c = shape_census(&s.target);
            let mut failing: Vec<String> = Vec::new();
            // Non-manifold means an edge with more than
            // two faces. Boundary edges (one face) are
            // manifold-with-boundary — the same ruling
            // make_manifold records — and a partial patch
            // must be committable, or quad_patch/quad_extend
            // are dead commands. (Reproduced 2026-12-25: a
            // 4x6 partial patch, census non_manifold 0 /
            // boundary 16, refused as "NonManifoldEdges(16)".)
            if c.non_manifold_edges > 0 {
                failing.push(format!("NonManifoldEdges({})", c.non_manifold_edges));
            }
            if c.degenerate_faces > 0 { failing.push(format!("DegenerateFaces({})", c.degenerate_faces)); }
            if c.quad_ratio < 0.95 { failing.push(format!("QuadRatioBelow95({:.4})", c.quad_ratio)); }
            let vert_cap = max_verts.unwrap_or(HEAD_MAX_VERTS);
            if c.verts > vert_cap { failing.push(format!("VertexCountAbove{vert_cap}({})", c.verts)); }
            if !failing.is_empty() {
                return Err(format!("RetopoCommitRefused: failing checks: {}", failing.join(", ")));
            }
            let t = s.target.clone();
            ed.doc = MeshDoc::new(t.positions, t.faces, t.uv, t.mask, t.skin_bones, t.skin_weights)
                .map_err(|e| format!("RetopoCommitInvalidTarget: {e}"))?;
            ed.doc.seams = t.seams;
            ed.doc.rebuild_all();
            ed.retopo = None;
        }
    }
    Ok(d)
}

fn quad_patch_impl(s: &mut crate::mesh::RetopoSession, seed: V3, rows: usize, cols: usize,
    span_u: f32, span_v: f32) -> Result<(), String> {
    let source = s.source.clone();
    let full_u = span_u >= 2.0 * std::f32::consts::PI - 1e-4;
    let full_v = span_v >= std::f32::consts::PI - 1e-3;
    let offset = s.target.positions.len() as u32;
    let mut pos: Vec<V3> = Vec::new();
    let mut faces: Vec<Vec<u32>> = Vec::new();
    if full_u && full_v {
        // Radial shell about the source centroid, axis
        // toward the seed: rings of `cols` verts
        // (wrap-shared), plus a pole vertex and tri fan
        // at each end. Every grid point starts at the
        // source's own extent in its direction -- the
        // support distance max_p (p - cen) . dir -- so
        // the shell is the source's radial silhouette:
        // each surface region has grid points just
        // outside it along its own direction, and no
        // direction's points start farther away than
        // that direction's own surface.
        //
        // (Cure, 2026-12-26, third form. The original
        // laid the grid on a sphere of MEAN vertex
        // distance: parts farther than the mean sat
        // outside the shell's reach and closest-point
        // projection collapsed the far side onto the
        // body's core -- at body scale the shins, feet
        // and hands received no vertices at all
        // (full-body A10 battery: the shin tube held 48
        // source verts and zero target verts; the knee
        // articulation leg failed on the starved
        // dominant set). Two enclosing forms were
        // measured and rejected on the same leg: a
        // max-radius sphere cured the knees but sat
        // ~0.9 m off the shoulders, bridged the armpit
        // concavity, and failed the hip and shoulder
        // legs; a bounds ellipsoid cured knees, spine
        // and one hip but left the shoulders failing
        // and the other hip's dominant set degenerate
        // (set-composition amplitude 121 deg). The
        // support shell keeps the tight fit the mean
        // sphere had at the shoulders -- its radius
        // there IS the shoulder's own distance -- while
        // reaching every protrusion along its own
        // direction.)
        let mut cen = [0.0f32; 3];
        for q in &source.positions { cen = [cen[0] + q[0] / source.positions.len() as f32, cen[1] + q[1] / source.positions.len() as f32, cen[2] + q[2] / source.positions.len() as f32]; }
        let axis = norm(sub(seed, cen));
        if axis == [0.0; 3] { return Err("RetopoBadSeed: seed at source centroid".into()); }
        let helper = if axis[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] };
        let b = norm(cross(axis, helper));
        let c = cross(axis, b);
        let rel: Vec<V3> = source.positions.iter().map(|q| sub(*q, cen)).collect();
        let support = |dir: V3| -> f32 {
            rel.iter().map(|d| dot(*d, dir)).fold(0.0f32, f32::max)
        };
        let ring_start = pos.len();
        for j in 0..rows {
            let phi = (j as f32 + 0.5) * std::f32::consts::PI / rows as f32;
            for i in 0..cols {
                let th = 2.0 * std::f32::consts::PI * i as f32 / cols as f32;
                let dir = add(mul(axis, phi.cos()),
                    mul(add(mul(b, th.cos()), mul(c, th.sin())), phi.sin()));
                pos.push(project_point(&source, add(cen, mul(dir, support(dir)))));
            }
        }
        let top = pos.len() as u32;
        pos.push(project_point(&source, add(cen, mul(axis, support(axis)))));
        let bot = pos.len() as u32;
        pos.push(project_point(&source, add(cen, mul(axis, -support(mul(axis, -1.0))))));
        let at = |j: usize, i: usize| (ring_start + j * cols + (i % cols)) as u32;
        for j in 0..rows - 1 {
            for i in 0..cols {
                faces.push(vec![at(j, i), at(j + 1, i), at(j + 1, i + 1), at(j, i + 1)]);
            }
        }
        for i in 0..cols {
            faces.push(vec![top, at(0, i), at(0, i + 1)]);
            faces.push(vec![bot, at(rows - 1, i + 1), at(rows - 1, i)]);
        }
    } else {
        // Planar grid in the tangent frame at the seed point,
        // spans are arc lengths, every vertex projected.
        let n = {
            let mut best = f32::MAX; let mut bn = [0.0f32; 3];
            let normals = vertex_normals_calc(&source);
            for (i, p) in source.positions.iter().enumerate() {
                let dd = dist(*p, seed); if dd < best { best = dd; bn = normals[i]; }
            }
            bn
        };
        if n == [0.0; 3] { return Err("RetopoBadSeed: no source normal at seed".into()); }
        let helper = if n[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] };
        let t1 = norm(cross(n, helper));
        let t2 = cross(n, t1);
        let base = pos.len();
        for j in 0..rows {
            let v = if rows == 1 { 0.0 } else { (j as f32 / (rows - 1) as f32 - 0.5) * span_v };
            for i in 0..cols {
                let u = if cols == 1 { 0.0 } else { (i as f32 / (cols - 1) as f32 - 0.5) * span_u };
                let p = add(seed, add(mul(t1, u), mul(t2, v)));
                pos.push(project_point(&source, p));
            }
        }
        for j in 0..rows - 1 {
            for i in 0..cols - 1 {
                let a = (base + j * cols + i) as u32; let b = a + 1;
                let cc = a + cols as u32; let dd = cc + 1;
                faces.push(vec![a, cc, dd, b]);
            }
        }
    }
    let n_new = pos.len();
    for p in pos { s.target.positions.push(p); }
    for i in 0..n_new {
        let _ = i;
        s.target.uv.push([0.0, 0.0]);
        s.target.mask.push(0.0);
        s.target.skin_bones.push([0, 0, 0, 0]);
        s.target.skin_weights.push([1.0, 0.0, 0.0, 0.0]);
    }
    for f in faces { s.target.faces.push(f.iter().map(|v| v + offset).collect()); }
    s.target.rebuild_all();
    Ok(())
}

/// Boundary loops of the target, in discovery order: walk from
/// the lowest-index boundary vertex along directed boundary
/// edges (the direction of their one face), neighbours in
/// sorted order.
fn boundary_loops(target: &MeshDoc) -> Vec<Vec<u32>> {
    let ef = edge_faces(&target.faces);
    let mut next: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for f in &target.faces {
        for k in 0..f.len() {
            let (a, b) = (f[k], f[(k + 1) % f.len()]);
            let key = if a < b { (a, b) } else { (b, a) };
            if ef[&key].len() == 1 { next.entry(a).or_default().push(b); }
        }
    }
    for v in next.values_mut() { v.sort_unstable(); v.dedup(); }
    let mut used: BTreeSet<(u32, u32)> = BTreeSet::new();
    let mut loops = Vec::new();
    let starts: Vec<u32> = next.keys().copied().collect();
    for start in starts {
        loop {
            let first = next.get(&start).and_then(|c| c.iter().find(|&&b| !used.contains(&(start, b))).copied());
            let Some(b0) = first else { break };
            let mut lp = vec![start];
            let mut cur = b0;
            used.insert((start, b0));
            let mut closed = false;
            while cur != start {
                lp.push(cur);
                let nxt = next.get(&cur).and_then(|c| c.iter().find(|&&b| !used.contains(&(cur, b))).copied());
                match nxt { Some(nx) => { used.insert((cur, nx)); cur = nx; } None => break, }
                if lp.len() > target.positions.len() + 1 { break; }
            }
            if cur == start { closed = true; }
            if closed && lp.len() >= 3 { loops.push(lp); } else { break; }
        }
    }
    loops
}

fn quad_extend_row(s: &mut crate::mesh::RetopoSession) -> Result<(), String> {
    let loops = boundary_loops(&s.target);
    let Some(lp) = loops.into_iter().next() else {
        return Err("RetopoExtendNoBoundary: target has no boundary loop to extend".into());
    };
    let target = &s.target;
    let normals = vertex_normals_calc(target);
    let nb = neighbours_calc(target);
    let mut cen = [0.0f32; 3];
    for &v in &lp { let p = target.positions[v as usize]; cen = [cen[0] + p[0] / lp.len() as f32, cen[1] + p[1] / lp.len() as f32, cen[2] + p[2] / lp.len() as f32]; }
    let m = lp.len();
    let mut step_sum = 0.0f32;
    for k in 0..m { step_sum += dist(target.positions[lp[k] as usize], target.positions[lp[(k + 1) % m] as usize]); }
    let step = step_sum / m as f32;
    // Curvature-direction formula (ledger, Step 3): for boundary
    // vertex v, the boundary tangent t(v) is the normalised sum
    // of the two boundary-edge directions at v; the extension
    // direction is e(v) = normalise(cross(N(v), t(v))) — the
    // surface-following direction perpendicular to the loop,
    // with N(v) the area-weighted vertex normal — flipped when
    // e(v) . (v - loop_centroid) < 0 so it points away from the
    // patch interior. New vertex = project(v + e(v) * step),
    // step = mean boundary edge length.
    let mut new_positions: Vec<V3> = Vec::with_capacity(m);
    for k in 0..m {
        let v = lp[k];
        let prev = target.positions[lp[(k + m - 1) % m] as usize];
        let nextp = target.positions[lp[(k + 1) % m] as usize];
        let p = target.positions[v as usize];
        let t = norm(add(norm(sub(p, prev)), norm(sub(nextp, p))));
        let mut e = norm(cross(normals[v as usize], t));
        if dot(e, sub(p, cen)) < 0.0 { e = mul(e, -1.0); }
        if e == [0.0; 3] { e = norm(sub(p, cen)); }
        let _ = &nb;
        new_positions.push(project_point(&s.source, add(p, mul(e, step))));
    }
    let mut new_idx: Vec<u32> = Vec::with_capacity(m);
    for np in new_positions {
        new_idx.push(s.target.positions.len() as u32);
        s.target.positions.push(np);
        s.target.uv.push([0.0, 0.0]);
        s.target.mask.push(0.0);
        s.target.skin_bones.push([0, 0, 0, 0]);
        s.target.skin_weights.push([1.0, 0.0, 0.0, 0.0]);
    }
    // Orientation: the existing face traverses its boundary edge
    // in the loop's direction (a->b); the new quad traverses the
    // shared edge b->a.
    for k in 0..m {
        let (a, b) = (lp[k], lp[(k + 1) % m]);
        let (na, nbv) = (new_idx[k], new_idx[(k + 1) % m]);
        s.target.faces.push(vec![b, a, na, nbv]);
    }
    Ok(())
}

fn relax_impl(s: &mut crate::mesh::RetopoSession, iterations: usize) {
    let source = s.source.clone();
    let ef = edge_faces(&s.target.faces);
    let mut boundary: BTreeSet<u32> = BTreeSet::new();
    for (e, fs) in &ef { if fs.len() == 1 { boundary.insert(e.0); boundary.insert(e.1); } }
    let nb = neighbours_calc(&s.target);
    for _ in 0..iterations {
        let pre = s.target.positions.clone();
        for v in 0..pre.len() {
            if boundary.contains(&(v as u32)) || nb[v].is_empty() { continue; }
            let mut c = [0.0f32; 3];
            for &u in &nb[v] { let p = pre[u as usize]; c = [c[0] + p[0] / nb[v].len() as f32, c[1] + p[1] / nb[v].len() as f32, c[2] + p[2] / nb[v].len() as f32]; }
            let p = pre[v];
            s.target.positions[v] = [p[0] + (c[0] - p[0]) * 0.5, p[1] + (c[1] - p[1]) * 0.5, p[2] + (c[2] - p[2]) * 0.5];
        }
    }
    project_positions(&source, &mut s.target);
}

// ---------------------------------------------------------------- UV

fn seam_key(a: u32, b: u32) -> [u32; 2] { if a < b { [a, b] } else { [b, a] } }
pub fn seam_set(doc: &MeshDoc) -> BTreeSet<[u32; 2]> { doc.seams.iter().copied().collect() }
/// Charts: connected face components across non-seam edges,
/// discovered in face-index order.
pub fn charts(doc: &MeshDoc) -> Vec<Vec<usize>> {
    let seams = seam_set(doc);
    let ef = edge_faces(&doc.faces);
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); doc.faces.len()];
    for (e, fs) in &ef {
        if seams.contains(&[e.0, e.1]) { continue; }
        for &f in fs { for &g in fs { if f != g { adj[f].push(g); } } }
    }
    for a in adj.iter_mut() { a.sort_unstable(); a.dedup(); }
    let mut seen = vec![false; doc.faces.len()];
    let mut out = Vec::new();
    for f0 in 0..doc.faces.len() {
        if seen[f0] { continue; }
        let mut comp = Vec::new();
        let mut q = VecDeque::from([f0]);
        seen[f0] = true;
        while let Some(f) = q.pop_front() {
            comp.push(f);
            for &g in &adj[f] { if !seen[g] { seen[g] = true; q.push_back(g); } }
        }
        comp.sort_unstable();
        out.push(comp);
    }
    out
}
fn validate_edges(doc: &MeshDoc, edges: &[[u32; 2]]) -> Result<Vec<[u32; 2]>, String> {
    let ef = edge_faces(&doc.faces);
    let mut out = Vec::with_capacity(edges.len());
    for e in edges {
        let (a, b) = (e[0], e[1]);
        if (a as usize) >= doc.positions.len() || (b as usize) >= doc.positions.len() {
            return Err(format!("UvSeamVertexOutOfRange: edge [{a}, {b}]"));
        }
        let k = seam_key(a, b);
        if !ef.contains_key(&(k[0], k[1])) {
            return Err(format!("UvSeamEdgeNotInMesh: edge [{a}, {b}] is not a mesh edge"));
        }
        out.push(k);
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

pub fn apply_uv(ed: &mut MeshEditor, uc: &UvCommand) -> Result<GenericDelta, String> {
    let mut d = GenericDelta::new(MeshCommand::Uv(uc.clone()));
    match uc {
        UvCommand::SeamMark { edges } => {
            if edges.is_empty() || edges.len() > 1_000_000 {
                return Err(format!("UvSeamBadEdgeList: {} edges outside [1, 1000000]", edges.len()));
            }
            let add = validate_edges(&ed.doc, edges)?;
            d.before_seams = Some(ed.doc.seams.clone());
            let mut set = seam_set(&ed.doc);
            for e in add { set.insert(e); }
            ed.doc.seams = set.into_iter().collect();
            ed.doc.refresh_digest();
        }
        UvCommand::SeamClear { edges, all } => {
            d.before_seams = Some(ed.doc.seams.clone());
            if *all {
                ed.doc.seams.clear();
            } else {
                let rem = validate_edges(&ed.doc, edges)?;
                let cur = seam_set(&ed.doc);
                for e in &rem {
                    if !cur.contains(e) {
                        return Err(format!("UvSeamNotMarked: edge [{}, {}] is not a marked seam", e[0], e[1]));
                    }
                }
                let remset: BTreeSet<[u32; 2]> = rem.into_iter().collect();
                ed.doc.seams.retain(|e| !remset.contains(e));
            }
            ed.doc.refresh_digest();
        }
        UvCommand::Unwrap { iterations } => {
            if *iterations > 10_000 {
                return Err(format!("UvUnwrapIterationsExceedBound: {iterations} > 10000"));
            }
            let c = shape_census(&ed.doc);
            if c.boundary_edges == 0 && c.non_manifold_edges == 0 && ed.doc.seams.is_empty() {
                return Err("UvUnwrapClosedMeshNoSeams: closed mesh with no seams cannot be cut flat".into());
            }
            d.before_uv = Some(ed.doc.uv.iter().enumerate().map(|(i, u)| (i as u32, *u)).collect());
            d.before_doc = Some(Box::new(ed.doc.clone()));
            unwrap_impl(&mut ed.doc, *iterations as usize);
            ed.doc.refresh_digest();
        }
        UvCommand::Pack { margin, target_resolution } => {
            if !margin.is_finite() || *margin < 0.0 || *margin >= 0.25 {
                return Err(format!("UvPackBadMargin: margin {margin} outside [0, 0.25)"));
            }
            if *target_resolution == 0 || *target_resolution > 8192 || !target_resolution.is_power_of_two() {
                return Err(format!("UvPackBadResolution: {target_resolution} not a power of two in [1, 8192]"));
            }
            d.before_uv = Some(ed.doc.uv.iter().enumerate().map(|(i, u)| (i as u32, *u)).collect());
            pack_impl(&mut ed.doc, *margin);
            ed.doc.refresh_digest();
        }
        UvCommand::PackRegions { margin, target_resolution, face_regions, atlas_target_px_per_mm, atlas_mm_per_unit } => {
            if !margin.is_finite() || *margin < 0.0 || *margin >= 0.25 {
                return Err(format!("UvPackBadMargin: margin {margin} outside [0, 0.25)"));
            }
            if *target_resolution == 0 || *target_resolution > 8192 || !target_resolution.is_power_of_two() {
                return Err(format!("UvPackBadResolution: {target_resolution} not a power of two in [1, 8192]"));
            }
            if face_regions.len() != ed.doc.faces.len() {
                return Err(format!("UvPackRegionsBadRegionList: {} region ids for {} faces", face_regions.len(), ed.doc.faces.len()));
            }
            d.before_uv = Some(ed.doc.uv.iter().enumerate().map(|(i, u)| (i as u32, *u)).collect());
            match (atlas_target_px_per_mm, atlas_mm_per_unit) {
                (Some(target), Some(mm)) => {
                    if !target.is_finite() || *target <= 0.0 || !mm.is_finite() || *mm <= 0.0 {
                        return Err(format!("UvPackRegionsBadAtlasTarget: target {target} px/mm at {mm} mm/unit — both must be finite and positive"));
                    }
                    let counts = region_atlas_counts(&ed.doc, face_regions, *margin, *mm, *target);
                    pack_regions_multi_impl(&mut ed.doc, *margin, face_regions, &counts);
                }
                (None, None) => pack_regions_impl(&mut ed.doc, *margin, face_regions),
                _ => return Err("UvPackRegionsBadAtlasTarget: hand atlas_target_px_per_mm and atlas_mm_per_unit together, or neither".into()),
            }
            ed.doc.refresh_digest();
        }
        UvCommand::Repair { defects, overlap_groups } => {
            if defects.is_empty() {
                return Err("UvRepairEmptyDefectList: hand at least one defect class".into());
            }
            for x in defects {
                if !["flipped", "overlap", "out_of_range"].contains(&x.as_str()) {
                    return Err(format!("UvRepairUnknownDefectClass: {x:?} — named classes are flipped, overlap, out_of_range"));
                }
            }
            for g in overlap_groups {
                for &f in g {
                    if f as usize >= ed.doc.faces.len() {
                        return Err(format!("UvRepairBadOverlapGroup: face {f} out of range"));
                    }
                }
            }
            d.before_uv = Some(ed.doc.uv.iter().enumerate().map(|(i, u)| (i as u32, *u)).collect());
            uv_repair_impl(&mut ed.doc, defects, overlap_groups)?;
            ed.doc.refresh_digest();
        }
    }
    Ok(d)
}

/// Signed UV area of a face (quad = two triangles).
pub fn uv_signed_area(uv: &[[f32; 2]], f: &[u32]) -> f32 {
    let p = |i: usize| uv[f[i] as usize];
    let tri = |a: [f32; 2], b: [f32; 2], c: [f32; 2]| 0.5 * ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]));
    if f.len() == 3 { tri(p(0), p(1), p(2)) } else { tri(p(0), p(1), p(2)) + tri(p(0), p(2), p(3)) }
}
pub fn uv_area(uv: &[[f32; 2]], f: &[u32]) -> f32 { uv_signed_area(uv, f).abs() }

fn place_by_distances(anchor_a: [f32; 2], anchor_b: [f32; 2], da: f32, db: f32, prefer_positive: bool) -> [f32; 2] {
    // Circle-circle intersection; the two solutions are mirror
    // images across the anchor line — the caller picks the side.
    let ab = [anchor_b[0] - anchor_a[0], anchor_b[1] - anchor_a[1]];
    let d = (ab[0] * ab[0] + ab[1] * ab[1]).sqrt();
    if d <= 1e-9 { return anchor_a; }
    let a = (da * da - db * db + d * d) / (2.0 * d);
    let h = (da * da - a * a).max(0.0).sqrt();
    let mid = [anchor_a[0] + a * ab[0] / d, anchor_a[1] + a * ab[1] / d];
    let perp = [-ab[1] / d, ab[0] / d];
    let s = if prefer_positive { 1.0 } else { -1.0 };
    [mid[0] + s * h * perp[0], mid[1] + s * h * perp[1]]
}

/// The cut (SPEC SS6 unwrap): a seam vert is duplicated
/// once per incident face FAN — the connected groups of its
/// incident faces under adjacency through non-seam edges at
/// that vert, within one chart. The first fan (lowest face
/// index) keeps the vert; each further fan gets an appended
/// copy (all per-vertex arrays copied, in vertex-index then
/// fan order) and its faces are re-indexed onto the copy.
/// This is the standard seam split: a vert on a slit has one
/// UV position per side of the slit, and charts come out
/// vertex-disjoint, so each flattens and packs independently
/// under the per-vertex UV model. The cut consumes the seam
/// list (adjacency is structural afterwards).
fn split_seam_verts(doc: &mut MeshDoc) {
    let seams = seam_set(doc);
    let chart_list = charts(doc);
    let mut face_chart = vec![0usize; doc.faces.len()];
    for (ci, comp) in chart_list.iter().enumerate() { for &fi in comp { face_chart[fi] = ci; } }
    // vert -> incident faces, in face-index order.
    let mut vert_faces: Vec<Vec<usize>> = vec![Vec::new(); doc.positions.len()];
    for (fi, f) in doc.faces.iter().enumerate() { for &v in f { vert_faces[v as usize].push(fi); } }
    let orig_len = doc.positions.len();
    for v in 0..orig_len {
        let faces_v = vert_faces[v].clone();
        if faces_v.len() <= 1 { continue; }
        // Union incident faces sharing a non-seam edge at v
        // within the same chart.
        let n = faces_v.len();
        let mut parent: Vec<usize> = (0..n).collect();
        fn find(p: &mut Vec<usize>, mut x: usize) -> usize { while p[x] != x { p[x] = p[p[x]]; x = p[x]; } x }
        let mut by_other: std::collections::BTreeMap<u32, Vec<usize>> = std::collections::BTreeMap::new();
        for (i, &fi) in faces_v.iter().enumerate() {
            let f = &doc.faces[fi];
            for k in 0..f.len() {
                if f[k] as usize != v { continue; }
                for &w in &[f[(k + 1) % f.len()], f[(k + f.len() - 1) % f.len()]] {
                    let e = if (v as u32) < w { [v as u32, w] } else { [w, v as u32] };
                    if !seams.contains(&e) { by_other.entry(w).or_default().push(i); }
                }
            }
        }
        for group in by_other.values() {
            for pair in group.windows(2) {
                let (ra, rb) = (find(&mut parent, pair[0]), find(&mut parent, pair[1]));
                if ra != rb { parent[ra] = rb; }
            }
        }
        // Fans keyed by (chart, union root); a fan in another
        // chart never shares the copy even without seams.
        let mut fans: std::collections::BTreeMap<(usize, usize), Vec<usize>> = std::collections::BTreeMap::new();
        for (i, &fi) in faces_v.iter().enumerate() {
            let root = find(&mut parent, i);
            fans.entry((face_chart[fi], root)).or_default().push(fi);
        }
        if fans.len() <= 1 { continue; }
        let mut fan_list: Vec<Vec<usize>> = fans.into_values().collect();
        fan_list.sort_by_key(|fan| *fan.iter().min().unwrap());
        for fan in fan_list.iter().skip(1) {
            let nv = doc.positions.len() as u32;
            doc.positions.push(doc.positions[v]);
            doc.uv.push(doc.uv[v]);
            doc.mask.push(doc.mask[v]);
            doc.skin_bones.push(doc.skin_bones[v]);
            doc.skin_weights.push(doc.skin_weights[v]);
            for &fi in fan {
                for x in doc.faces[fi].iter_mut() { if *x as usize == v { *x = nv; } }
            }
        }
    }
    doc.seams.clear();
    doc.rebuild_all();
}

/// Flip-monotone relaxation over one chart on a UV
/// vector: fixed sweeps in vertex index order; a vert
/// moves to its UV-neighbour centroid only when the
/// number of flipped faces incident to it does not
/// increase (plateau moves allowed — they reposition a
/// tangled fan until a later move can unfold it). Stops
/// early at zero chart flips. Shared by the unwrap
/// candidate evaluation (a conformal candidate that
/// folds a face or two is relaxed before comparison,
/// 100 sweeps) and by UV repair's flipped pass (the
/// same relaxation at 500 sweeps).
fn relax_chart_flips(faces: &[Vec<u32>], comp: &[usize], nb: &[Vec<u32>], uv: &mut Vec<[f32; 2]>, sweeps: usize) {
    let mut chart_verts: Vec<u32> = comp.iter().flat_map(|&fi| faces[fi].iter().copied()).collect();
    chart_verts.sort_unstable(); chart_verts.dedup();
    let mut vert_faces: Vec<Vec<usize>> = vec![Vec::new(); uv.len()];
    for &fi in comp { for &v in &faces[fi] { vert_faces[v as usize].push(fi); } }
    let chart_flips = |uv: &Vec<[f32; 2]>| comp.iter().filter(|&&fi| uv_signed_area(uv, &faces[fi]) < 0.0).count();
    if chart_flips(uv) == 0 { return; }
    for _ in 0..sweeps {
        if chart_flips(uv) == 0 { break; }
        for &v in &chart_verts {
            if nb[v as usize].is_empty() { continue; }
            let before = vert_faces[v as usize].iter().filter(|&&fi| uv_signed_area(uv, &faces[fi]) < 0.0).count();
            if before == 0 { continue; }
            let mut c = [0.0f32; 2];
            for &u in &nb[v as usize] { c = [c[0] + uv[u as usize][0] / nb[v as usize].len() as f32, c[1] + uv[u as usize][1] / nb[v as usize].len() as f32]; }
            let old = uv[v as usize];
            uv[v as usize] = c;
            let after = vert_faces[v as usize].iter().filter(|&&fi| uv_signed_area(uv, &faces[fi]) < 0.0).count();
            if after > before { uv[v as usize] = old; }
        }
    }
}

fn unwrap_impl(doc: &mut MeshDoc, iterations: usize) {
    if !doc.seams.is_empty() {
        split_seam_verts(doc);
    }
    let chart_list = charts(doc);
    let seams = seam_set(doc);
    let ef = edge_faces(&doc.faces);
    // Face adjacency with the shared edge and the neighbour's
    // opposite vertex (for placement side choice).
    let mut placed: HashMap<u32, [f32; 2]> = HashMap::new();
    let d3 = |a: u32, b: u32| dist(doc.positions[a as usize], doc.positions[b as usize]);
    for comp in &chart_list {
        let in_comp: BTreeSet<usize> = comp.iter().copied().collect();
        let mut visited: BTreeSet<usize> = BTreeSet::new();
        let mut queue: VecDeque<(usize, Option<(u32, u32, u32)>)> = VecDeque::new();
        // Seed at the chart's centre face (centroid closest to
        // the chart centroid, ties by lowest face index):
        // unfolding strain grows with BFS path length, and the
        // centre seed halves the longest path.
        let seed_face = {
            let mut cen = [0.0f32; 3];
            for &fi in comp {
                let f = &doc.faces[fi];
                for &v in f {
                    let p = doc.positions[v as usize];
                    cen = [cen[0] + p[0] / (comp.len() * f.len()) as f32, cen[1] + p[1] / (comp.len() * f.len()) as f32, cen[2] + p[2] / (comp.len() * f.len()) as f32];
                }
            }
            let mut best = f32::MAX; let mut bf = comp[0];
            for &fi in comp {
                let f = &doc.faces[fi];
                let mut c = [0.0f32; 3];
                for &v in f { let p = doc.positions[v as usize]; c = [c[0] + p[0] / f.len() as f32, c[1] + p[1] / f.len() as f32, c[2] + p[2] / f.len() as f32]; }
                let d = (c[0] - cen[0]).powi(2) + (c[1] - cen[1]).powi(2) + (c[2] - cen[2]).powi(2);
                if d < best { best = d; bf = fi; }
            }
            bf
        };
        queue.push_back((seed_face, None));
        while let Some((fi, hinge_hint)) = queue.pop_front() {
            if visited.contains(&fi) { continue; }
            visited.insert(fi);
            let f = doc.faces[fi].clone();
            let already: Vec<u32> = f.iter().copied().filter(|v| placed.contains_key(v)).collect();
            if already.len() < 2 {
                // Seed placement: first three verts rigidly.
                let (a, b, c) = (f[0], f[1], f[2]);
                if !placed.contains_key(&a) { placed.insert(a, [0.0, 0.0]); }
                if !placed.contains_key(&b) { placed.insert(b, [d3(a, b), 0.0]); }
                if !placed.contains_key(&c) {
                    let p = place_by_distances(placed[&a], placed[&b], d3(a, c), d3(b, c), true);
                    placed.insert(c, p);
                }
                if f.len() == 4 && !placed.contains_key(&f[3]) {
                    let dd = f[3];
                    let p = place_by_distances(placed[&a], placed[&c], d3(a, dd), d3(c, dd),
                        {
                            let pa = placed[&a]; let pc = placed[&c]; let pb = placed[&b];
                            let cr = (pc[0] - pa[0]) * (pb[1] - pa[1]) - (pc[1] - pa[1]) * (pb[0] - pa[0]);
                            cr <= 0.0
                        });
                    placed.insert(dd, p);
                }
            } else {
                // Hinge = an adjacent placed pair in the face.
                let mut hinge: Option<(u32, u32, u32)> = hinge_hint;
                if hinge.is_none() {
                    for k in 0..f.len() {
                        let (a, b) = (f[k], f[(k + 1) % f.len()]);
                        if placed.contains_key(&a) && placed.contains_key(&b) {
                            let opp = f.iter().copied().find(|&v| v != a && v != b && placed.contains_key(&v));
                            if let Some(o) = opp { hinge = Some((a, b, o)); break; }
                        }
                    }
                }
                if hinge.is_none() {
                    // Fallback: anchor on the first two placed
                    // verts of this face and place the rest by
                    // their distances to both anchors.
                    let anchors: Vec<u32> = f.iter().copied().filter(|v| placed.contains_key(v)).take(2).collect();
                    if anchors.len() == 2 {
                        let (a, b) = (anchors[0], anchors[1]);
                        for &v in &f {
                            if placed.contains_key(&v) { continue; }
                            let p = place_by_distances(placed[&a], placed[&b], d3(a, v), d3(b, v), true);
                            placed.insert(v, p);
                        }
                    }
                }
                if let Some((a, b, opp)) = hinge {
                    // Unknown verts in cyclic order starting after b.
                    let start = f.iter().position(|&v| v == b).unwrap();
                    let mut prev_placed = b;
                    for step in 1..f.len() {
                        let v = f[(start + step) % f.len()];
                        if v == a { prev_placed = a; continue; }
                        if placed.contains_key(&v) { prev_placed = v; continue; }
                        // Anchor pair: prev placed vert + the
                        // hinge end it is not (after the walk
                        // wraps past a, the pair is (a, b); for a
                        // newly placed vert, the pair is
                        // (new vert, a) — its diagonal).
                        let anchor2 = if prev_placed == b {
                            a
                        } else if prev_placed == a {
                            b
                        } else {
                            a
                        };
                        let pa = placed[&prev_placed];
                        let pb = placed[&anchor2];
                        // Side rule: the reference vert is a
                        // placed vert of this face outside the
                        // anchors when one exists, else the
                        // parent face's opposite vert. If the
                        // anchors form a face EDGE, the new vert
                        // lies on the SAME side of the anchor
                        // line as an in-face reference; if they
                        // form a DIAGONAL, on the OPPOSITE side.
                        // An out-of-face reference (the parent's
                        // vert across the hinge) is always
                        // opposite.
                        let in_face_ref = f.iter().copied().find(|&v| v != prev_placed && v != anchor2 && placed.contains_key(&v));
                        let (ref_p, opposite) = match in_face_ref {
                            Some(r) => {
                                let i1 = f.iter().position(|&v| v == prev_placed).unwrap();
                                let i2 = f.iter().position(|&v| v == anchor2).unwrap();
                                let n = f.len();
                                let adjacent = (i1 + 1) % n == i2 || (i2 + 1) % n == i1;
                                (placed[&r], !adjacent)
                            }
                            None => (placed[&opp], true),
                        };
                        let cr = (pb[0] - pa[0]) * (ref_p[1] - pa[1]) - (pb[1] - pa[1]) * (ref_p[0] - pa[0]);
                        let pref = if opposite { cr <= 0.0 } else { cr > 0.0 };
                        let p = place_by_distances(pa, pb, d3(prev_placed, v), d3(anchor2, v), pref);
                        placed.insert(v, p);
                        prev_placed = v;
                    }
                }
            }
            // Enqueue neighbours across non-seam edges.
            for k in 0..f.len() {
                let (a, b) = (f[k], f[(k + 1) % f.len()]);
                if seams.contains(&seam_key(a, b)) { continue; }
                let key = (a.min(b), a.max(b));
                if let Some(fs) = ef.get(&key) {
                    for &g in fs {
                        if g != fi && in_comp.contains(&g) && !visited.contains(&g) {
                            let opp = f.iter().copied().find(|&v| v != a && v != b).unwrap_or(a);
                            queue.push_back((g, Some((a, b, opp))));
                        }
                    }
                }
            }
        }
    }
    let mut uv: Vec<[f32; 2]> = (0..doc.positions.len())
        .map(|i| placed.get(&(i as u32)).copied().unwrap_or([0.0, 0.0])).collect();
    // Pole pass (one fixed pass, index order): a vert whose
    // incident faces are all triangles fanning around it (a
    // pole vert) is re-placed at the centroid of its UV
    // neighbours — the rigid fan placement squeezes the far
    // side of the fan; the centroid fan is the deterministic
    // un-squeezed form.
    {
        let mut vert_faces: Vec<Vec<usize>> = vec![Vec::new(); doc.positions.len()];
        for (fi, f) in doc.faces.iter().enumerate() { for &v in f { vert_faces[v as usize].push(fi); } }
        let nb0 = neighbours_calc(doc);
        for v in 0..uv.len() {
            if vert_faces[v].is_empty() || nb0[v].len() < 3 { continue; }
            if vert_faces[v].iter().all(|&fi| doc.faces[fi].len() == 3) {
                let mut c = [0.0f32; 2];
                for &u in &nb0[v] { c = [c[0] + uv[u as usize][0] / nb0[v].len() as f32, c[1] + uv[u as usize][1] / nb0[v].len() as f32]; }
                uv[v] = c;
            }
        }
    }
    // Fixed-count guarded smoothing (command data carries the
    // count; no convergence termination): a vertex moves toward
    // its UV neighbours' centroid only if no adjacent face flips
    // and no adjacent face's |log2 area ratio| exceeds 0.5.
    let nb = neighbours_calc(doc);
    let areas3: Vec<f32> = doc.faces.iter().map(|f| face_area(&doc.positions, f)).collect();
    let mut vert_faces: Vec<Vec<usize>> = vec![Vec::new(); doc.positions.len()];
    for (fi, f) in doc.faces.iter().enumerate() { for &v in f { vert_faces[v as usize].push(fi); } }
    for _ in 0..iterations {
        for v in 0..uv.len() {
            if nb[v].is_empty() { continue; }
            let mut c = [0.0f32; 2];
            for &u in &nb[v] { c = [c[0] + uv[u as usize][0] / nb[v].len() as f32, c[1] + uv[u as usize][1] / nb[v].len() as f32]; }
            let cand = [uv[v][0] + (c[0] - uv[v][0]) * 0.25, uv[v][1] + (c[1] - uv[v][1]) * 0.25];
            if cand == uv[v] { continue; }
            let old = uv[v];
            uv[v] = cand;
            let mut ok = true;
            for &fi in &vert_faces[v] {
                let f = &doc.faces[fi];
                let sa = uv_signed_area(&uv, f);
                if sa <= 0.0 { ok = false; break; }
                if areas3[fi] > 0.0 {
                    let ratio = (uv_area(&uv, f) / areas3[fi]).log2().abs();
                    if ratio > 0.5 { ok = false; break; }
                }
                let _ = fi;
            }
            if !ok { uv[v] = old; }
        }
    }
    // Harmonic candidate per chart: boundary verts fixed at
    // their greedy placements, interior verts relaxed by
    // 400 fixed Gauss-Seidel sweeps (index order) of the
    // cotangent-weighted Laplacian. Per chart, the candidate
    // with fewer flipped faces wins; ties keep the harmonic
    // result (lower distortion in practice). Deterministic:
    // fixed sweep count, index order, no convergence test.
    {
        let nb = neighbours_calc(doc);
        // Cotangent weights for the harmonic candidate: the
        // uniform Laplacian flattens toward the centroid and
        // distorts curved regions; cotan weights (discrete
        // harmonic map) track the surface metric. Weight of
        // edge (a,b) = sum over adjacent faces of the
        // cotangent of the angle opposite the edge; negative
        // weights (obtuse corners) are clamped to zero and a
        // vert with no positive weight falls back to uniform.
        let cotan: Vec<Vec<(u32, f32)>> = {
            let mut acc: Vec<std::collections::BTreeMap<u32, f32>> = vec![std::collections::BTreeMap::new(); doc.positions.len()];
            for f in &doc.faces {
                let tris: Vec<[u32; 3]> = if f.len() == 3 { vec![[f[0], f[1], f[2]]] } else { vec![[f[0], f[1], f[2]], [f[0], f[2], f[3]]] };
                for t in tris {
                    for k in 0..3 {
                        let (a, b, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
                        let pa = doc.positions[a as usize];
                        let pb = doc.positions[b as usize];
                        let pc = doc.positions[c as usize];
                        let (ux, uy, uz) = (pa[0] - pc[0], pa[1] - pc[1], pa[2] - pc[2]);
                        let (vx, vy, vz) = (pb[0] - pc[0], pb[1] - pc[1], pb[2] - pc[2]);
                        let dot = ux * vx + uy * vy + uz * vz;
                        let (cx, cy, cz) = (uy * vz - uz * vy, uz * vx - ux * vz, ux * vy - uy * vx);
                        let cr = (cx * cx + cy * cy + cz * cz).sqrt();
                        if cr <= 1e-12 { continue; }
                        let cot = dot / cr;
                        *acc[a as usize].entry(b).or_default() += cot;
                        *acc[b as usize].entry(a).or_default() += cot;
                    }
                }
            }
            acc.iter().map(|m| m.iter().map(|(&u, &w)| (u, w.max(0.0))).collect()).collect()
        };
        for comp in &chart_list {
            let mut chart_verts: Vec<u32> = comp.iter().flat_map(|&fi| doc.faces[fi].iter().copied()).collect();
            chart_verts.sort_unstable(); chart_verts.dedup();
            // Chart-local boundary: edges used by one chart face.
            let mut ecount: std::collections::BTreeMap<(u32, u32), usize> = std::collections::BTreeMap::new();
            for &fi in comp {
                let f = &doc.faces[fi];
                for k in 0..f.len() {
                    let (a, b) = (f[k], f[(k + 1) % f.len()]);
                    *ecount.entry(if a < b { (a, b) } else { (b, a) }).or_default() += 1;
                }
            }
            let mut boundary: std::collections::BTreeSet<u32> = std::collections::BTreeSet::new();
            for ((a, b), c) in &ecount { if *c == 1 { boundary.insert(*a); boundary.insert(*b); } }
            if boundary.is_empty() { continue; }
            let flips = |u: &Vec<[f32; 2]>| comp.iter().filter(|&&fi| uv_signed_area(u, &doc.faces[fi]) < 0.0).count();
            // Density-normalised distortion score: mean
            // |log2 area ratio| over the chart, normalisation
            // from the chart's own area totals. Candidates
            // run on every chart, not only flipped ones, so a
            // zero-flip but distorted unfolding can still be
            // beaten by a conformal candidate.
            let score = |u: &Vec<[f32; 2]>| -> f32 {
                let (mut su, mut sw) = (0.0f32, 0.0f32);
                for &fi in comp {
                    su += uv_area(u, &doc.faces[fi]);
                    sw += face_area(&doc.positions, &doc.faces[fi]);
                }
                if su <= 0.0 || sw <= 0.0 { return f32::MAX; }
                let k = su / sw;
                let mut acc = 0.0f32;
                for &fi in comp {
                    let w = face_area(&doc.positions, &doc.faces[fi]);
                    if w > 0.0 { acc += (uv_area(u, &doc.faces[fi]) / (w * k)).log2().abs(); }
                }
                acc / comp.len() as f32
            };
            // Candidate acceptance is flip-count first,
            // distortion score second. A candidate that
            // folds faces is first relaxed (relax_chart_
            // flips, 100 sweeps): conformal candidates
            // (LSCM on curved charts) often fold a face
            // or two that the relaxation unfolds, letting
            // them win on score at equal flips; a
            // whole-region fold survives the relaxation
            // and loses on flip count, however good its
            // score (a fold preserves areas and scores
            // deceptively well — measured: 90 of 374
            // faces folded on a factory eye chart).
            // Intra-chart overlapping face pairs (the
            // census's SAT test, candidate pairs from a
            // 32x32 uniform grid over the chart bbox). A
            // conformal embedding can self-overlap without
            // flipping (areas stay positive), so overlaps
            // rank between flips and score in acceptance.
            let overlaps = |u: &Vec<[f32; 2]>| -> usize {
                let mut min = [f32::MAX; 2]; let mut max = [f32::MIN; 2];
                for &fi in comp { for &v in &doc.faces[fi] { let p = u[v as usize]; min = [min[0].min(p[0]), min[1].min(p[1])]; max = [max[0].max(p[0]), max[1].max(p[1])]; } }
                let cell = [((max[0] - min[0]) / 32.0).max(1e-12), ((max[1] - min[1]) / 32.0).max(1e-12)];
                let mut grid: std::collections::BTreeMap<(i32, i32), Vec<usize>> = std::collections::BTreeMap::new();
                for (pos, &fi) in comp.iter().enumerate() {
                    let f = &doc.faces[fi];
                    let mut fmin = [f32::MAX; 2]; let mut fmax = [f32::MIN; 2];
                    for &v in f { let p = u[v as usize]; fmin = [fmin[0].min(p[0]), fmin[1].min(p[1])]; fmax = [fmax[0].max(p[0]), fmax[1].max(p[1])]; }
                    let (x0, x1) = (((fmin[0] - min[0]) / cell[0]).floor() as i32, ((fmax[0] - min[0]) / cell[0]).floor() as i32);
                    let (y0, y1) = (((fmin[1] - min[1]) / cell[1]).floor() as i32, ((fmax[1] - min[1]) / cell[1]).floor() as i32);
                    for x in x0..=x1 { for y in y0..=y1 { grid.entry((x, y)).or_default().push(pos); } }
                }
                let mut pairs: std::collections::BTreeSet<(usize, usize)> = std::collections::BTreeSet::new();
                for cell_faces in grid.values() {
                    for (ai, &i) in cell_faces.iter().enumerate() {
                        for &j in &cell_faces[ai + 1..] { pairs.insert(if i < j { (i, j) } else { (j, i) }); }
                    }
                }
                pairs.iter().filter(|&&(i, j)| faces_overlap(u, &doc.faces[comp[i]], &doc.faces[comp[j]])).count()
            };
            // Acceptance: fewer flips, then fewer
            // overlapping pairs, then lower distortion.
            let better = |cand: &Vec<[f32; 2]>, cur: &Vec<[f32; 2]>| -> bool {
                let (cf, uf) = (flips(cand), flips(cur));
                if cf != uf { return cf < uf; }
                let (co, uo) = (overlaps(cand), overlaps(cur));
                if co != uo { return co < uo; }
                score(cand) < score(cur)
            };
            // The chart's greedy embedding, kept for the
            // world-scale restoration at the end of the
            // candidate sequence (a collapsed winner
            // falls back to it).
            let greedy = uv.clone();
            let mut cand = uv.clone();
            for _ in 0..400 {
                for &v in &chart_verts {
                    if boundary.contains(&v) || nb[v as usize].is_empty() { continue; }
                    let ws = &cotan[v as usize];
                    let wsum: f32 = ws.iter().map(|&(_, w)| w).sum();
                    let mut c = [0.0f32; 2];
                    if wsum > 0.0 {
                        for &(u, w) in ws { c = [c[0] + cand[u as usize][0] * w / wsum, c[1] + cand[u as usize][1] * w / wsum]; }
                    } else {
                        for &u in &nb[v as usize] { c = [c[0] + cand[u as usize][0] / nb[v as usize].len() as f32, c[1] + cand[u as usize][1] / nb[v as usize].len() as f32]; }
                    }
                    cand[v as usize] = c;
                }
            }
            if flips(&cand) > 0 { relax_chart_flips(&doc.faces, comp, &nb, &mut cand, 100); }
            if better(&cand, &uv) { uv = cand; }
            // Tutte candidate: boundary walked as one loop
            // (refused silently for this chart when the
            // boundary is not a single loop) and placed on a
            // rectangle of the greedy bbox aspect by 3D arc
            // length; interior harmonic as above. Both loop
            // directions are tried; the better is kept.
            {
                let mut badj: std::collections::BTreeMap<u32, Vec<u32>> = std::collections::BTreeMap::new();
                for ((a, b), c) in &ecount { if *c == 1 { badj.entry(*a).or_default().push(*b); badj.entry(*b).or_default().push(*a); } }
                let single_loop = !badj.is_empty() && badj.values().all(|v| v.len() == 2) && badj.len() == boundary.len();
                if single_loop {
                    let start = *boundary.iter().next().unwrap();
                    let mut loopv: Vec<u32> = vec![start];
                    let mut prev = u32::MAX; let mut cur = start;
                    loop {
                        let ns = &badj[&cur];
                        let nxt = if ns[0] == prev { ns[1] } else { ns[0] };
                        prev = cur; cur = nxt;
                        if cur == start { break; }
                        loopv.push(cur);
                        if loopv.len() > boundary.len() { break; }
                    }
                    if loopv.len() == boundary.len() {
                        // Greedy bbox aspect.
                        let (mut mn, mut mx) = ([f32::MAX; 2], [f32::MIN; 2]);
                        for &v in &chart_verts { let p = uv[v as usize]; mn = [mn[0].min(p[0]), mn[1].min(p[1])]; mx = [mx[0].max(p[0]), mx[1].max(p[1])]; }
                        let aspect = ((mx[0] - mn[0]) / (mx[1] - mn[1]).max(1e-9)).clamp(0.05, 20.0);
                        let (w, h) = (aspect.sqrt(), 1.0 / aspect.sqrt());
                        let per = 2.0 * (w + h);
                        // Arc lengths along the loop.
                        let mut arcs: Vec<f32> = Vec::with_capacity(loopv.len());
                        let mut total = 0.0f32;
                        for i in 0..loopv.len() {
                            let a3 = doc.positions[loopv[i] as usize];
                            let b3 = doc.positions[loopv[(i + 1) % loopv.len()] as usize];
                            total += ((a3[0]-b3[0]).powi(2) + (a3[1]-b3[1]).powi(2) + (a3[2]-b3[2]).powi(2)).sqrt();
                            arcs.push(total);
                        }
                        let place_at = |d: f32| -> [f32; 2] {
                            let mut d = d % per; if d < 0.0 { d += per; }
                            if d < w { [d, 0.0] } else if d < w + h { [w, d - w] } else if d < 2.0 * w + h { [2.0 * w + h - d, h] } else { [0.0, per - d] }
                        };
                        let mut best_t: Option<(usize, Vec<[f32; 2]>)> = None;
                        for reversed in [false, true] {
                            let mut cand = uv.clone();
                            let n = loopv.len();
                            for (i, &v) in loopv.iter().enumerate() {
                                let along = if i == 0 { 0.0 } else { arcs[i - 1] };
                                let frac = along / total.max(1e-9);
                                let d = if reversed { (1.0 - frac) * per } else { frac * per };
                                let _ = n;
                                cand[v as usize] = place_at(d);
                            }
                            for _ in 0..200 {
                                for &v in &chart_verts {
                                    if boundary.contains(&v) || nb[v as usize].is_empty() { continue; }
                                    let mut c = [0.0f32; 2];
                                    for &u in &nb[v as usize] { c = [c[0] + cand[u as usize][0] / nb[v as usize].len() as f32, c[1] + cand[u as usize][1] / nb[v as usize].len() as f32]; }
                                    cand[v as usize] = c;
                                }
                            }
                            let fl = flips(&cand);
                            if best_t.as_ref().map_or(true, |(bf, _)| fl < *bf) { best_t = Some((fl, cand)); }
                        }
                        if let Some((_, mut cand)) = best_t {
                            if flips(&cand) > 0 { relax_chart_flips(&doc.faces, comp, &nb, &mut cand, 100); }
                            if better(&cand, &uv) { uv = cand; }
                        }
                    }
                }
            }
            // Circle-boundary harmonic candidate: the
            // rectangle frame distorts cap-like charts
            // (skull caps, shoulder blends, pole fans —
            // their natural boundary is a closed curve,
            // not a quad, and LSCM folds them: measured
            // 35 overlapping pairs on a synthetic cap).
            // The boundary loop is placed on a circle by
            // 3D arc length at radius perimeter/2π (the
            // boundary keeps its 3D scale), the interior
            // relaxed by 400 fixed cotan-weighted
            // harmonic sweeps; both directions tried.
            // The boundary is convex, so Tutte's theorem
            // keeps the embedding fold-free on disk
            // charts.
            {
                let mut badj: std::collections::BTreeMap<u32, Vec<u32>> = std::collections::BTreeMap::new();
                for ((a, b), c) in &ecount { if *c == 1 { badj.entry(*a).or_default().push(*b); badj.entry(*b).or_default().push(*a); } }
                let single_loop = !badj.is_empty() && badj.values().all(|v| v.len() == 2) && badj.len() == boundary.len();
                if single_loop {
                    let start = *boundary.iter().next().unwrap();
                    let mut loopv: Vec<u32> = vec![start];
                    let mut prev = u32::MAX; let mut cur = start;
                    loop {
                        let ns = &badj[&cur];
                        let nxt = if ns[0] == prev { ns[1] } else { ns[0] };
                        prev = cur; cur = nxt;
                        if cur == start { break; }
                        loopv.push(cur);
                        if loopv.len() > boundary.len() { break; }
                    }
                    if loopv.len() == boundary.len() {
                        let mut arcs: Vec<f32> = Vec::with_capacity(loopv.len());
                        let mut total = 0.0f32;
                        for i in 0..loopv.len() {
                            let a3 = doc.positions[loopv[i] as usize];
                            let b3 = doc.positions[loopv[(i + 1) % loopv.len()] as usize];
                            total += ((a3[0]-b3[0]).powi(2) + (a3[1]-b3[1]).powi(2) + (a3[2]-b3[2]).powi(2)).sqrt();
                            arcs.push(total);
                        }
                        let radius = total / std::f32::consts::TAU;
                        let mut best_c: Option<(usize, Vec<[f32; 2]>)> = None;
                        for reversed in [false, true] {
                            let mut cand = uv.clone();
                            for (i, &v) in loopv.iter().enumerate() {
                                let along = if i == 0 { 0.0 } else { arcs[i - 1] };
                                let frac = along / total.max(1e-9);
                                let ang = (if reversed { 1.0 - frac } else { frac }) * std::f32::consts::TAU;
                                cand[v as usize] = [radius * ang.cos(), radius * ang.sin()];
                            }
                            for _ in 0..400 {
                                for &v in &chart_verts {
                                    if boundary.contains(&v) || nb[v as usize].is_empty() { continue; }
                                    let ws = &cotan[v as usize];
                                    let wsum: f32 = ws.iter().map(|&(_, w)| w).sum();
                                    let mut c = [0.0f32; 2];
                                    if wsum > 0.0 {
                                        for &(u, w) in ws { c = [c[0] + cand[u as usize][0] * w / wsum, c[1] + cand[u as usize][1] * w / wsum]; }
                                    } else {
                                        for &u in &nb[v as usize] { c = [c[0] + cand[u as usize][0] / nb[v as usize].len() as f32, c[1] + cand[u as usize][1] / nb[v as usize].len() as f32]; }
                                    }
                                    cand[v as usize] = c;
                                }
                            }
                            let fl = flips(&cand);
                            if best_c.as_ref().map_or(true, |(bf, _)| fl < *bf) { best_c = Some((fl, cand)); }
                        }
                        if let Some((_, mut cand)) = best_c {
                            if flips(&cand) > 0 { relax_chart_flips(&doc.faces, comp, &nb, &mut cand, 100); }
                            if better(&cand, &uv) { uv = cand; }
                        }
                    }
                }
            }
            // LSCM candidate (Levy et al. least-squares
            // conformal map): per-triangle complex-similarity
            // equations assembled into the normal equations,
            // two pinned verts (chart BFS diameter endpoints,
            // placed at (0,0) and (3D distance, 0)), solved by
            // conjugate gradient at a fixed iteration count.
            // Deterministic: fixed count, no convergence
            // test. Wins the chart on fewer flips,
            // on equal flips with lower chart distortion.
            {
                if chart_verts.len() >= 4 {
                    if let Some(mut cand) = lscm_chart(doc, comp, &chart_verts, &uv) {
                        if flips(&cand) > 0 { relax_chart_flips(&doc.faces, comp, &nb, &mut cand, 100); }
                        if better(&cand, &uv) { uv = cand; }
                    }
                }
            }
            // Area-relaxation candidate: LSCM minimises
            // angle distortion, but the gate scores AREA
            // distortion (|log2 area ratio|). From the
            // current best, 400 fixed sweeps move each
            // vert to the average of its incident
            // triangles' area-corrected positions: each
            // triangle (fan triangulation, the census's
            // own) is scaled about its centroid by
            // sqrt(target/current), target = world area x
            // the chart's current mean scale k, the scale
            // clamped to [0.5, 2] per sweep. All chart
            // verts move, boundary included — after the
            // seam split a chart's boundary verts belong
            // to this chart alone, and a fixed boundary
            // would cap how much area error the interior
            // can shed. Deterministic: fixed sweep count,
            // index order, no convergence test.
            {
                let (mut su, mut sw) = (0.0f32, 0.0f32);
                for &fi in comp {
                    su += uv_area(&uv, &doc.faces[fi]);
                    sw += face_area(&doc.positions, &doc.faces[fi]);
                }
                let k = if sw > 0.0 { su / sw } else { 1.0 };
                if k > 0.0 {
                    let mut cand = uv.clone();
                    for _ in 0..400 {
                        let mut acc: Vec<[f32; 2]> = vec![[0.0; 2]; doc.positions.len()];
                        let mut cnt: Vec<u32> = vec![0; doc.positions.len()];
                        for &fi in comp {
                            let f = &doc.faces[fi];
                            let tris: Vec<[u32; 3]> = if f.len() == 3 { vec![[f[0], f[1], f[2]]] } else { vec![[f[0], f[1], f[2]], [f[0], f[2], f[3]]] };
                            for t in tris {
                                let wa = face_area(&doc.positions, &t);
                                let ua = uv_signed_area(&cand, &t).abs();
                                if wa <= 0.0 || ua <= 0.0 { continue; }
                                let sc = ((wa * k) / ua).sqrt().clamp(0.5, 2.0);
                                let cen = [
                                    (cand[t[0] as usize][0] + cand[t[1] as usize][0] + cand[t[2] as usize][0]) / 3.0,
                                    (cand[t[0] as usize][1] + cand[t[1] as usize][1] + cand[t[2] as usize][1]) / 3.0,
                                ];
                                for &v in &t {
                                    let p = cand[v as usize];
                                    acc[v as usize] = [acc[v as usize][0] + cen[0] + (p[0] - cen[0]) * sc, acc[v as usize][1] + cen[1] + (p[1] - cen[1]) * sc];
                                    cnt[v as usize] += 1;
                                }
                            }
                        }
                        for &v in &chart_verts {
                            if cnt[v as usize] == 0 { continue; }
                            cand[v as usize] = [acc[v as usize][0] / cnt[v as usize] as f32, acc[v as usize][1] / cnt[v as usize] as f32];
                        }
                    }
                    if flips(&cand) > 0 { relax_chart_flips(&doc.faces, comp, &nb, &mut cand, 100); }
                    if better(&cand, &uv) { uv = cand; }
                }
            }
            // World-scale restoration (gap item 9
            // follow-on — the collapsed-chart cure).
            // Every acceptance term above is invariant
            // under a uniform rescale of the chart:
            // flips and overlaps are scale-free, and the
            // distortion score normalises by the chart's
            // own area totals. Two candidates are not
            // scale-true, so the winner can leave at an
            // arbitrary scale that acceptance cannot
            // see: LSCM's scale is set by its pin pair —
            // BFS-diameter endpoints, which on folded
            // charts and seam-duplicated charts (a cut
            // tube's two seam copies of one generator
            // line) sit arbitrarily close in 3D while
            // lying a whole chart apart intrinsically,
            // rescaling the solve by pin/intrinsic
            // distance — and the Tutte candidate's
            // rectangle frame is unit-area whatever the
            // chart's 3D size. Measured on the Class A
            // reference: LSCM winners at 1/185-1/284 of
            // world area on the body charts, a Tutte
            // winner inflating a 2-face chart ~500x;
            // the pack's one common scale then prices
            // the error into the density legs. The pack
            // and the density derivation both assume the
            // unwrap preserves world scale (the greedy,
            // harmonic, and circle candidates do), so
            // restore it here, per chart, whatever
            // solver produced the shape: rescale the
            // winner about its UV centroid by
            // sqrt(world / uv), leaving the chart at
            // q = 1. A winner at zero UV area over real
            // world area is a collapse no rescale can
            // cure: fall back to the chart's greedy
            // embedding — rigid, world-scale by
            // construction — rather than ship it.
            {
                let (mut su, mut sw) = (0.0f32, 0.0f32);
                for &fi in comp {
                    su += uv_area(&uv, &doc.faces[fi]);
                    sw += face_area(&doc.positions, &doc.faces[fi]);
                }
                if sw > 0.0 && su <= 0.0 {
                    for &v in &chart_verts { uv[v as usize] = greedy[v as usize]; }
                    su = comp.iter().map(|&fi| uv_area(&uv, &doc.faces[fi])).sum();
                }
                if sw > 0.0 && su > 0.0 {
                    let sc = (sw / su).sqrt();
                    if (sc - 1.0).abs() > 1e-6 {
                        let mut cen = [0.0f32; 2];
                        for &v in &chart_verts {
                            cen[0] += uv[v as usize][0] / chart_verts.len() as f32;
                            cen[1] += uv[v as usize][1] / chart_verts.len() as f32;
                        }
                        for &v in &chart_verts {
                            let p = uv[v as usize];
                            uv[v as usize] = [cen[0] + (p[0] - cen[0]) * sc, cen[1] + (p[1] - cen[1]) * sc];
                        }
                    }
                }
            }
        }
    }
    doc.uv = uv;
}

/// One chart's LSCM solve. Returns UVs for the whole document
/// (only the chart's verts differ from `base`). Variable
/// order: chart verts in index order, u then v per vert.
fn lscm_chart(doc: &MeshDoc, comp: &[usize], chart_verts: &[u32], base: &Vec<[f32; 2]>) -> Option<Vec<[f32; 2]>> {
    use std::collections::BTreeMap;
    let idx: BTreeMap<u32, usize> = chart_verts.iter().enumerate().map(|(i, &v)| (v, i)).collect();
    let nv = chart_verts.len();
    // Pins: BFS diameter endpoints over chart adjacency.
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); nv];
    for &fi in comp {
        let f = &doc.faces[fi];
        for k in 0..f.len() {
            let (a, b) = (idx[&f[k]], idx[&f[(k + 1) % f.len()]]);
            adj[a].push(b); adj[b].push(a);
        }
    }
    for a in adj.iter_mut() { a.sort_unstable(); a.dedup(); }
    let bfs_far = |src: usize| -> (usize, Vec<usize>) {
        let mut dist = vec![usize::MAX; nv];
        let mut par = vec![usize::MAX; nv];
        let mut q = std::collections::VecDeque::from([src]);
        dist[src] = 0;
        while let Some(v) = q.pop_front() {
            for &u in &adj[v] { if dist[u] == usize::MAX { dist[u] = dist[v] + 1; par[u] = v; q.push_back(u); } }
        }
        let mut best = 0usize; let mut bv = src;
        for v in 0..nv { if dist[v] != usize::MAX && dist[v] > best { best = dist[v]; bv = v; } }
        (bv, par)
    };
    let (a_end, _) = bfs_far(0);
    let (b_end, _) = bfs_far(a_end);
    if a_end == b_end { return None; }
    let pa3 = doc.positions[chart_verts[a_end] as usize];
    let pb3 = doc.positions[chart_verts[b_end] as usize];
    let pin_dist = ((pa3[0]-pb3[0]).powi(2) + (pa3[1]-pb3[1]).powi(2) + (pa3[2]-pb3[2]).powi(2)).sqrt();
    let pinned: BTreeMap<u32, [f32; 2]> = BTreeMap::from([
        (chart_verts[a_end], [0.0, 0.0]),
        (chart_verts[b_end], [pin_dist, 0.0]),
    ]);
    lscm_solve(doc, comp, &pinned, base)
}

/// The LSCM linear solve over an arbitrary face set with
/// caller-chosen pinned verts (vertex id -> UV position).
/// Assembles the normal equations over the faces' triangles
/// and relaxes free variables by 2500 fixed Gauss-Seidel
/// sweeps in variable index order (chart verts in index
/// order, u then v per vert). Returns the full UV buffer
/// with only the face set's verts changed, or None when the
/// set is degenerate.
fn lscm_solve(doc: &MeshDoc, comp: &[usize], pinned_in: &std::collections::BTreeMap<u32, [f32; 2]>, base: &Vec<[f32; 2]>) -> Option<Vec<[f32; 2]>> {
    use std::collections::BTreeMap;
    let mut chart_verts: Vec<u32> = comp.iter().flat_map(|&fi| doc.faces[fi].iter().copied()).collect();
    chart_verts.sort_unstable(); chart_verts.dedup();
    let chart_verts = &chart_verts[..];
    let idx: BTreeMap<u32, usize> = chart_verts.iter().enumerate().map(|(i, &v)| (v, i)).collect();
    let nv = chart_verts.len();
    // Assemble normal equations: entries[(row, col)] += val.
    let mut entries: BTreeMap<(usize, usize), f32> = BTreeMap::new();
    let add = |entries: &mut BTreeMap<(usize, usize), f32>, r: usize, c: usize, val: f32| {
        *entries.entry((r, c)).or_default() += val;
    };
    for &fi in comp {
        let f = &doc.faces[fi];
        let tris: Vec<[u32; 3]> = if f.len() == 3 { vec![[f[0], f[1], f[2]]] } else { vec![[f[0], f[1], f[2]], [f[0], f[2], f[3]]] };
        for t in tris {
            let p: Vec<[f32; 3]> = t.iter().map(|&v| doc.positions[v as usize]).collect();
            let e1 = [p[1][0]-p[0][0], p[1][1]-p[0][1], p[1][2]-p[0][2]];
            let l1 = (e1[0]*e1[0] + e1[1]*e1[1] + e1[2]*e1[2]).sqrt();
            if l1 <= 1e-12 { continue; }
            let x = [e1[0]/l1, e1[1]/l1, e1[2]/l1];
            let cr = [e1[1]*(p[2][2]-p[0][2]) - e1[2]*(p[2][1]-p[0][1]), e1[2]*(p[2][0]-p[0][0]) - e1[0]*(p[2][2]-p[0][2]), e1[0]*(p[2][1]-p[0][1]) - e1[1]*(p[2][0]-p[0][0])];
            let lc = (cr[0]*cr[0] + cr[1]*cr[1] + cr[2]*cr[2]).sqrt();
            if lc <= 1e-12 { continue; }
            let nrm = [cr[0]/lc, cr[1]/lc, cr[2]/lc];
            let y = [nrm[1]*x[2] - nrm[2]*x[1], nrm[2]*x[0] - nrm[0]*x[2], nrm[0]*x[1] - nrm[1]*x[0]];
            let loc = |i: usize| -> [f32; 2] {
                let d = [p[i][0]-p[0][0], p[i][1]-p[0][1], p[i][2]-p[0][2]];
                [d[0]*x[0] + d[1]*x[1] + d[2]*x[2], d[0]*y[0] + d[1]*y[1] + d[2]*y[2]]
            };
            let z1 = loc(1); let z2 = loc(2);
            let (ax, ay) = (z1[0], z1[1]); // a = z1 - z0, z0 = origin
            let (bx, by) = (z2[0], z2[1]); // b = z2 - z0
            let area2 = (ax * by - ay * bx).abs();
            if area2 <= 1e-12 { continue; }
            let wgt = area2; // rows weighted by sqrt(area); normal equations scale by area
            let vi: Vec<usize> = t.iter().map(|&v| idx[&v]).collect();
            // Row coefficients over vars [u0,v0,u1,v1,u2,v2].
            let rows: [[f32; 6]; 2] = [
                [ax - bx, by - ay, bx, -by, -ax, ay],
                [ay - by, ax - bx, by, bx, -ay, -ax],
            ];
            for row in rows {
                for i in 0..6 {
                    if row[i] == 0.0 { continue; }
                    for j in 0..6 {
                        if row[j] == 0.0 { continue; }
                        let r = vi[i / 2] * 2 + (i % 2);
                        let c = vi[j / 2] * 2 + (j % 2);
                        add(&mut entries, r, c, wgt * row[i] * row[j]);
                    }
                }
            }
        }
    }
    // CSR rows for free variables; pinned vars eliminated.
    let pinned: BTreeMap<usize, f32> = pinned_in.iter().flat_map(|(&v, &p)| {
        let i = idx[&v];
        [(i * 2, p[0]), (i * 2 + 1, p[1])]
    }).collect();
    let nvars = nv * 2;
    let mut rows: Vec<Vec<(usize, f32)>> = vec![Vec::new(); nvars];
    let mut rhs = vec![0.0f32; nvars];
    let mut diag = vec![0.0f32; nvars];
    for ((r, c), val) in entries {
        if pinned.contains_key(&r) { continue; }
        if let Some(&pv) = pinned.get(&c) { rhs[r] -= val * pv; }
        else {
            if r == c { diag[r] = val; }
            rows[r].push((c, val));
        }
    }
    for r in rows.iter_mut() { r.sort_unstable_by_key(|&(c, _)| c); }
    // Initial guess: the current best candidate's UVs.
    let mut x: Vec<f32> = vec![0.0; nvars];
    for (i, &v) in chart_verts.iter().enumerate() {
        x[i * 2] = base[v as usize][0];
        x[i * 2 + 1] = base[v as usize][1];
    }
    for (&var, &val) in &pinned { x[var] = val; }
    // Solve by conjugate gradient on the normal equations
    // (f64 accumulation, fixed iteration count
    // min(2000, free vars), no convergence test).
    // Gauss-Seidel on the squared system converges too
    // slowly to be the solver of record: on a spherical
    // cap chart, 4 x 2500 GS sweeps were still moving the
    // solution materially (measured 2026-12-25, scores
    // 1.65 -> 1.54 -> 1.46 -> 1.38 across re-solves). CG
    // reaches the same system's optimum in a few hundred
    // iterations. Degenerate guards (zero residual /
    // non-positive curvature) turn the update into a no-op
    // for that iteration rather than terminating early, so
    // the iteration count is literally fixed. On grid-like
    // charts the system has a near-null mode; CG preserves
    // the initial guess's component along it (the greedy
    // embedding's), which is the valid one.
    {
        let free: Vec<usize> = (0..nvars).filter(|r| !pinned.contains_key(r) && diag[*r] != 0.0).collect();
        let fidx: BTreeMap<usize, usize> = free.iter().enumerate().map(|(i, &r)| (r, i)).collect();
        let nf = free.len();
        if nf > 0 {
            let arows: Vec<Vec<(usize, f64)>> = free.iter().map(|&r| {
                rows[r].iter().filter_map(|&(c, v)| fidx.get(&c).map(|&j| (j, v as f64))).collect::<Vec<(usize, f64)>>()
            }).collect();
            let brhs: Vec<f64> = free.iter().map(|&r| rhs[r] as f64).collect();
            let mut xf: Vec<f64> = free.iter().map(|&r| x[r] as f64).collect();
            let matvec = |v: &[f64], out: &mut [f64]| {
                for (i, row) in arows.iter().enumerate() {
                    out[i] = row.iter().map(|&(j, a)| a * v[j]).sum();
                }
            };
            let mut ax = vec![0.0f64; nf];
            matvec(&xf, &mut ax);
            let mut r: Vec<f64> = brhs.iter().zip(ax.iter()).map(|(b, a)| b - a).collect();
            let mut p = r.clone();
            let mut rs: f64 = r.iter().map(|v| v * v).sum();
            let iters = 2000usize.min(nf);
            let mut ap = vec![0.0f64; nf];
            for _ in 0..iters {
                matvec(&p, &mut ap);
                let pap: f64 = p.iter().zip(ap.iter()).map(|(a, b)| a * b).sum();
                let alpha = if rs > 0.0 && pap > 0.0 { rs / pap } else { 0.0 };
                for i in 0..nf { xf[i] += alpha * p[i]; r[i] -= alpha * ap[i]; }
                let rs2: f64 = r.iter().map(|v| v * v).sum();
                let beta = if rs > 0.0 { rs2 / rs } else { 0.0 };
                for i in 0..nf { p[i] = r[i] + beta * p[i]; }
                rs = rs2;
            }
            for (i, &var) in free.iter().enumerate() { x[var] = xf[i] as f32; }
        }
    }
    let mut out = base.clone();
    for (i, &v) in chart_verts.iter().enumerate() {
        out[v as usize] = [x[i * 2], x[i * 2 + 1]];
    }
    Some(out)
}

#[derive(Clone)]
struct ChartBox { verts: Vec<u32>, cen: [f32; 2], cos: f32, sin: f32, min: [f32; 2], size: [f32; 2], scale: f32, rot: bool }

/// Per-chart local frames for the charts in `comps`:
/// rotate each chart's UVs onto their principal axes
/// (area-weighted covariance of face centroids), so an
/// elongated chart's bbox hugs the chart instead of its
/// diagonal; then the longer bbox side is made horizontal
/// by a proper quarter-turn when needed. A rotation has
/// determinant +1: no face flips, no area change.
fn chart_boxes(doc: &MeshDoc, comps: &[Vec<usize>]) -> Vec<ChartBox> {
    let mut boxes: Vec<ChartBox> = Vec::new();
    for comp in comps {
        let mut verts: Vec<u32> = comp.iter().flat_map(|&fi| doc.faces[fi].iter().copied()).collect();
        verts.sort_unstable(); verts.dedup();
        // Area-weighted centroid + covariance of face
        // centroids (fan-triangulated).
        let (mut tw, mut cx, mut cy, mut cxx, mut cyy, mut cxy) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let mut centroids: Vec<([f32; 2], f32)> = Vec::new();
        for &fi in comp {
            let f = &doc.faces[fi];
            let tris: Vec<[u32; 3]> = if f.len() == 3 { vec![[f[0], f[1], f[2]]] } else { vec![[f[0], f[1], f[2]], [f[0], f[2], f[3]]] };
            for t in tris {
                let a = uv_signed_area(&doc.uv, &t).abs();
                if a <= 0.0 { continue; }
                let c = [
                    (doc.uv[t[0] as usize][0] + doc.uv[t[1] as usize][0] + doc.uv[t[2] as usize][0]) / 3.0,
                    (doc.uv[t[0] as usize][1] + doc.uv[t[1] as usize][1] + doc.uv[t[2] as usize][1]) / 3.0,
                ];
                centroids.push((c, a));
                tw += a; cx += c[0] * a; cy += c[1] * a;
            }
        }
        let cen = if tw > 0.0 { [cx / tw, cy / tw] } else { [0.0, 0.0] };
        for (c, a) in &centroids {
            let (dx, dy) = (c[0] - cen[0], c[1] - cen[1]);
            cxx += a * dx * dx; cyy += a * dy * dy; cxy += a * dx * dy;
        }
        // Principal-axis angle; rotate by -theta.
        let theta = 0.5 * (2.0 * cxy).atan2(cxx - cyy);
        let (cos, sin) = (theta.cos(), theta.sin());
        let rot_pt = |p: [f32; 2]| -> [f32; 2] {
            let (dx, dy) = (p[0] - cen[0], p[1] - cen[1]);
            [cos * dx + sin * dy, -sin * dx + cos * dy]
        };
        let mut min = [f32::MAX; 2]; let mut max = [f32::MIN; 2];
        for &v in &verts {
            let u = rot_pt(doc.uv[v as usize]);
            min = [min[0].min(u[0]), min[1].min(u[1])];
            max = [max[0].max(u[0]), max[1].max(u[1])];
        }
        let raw_size = [max[0] - min[0], max[1] - min[1]];
        let rot = raw_size[1] > raw_size[0];
        let size = if rot { [raw_size[1], raw_size[0]] } else { raw_size };
        boxes.push(ChartBox { verts, cen, cos, sin, min, size, scale: 1.0, rot });
    }
    boxes
}

/// Skyline layout for one atlas: set the boxes' common
/// scale and return (placements, layout width, layout
/// height). One common scale for every chart in the
/// atlas (the largest chart's long side becomes 1):
/// relative world sizes are preserved. A per-chart
/// normalisation was tried and measured WORSE on the
/// head gate (face density 11.48 -> 4.96, occupancy
/// 0.76 -> 0.68): the pack's per-axis fit is
/// anisotropic, so per-chart scales do not divide out
/// of the density census after all — each chart's long
/// axis meets the fit at its own PCA angle. Common
/// scale is the rule of record.
fn skyline_pack(boxes: &mut [ChartBox]) -> (Vec<(f32, f32)>, f32, f32) {
    let common = 1.0 / boxes.iter().map(|b| b.size[0].max(b.size[1])).fold(0.0f32, f32::max).max(1e-9);
    skyline_pack_scaled(boxes, common)
}

/// skyline_pack with the common scale prescribed by
/// the caller (multi-atlas packing holds one common
/// scale across a region's atlases; the layout search
/// below is the same).
fn skyline_pack_scaled(boxes: &mut [ChartBox], common: f32) -> (Vec<(f32, f32)>, f32, f32) {
    for b in boxes.iter_mut() { b.scale = common; }
    // Skyline packing in descending scaled-height order
    // (ties: descending width, then chart index, so the
    // order is total and deterministic): each chart is
    // placed at the lowest skyline position (lowest y,
    // ties to lowest x). Index order was the original
    // rule; measured on the Class A reference (Nicole,
    // 1,814 charts) it packs to occupancy 0.405 against
    // the 0.70 budget -- small charts sprinkled between
    // tall ones strand unusable skyline notches. Tallest
    // first is the standard skyline discipline. (Shelf
    // packing in index order wastes the rectangle beside
    // every tall chart; measured occupancy 0.21-0.44
    // against the 0.70 budget.) The layout width is
    // chosen from a fixed candidate list (multiples of
    // the square-root of the total normalised bbox area)
    // by the best layout fill fraction, ties to the
    // earliest candidate. Then one recorded fit maps the
    // layout into the unit square (per-axis fit scale;
    // density-normalised distortion is invariant).
    let total_area: f32 = boxes.iter().map(|b| (b.size[0] * b.scale) * (b.size[1] * b.scale)).sum();
    let mut best: Option<(f32, Vec<(f32, f32)>, f32, f32)> = None;
    for mult in [0.5f32, 0.625, 0.75, 0.875, 1.0, 1.125, 1.25, 1.5, 1.75, 2.0] {
        let target_w = (total_area.sqrt() * mult).max(1.0);
        // Skyline nodes: (x, height), sorted by x, the
        // last node extends to target_w.
        let mut sky: Vec<(f32, f32)> = vec![(0.0, 0.0)];
        let mut placements: Vec<(f32, f32)> = vec![(0.0, 0.0); boxes.len()];
        let mut order: Vec<usize> = (0..boxes.len()).collect();
        order.sort_by(|&a, &b| {
            let (ba, bb) = (&boxes[a], &boxes[b]);
            (bb.size[1] * bb.scale).partial_cmp(&(ba.size[1] * ba.scale)).unwrap()
                .then((bb.size[0] * ba.scale).partial_cmp(&(ba.size[0] * ba.scale)).unwrap())
                .then(a.cmp(&b))
        });
        let (mut layout_w, mut layout_h) = (0.0f32, 0.0f32);
        for &bi in &order {
            let b = &boxes[bi];
            let (w, h) = (b.size[0] * b.scale, b.size[1] * b.scale);
            let eff_w = target_w.max(w);
            // Find the lowest placement.
            let (mut bx, mut by) = (0.0f32, f32::MAX);
            for i in 0..sky.len() {
                let x = sky[i].0;
                if x + w > eff_w { continue; }
                let mut y = 0.0f32;
                for (j, &(nx, nh)) in sky.iter().enumerate() {
                    let seg_end = if j + 1 < sky.len() { sky[j + 1].0 } else { eff_w };
                    if nx < x + w && seg_end > x { y = y.max(nh); }
                }
                if y < by - 1e-9 || ((y - by).abs() <= 1e-9 && x < bx) { by = y; bx = x; }
            }
            if by == f32::MAX { by = sky.iter().map(|&(_, hh)| hh).fold(0.0f32, f32::max); bx = 0.0; }
            placements[bi] = (bx, by);
            layout_w = layout_w.max(bx + w);
            layout_h = layout_h.max(by + h);
            // Raise the skyline over [bx, bx + w] to by + h.
            let (x0, x1, nh) = (bx, bx + w, by + h);
            let height_at = |sky: &Vec<(f32, f32)>, x: f32, eff_w: f32| -> f32 {
                let mut h = 0.0f32;
                for (j, &(nx, nhh)) in sky.iter().enumerate() {
                    let seg_end = if j + 1 < sky.len() { sky[j + 1].0 } else { eff_w };
                    if nx <= x && x < seg_end { h = nhh; }
                }
                h
            };
            let end_h = height_at(&sky, x1.min(eff_w - 1e-9), eff_w);
            let mut next: Vec<(f32, f32)> = Vec::new();
            for &(nx, nhh) in &sky {
                if nx < x0 { next.push((nx, nhh)); }
            }
            next.push((x0, nh));
            if x1 < eff_w { next.push((x1, end_h)); }
            for &(nx, nhh) in &sky {
                if nx > x1 { next.push((nx, nhh)); }
            }
            next.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
            next.dedup_by(|a, b| (a.0 - b.0).abs() <= 1e-9);
            // Merge adjacent equal heights.
            let mut merged: Vec<(f32, f32)> = Vec::new();
            for node in next {
                if let Some(last) = merged.last_mut() {
                    if (last.1 - node.1).abs() <= 1e-9 { continue; }
                }
                merged.push(node);
            }
            sky = merged;
        }
        let fill = total_area / (layout_w * layout_h).max(1e-9);
        if best.as_ref().map_or(true, |(bf, _, _, _)| fill > *bf) {
            best = Some((fill, placements, layout_w, layout_h));
        }
    }
    let (_, placements, layout_w, layout_h) = best.unwrap();
    (placements, layout_w, layout_h)
}

/// Write one atlas: map the layout into the unit
/// square at `margin` (per-axis fit scale) and stamp
/// every placed vertex with `atlas`.
fn write_pack(doc: &mut MeshDoc, boxes: &[ChartBox], placements: &[(f32, f32)], layout_w: f32, layout_h: f32, margin: f32, atlas: u32) {
    let fit = [(1.0 - 2.0 * margin) / layout_w.max(1e-9), (1.0 - 2.0 * margin) / layout_h.max(1e-9)];
    write_pack_fit(doc, boxes, placements, fit, margin, atlas);
}

/// write_pack with the per-axis fit prescribed by the
/// caller (multi-atlas packing holds one fit across a
/// region's atlases, so every chart of the region
/// shares one common scale).
fn write_pack_fit(doc: &mut MeshDoc, boxes: &[ChartBox], placements: &[(f32, f32)], fit: [f32; 2], margin: f32, atlas: u32) {
    for (bi, b) in boxes.iter().enumerate() {
        let (px, py) = placements[bi];
        for &v in &b.verts {
            let p = doc.uv[v as usize];
            let (dx, dy) = (p[0] - b.cen[0], p[1] - b.cen[1]);
            let rp = [b.cos * dx + b.sin * dy, -b.sin * dx + b.cos * dy];
            let mut local = [(rp[0] - b.min[0]) * b.scale, (rp[1] - b.min[1]) * b.scale];
            // A quarter-turn, NOT an axis swap: swapping u/v
            // is a reflection (determinant -1) and flips every
            // face in the chart. (x, y) -> (y, W - x) has
            // determinant +1.
            if b.rot { local = [local[1], b.size[1] * b.scale - local[0]]; }
            doc.uv[v as usize] = [margin + (px + local[0]) * fit[0], margin + (py + local[1]) * fit[1]];
            if (v as usize) < doc.uv_atlas.len() { doc.uv_atlas[v as usize] = atlas; }
        }
    }
}

/// Single-atlas pack: every chart into one shared unit
/// square, atlas 0 everywhere. The form gate (c) shipped
/// with; retained as the no-region path.
fn pack_impl(doc: &mut MeshDoc, margin: f32) {
    let chart_list = charts(doc);
    doc.uv_atlas = vec![0; doc.positions.len()];
    if chart_list.is_empty() { return; }
    let mut boxes = chart_boxes(doc, &chart_list);
    let (placements, layout_w, layout_h) = skyline_pack(&mut boxes);
    write_pack(doc, &boxes, &placements, layout_w, layout_h, margin, 0);
}

/// A chart's region under per-region packing: the
/// majority face region among its faces, ties to the
/// lowest region id — the assignment is total and
/// deterministic. (The density leg's chart region is
/// the same majority rule over materials; here the
/// caller's per-face region ids are the input.)
pub fn chart_region_of(comp: &[usize], face_regions: &[usize]) -> usize {
    let mut counts: std::collections::BTreeMap<usize, usize> = std::collections::BTreeMap::new();
    for &fi in comp {
        if let Some(&r) = face_regions.get(fi) { *counts.entry(r).or_default() += 1; }
    }
    counts.iter().max_by_key(|&(_, &n)| n).map(|(&r, _)| r).unwrap_or(0)
}

/// Per-region packing (Owner ruling 2026-12-26, gate
/// (c)): home each region's charts to that region's own
/// unit-square atlas — the form the SPEC SS8(c) budgets
/// were derived from (one 2048^2 atlas per region).
/// Charts are grouped by majority face region (region
/// ids in ascending order take atlas indices 0, 1, 2,
/// ...); each group is skyline-packed with its own
/// common scale into its own square, and every placed
/// vertex is stamped with its atlas in `doc.uv_atlas`.
/// With a single region present this is exactly
/// pack_impl (same boxes, same layout, atlas 0).
pub fn pack_regions_impl(doc: &mut MeshDoc, margin: f32, face_regions: &[usize]) {
    let chart_list = charts(doc);
    doc.uv_atlas = vec![0; doc.positions.len()];
    let mut groups: std::collections::BTreeMap<usize, Vec<usize>> = std::collections::BTreeMap::new();
    for (ci, comp) in chart_list.iter().enumerate() {
        groups.entry(chart_region_of(comp, face_regions)).or_default().push(ci);
    }
    for (atlas, cis) in groups.values().enumerate() {
        let comps: Vec<Vec<usize>> = cis.iter().map(|&ci| chart_list[ci].clone()).collect();
        if comps.is_empty() { continue; }
        let mut boxes = chart_boxes(doc, &comps);
        let (placements, layout_w, layout_h) = skyline_pack(&mut boxes);
        write_pack(doc, &boxes, &placements, layout_w, layout_h, margin, atlas as u32);
    }
}

/// The highest atlas count the allocation rule will
/// hand a region (a guard, not a target: the gate
/// subjects need at most a few dozen).
pub const REGION_ATLAS_MAX: u32 = 4096;

/// The multi-atlas allocation rule (Owner ruling
/// 2026-12-27, gate (c)): region R is allocated the
/// smallest atlas count N whose total texels lift
/// the region's minimum chart density to the target
/// — d_min(N) = d_min(1) * sqrt(N) under the
/// per-region measure (see uv_metrics), so
/// N = ceil((target / d_min(1))^2), at least 1.
/// d_min(1) is read from the document as handed in
/// (the unwrapped document, charts at their embedded
/// scale): A_R is the region's total embedded UV
/// area and q_min its lowest chart stretch
/// sqrt(uv_area / world_area) over charts with both
/// areas positive. A region with no such chart (or
/// no area) is allocated 1: no finite atlas count
/// lifts a zero-area chart, and the leg reads it as
/// it lies.
pub fn region_atlas_counts(doc: &MeshDoc, face_regions: &[usize], margin: f32, mm_per_unit: f32, target_px_per_mm: f32) -> std::collections::BTreeMap<usize, u32> {
    let chart_list = charts(doc);
    let mut area_r: std::collections::BTreeMap<usize, f32> = std::collections::BTreeMap::new();
    let mut q_min: std::collections::BTreeMap<usize, f32> = std::collections::BTreeMap::new();
    for comp in &chart_list {
        let r = chart_region_of(comp, face_regions);
        let mut area_uv = 0.0f32;
        let mut area_w = 0.0f32;
        for &fi in comp {
            area_uv += uv_area(&doc.uv, &doc.faces[fi]);
            area_w += face_area(&doc.positions, &doc.faces[fi]);
        }
        *area_r.entry(r).or_default() += area_uv;
        if area_uv > 0.0 && area_w > 0.0 {
            let q = (area_uv / area_w).sqrt();
            let e = q_min.entry(r).or_insert(f32::MAX);
            if q < *e { *e = q; }
        }
    }
    let mut out = std::collections::BTreeMap::new();
    for (&r, &a_r) in &area_r {
        let n = match q_min.get(&r) {
            Some(&q) if a_r > 0.0 && q > 0.0 => {
                let d_min = 2048.0 * (1.0 - 2.0 * margin) / a_r.sqrt() * q / mm_per_unit;
                if d_min > 0.0 {
                    ((target_px_per_mm / d_min).powi(2).ceil() as u32).clamp(1, REGION_ATLAS_MAX)
                } else { 1 }
            }
            _ => 1,
        };
        out.insert(r, n);
    }
    out
}

/// Multi-atlas per-region packing (Owner ruling
/// 2026-12-27, gate (c)): as pack_regions_impl,
/// except a region handed more than one atlas in
/// `atlas_counts` has its charts packed across that
/// many unit-square atlases. One common scale holds
/// across the whole region (the group's skyline
/// scale, and one per-axis fit — from the largest
/// layout among the region's atlases — applied to
/// every atlas of the region), so relative world
/// sizes are preserved exactly as in the one-atlas
/// form. Charts are dealt to atlases deterministically:
/// descending box area (ties to chart order), each
/// chart to the atlas carrying the least box area so
/// far (ties to the lowest atlas). A region handed
/// one atlas (or none) takes exactly the
/// pack_regions_impl path. Atlas indices run
/// consecutively across regions in region-id order,
/// as in pack_regions_impl.
/// One atlas of a multi-atlas region pack: the
/// atlas's chart boxes with their skyline placements.
type PackedBin = (Vec<ChartBox>, Vec<(f32, f32)>);

pub fn pack_regions_multi_impl(doc: &mut MeshDoc, margin: f32, face_regions: &[usize], atlas_counts: &std::collections::BTreeMap<usize, u32>) {
    let chart_list = charts(doc);
    doc.uv_atlas = vec![0; doc.positions.len()];
    let mut groups: std::collections::BTreeMap<usize, Vec<usize>> = std::collections::BTreeMap::new();
    for (ci, comp) in chart_list.iter().enumerate() {
        groups.entry(chart_region_of(comp, face_regions)).or_default().push(ci);
    }
    let mut base = 0u32;
    for (region, cis) in &groups {
        let comps: Vec<Vec<usize>> = cis.iter().map(|&ci| chart_list[ci].clone()).collect();
        if comps.is_empty() { continue; }
        let want = atlas_counts.get(region).copied().unwrap_or(1).max(1);
        let mut boxes = chart_boxes(doc, &comps);
        if want <= 1 {
            let (placements, layout_w, layout_h) = skyline_pack(&mut boxes);
            write_pack(doc, &boxes, &placements, layout_w, layout_h, margin, base);
            base += 1;
            continue;
        }
        // The group's common scale (the scale
        // skyline_pack would set for the whole group).
        let common = 1.0 / boxes.iter().map(|b| b.size[0].max(b.size[1])).fold(0.0f32, f32::max).max(1e-9);
        // Deal the boxes to atlases: descending box
        // area, each to the least-loaded atlas.
        let mut order: Vec<usize> = (0..boxes.len()).collect();
        order.sort_by(|&a, &b| {
            let (ba, bb) = (&boxes[a], &boxes[b]);
            (bb.size[0] * bb.size[1]).partial_cmp(&(ba.size[0] * ba.size[1])).unwrap()
                .then(a.cmp(&b))
        });
        let mut bins: Vec<Vec<usize>> = vec![Vec::new(); want as usize];
        let mut loads = vec![0.0f32; want as usize];
        for bi in order {
            let area = boxes[bi].size[0] * boxes[bi].size[1];
            let mut target = 0usize;
            for k in 1..loads.len() { if loads[k] < loads[target] { target = k; } }
            bins[target].push(bi);
            loads[target] += area;
        }
        // Pack each non-empty atlas at the common
        // scale; one fit (from the largest layout)
        // serves the whole region.
        let mut packed_bins: Vec<PackedBin> = Vec::new();
        let (mut max_lw, mut max_lh) = (0.0f32, 0.0f32);
        for bin in &bins {
            if bin.is_empty() { continue; }
            let mut bin_boxes: Vec<ChartBox> = bin.iter().map(|&bi| boxes[bi].clone()).collect();
            let (placements, lw, lh) = skyline_pack_scaled(&mut bin_boxes, common);
            max_lw = max_lw.max(lw);
            max_lh = max_lh.max(lh);
            packed_bins.push((bin_boxes, placements));
        }
        let fit = [(1.0 - 2.0 * margin) / max_lw.max(1e-9), (1.0 - 2.0 * margin) / max_lh.max(1e-9)];
        for (bin_boxes, placements) in &packed_bins {
            write_pack_fit(doc, bin_boxes, placements, fit, margin, base);
            base += 1;
        }
    }
}
fn faces_overlap(uv: &[[f32; 2]], a: &[u32], b: &[u32]) -> bool {
    let bbox = |f: &[u32]| {
        let mut min = [f32::MAX; 2]; let mut max = [f32::MIN; 2];
        for &v in f { let u = uv[v as usize]; min = [min[0].min(u[0]), min[1].min(u[1])]; max = [max[0].max(u[0]), max[1].max(u[1])]; }
        (min, max)
    };
    let (amin, amax) = bbox(a); let (bmin, bmax) = bbox(b);
    if amax[0] <= bmin[0] || bmax[0] <= amin[0] || amax[1] <= bmin[1] || bmax[1] <= amin[1] { return false; }
    let tri = |f: &[u32], t: usize| -> [[f32; 2]; 3] {
        let p = |i: usize| uv[f[i] as usize];
        if f.len() == 3 || t == 0 { [p(0), p(1), p(2)] } else { [p(0), p(2), p(3)] }
    };
    let ntris = |f: &[u32]| if f.len() == 3 { 1 } else { 2 };
    // SAT in f64: in f32, the two endpoints of a shared edge
    // project to slightly different values on that edge's own
    // normal axis (rounding ~1e-7), which reads as a sliver
    // overlap between every pair of adjacent faces. In f64 the
    // projections coincide to ~1e-17, and the 1e-12 separation
    // epsilon counts only positive-area intersections.
    let tri_overlap = |t1: &[[f32; 2]; 3], t2: &[[f32; 2]; 3]| -> bool {
        let a1: [[f64; 2]; 3] = t1.map(|p| [p[0] as f64, p[1] as f64]);
        let a2: [[f64; 2]; 3] = t2.map(|p| [p[0] as f64, p[1] as f64]);
        for side in 0..2 {
            let t = if side == 0 { &a1 } else { &a2 };
            for i in 0..3 {
                let e = [t[(i + 1) % 3][0] - t[i][0], t[(i + 1) % 3][1] - t[i][1]];
                let ax = [-e[1], e[0]];
                let mut l1 = f64::MAX; let mut h1 = f64::MIN;
                let mut l2 = f64::MAX; let mut h2 = f64::MIN;
                for p in &a1 { let x = p[0] * ax[0] + p[1] * ax[1]; l1 = l1.min(x); h1 = h1.max(x); }
                for p in &a2 { let x = p[0] * ax[0] + p[1] * ax[1]; l2 = l2.min(x); h2 = h2.max(x); }
                if h1 <= l2 + 1e-12 || h2 <= l1 + 1e-12 { return false; }
            }
        }
        true
    };
    for i in 0..ntris(a) { for j in 0..ntris(b) { if tri_overlap(&tri(a, i), &tri(b, j)) { return true; } } }
    false
}

fn uv_repair_impl(doc: &mut MeshDoc, defects: &[String], groups: &[Vec<u32>]) -> Result<(), String> {
    let in_group_together = |a: u32, b: u32| groups.iter().any(|g| g.contains(&a) && g.contains(&b));
    if defects.iter().any(|x| x == "out_of_range") {
        // Translate each chart into [0,1]^2; scale uniformly if
        // the chart is larger than the unit square.
        for comp in charts(doc) {
            let mut verts: Vec<u32> = comp.iter().flat_map(|&fi| doc.faces[fi].iter().copied()).collect();
            verts.sort_unstable(); verts.dedup();
            let mut min = [f32::MAX; 2]; let mut max = [f32::MIN; 2];
            for &v in &verts { let u = doc.uv[v as usize]; min = [min[0].min(u[0]), min[1].min(u[1])]; max = [max[0].max(u[0]), max[1].max(u[1])]; }
            // Only charts actually out of range are touched:
            // an in-range chart (the normal post-pack state)
            // keeps its packed position exactly.
            if min[0] >= 0.0 && min[1] >= 0.0 && max[0] <= 1.0 && max[1] <= 1.0 { continue; }
            let size = [max[0] - min[0], max[1] - min[1]];
            let s = if size[0] > 1.0 || size[1] > 1.0 { 1.0 / size[0].max(size[1]) } else { 1.0 };
            // Translate minimally: pull a negative min to 0,
            // then a still-overflowing max back to 1.
            let mut shift = [0.0f32; 2];
            for k in 0..2 {
                let lo = min[k] * s; let hi = max[k] * s;
                if lo < 0.0 { shift[k] = -lo; }
                if hi + shift[k] > 1.0 { shift[k] = 1.0 - hi; }
            }
            for &v in &verts {
                let u = doc.uv[v as usize];
                doc.uv[v as usize] = [u[0] * s + shift[0], u[1] * s + shift[1]];
            }
        }
    }
    if defects.iter().any(|x| x == "flipped") {
        // Guarded local moves, in fixed passes (at most 8)
        // over the flipped faces in index order. For each
        // flipped face, two moves are tried per vert (face
        // order): (1) reflect the vert across the line through
        // its two face-neighbours; (2) move the vert to the
        // centroid of its UV neighbours. A move is accepted
        // only if it makes this face positive and flips no
        // currently-positive face containing that vert.
        // Passes repeat because fixing one face can unblock
        // its neighbours; if a full pass fixes nothing and
        // flips remain, refuse by name on the first one.
        let nb = neighbours_calc(doc);
        // Flip-monotone relaxation first, per chart with
        // flipped faces (relax_chart_flips, 500 sweeps).
        {
            for comp in charts(doc) {
                relax_chart_flips(&doc.faces, &comp, &nb, &mut doc.uv, 500);
            }
        }
        let mut passes = 0usize;
        loop {
            passes += 1;
            let mut any_fixed = false;
            let mut first_flipped: Option<usize> = None;
            for fi in 0..doc.faces.len() {
                if uv_signed_area(&doc.uv, &doc.faces[fi].clone()) >= 0.0 { continue; }
                if first_flipped.is_none() { first_flipped = Some(fi); }
                let f = doc.faces[fi].clone();
                let mut fixed = false;
                'verts: for (pos_in_face, &v) in f.iter().enumerate() {
                    let a = doc.uv[f[(pos_in_face + f.len() - 1) % f.len()] as usize];
                    let b = doc.uv[f[(pos_in_face + 1) % f.len()] as usize];
                    let p = doc.uv[v as usize];
                    let mut cands: Vec<[f32; 2]> = Vec::new();
                    let ab = [b[0] - a[0], b[1] - a[1]];
                    let denom = ab[0] * ab[0] + ab[1] * ab[1];
                    if denom > 0.0 {
                        let tt = ((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / denom;
                        let proj = [a[0] + ab[0] * tt, a[1] + ab[1] * tt];
                        cands.push([2.0 * proj[0] - p[0], 2.0 * proj[1] - p[1]]);
                    }
                    if !nb[v as usize].is_empty() {
                        let mut c = [0.0f32; 2];
                        for &u in &nb[v as usize] { c = [c[0] + doc.uv[u as usize][0] / nb[v as usize].len() as f32, c[1] + doc.uv[u as usize][1] / nb[v as usize].len() as f32]; }
                        cands.push(c);
                    }
                    for cand in cands {
                        let old = doc.uv[v as usize];
                        doc.uv[v as usize] = cand;
                        let mut ok = uv_signed_area(&doc.uv, &doc.faces[fi].clone()) > 0.0;
                        if ok {
                            for (gi, g) in doc.faces.iter().enumerate() {
                                if gi != fi && g.contains(&v) && uv_signed_area(&doc.uv, g) < 0.0 {
                                    doc.uv[v as usize] = old;
                                    let was = uv_signed_area(&doc.uv, g);
                                    doc.uv[v as usize] = cand;
                                    if was >= 0.0 { ok = false; break; }
                                }
                            }
                        }
                        if ok { fixed = true; break 'verts; }
                        doc.uv[v as usize] = old;
                    }
                }
                if !fixed {
                    // Patch re-placement: the flipped face's
                    // two-ring neighbourhood forms a patch;
                    // verts also used outside the
                    // patch are pinned, the rest are relaxed by
                    // 200 fixed centroid sweeps (index order).
                    // Accepted only if every patch face ends
                    // positive and no outside face containing a
                    // moved vert flips.
                    // Two-ring patch: faces sharing a vert
                    // with the flipped face, expanded once
                    // more through their own verts. A fold's
                    // hinge can sit a full ring away from the
                    // flipped face itself; the one-ring patch
                    // pins the hinge shut.
                    let fverts: std::collections::BTreeSet<u32> = f.iter().copied().collect();
                    let ring1: Vec<usize> = (0..doc.faces.len())
                        .filter(|&gi| doc.faces[gi].iter().any(|v| fverts.contains(v)))
                        .collect();
                    let rverts: std::collections::BTreeSet<u32> = ring1.iter().flat_map(|&gi| doc.faces[gi].iter().copied()).collect();
                    let patch: Vec<usize> = (0..doc.faces.len())
                        .filter(|&gi| doc.faces[gi].iter().any(|v| rverts.contains(v)))
                        .collect();
                    let in_patch: std::collections::BTreeSet<usize> = patch.iter().copied().collect();
                    let mut patch_verts: Vec<u32> = patch.iter().flat_map(|&gi| doc.faces[gi].iter().copied()).collect();
                    patch_verts.sort_unstable(); patch_verts.dedup();
                    let mut pinned: std::collections::BTreeSet<u32> = std::collections::BTreeSet::new();
                    for (gi, g) in doc.faces.iter().enumerate() {
                        if in_patch.contains(&gi) { continue; }
                        for &v in g { if patch_verts.contains(&v) { pinned.insert(v); } }
                    }
                    let interior: Vec<u32> = patch_verts.iter().copied().filter(|v| !pinned.contains(v)).collect();
                    if !interior.is_empty() {
                        let saved: Vec<[f32; 2]> = doc.uv.clone();
                        for _ in 0..200 {
                            for &v in &interior {
                                if nb[v as usize].is_empty() { continue; }
                                let mut c = [0.0f32; 2];
                                for &u in &nb[v as usize] { c = [c[0] + doc.uv[u as usize][0] / nb[v as usize].len() as f32, c[1] + doc.uv[u as usize][1] / nb[v as usize].len() as f32]; }
                                doc.uv[v as usize] = c;
                            }
                        }
                        let mut ok = patch.iter().all(|&gi| uv_signed_area(&doc.uv, &doc.faces[gi]) > 0.0);
                        if ok {
                            for (gi, g) in doc.faces.iter().enumerate() {
                                if in_patch.contains(&gi) { continue; }
                                if g.iter().any(|v| interior.contains(v)) && uv_signed_area(&doc.uv, g) < 0.0 && uv_signed_area(&saved, g) >= 0.0 { ok = false; break; }
                            }
                        }
                        if ok { fixed = true; } else { doc.uv = saved; }
                    }
                }
                if !fixed {
                    // Patch LSCM re-solve: the same two-ring patch,
                    // boundary verts pinned at their current
                    // UVs, interior re-solved conformally.
                    // A tangled fan whose boundary polygon is
                    // simple untangles under the solve even
                    // when every single-vert move is blocked.
                    // Two-ring patch: faces sharing a vert
                    // with the flipped face, expanded once
                    // more through their own verts. A fold's
                    // hinge can sit a full ring away from the
                    // flipped face itself; the one-ring patch
                    // pins the hinge shut.
                    let fverts: std::collections::BTreeSet<u32> = f.iter().copied().collect();
                    let ring1: Vec<usize> = (0..doc.faces.len())
                        .filter(|&gi| doc.faces[gi].iter().any(|v| fverts.contains(v)))
                        .collect();
                    let rverts: std::collections::BTreeSet<u32> = ring1.iter().flat_map(|&gi| doc.faces[gi].iter().copied()).collect();
                    let patch: Vec<usize> = (0..doc.faces.len())
                        .filter(|&gi| doc.faces[gi].iter().any(|v| rverts.contains(v)))
                        .collect();
                    let in_patch: std::collections::BTreeSet<usize> = patch.iter().copied().collect();
                    let mut patch_verts: Vec<u32> = patch.iter().flat_map(|&gi| doc.faces[gi].iter().copied()).collect();
                    patch_verts.sort_unstable(); patch_verts.dedup();
                    // Pins are the verts on the patch's
                    // boundary edges (edges with exactly one
                    // patch face) — the topological boundary.
                    // (Pinning every vert that merely touches
                    // an outside face also pins verts inside
                    // a fold, which defeats the re-solve.)
                    let mut pins: std::collections::BTreeMap<u32, [f32; 2]> = std::collections::BTreeMap::new();
                    {
                        let mut ec: std::collections::BTreeMap<(u32, u32), usize> = std::collections::BTreeMap::new();
                        for &gi in &patch {
                            let f = &doc.faces[gi];
                            for k in 0..f.len() {
                                let (a, b) = (f[k], f[(k + 1) % f.len()]);
                                *ec.entry(if a < b { (a, b) } else { (b, a) }).or_default() += 1;
                            }
                        }
                        for ((a, b), c) in &ec {
                            if *c == 1 {
                                pins.insert(*a, doc.uv[*a as usize]);
                                pins.insert(*b, doc.uv[*b as usize]);
                            }
                        }
                    }
                    let _ = in_patch;
                    let moved: Vec<u32> = patch_verts.iter().copied().filter(|v| !pins.contains_key(v)).collect();
                    if !moved.is_empty() && pins.len() >= 2 {
                        if let Some(cand) = lscm_solve(doc, &patch, &pins, &doc.uv) {
                            let mut ok = patch.iter().all(|&gi| uv_signed_area(&cand, &doc.faces[gi]) > 0.0);
                            if ok {
                                for (gi, g) in doc.faces.iter().enumerate() {
                                    if in_patch.contains(&gi) { continue; }
                                    if g.iter().any(|v| moved.contains(v)) && uv_signed_area(&cand, g) < 0.0 && uv_signed_area(&doc.uv, g) >= 0.0 { ok = false; break; }
                                }
                            }
                            if ok { doc.uv = cand; fixed = true; }
                        }
                    }
                }
                if fixed { any_fixed = true; }
            }
            match first_flipped {
                None => break,
                Some(fi) => {
                    if !any_fixed || passes >= 8 {
                        return Err(format!("UvRepairFlippedUnfixable: face {fi} remains flipped after guarded repair passes"));
                    }
                }
            }
        }
    }
    if defects.iter().any(|x| x == "overlap") {
        // Move each later overlapping face's exclusive verts to
        // the first free grid slot (scan order u then v, step
        // = the face's bbox size), in face-index order.
        // Overlap is read atlas-aware (the multi-atlas form,
        // Owner ruling 2026-12-27, as in the uv_metrics
        // census): faces in different atlases share the unit
        // square legitimately and never count as overlapping,
        // and a relocated face is only checked inside its own
        // atlas. A face's atlas is its first vertex's atlas
        // index — the census's reading.
        let atlas_of = |doc: &MeshDoc, f: &[u32]| -> u32 {
            f.first().map(|&v| doc.uv_atlas.get(v as usize).copied().unwrap_or(0)).unwrap_or(0)
        };
        for fi in 0..doc.faces.len() {
            let f = doc.faces[fi].clone();
            let overlaps = (0..fi).any(|gj| {
                atlas_of(doc, &doc.faces[gj]) == atlas_of(doc, &f)
                    && !in_group_together(fi as u32, gj as u32) && faces_overlap(&doc.uv, &doc.faces[gj].clone(), &f)
            });
            if !overlaps { continue; }
            let mut counts: BTreeMap<u32, usize> = BTreeMap::new();
            for (gi, g) in doc.faces.iter().enumerate() { if gi != fi { for &v in g { *counts.entry(v).or_default() += 1; } } }
            let exclusive: Vec<u32> = f.iter().copied().filter(|v| counts.get(v).copied().unwrap_or(0) == 0).collect();
            if exclusive.len() != f.len() {
                return Err(format!("UvRepairOverlapSharedVerts: face {fi} overlaps but its verts are shared"));
            }
            let mut min = [f32::MAX; 2]; let mut max = [f32::MIN; 2];
            for &v in &f { let u = doc.uv[v as usize]; min = [min[0].min(u[0]), min[1].min(u[1])]; max = [max[0].max(u[0]), max[1].max(u[1])]; }
            let size = [ (max[0] - min[0]).max(0.01), (max[1] - min[1]).max(0.01) ];
            let orig: Vec<[f32; 2]> = f.iter().map(|&v| doc.uv[v as usize]).collect();
            let mut placed_ok = false;
            'scan: for gy in 0..20 {
                for gx in 0..20 {
                    let off = [gx as f32 * size[0] - min[0], gy as f32 * size[1] - min[1]];
                    for (i, &v) in f.iter().enumerate() { doc.uv[v as usize] = [orig[i][0] + off[0], orig[i][1] + off[1]]; }
                    let bad = (0..doc.faces.len()).any(|gj| gj != fi
                        && atlas_of(doc, &doc.faces[gj]) == atlas_of(doc, &doc.faces[fi])
                        && !in_group_together(fi as u32, gj as u32)
                        && faces_overlap(&doc.uv, &doc.faces[gj].clone(), &doc.faces[fi].clone()));
                    if !bad { placed_ok = true; break 'scan; }
                }
            }
            if !placed_ok {
                for (i, &v) in f.iter().enumerate() { doc.uv[v as usize] = orig[i]; }
                return Err(format!("UvRepairOverlapNoFreeSlot: face {fi}"));
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- seam feedback

/// Gate (c) distortion bars (SPEC SS8(c)), applied per
/// chart by the feedback census: a chart whose embedding
/// breaks a bar is defective even when nothing in it
/// folds — its faces carry the gate's failing distortion
/// legs. The bars are the gate's own, read here, never
/// re-derived.
pub const CHART_DISTORTION_MEAN_BAR: f32 = 0.25;
pub const CHART_DISTORTION_P95_BAR: f32 = 1.0;

/// Per-chart defect census under the document's current
/// UVs: flipped faces (signed area < 0), zero-area faces
/// (signed area == 0 with positive world area — an
/// embedding failure the flip test cannot see; counted
/// and reported, but not a split trigger: the gate's
/// legs do not count them, and splitting around them
/// was measured to cascade without moving any leg),
/// intra-chart overlapping face pairs (the SAT test,
/// candidate pairs from a 32x32 uniform grid over the
/// chart bbox — the unwrap candidates' own census
/// shape; inter-chart pairs are the packer's business,
/// packed charts occupy disjoint boxes), and distortion:
/// the chart's density-normalised |log2 area ratio|
/// mean / p95 (the uv_metrics per-chart construction)
/// with the faces beyond the p95 bar named as distorted.
pub struct ChartDefects {
    pub flipped: Vec<usize>,
    pub zero_area: Vec<usize>,
    pub overlap_pairs: Vec<(usize, usize)>,
    pub distorted: Vec<usize>,
    pub mean_abs_log2: f32,
    pub p95_abs_log2: f32,
}

impl ChartDefects {
    /// Split triggers: folds, overlaps, gate-bar
    /// distortion.
    pub fn is_empty(&self) -> bool {
        self.flipped.is_empty() && self.overlap_pairs.is_empty()
            && self.mean_abs_log2 <= CHART_DISTORTION_MEAN_BAR
            && self.p95_abs_log2 <= CHART_DISTORTION_P95_BAR
    }
    pub fn has_distortion_defects(&self) -> bool {
        self.mean_abs_log2 > CHART_DISTORTION_MEAN_BAR || self.p95_abs_log2 > CHART_DISTORTION_P95_BAR
    }
    /// Faces the split placement works on: folded,
    /// overlapped and distorted faces.
    pub fn faces(&self) -> BTreeSet<usize> {
        let mut out: BTreeSet<usize> = BTreeSet::new();
        for &fi in self.flipped.iter().chain(self.distorted.iter()) { out.insert(fi); }
        for &(i, j) in &self.overlap_pairs { out.insert(i); out.insert(j); }
        out
    }
}

pub fn chart_defects(doc: &MeshDoc, comp: &[usize]) -> ChartDefects {
    let mut flipped = Vec::new();
    let mut zero_area = Vec::new();
    for &fi in comp {
        let a = uv_signed_area(&doc.uv, &doc.faces[fi]);
        if a < 0.0 { flipped.push(fi); } else if a == 0.0 && face_area(&doc.positions, &doc.faces[fi]) > 0.0 { zero_area.push(fi); }
    }
    // Distortion, density-normalised per chart exactly as
    // uv_metrics computes it.
    let (mut su, mut sw) = (0.0f32, 0.0f32);
    for &fi in comp {
        su += uv_area(&doc.uv, &doc.faces[fi]);
        sw += face_area(&doc.positions, &doc.faces[fi]);
    }
    let k = if sw > 0.0 { su / sw } else { 0.0 };
    let mut ratios: Vec<(usize, f32)> = Vec::new();
    if k > 0.0 {
        for &fi in comp {
            let w = face_area(&doc.positions, &doc.faces[fi]);
            if w > 0.0 {
                let r = (uv_area(&doc.uv, &doc.faces[fi]) / (w * k)).log2().abs();
                ratios.push((fi, r));
            }
        }
    }
    let mut sorted: Vec<f32> = ratios.iter().map(|&(_, r)| r).collect();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let mean = if sorted.is_empty() { 0.0 } else { sorted.iter().sum::<f32>() / sorted.len() as f32 };
    let p95 = if sorted.is_empty() { 0.0 } else { sorted[((sorted.len() as f32 * 0.95).ceil() as usize).saturating_sub(1).min(sorted.len() - 1)] };
    let mut distorted: Vec<usize> = ratios.iter().filter(|&&(_, r)| r > CHART_DISTORTION_P95_BAR).map(|&(fi, _)| fi).collect();
    if distorted.is_empty() && mean > CHART_DISTORTION_MEAN_BAR {
        // Defective by the mean alone: place the split on
        // the chart's single worst face.
        if let Some(&(fi, _)) = ratios.iter().max_by(|a, b| a.1.partial_cmp(&b.1).unwrap()) { distorted.push(fi); }
    }
    // Candidate pairs from a uniform grid over the chart
    // bbox (same construction as the unwrap acceptance
    // census), exact-tested with faces_overlap.
    let mut min = [f32::MAX; 2]; let mut max = [f32::MIN; 2];
    for &fi in comp { for &v in &doc.faces[fi] { let p = doc.uv[v as usize]; min = [min[0].min(p[0]), min[1].min(p[1])]; max = [max[0].max(p[0]), max[1].max(p[1])]; } }
    let cell = [((max[0] - min[0]) / 32.0).max(1e-12), ((max[1] - min[1]) / 32.0).max(1e-12)];
    let mut grid: std::collections::BTreeMap<(i32, i32), Vec<usize>> = std::collections::BTreeMap::new();
    for (pos, &fi) in comp.iter().enumerate() {
        let f = &doc.faces[fi];
        let mut fmin = [f32::MAX; 2]; let mut fmax = [f32::MIN; 2];
        for &v in f { let p = doc.uv[v as usize]; fmin = [fmin[0].min(p[0]), fmin[1].min(p[1])]; fmax = [fmax[0].max(p[0]), fmax[1].max(p[1])]; }
        let (x0, x1) = (((fmin[0] - min[0]) / cell[0]).floor() as i32, ((fmax[0] - min[0]) / cell[0]).floor() as i32);
        let (y0, y1) = (((fmin[1] - min[1]) / cell[1]).floor() as i32, ((fmax[1] - min[1]) / cell[1]).floor() as i32);
        for x in x0..=x1 { for y in y0..=y1 { grid.entry((x, y)).or_default().push(pos); } }
    }
    let mut pairs: BTreeSet<(usize, usize)> = BTreeSet::new();
    for cell_faces in grid.values() {
        for (ai, &i) in cell_faces.iter().enumerate() {
            for &j in &cell_faces[ai + 1..] { pairs.insert(if i < j { (i, j) } else { (j, i) }); }
        }
    }
    let overlap_pairs = pairs.iter()
        .filter(|&&(i, j)| faces_overlap(&doc.uv, &doc.faces[comp[i]], &doc.faces[comp[j]]))
        .map(|&(i, j)| (comp[i], comp[j]))
        .collect();
    ChartDefects { flipped, zero_area, overlap_pairs, distorted, mean_abs_log2: mean, p95_abs_log2: p95 }
}

/// Vertex adjacency of one chart (undirected, sorted).
fn chart_vert_adj(doc: &MeshDoc, comp: &[usize]) -> std::collections::BTreeMap<u32, Vec<u32>> {
    let mut adj: std::collections::BTreeMap<u32, Vec<u32>> = std::collections::BTreeMap::new();
    for &fi in comp {
        let f = &doc.faces[fi];
        for k in 0..f.len() {
            let (a, b) = (f[k], f[(k + 1) % f.len()]);
            adj.entry(a).or_default().push(b);
            adj.entry(b).or_default().push(a);
        }
    }
    for ns in adj.values_mut() { ns.sort_unstable(); ns.dedup(); }
    adj
}

/// BFS distances + parents over a vertex adjacency.
fn vert_bfs(adj: &std::collections::BTreeMap<u32, Vec<u32>>, src: u32) -> (std::collections::BTreeMap<u32, u32>, std::collections::BTreeMap<u32, u32>) {
    let mut dist: std::collections::BTreeMap<u32, u32> = std::collections::BTreeMap::from([(src, 0)]);
    let mut par: std::collections::BTreeMap<u32, u32> = std::collections::BTreeMap::new();
    let mut q = VecDeque::from([src]);
    while let Some(v) = q.pop_front() {
        for &u in &adj[&v] {
            if dist.contains_key(&u) { continue; }
            dist.insert(u, dist[&v] + 1);
            par.insert(u, v);
            q.push_back(u);
        }
    }
    (dist, par)
}

/// The seam edges that split one defective chart at its
/// defect. The chart's BFS diameter endpoints A..B give
/// a layering (distance from A). The defective faces
/// span layers [lmin, lmax]; the cut is the pair of
/// layer frontiers bracketing that span, so the defect
/// band is cut out as its own chart and the rest of the
/// chart keeps its extent (a whole-chart bisection was
/// measured to cost more pack occupancy per cured leg:
/// every split re-prices the pack through the charts'
/// bounding boxes, and two half-charts' boxes outgrow
/// the parent's by more than a band's does). When the
/// span covers the whole layering, the cut falls back
/// to the single frontier at the span's median layer;
/// when no frontier separates faces, to the diameter
/// path itself. Deterministic: BFS in sorted-adjacency
/// order, ties by lowest vertex index.
fn chart_split_seams(doc: &MeshDoc, comp: &[usize], defects: &ChartDefects) -> Vec<[u32; 2]> {
    let adj = chart_vert_adj(doc, comp);
    if adj.len() < 2 { return Vec::new(); }
    let start = *adj.keys().next().unwrap();
    let (d0, _) = vert_bfs(&adj, start);
    let far = |d: &std::collections::BTreeMap<u32, u32>| -> u32 {
        let mut best = start; let mut bd = 0u32;
        for (&v, &dv) in d { if dv > bd { bd = dv; best = v; } }
        best
    };
    let a = far(&d0);
    let (da, par) = vert_bfs(&adj, a);
    let b = far(&da);
    if a == b { return Vec::new(); }
    let dmax = da[&b];
    // Layer span of the defective faces' verts.
    let dfaces = defects.faces();
    let (mut lmin, mut lmax) = (u32::MAX, 0u32);
    for &fi in &dfaces {
        for &v in &doc.faces[fi] {
            if let Some(&dv) = da.get(&v) { lmin = lmin.min(dv); lmax = lmax.max(dv); }
        }
    }
    if lmin == u32::MAX { return Vec::new(); }
    // Frontier at level t: chart edges whose endpoints
    // straddle t (one side <= t, the other > t).
    let frontier = |t: u32| -> Vec<[u32; 2]> {
        let mut out: Vec<[u32; 2]> = Vec::new();
        for &fi in comp {
            let f = &doc.faces[fi];
            for k in 0..f.len() {
                let (x, y) = (f[k], f[(k + 1) % f.len()]);
                if (da[&x] <= t) != (da[&y] <= t) { out.push(seam_key(x, y)); }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    };
    // Faces on each side of a level (by first vert).
    let side_faces = |t: u32| -> (usize, usize) {
        let (mut lo, mut hi) = (0usize, 0usize);
        for &fi in comp {
            if da[&doc.faces[fi][0]] <= t { lo += 1; } else { hi += 1; }
        }
        (lo, hi)
    };
    let mut cut: Vec<[u32; 2]> = Vec::new();
    if lmin > 0 {
        let (lo, hi) = side_faces(lmin - 1);
        if lo > 0 && hi > 0 { cut.extend(frontier(lmin - 1)); }
    }
    if lmax < dmax {
        let (lo, hi) = side_faces(lmax);
        if lo > 0 && hi > 0 { cut.extend(frontier(lmax)); }
    }
    if cut.is_empty() {
        // The defect spans the whole layering (or the
        // band frontiers separate nothing): one frontier
        // at the span's median layer.
        let m = (lmin + lmax) / 2;
        if m < dmax {
            let (lo, hi) = side_faces(m);
            if lo > 0 && hi > 0 { cut = frontier(m); }
        }
    }
    if cut.is_empty() {
        // Diameter path fallback.
        let mut path = vec![b];
        let mut cur = b;
        while cur != a {
            match par.get(&cur) { Some(&p) => { path.push(p); cur = p; } None => return Vec::new() }
        }
        let mut edges: Vec<[u32; 2]> = path.windows(2).map(|w| seam_key(w[0], w[1])).collect();
        edges.sort_unstable();
        edges.dedup();
        return edges;
    }
    cut.sort_unstable();
    cut.dedup();
    cut
}

/// Outcome of a seam-feedback unwrap run: how the loop
/// terminated and the defect census of the final unwrap.
#[derive(Debug, Clone, PartialEq)]
pub struct SeamFeedbackReport {
    /// Unwrap passes run (split rounds + 1).
    pub rounds: usize,
    /// Charts split over the whole run.
    pub splits: usize,
    pub charts_before: usize,
    pub charts_after: usize,
    /// Charts still defective after the final unwrap
    /// (split triggers only: folds, overlaps, distortion
    /// bars).
    pub defective_charts: usize,
    /// Charts breaking a distortion bar after the final
    /// unwrap (a subset of defective_charts).
    pub distorted_charts: usize,
    pub flipped: usize,
    pub zero_area: usize,
    pub overlaps: usize,
    /// The final round's packed gate legs (uv_metrics on
    /// a packed clone): all four defect legs inside
    /// their bars.
    pub legs_pass: bool,
    /// The final round's packed occupancy. In the
    /// per-region form this is the mean of
    /// `occupancy_by_region`; in the single-atlas form
    /// the plain packed sum — the form each round was
    /// packed in decides, as stated on
    /// seam_feedback_unwrap_regions.
    pub occupancy: f32,
    /// Per-region packed occupancy of the final round
    /// (region id, mean occupied fraction across that
    /// region's atlases), region-id order. A single
    /// region-0 entry in the single-atlas form.
    pub occupancy_by_region: Vec<(usize, f32)>,
    /// The round whose document the loop returned
    /// (1-based unwrap count). Equals rounds unless the
    /// bound ran out with the legs still failing, in
    /// which case the loop returns its best measured
    /// state instead (see seam_feedback_unwrap).
    pub returned_round: usize,
    /// Per-round census after each unwrap.
    pub rounds_detail: Vec<SeamFeedbackRound>,
}

/// One round of the feedback loop, as measured after
/// that round's unwrap: the chart census of the
/// unwrapped document, and the packed gate readings
/// (post-repair, the gate apparatus's convention).
#[derive(Debug, Clone, PartialEq)]
pub struct SeamFeedbackRound {
    pub charts: usize,
    pub flipped: usize,
    pub zero_area: usize,
    pub overlaps: usize,
    pub distorted_charts: usize,
    pub occupancy: f32,
    pub mean_abs_log2: f32,
    pub p95_abs_log2: f32,
}

/// Default bound on split rounds.
pub const SEAM_FEEDBACK_MAX_ROUNDS: usize = 8;
/// Guard: never split past this many charts.
pub const SEAM_FEEDBACK_MAX_CHARTS: usize = 16384;
/// Guard: charts split per round, worst first — a round
/// of splits re-prices the whole pack, so the loop takes
/// the worst offenders in bounded batches and re-reads
/// the census between batches.
pub const SEAM_FEEDBACK_MAX_SPLITS_PER_ROUND: usize = 24;

/// Unwrap with seam feedback (gap item 9 follow-on, the
/// Owner-ruled cure of 2026-12-26): unwrap; census each
/// chart for flipped / overlapping faces and for
/// gate-bar distortion; read the packed gate legs on a
/// packed clone; while any defect leg fails and the
/// round bound allows, split the worst defective charts
/// along new seams bracketing their defects
/// (chart_split_seams) and re-unwrap. The loop stops at
/// the first round whose packed legs all pass — the
/// gate's legs are global, and curing every chart past
/// the point where they pass was measured to keep
/// costing pack occupancy. The document's marked seams
/// are consumed by the first unwrap as usual; feedback
/// seams are marked on the split document between
/// rounds. The legs are read on a packed clone after
/// the pipeline's own repair step, the gate apparatus's
/// reading convention. If the bound runs out with the legs still
/// failing, the loop returns the best state it measured
/// rather than the last one: among rounds whose packed
/// census was fold-free (no flipped faces, no overlaps),
/// the highest-occupancy round's document, with
/// returned_round naming it; if no round was fold-free,
/// the final round. The ranking is stated here and is
/// part of the mechanism, not a per-fixture choice.
/// Deterministic: fixed round bound, index-order
/// censuses, worst-first batch order with index ties, no
/// convergence tests. Charts of one face cannot be split
/// (a single triangle's fold is its own winding) and a
/// chart whose split yields no seam stays defective —
/// both are reported in the returned census, never
/// silently dropped.
pub fn seam_feedback_unwrap(doc: &mut MeshDoc, iterations: usize, max_rounds: usize, margin: f32) -> SeamFeedbackReport {
    seam_feedback_unwrap_regions(doc, iterations, max_rounds, margin, None)
}

/// seam_feedback_unwrap with per-region packing (Owner
/// ruling 2026-12-26): when `face_regions` is given (one
/// region id per face — face count and identity are
/// invariant under seam splits, so the assignment stays
/// valid across rounds), each round's packed legs are
/// read on a per-region pack (charts homed to their
/// majority region's own atlas, splits re-pack per
/// region) and the occupancy the loop ranks fold-free
/// rounds by is the mean of the per-region occupancies,
/// stated on the report beside the per-region figures.
/// Without it, the loop is exactly the single-atlas
/// form above.
pub fn seam_feedback_unwrap_regions(doc: &mut MeshDoc, iterations: usize, max_rounds: usize, margin: f32, face_regions: Option<&[usize]>) -> SeamFeedbackReport {
    seam_feedback_unwrap_regions_impl(doc, iterations, max_rounds, margin, face_regions, None)
}

/// seam_feedback_unwrap_regions with multi-atlas
/// packing (Owner ruling 2026-12-27): when
/// `face_regions` is given, each round's packed legs
/// are read on a multi-atlas per-region pack — every
/// round re-derives the region atlas counts from the
/// current document under the allocation rule
/// (region_atlas_counts) at the handed millimetre
/// scale and density target, so the allocation
/// follows the document as splits change it. The
/// occupancy the loop ranks fold-free rounds by is
/// the mean per-atlas fill (uv_metrics restates
/// occupancy per region atlas under the same rule).
pub fn seam_feedback_unwrap_regions_multi(doc: &mut MeshDoc, iterations: usize, max_rounds: usize, margin: f32, face_regions: Option<&[usize]>, mm_per_unit: f32, target_px_per_mm: f32) -> SeamFeedbackReport {
    seam_feedback_unwrap_regions_impl(doc, iterations, max_rounds, margin, face_regions, Some((mm_per_unit, target_px_per_mm)))
}

fn seam_feedback_unwrap_regions_impl(doc: &mut MeshDoc, iterations: usize, max_rounds: usize, margin: f32, face_regions: Option<&[usize]>, atlas_target: Option<(f32, f32)>) -> SeamFeedbackReport {
    let mut splits = 0usize;
    let mut charts_before = 0usize;
    let mut split_rounds = 0usize;
    let mut rounds_detail: Vec<SeamFeedbackRound> = Vec::new();
    let mut best_fold_free: Option<(f32, MeshDoc, SeamFeedbackReport)> = None;
    loop {
        unwrap_impl(doc, iterations);
        let chart_list = charts(doc);
        if split_rounds == 0 { charts_before = chart_list.len(); }
        let mut report = SeamFeedbackReport {
            rounds: split_rounds + 1,
            splits,
            charts_before,
            charts_after: chart_list.len(),
            defective_charts: 0,
            distorted_charts: 0,
            flipped: 0,
            zero_area: 0,
            overlaps: 0,
            legs_pass: false,
            occupancy: 0.0,
            occupancy_by_region: Vec::new(),
            returned_round: split_rounds + 1,
            rounds_detail: Vec::new(),
        };
        let mut defective: Vec<(&Vec<usize>, ChartDefects)> = Vec::new();
        for comp in &chart_list {
            let d = chart_defects(doc, comp);
            report.zero_area += d.zero_area.len();
            if !d.is_empty() {
                report.defective_charts += 1;
                if d.has_distortion_defects() { report.distorted_charts += 1; }
                report.flipped += d.flipped.len();
                report.overlaps += d.overlap_pairs.len();
                defective.push((comp, d));
            }
        }
        // Packed gate legs on a clone, read the way the
        // gate apparatus reads them: pack, then the
        // pipeline's own repair (flipped + out_of_range —
        // the pack step itself can mirror a chart into a
        // flip, measured on the proxy: 2 flipped faces
        // and 2 overlaps exist only after packing, and
        // repair is what clears them), then the metrics.
        // A repair refusal (the pre-cure reference's
        // UvRepairFlippedUnfixable is the standing
        // example) reads as legs failing. Pack and repair
        // are deterministic, so these are the caller's
        // legs.
        let mut packed = doc.clone();
        let packed_chart_regions: Option<Vec<usize>> = face_regions.map(|fr| {
            chart_list.iter().map(|comp| chart_region_of(comp, fr)).collect()
        });
        match (face_regions, atlas_target) {
            (Some(fr), Some((mm, target))) => {
                let counts = region_atlas_counts(&packed, fr, margin, mm, target);
                pack_regions_multi_impl(&mut packed, margin, fr, &counts);
            }
            (Some(fr), None) => pack_regions_impl(&mut packed, margin, fr),
            (None, _) => pack_impl(&mut packed, margin),
        }
        let repair_ok = uv_repair_impl(
            &mut packed,
            &["flipped".to_string(), "out_of_range".to_string()],
            &[],
        )
        .is_ok();
        let pm = uv_metrics(&packed, 1000.0, margin, &[], packed_chart_regions.as_deref());
        report.occupancy_by_region = pm.occupancy_by_region.clone();
        report.occupancy = if face_regions.is_some() && !pm.occupancy_by_region.is_empty() {
            pm.occupancy_by_region.iter().map(|&(_, a)| a).sum::<f32>() / pm.occupancy_by_region.len() as f32
        } else {
            pm.occupancy
        };
        report.legs_pass = repair_ok && pm.flipped == 0 && pm.overlaps_outside_groups == 0
            && pm.mean_abs_log2 <= CHART_DISTORTION_MEAN_BAR
            && pm.p95_abs_log2 <= CHART_DISTORTION_P95_BAR;
        rounds_detail.push(SeamFeedbackRound {
            charts: report.charts_after,
            flipped: report.flipped,
            zero_area: report.zero_area,
            overlaps: report.overlaps,
            distorted_charts: report.distorted_charts,
            occupancy: report.occupancy,
            mean_abs_log2: pm.mean_abs_log2,
            p95_abs_log2: pm.p95_abs_log2,
        });
        report.rounds_detail = rounds_detail.clone();
        if repair_ok && pm.flipped == 0 && pm.overlaps_outside_groups == 0 {
            let better = match &best_fold_free {
                None => true,
                Some((occ, _, _)) => report.occupancy > *occ,
            };
            if better { best_fold_free = Some((report.occupancy, doc.clone(), report.clone())); }
        }
        if report.legs_pass || defective.is_empty() { return report; }
        if split_rounds >= max_rounds || chart_list.len() >= SEAM_FEEDBACK_MAX_CHARTS {
            // Bound out with the legs still failing:
            // return the best fold-free state measured,
            // if one exists.
            if let Some((_, best_doc, mut best_report)) = best_fold_free
                && best_report.returned_round != report.rounds {
                    best_report.rounds = report.rounds;
                    best_report.rounds_detail = rounds_detail.clone();
                    *doc = best_doc;
                    return best_report;
                }
            return report;
        }
        // Worst first: fold/overlap defect count, then
        // p95 distortion, then chart index.
        let mut order: Vec<usize> = (0..defective.len()).collect();
        order.sort_by(|&x, &y| {
            let (cx, cy) = (&defective[x].1, &defective[y].1);
            let fx = cx.flipped.len() + cx.overlap_pairs.len();
            let fy = cy.flipped.len() + cy.overlap_pairs.len();
            fy.cmp(&fx)
                .then(cy.p95_abs_log2.partial_cmp(&cx.p95_abs_log2).unwrap())
                .then(defective[x].0[0].cmp(&defective[y].0[0]))
        });
        let mut new_seams: Vec<[u32; 2]> = Vec::new();
        let mut split_now = 0usize;
        for &di in order.iter().take(SEAM_FEEDBACK_MAX_SPLITS_PER_ROUND) {
            let (comp, d) = &defective[di];
            if comp.len() < 2 { continue; }
            let edges = chart_split_seams(doc, comp, d);
            if !edges.is_empty() { new_seams.extend(edges); split_now += 1; }
        }
        if split_now == 0 { return report; }
        new_seams.sort_unstable();
        new_seams.dedup();
        doc.seams = new_seams;
        splits += split_now;
        split_rounds += 1;
    }
}

// ---------------------------------------------------------------- metrics

/// UV gate metrics (SPEC SS8(c)) for one document. `mm_per_unit`
/// is the fixture's recorded world scale. Two densities are
/// computed per chart. `density_px_per_mm` is the coded
/// own-atlas figure, retained for continuity of record: each
/// chart measured against a private 2048^2 atlas (chart
/// normalised by its largest bbox dimension, fit into the
/// atlas with the recorded margin) — approximately
/// 2007 / (chart long axis in mm), so it prices chart size,
/// not texel density, and it moves when only the packing
/// changes (gap item 9, ledger). `density_region_px_per_mm`
/// is the gate leg since the Owner ruling of 2026-12-26:
/// the per-region measure the SPEC budgets were derived
/// from. ZZZ Class A paints one 2048^2 atlas per region
/// (face/hair/body/skin — the SPEC SS8(c) derivation: a
/// face region on its own 2048^2 atlas measures ~11 px/mm).
/// A chart's region density is its texel density if its
/// region's charts were re-homed to their own 2048^2 atlas
/// at the recorded margin, relative sizes preserved: with
/// A_R the region's total embedded UV area and q_i the
/// chart's linear area stretch sqrt(uv_area / world_area),
/// d_i = 2048*(1-2*margin)/sqrt(A_R) * q_i / mm_per_unit.
/// Multi-atlas extension (Owner ruling 2026-12-27): the
/// density is read against the region's TOTAL allocated
/// texels — with K_R the atlases the measured document
/// allocates region R (its uv_atlas key), the formula
/// gains a sqrt(K_R) factor: d_i = 2048*sqrt(K_R)*
/// (1-2*margin)/sqrt(A_R) * q_i / mm_per_unit. A document
/// allocating one atlas per region (every document
/// before the ruling) reads exactly the one-atlas
/// figure. It depends only on areas, region membership
/// and the document's own atlas allocation, so it stays
/// invariant under re-placement, re-ordering, rotation
/// and common rescaling of the pack. `chart_regions`, when
/// given, assigns each chart (in `charts` order) a region
/// id; without it all charts form one region. The
/// combined-pack legs (occupancy, overlaps) are measured
/// on the document as packed; overlaps are counted only
/// between faces in the same atlas (a per-region pack
/// homes different regions to the same unit square
/// legitimately), and `occupancy_by_region` restates
/// occupancy per region atlas (the region's packed area
/// over its atlas count).
#[derive(Debug, Clone, PartialEq)]
pub struct ChartMetric {
    pub chart: usize,
    pub faces: usize,
    pub area_world: f32,
    pub area_uv: f32,
    pub density_px_per_mm: f32,
    pub density_region_px_per_mm: f32,
    pub mean_abs_log2: f32,
    pub p95_abs_log2: f32,
}
#[derive(Debug, Clone, PartialEq)]
pub struct UvMetrics {
    pub charts: Vec<ChartMetric>,
    pub flipped: usize,
    pub overlaps_outside_groups: usize,
    pub occupancy: f32,
    /// Occupied fraction of each region's own atlas
    /// (region id, fraction), region-id order, summed
    /// from the per-chart embedded areas under the
    /// caller's chart regions. One entry (region 0)
    /// when no regions are given. Under the single-
    /// atlas pack this is the combined reading split by
    /// region membership; under the per-region pack it
    /// is what each atlas actually carries; under a
    /// multi-atlas pack it is the mean fill across the
    /// region's atlases (the region's packed area over
    /// its atlas count).
    pub occupancy_by_region: Vec<(usize, f32)>,
    /// Distinct atlas indices present on the packed
    /// document's faces (1 for a single-atlas pack or a
    /// never-packed document).
    pub atlases: usize,
    /// Atlases allocated to each region on the
    /// measured document (region id, atlas count),
    /// region-id order — the K_R of the density
    /// derivation. One entry (region 0, one atlas)
    /// when no regions are given.
    pub atlases_by_region: Vec<(usize, usize)>,
    pub density_ratio: f32,
    pub density_ratio_region: f32,
    pub mean_abs_log2: f32,
    pub p95_abs_log2: f32,
}
pub fn uv_metrics(doc: &MeshDoc, mm_per_unit: f32, margin: f32, groups: &[Vec<u32>], chart_regions: Option<&[usize]>) -> UvMetrics {
    let chart_list = charts(doc);
    let mut chart_metrics = Vec::new();
    let mut uv_area_totals: Vec<f32> = Vec::new();
    let mut all_ratios: Vec<f32> = Vec::new();
    for (ci, comp) in chart_list.iter().enumerate() {
        let mut verts: Vec<u32> = comp.iter().flat_map(|&fi| doc.faces[fi].iter().copied()).collect();
        verts.sort_unstable(); verts.dedup();
        let mut min = [f32::MAX; 2]; let mut max = [f32::MIN; 2];
        for &v in &verts { let u = doc.uv[v as usize]; min = [min[0].min(u[0]), min[1].min(u[1])]; max = [max[0].max(u[0]), max[1].max(u[1])]; }
        let size = [max[0] - min[0], max[1] - min[1]];
        // Own-atlas scale: normalise by the largest dimension,
        // fit the other axis into the square at the margin.
        let n = 1.0 / size[0].max(size[1]).max(1e-9);
        let fit_other = (1.0 - 2.0 * margin) / (size[0].min(size[1]) * n).max(1e-9);
        let _ = fit_other;
        let mut area_w = 0.0f32;
        let mut ratios: Vec<f32> = Vec::new();
        for &fi in comp {
            let f = &doc.faces[fi];
            let aw = face_area(&doc.positions, f);
            area_w += aw;
            if aw > 0.0 {
                // Density-normalised area ratio uses the chart's
                // mean scale, computed after the loop.
                ratios.push(uv_area(&doc.uv, f) / aw);
            }
        }
        // Density under the own-atlas convention: the chart's
        // long bbox axis (packed length `long`, packed linear
        // scale sqrt(packed_scale)) maps to (1-2*margin) of a
        // 2048^2 atlas; density = that linear scale in px/mm.
        let uv_area_total: f32 = comp.iter().map(|&fi| uv_area(&doc.uv, &doc.faces[fi])).sum();
        let packed_scale = if area_w > 0.0 { uv_area_total / area_w } else { 0.0 };
        let long = size[0].max(size[1]).max(1e-9);
        let density = if packed_scale > 0.0 {
            2048.0 * (1.0 - 2.0 * margin) * packed_scale.sqrt() / (long * mm_per_unit)
        } else { 0.0 };
        let mut abs_ratios: Vec<f32> = Vec::new();
        if packed_scale > 0.0 {
            for &fi in comp {
                let f = &doc.faces[fi];
                let aw = face_area(&doc.positions, f);
                if aw > 0.0 {
                    let r = (uv_area(&doc.uv, f) / aw) / packed_scale;
                    if r > 0.0 { abs_ratios.push(r.log2().abs()); }
                }
            }
        }
        abs_ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let mean = if abs_ratios.is_empty() { 0.0 } else { abs_ratios.iter().sum::<f32>() / abs_ratios.len() as f32 };
        let p95 = if abs_ratios.is_empty() { 0.0 } else { abs_ratios[((abs_ratios.len() as f32 * 0.95).ceil() as usize).saturating_sub(1).min(abs_ratios.len() - 1)] };
        all_ratios.extend(abs_ratios.iter().copied());
        uv_area_totals.push(uv_area_total);
        chart_metrics.push(ChartMetric { chart: ci, faces: comp.len(), area_world: area_w, area_uv: uv_area_total,
            density_px_per_mm: density, density_region_px_per_mm: 0.0, mean_abs_log2: mean, p95_abs_log2: p95 });
    }
    let flipped = doc.faces.iter().filter(|f| uv_signed_area(&doc.uv, f) < 0.0).count();
    let in_group = |a: usize, b: usize| groups.iter().any(|g| g.contains(&(a as u32)) && g.contains(&(b as u32)));
    let mut overlaps = 0;
    {
        // Candidate pairs from a UV bbox grid (cell 0.05):
        // exact overlap tests run only on candidates.
        // Candidate pairs are keyed by atlas first:
        // faces in different atlases share the unit
        // square legitimately and are never candidates.
        let mut grid: BTreeMap<(u32, i32, i32), Vec<usize>> = BTreeMap::new();
        let cell = 0.05f32;
        for (fi, f) in doc.faces.iter().enumerate() {
            let at = f.first().map(|&v| doc.uv_atlas.get(v as usize).copied().unwrap_or(0)).unwrap_or(0);
            let mut min = [f32::MAX; 2]; let mut max = [f32::MIN; 2];
            for &v in f { let u = doc.uv[v as usize]; min = [min[0].min(u[0]), min[1].min(u[1])]; max = [max[0].max(u[0]), max[1].max(u[1])]; }
            let (x0, x1) = ((min[0] / cell).floor() as i32, (max[0] / cell).floor() as i32);
            let (y0, y1) = ((min[1] / cell).floor() as i32, (max[1] / cell).floor() as i32);
            for x in x0..=x1 { for y in y0..=y1 { grid.entry((at, x, y)).or_default().push(fi); } }
        }
        let mut pairs: BTreeSet<(usize, usize)> = BTreeSet::new();
        for cell_faces in grid.values() {
            for (ai, &i) in cell_faces.iter().enumerate() {
                for &j in &cell_faces[ai + 1..] {
                    pairs.insert(if i < j { (i, j) } else { (j, i) });
                }
            }
        }
        for (i, j) in pairs {
            if !in_group(i, j) && faces_overlap(&doc.uv, &doc.faces[i], &doc.faces[j]) { overlaps += 1; }
        }
    }
    let occupancy: f32 = doc.faces.iter().map(|f| uv_area(&doc.uv, f)).sum();
    let densities: Vec<f32> = chart_metrics.iter().map(|c| c.density_px_per_mm).filter(|d| *d > 0.0).collect();
    let ratio = if densities.len() > 1 {
        densities.iter().copied().fold(f32::MIN, f32::max) / densities.iter().copied().fold(f32::MAX, f32::min)
    } else { 1.0 };
    all_ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let mean = if all_ratios.is_empty() { 0.0 } else { all_ratios.iter().sum::<f32>() / all_ratios.len() as f32 };
    let p95 = if all_ratios.is_empty() { 0.0 } else { all_ratios[((all_ratios.len() as f32 * 0.95).ceil() as usize).saturating_sub(1).min(all_ratios.len() - 1)] };
    // Per-region density pass (see the convention note on
    // this function): region UV-area totals come from the
    // embedded areas only, never from placement.
    let mut region_uv: std::collections::BTreeMap<usize, f32> = std::collections::BTreeMap::new();
    for (i, total) in uv_area_totals.iter().enumerate() {
        let r = chart_regions.and_then(|rs| rs.get(i).copied()).unwrap_or(0);
        *region_uv.entry(r).or_default() += total;
    }
    // Atlases allocated per region on this document
    // (the multi-atlas extension, Owner ruling
    // 2026-12-27): a chart's atlas is the atlas index
    // of its first face's first vertex — the same
    // reading the `atlases` census below takes. A
    // document carrying no atlas key reads one atlas
    // per region, which reproduces the one-atlas
    // measure exactly.
    let mut region_atlases: std::collections::BTreeMap<usize, std::collections::BTreeSet<u32>> = std::collections::BTreeMap::new();
    for (i, comp) in chart_list.iter().enumerate() {
        let r = chart_regions.and_then(|rs| rs.get(i).copied()).unwrap_or(0);
        let at = comp.first()
            .and_then(|&fi| doc.faces[fi].first())
            .map(|&v| doc.uv_atlas.get(v as usize).copied().unwrap_or(0))
            .unwrap_or(0);
        region_atlases.entry(r).or_default().insert(at);
    }
    for (i, cm) in chart_metrics.iter_mut().enumerate() {
        let r = chart_regions.and_then(|rs| rs.get(i).copied()).unwrap_or(0);
        let a_r = region_uv.get(&r).copied().unwrap_or(0.0);
        let k_r = region_atlases.get(&r).map(|s| s.len()).unwrap_or(1) as f32;
        let q = if cm.area_world > 0.0 { (uv_area_totals[i] / cm.area_world).sqrt() } else { 0.0 };
        cm.density_region_px_per_mm = if a_r > 0.0 && q > 0.0 {
            2048.0 * (1.0 - 2.0 * margin) / a_r.sqrt() * q / mm_per_unit * k_r.sqrt()
        } else { 0.0 };
    }
    let region_densities: Vec<f32> = chart_metrics.iter().map(|c| c.density_region_px_per_mm).filter(|d| *d > 0.0).collect();
    let ratio_region = if region_densities.len() > 1 {
        region_densities.iter().copied().fold(f32::MIN, f32::max) / region_densities.iter().copied().fold(f32::MAX, f32::min)
    } else { 1.0 };
    let occupancy_by_region: Vec<(usize, f32)> = region_uv.iter().map(|(&r, &a)| {
        let k_r = region_atlases.get(&r).map(|s| s.len()).unwrap_or(1) as f32;
        (r, a / k_r)
    }).collect();
    let atlases_by_region: Vec<(usize, usize)> = region_atlases.iter().map(|(&r, s)| (r, s.len())).collect();
    let atlases = {
        let mut set = std::collections::BTreeSet::new();
        for f in &doc.faces {
            if let Some(&v) = f.first() { set.insert(doc.uv_atlas.get(v as usize).copied().unwrap_or(0)); }
        }
        if set.is_empty() { 1 } else { set.len() }
    };
    UvMetrics { charts: chart_metrics, flipped, overlaps_outside_groups: overlaps,
        occupancy, occupancy_by_region, atlases, atlases_by_region, density_ratio: ratio, density_ratio_region: ratio_region, mean_abs_log2: mean, p95_abs_log2: p95 }
}

