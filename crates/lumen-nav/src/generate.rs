//! Generation pipeline: mesh -> heightfield -> filters -> compact
//! heightfield -> regions -> contours -> polygon mesh + detail mesh.

use crate::limits;
use crate::{AREA_GROUND, AREA_NULL, Config, Result, TriMesh, V3, cross, cross2, err, sub};
use std::collections::BTreeMap;

/// Which region segmentation the build uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegionMethod {
    /// Distance-field watershed partition.
    Watershed,
    /// Scanline monotone partition.
    Monotone,
}

/// Grid size for bounds at a cell size: rounds extent/cell to nearest,
/// matching the classic grid-size convention (extent 1.0 at cell 1.5 -> 1).
pub fn calc_grid_size(bmin: V3, bmax: V3, cell_size: f32) -> (usize, usize) {
    let w = (((bmax[0] - bmin[0]) / cell_size) + 0.5) as usize;
    let h = (((bmax[2] - bmin[2]) / cell_size) + 0.5) as usize;
    (w.max(1), h.max(1))
}

/// Mark each triangle walkable by slope: a triangle is walkable when
/// its up-facing normal's y component is strictly greater than
/// cos(slope) — a slope exactly equal to the limit is unwalkable.
/// Walkable triangles get `AREA_GROUND`; others keep their input area.
pub fn mark_walkable_triangles(mesh: &TriMesh, slope_deg: f32, areas: &mut [u8]) {
    let cos_limit = slope_deg.to_radians().cos();
    for (t, area) in areas.iter_mut().enumerate() {
        let i = &mesh.indices[t * 3..t * 3 + 3];
        let a = mesh.verts[i[0] as usize];
        let b = mesh.verts[i[1] as usize];
        let c = mesh.verts[i[2] as usize];
        let n = cross(sub(b, a), sub(c, a));
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len > 1e-12 && n[1] / len > cos_limit {
            *area = AREA_GROUND;
        }
    }
}

/// Clear (set to `AREA_NULL`) every triangle whose slope is at or
/// beyond the walkable limit; walkable triangles keep their area id.
pub fn clear_unwalkable_triangles(mesh: &TriMesh, slope_deg: f32, areas: &mut [u8]) {
    let cos_limit = slope_deg.to_radians().cos();
    for (t, area) in areas.iter_mut().enumerate() {
        let i = &mesh.indices[t * 3..t * 3 + 3];
        let a = mesh.verts[i[0] as usize];
        let b = mesh.verts[i[1] as usize];
        let c = mesh.verts[i[2] as usize];
        let n = cross(sub(b, a), sub(c, a));
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if !(len > 1e-12 && n[1] / len > cos_limit) {
            *area = AREA_NULL;
        }
    }
}

/// One vertical span in a heightfield column. Heights are in
/// cell-height voxels relative to the heightfield's `bmin.y`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    /// Bottom voxel (inclusive).
    pub smin: u32,
    /// Top voxel (exclusive-ish: a flat surface at voxel k is k..k+1).
    pub smax: u32,
    /// Area id carried from the source triangle.
    pub area: u8,
}

/// Solid heightfield: per x/z column, a sorted list of spans.
#[derive(Debug, Clone, PartialEq)]
pub struct Heightfield {
    /// Columns in x.
    pub width: usize,
    /// Columns in z.
    pub height: usize,
    /// World-space minimum corner.
    pub bmin: V3,
    /// World-space maximum corner.
    pub bmax: V3,
    /// Cell size in x/z.
    pub cs: f32,
    /// Cell height in y.
    pub ch: f32,
    /// Spans per column, index `x + z * width`, sorted by `smin`.
    pub spans: Vec<Vec<Span>>,
}

impl Heightfield {
    fn new(width: usize, height: usize, bmin: V3, bmax: V3, cs: f32, ch: f32) -> Self {
        Self {
            width,
            height,
            bmin,
            bmax,
            cs,
            ch,
            spans: vec![Vec::new(); width * height],
        }
    }
    /// Column index helper with bounds check.
    pub fn column(&self, x: usize, z: usize) -> Option<&Vec<Span>> {
        if x < self.width && z < self.height {
            Some(&self.spans[x + z * self.width])
        } else {
            None
        }
    }
}

/// Rasterise a triangle mesh into a solid heightfield. Each triangle
/// is clipped against every grid cell it overlaps in x/z; a cell gains
/// a span when the clipped piece keeps at least three vertices,
/// spanning the piece's y range in voxels. (A vertical triangle
/// projects to zero x/z area yet still spans the cell's height
/// range; dropping such pieces on an area test was the round-2
/// population divergence.) Overlapping spans in a column merge in
/// triangle order under the classic add-span rule (see
/// `merge_spans`).
pub fn rasterize(mesh: &TriMesh, areas: &[u8], cfg: &Config) -> Result<Heightfield> {
    cfg.validate()?;
    let tris = mesh.validate()?;
    if areas.len() != tris {
        return err(
            "LNAV-BAD-AREAS",
            "area list length differs from triangle count",
        );
    }
    let (bmin, bmax) = mesh.bounds()?;
    let (width, height) = calc_grid_size(bmin, bmax, cfg.cell_size);
    if width.saturating_mul(height) > limits::CELLS_MAX {
        return err("LNAV-TOO-MANY-CELLS", "heightfield grid over the cell cap");
    }
    let mut hf = Heightfield::new(width, height, bmin, bmax, cfg.cell_size, cfg.cell_height);
    for t in 0..tris {
        let idx = &mesh.indices[t * 3..t * 3 + 3];
        let tri = [
            mesh.verts[idx[0] as usize],
            mesh.verts[idx[1] as usize],
            mesh.verts[idx[2] as usize],
        ];
        rasterize_triangle(&mut hf, tri, areas[t]);
    }
    let flag_merge_thr = cfg.voxels_y(cfg.walkable_climb);
    for col in &mut hf.spans {
        merge_spans(col, flag_merge_thr);
    }
    Ok(hf)
}

/// Split a polygon by a plane on one axis, upstream `dividePoly`:
/// returns the part at or below `offset` on `axis` and the rest.
/// Crossing edges emit their intersection point into both parts;
/// points exactly on the plane go to both parts as well. The split
/// is consuming — the rest is what later cells see — which is what
/// keeps point/edge touches from leaking degenerate spans into
/// neighbouring cells.
fn divide_poly(poly: &[V3], axis: usize, offset: f32) -> (Vec<V3>, Vec<V3>) {
    let n = poly.len();
    let deltas: Vec<f32> = poly.iter().map(|v| offset - v[axis]).collect();
    let mut p1 = Vec::with_capacity(n + 1);
    let mut p2 = Vec::with_capacity(n + 1);
    for a in 0..n {
        let b = (a + n - 1) % n;
        let (da, db) = (deltas[a], deltas[b]);
        if (da >= 0.0) != (db >= 0.0) {
            let s = db / (db - da);
            let isect = [
                poly[b][0] + (poly[a][0] - poly[b][0]) * s,
                poly[b][1] + (poly[a][1] - poly[b][1]) * s,
                poly[b][2] + (poly[a][2] - poly[b][2]) * s,
            ];
            p1.push(isect);
            p2.push(isect);
            if da > 0.0 {
                p1.push(poly[a]);
            } else if da < 0.0 {
                p2.push(poly[a]);
            }
        } else {
            if da >= 0.0 {
                p1.push(poly[a]);
                if da != 0.0 {
                    continue;
                }
            }
            p2.push(poly[a]);
        }
    }
    (p1, p2)
}

/// Rasterize one triangle, upstream `rasterizeTri`: clip the
/// triangle into row bands along z, then into columns along x,
/// each clip consuming the polygon so a cell only ever receives
/// the part no earlier cell took. A piece with fewer than three
/// vertices yields no span.
fn rasterize_triangle(hf: &mut Heightfield, tri: [V3; 3], area: u8) {
    let (cs, ch) = (hf.cs, hf.ch);
    let (w, h) = (hf.width as i64, hf.height as i64);
    let by = hf.bmax[1] - hf.bmin[1];
    let minz = tri.iter().map(|v| v[2]).fold(f32::INFINITY, f32::min);
    let maxz = tri.iter().map(|v| v[2]).fold(f32::NEG_INFINITY, f32::max);
    let z0 = (((minz - hf.bmin[2]) / cs) as i64).clamp(-1, h - 1);
    let z1 = (((maxz - hf.bmin[2]) / cs) as i64).clamp(0, h - 1);
    let mut in_poly: Vec<V3> = tri.to_vec();
    for z in z0..=z1 {
        let cell_z = hf.bmin[2] + z as f32 * cs;
        let (row, rest) = divide_poly(&in_poly, 2, cell_z + cs);
        in_poly = rest;
        if row.len() < 3 || z < 0 {
            continue;
        }
        let rminx = row.iter().map(|v| v[0]).fold(f32::INFINITY, f32::min);
        let rmaxx = row.iter().map(|v| v[0]).fold(f32::NEG_INFINITY, f32::max);
        let mut x0 = ((rminx - hf.bmin[0]) / cs) as i64;
        let mut x1 = ((rmaxx - hf.bmin[0]) / cs) as i64;
        if x1 < 0 || x0 >= w {
            continue;
        }
        x0 = x0.clamp(-1, w - 1);
        x1 = x1.clamp(0, w - 1);
        let mut in_row = row;
        for x in x0..=x1 {
            let cx = hf.bmin[0] + x as f32 * cs;
            let (piece, rest2) = divide_poly(&in_row, 0, cx + cs);
            in_row = rest2;
            if piece.len() < 3 || x < 0 {
                continue;
            }
            let ymin = piece
                .iter()
                .map(|v| v[1])
                .fold(f32::INFINITY, f32::min)
                - hf.bmin[1];
            let ymax = piece
                .iter()
                .map(|v| v[1])
                .fold(f32::NEG_INFINITY, f32::max)
                - hf.bmin[1];
            if ymax < 0.0 || ymin > by {
                continue;
            }
            let span_min = ymin.max(0.0);
            let span_max = ymax.min(by);
            let smin = ((span_min / ch).floor() as i64).max(0) as u32;
            let mut smax = ((span_max / ch).ceil() as i64).max(0) as u32;
            if smax <= smin {
                smax = smin + 1;
            }
            let col = &mut hf.spans[x as usize + z as usize * hf.width];
            if col.len() < limits::SPANS_PER_COLUMN_MAX {
                col.push(Span { smin, smax, area });
            }
        }
    }
}

/// Merge a column's fragments into disjoint spans, in the order
/// the fragments were produced (triangle order). Each fragment is
/// inserted into the sorted span list and merged with every span it
/// overlaps or touches; the merged span takes the higher area id
/// only when the two spans' tops are within `flag_merge_thr` of
/// each other, and the incoming fragment's area otherwise. This is
/// the classic add-span rule; a sorted sweep with a "higher span
/// wins" area rule loses walkable fragments to wall fragments that
/// bridge them (round-2 population divergence, filter stage).
fn merge_spans(col: &mut Vec<Span>, flag_merge_thr: u32) {
    let fragments = std::mem::take(col);
    let mut out: Vec<Span> = Vec::with_capacity(fragments.len());
    for frag in fragments {
        add_span(&mut out, frag, flag_merge_thr);
    }
    *col = out;
}

fn add_span(out: &mut Vec<Span>, mut new: Span, flag_merge_thr: u32) {
    let mut i = 0;
    while i < out.len() {
        let cur = out[i];
        if cur.smin > new.smax {
            break;
        }
        if cur.smax < new.smin {
            i += 1;
            continue;
        }
        // Overlap (touching counts): merge cur into new.
        if cur.smin < new.smin {
            new.smin = cur.smin;
        }
        if cur.smax > new.smax {
            new.smax = cur.smax;
        }
        if new.smax.abs_diff(cur.smax) <= flag_merge_thr {
            new.area = new.area.max(cur.area);
        }
        out.remove(i);
    }
    out.insert(i, new);
}

/// Span filters, applied in place to a solid heightfield, in the
/// classic pipeline order (low-hanging, then ledge and low-headroom
/// over the post-low-hanging state; the two later tests read only
/// span geometry, so applying them in one pass over a snapshot is
/// equivalent to running them in sequence).
///
/// - Low-hanging: a non-walkable span whose top is within the climb
///   of the span directly below it becomes walkable with that span's
///   area, when the span below was walkable before this filter ran
///   (flips never chain up a stack of non-walkable spans).
/// - Ledge: a walkable span is cleared when any one neighbour
///   direction presents a drop greater than the climb across a gap
///   tall enough to move through, when a neighbour direction leaves
///   the grid or faces open space with headroom, or when the
///   traversable neighbour floors span more than the climb (a steep
///   slope). See `is_ledge`.
/// - Low-headroom: a walkable span with another span above it
///   leaving less than the walkable height of clearance is cleared.
pub fn filter_spans(hf: &mut Heightfield, cfg: &Config) {
    let climb = cfg.voxels_y(cfg.walkable_climb);
    let headroom = cfg.voxels_y(cfg.walkable_height);
    let (w, h) = (hf.width, hf.height);
    for z in 0..h {
        for x in 0..w {
            let col = &mut hf.spans[x + z * w];
            // (was walkable before this pass, area after its own
            // test, smax) of the span directly below.
            let mut prev: Option<(bool, u8, u32)> = None;
            for s in col.iter_mut() {
                let was_walkable = s.area != AREA_NULL;
                if !was_walkable
                    && let Some((prev_walkable, prev_area, prev_smax)) = prev
                    && prev_walkable
                    && s.smax.saturating_sub(prev_smax) <= climb
                {
                    s.area = prev_area;
                }
                prev = Some((was_walkable, s.area, s.smax));
            }
        }
    }
    let snapshot = hf.spans.clone();
    let at = |x: i64, z: i64| -> Option<&Vec<Span>> {
        if x >= 0 && z >= 0 && (x as usize) < w && (z as usize) < h {
            Some(&snapshot[x as usize + z as usize * w])
        } else {
            None
        }
    };
    for z in 0..h {
        for x in 0..w {
            let col_snapshot = snapshot[x + z * w].clone();
            let col = &mut hf.spans[x + z * w];
            for (i, s) in col_snapshot.iter().enumerate() {
                if s.area == AREA_NULL {
                    continue;
                }
                // Low headroom: a span above with too little clearance.
                let headroom_fail = match col_snapshot.get(i + 1) {
                    Some(above) => above.smin.saturating_sub(s.smax) < headroom,
                    None => false,
                };
                let ledge_fail = is_ledge(&at, w, h, x, z, s, col_snapshot.get(i + 1), headroom, climb);
                if headroom_fail || ledge_fail {
                    col[i].area = AREA_NULL;
                }
            }
        }
    }
}

/// The ledge test (see `filter_spans`). Heights are compared in
/// voxels with the classic open-top sentinel for a column top.
#[allow(clippy::too_many_arguments)]
fn is_ledge<'a>(
    at: &impl Fn(i64, i64) -> Option<&'a Vec<Span>>,
    w: usize,
    h: usize,
    x: usize,
    z: usize,
    s: &Span,
    above: Option<&Span>,
    headroom: u32,
    climb: u32,
) -> bool {
    const MAX_H: i64 = 0xffff;
    let floor = i64::from(s.smax);
    let ceiling = above.map_or(MAX_H, |a| i64::from(a.smin));
    let climb = i64::from(climb);
    let headroom = i64::from(headroom);
    let mut lowest_diff = MAX_H;
    let mut lowest_trav = floor;
    let mut highest_trav = floor;
    for (dx, dz) in [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)] {
        let (nx, nz) = (x as i64 + dx, z as i64 + dz);
        if nx < 0 || nz < 0 || nx as usize >= w || nz as usize >= h {
            lowest_diff = -climb - 1;
            break;
        }
        let ncol = at(nx, nz).map_or(&[][..], |c| &c[..]);
        let first_ceiling = ncol.first().map_or(MAX_H, |n| i64::from(n.smin));
        if ceiling.min(first_ceiling) - floor >= headroom {
            lowest_diff = -climb - 1;
            break;
        }
        for (j, ns) in ncol.iter().enumerate() {
            let nfloor = i64::from(ns.smax);
            let nceiling = ncol.get(j + 1).map_or(MAX_H, |n| i64::from(n.smin));
            // Only neighbour spans with room to move between the two
            // surfaces count toward the drop.
            if ceiling.min(nceiling) - floor.max(nfloor) < headroom {
                continue;
            }
            let diff = nfloor - floor;
            lowest_diff = lowest_diff.min(diff);
            if diff.abs() <= climb {
                lowest_trav = lowest_trav.min(nfloor);
                highest_trav = highest_trav.max(nfloor);
            } else if diff < -climb {
                break;
            }
        }
    }
    lowest_diff < -climb || highest_trav - lowest_trav > climb
}

/// One compact span: a walkable surface in a column. A column can
/// hold several compact spans (multi-level spaces: a floor under a
/// bridge), each with its own region and connections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompactSpan {
    /// Top voxel of the source span.
    pub y: u32,
    /// Region id (0 = none) after segmentation.
    pub reg: u32,
    /// Chamfer distance to the nearest erosion border, in
    /// half-cells (cardinal step 2, diagonal step 3), matching the
    /// upstream distance-field metric. 0 at a border span.
    pub dist: u32,
    /// Area id.
    pub area: u8,
    /// Per-direction connection (dirs 0..3 = +x, +z, -x, -z): the
    /// span index inside the neighbour column, or -1 for none.
    pub con: [i32; 4],
}

/// Compact heightfield: per column, the walkable spans of that
/// column (bottom to top), with neighbour connections, an erosion
/// distance field, and region ids after segmentation.
#[derive(Debug, Clone, PartialEq)]
pub struct CompactHeightfield {
    /// Columns in x.
    pub width: usize,
    /// Columns in z.
    pub height: usize,
    /// World minimum corner.
    pub bmin: V3,
    /// Cell size in x/z.
    pub cs: f32,
    /// Cell height in y.
    pub ch: f32,
    /// Spans per column, index `x + z * width`, bottom to top.
    pub spans: Vec<Vec<CompactSpan>>,
}

const DIRS: [(i64, i64); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];

/// Build the compact heightfield: keep every walkable span with
/// headroom, wire per-span neighbour connections (step within
/// climb), compute the distance field over the connection graph,
/// and erode by agent radius.
pub fn build_compact(hf: &Heightfield, cfg: &Config) -> CompactHeightfield {
    let (w, h) = (hf.width, hf.height);
    let climb = cfg.voxels_y(cfg.walkable_climb);
    let headroom = cfg.voxels_y(cfg.walkable_height);
    let mut spans: Vec<Vec<CompactSpan>> = vec![Vec::new(); w * h];
    let mut hs: Vec<Vec<u32>> = vec![Vec::new(); w * h];
    for z in 0..h {
        for x in 0..w {
            let col = &hf.spans[x + z * w];
            for (i, s) in col.iter().enumerate() {
                if s.area == AREA_NULL {
                    continue;
                }
                if let Some(above) = col.get(i + 1)
                    && above.smin.saturating_sub(s.smax) < headroom
                {
                    continue;
                }
                let hgt = match col.get(i + 1) {
                    Some(above) => above.smin.saturating_sub(s.smax).min(255),
                    None => 255,
                };
                hs[x + z * w].push(hgt);
                spans[x + z * w].push(CompactSpan {
                    y: s.smax,
                    reg: 0,
                    dist: 0,
                    area: s.area,
                    con: [-1; 4],
                });
            }
        }
    }
    // Connections: per span, per direction, the neighbour span
    // passing the upstream overlap test (rcBuildCompactHeightfield):
    // the vertical overlap of the two spans' headroom columns must
    // reach the walkable height and the step must be within the
    // climb; the last passing span in the neighbour column wins.
    for z in 0..h {
        for x in 0..w {
            let ci = x + z * w;
            for si in 0..spans[ci].len() {
                let y = spans[ci][si].y;
                let top_self = y + hs[ci][si];
                for (d, (dx, dz)) in DIRS.iter().enumerate() {
                    let (nx, nz) = (x as i64 + dx, z as i64 + dz);
                    if nx < 0 || nz < 0 || nx as usize >= w || nz as usize >= h {
                        continue;
                    }
                    let nci = nx as usize + nz as usize * w;
                    let ncol = &spans[nci];
                    let mut chosen: Option<i32> = None;
                    for (ni, ns) in ncol.iter().enumerate() {
                        let bot = y.max(ns.y);
                        let top = top_self.min(ns.y + hs[nci][ni]);
                        if top >= bot
                            && top - bot >= headroom
                            && (ns.y as i64 - y as i64).unsigned_abs() as u32 <= climb
                        {
                            chosen = Some(ni as i32);
                        }
                    }
                    if let Some(ni) = chosen {
                        spans[ci][si].con[d] = ni;
                    }
                }
            }
        }
    }
    // Distance field: chamfer distance to the nearest border span
    // (a span missing any connection), in half-cells — cardinal
    // steps cost 2, diagonal steps cost 3 — computed with a
    // Dijkstra pass over cardinal connections plus diagonal moves
    // whose two corner columns both hold a span within climb.
    // This is the upstream erosion metric (D1): diagonal clearance
    // is enforced at the same radius as cardinal clearance.
    let offsets = span_offsets(&spans);
    let total = *offsets.last().unwrap_or(&0);
    let mut dist = vec![u32::MAX; total];
    // (distance, flat index) min-heap via reversed ordering.
    let mut heap: std::collections::BinaryHeap<std::cmp::Reverse<(u32, usize)>> =
        std::collections::BinaryHeap::new();
    for (ci, col) in spans.iter().enumerate() {
        for (si, sp) in col.iter().enumerate() {
            if sp.con.iter().any(|&c| c < 0) {
                let f = offsets[ci] + si;
                dist[f] = 0;
                heap.push(std::cmp::Reverse((0, f)));
            }
        }
    }
    // Diagonal moves follow the upstream chain rule: a diagonal
    // step from a span goes through a cardinal neighbour's own
    // connection — span -> cardinal span A (via A's connection in
    // a perpendicular direction) -> diagonal span B. Both corner
    // chains are admitted; a diagonal is never taken through a
    // corner that no connected span rounds.
    while let Some(std::cmp::Reverse((d, f))) = heap.pop() {
        if d != dist[f] {
            continue;
        }
        let (ci, si) = locate(&offsets, f);
        let (x, z) = (ci % w, ci / w);
        let con = spans[ci][si].con;
        let y = spans[ci][si].y;
        for (dir, (dx, dz)) in DIRS.iter().enumerate() {
            if con[dir] < 0 {
                continue;
            }
            let nci = (x as i64 + dx) as usize + (z as i64 + dz) as usize * w;
            let nf = offsets[nci] + con[dir] as usize;
            if dist[nf] > d + 2 {
                dist[nf] = d + 2;
                heap.push(std::cmp::Reverse((d + 2, nf)));
            }
        }
        let _ = y;
        for d1 in 0..4usize {
            if con[d1] < 0 {
                continue;
            }
            let (dx1, dz1) = DIRS[d1];
            let aci = (x as i64 + dx1) as usize + (z as i64 + dz1) as usize * w;
            let af = offsets[aci] + con[d1] as usize;
            let (aci2, asi2) = locate(&offsets, af);
            let acon = spans[aci2][asi2].con;
            for d2 in 0..4usize {
                if d2 == d1 || d2 == (d1 + 2) % 4 {
                    continue; // perpendicular only
                }
                if acon[d2] < 0 {
                    continue;
                }
                let (dx2, dz2) = DIRS[d2];
                let bci = (x as i64 + dx1 + dx2) as usize + (z as i64 + dz1 + dz2) as usize * w;
                let nf = offsets[bci] + acon[d2] as usize;
                if dist[nf] > d + 3 {
                    dist[nf] = d + 3;
                    heap.push(std::cmp::Reverse((d + 3, nf)));
                }
            }
        }
    }
    // Erode by agent radius: upstream threshold is the diameter in
    // half-cells (2 * radius-in-cells) against the chamfer field.
    let radius = cfg.radius_cells();
    for (ci, col) in spans.iter_mut().enumerate() {
        for (si, sp) in col.iter_mut().enumerate() {
            sp.dist = dist[offsets[ci] + si];
            if sp.dist < radius * 2 {
                sp.area = AREA_NULL;
            }
        }
    }
    CompactHeightfield {
        width: w,
        height: h,
        bmin: hf.bmin,
        cs: hf.cs,
        ch: hf.ch,
        spans,
    }
}

/// Flat-index offsets per column for a span-list grid.
fn span_offsets(spans: &[Vec<CompactSpan>]) -> Vec<usize> {
    let mut out = Vec::with_capacity(spans.len() + 1);
    let mut acc = 0usize;
    for col in spans {
        out.push(acc);
        acc += col.len();
    }
    out.push(acc);
    out
}

/// (column, span) for a flat span index, given column offsets.
fn locate(offsets: &[usize], flat: usize) -> (usize, usize) {
    debug_assert!(flat < *offsets.last().unwrap_or(&0));
    let col = offsets.partition_point(|&o| o <= flat) - 1;
    (col, flat - offsets[col])
}

/// Segment the compact heightfield into regions over spans.
///
/// The two builders are faithful ports of upstream Recast's
/// `rcBuildRegions` (watershed) and `rcBuildRegionsMonotone`, with
/// their shared `mergeAndFilterRegions`, from RecastRegion.cpp at the
/// pinned oracle commit — the estate's earlier home-grown watershed
/// and scanline rules diverged from upstream in the distance-field
/// basis, the expansion race, and the merge discipline, which left
/// region counts permanently off the oracle (D2/D6). Walkable spans
/// with `AREA_NULL` after erosion never join a region; regions left
/// regionless by the merge/filter pass have their area cleared, as
/// before.
pub fn segment_regions(chf: &mut CompactHeightfield, cfg: &Config, method: RegionMethod) {
    let flat = FlatChf::build(chf);
    let reg = match method {
        RegionMethod::Watershed => {
            build_regions_watershed(&flat, cfg.min_region_area as i32, cfg.merge_region_area as i32)
        }
        RegionMethod::Monotone => {
            build_regions_monotone(&flat, cfg.min_region_area as i32, cfg.merge_region_area as i32)
        }
    };
    for (ci, col) in chf.spans.iter_mut().enumerate() {
        for (si, cell) in col.iter_mut().enumerate() {
            cell.reg = reg[flat.offsets[ci] + si];
            if cell.reg == 0 {
                cell.area = AREA_NULL;
            }
        }
    }
}

// ---------------------------------------------------------------------
// Faithful ports of the upstream Recast region machinery
// (RecastRegion.cpp, pinned oracle commit b4acaf06).
//
// Upstream numbers its directions (-x, +z, +x, -z); lumen's
// connection slots are (+x, +z, -x, -z). The flat view below stores
// connections reordered into upstream direction order so the ported
// code reads exactly like the source it ports.
// ---------------------------------------------------------------------

/// Region flag for tile-border regions (never set at border size 0,
/// carried for fidelity with the source).
const BORDER_REG: u32 = 0x8000;
/// Monotone sweep marker: a row run touching two north regions.
const NULL_NEI: u32 = 0xffff;
/// Upstream direction offsets, in upstream direction order.
const UDX: [i64; 4] = [-1, 0, 1, 0];
const UDZ: [i64; 4] = [0, 1, 0, -1];

/// A flat view of the compact heightfield for the region builders.
struct FlatChf {
    w: usize,
    h: usize,
    /// First flat span index per column (`x + z * w`).
    offsets: Vec<usize>,
    /// Span count per column.
    counts: Vec<usize>,
    /// Post-erosion area id per flat span.
    area: Vec<u8>,
    /// Connection target layer per flat span, upstream direction
    /// order; -1 when not connected.
    con: Vec<[i32; 4]>,
}

impl FlatChf {
    fn build(chf: &CompactHeightfield) -> FlatChf {
        let offsets = span_offsets(&chf.spans);
        let counts: Vec<usize> = offsets
            .windows(2)
            .map(|pair| pair[1] - pair[0])
            .collect();
        let total = *offsets.last().unwrap_or(&0);
        let mut area = Vec::with_capacity(total);
        let mut con = Vec::with_capacity(total);
        for col in &chf.spans {
            for s in col {
                area.push(s.area);
                // Lumen slots (+x, +z, -x, -z) -> upstream (-x, +z, +x, -z).
                con.push([s.con[2], s.con[1], s.con[0], s.con[3]]);
            }
        }
        FlatChf {
            w: chf.width,
            h: chf.height,
            offsets,
            counts,
            area,
            con,
        }
    }

    /// Column index reached from column `ci` in upstream direction
    /// `dir` (the caller guarantees the step stays in bounds, as a
    /// live connection implies).
    fn ncol(&self, ci: usize, dir: usize) -> usize {
        let x = (ci % self.w) as i64 + UDX[dir];
        let z = (ci / self.w) as i64 + UDZ[dir];
        (z as usize) * self.w + x as usize
    }

    /// Flat index of the span connected to flat span `f` of column
    /// `ci` in upstream direction `dir`, if connected.
    fn nei(&self, f: usize, ci: usize, dir: usize) -> Option<usize> {
        let c = self.con[f][dir];
        if c < 0 {
            return None;
        }
        Some(self.offsets[self.ncol(ci, dir)] + c as usize)
    }
}

/// Upstream `calculateDistanceField`: a span is a boundary span
/// (distance 0) unless all four connections lead to spans of the
/// same area; two chamfer passes (cardinal 2, diagonal 3 through the
/// corner span's perpendicular connection) propagate the field.
/// Returns the field and its maximum.
fn distance_field(flat: &FlatChf) -> (Vec<u32>, u32) {
    let n = flat.area.len();
    let mut src = vec![u32::MAX; n];
    for ci in 0..flat.w * flat.h {
        for si in 0..flat.counts[ci] {
            let f = flat.offsets[ci] + si;
            let mut nc = 0;
            for dir in 0..4 {
                if let Some(ai) = flat.nei(f, ci, dir)
                    && flat.area[ai] == flat.area[f]
                {
                    nc += 1;
                }
            }
            if nc != 4 {
                src[f] = 0;
            }
        }
    }
    // Pass 1: dirs 0 (-x) and 3 (-z), diagonals through them.
    for ci in 0..flat.w * flat.h {
        for si in 0..flat.counts[ci] {
            let f = flat.offsets[ci] + si;
            for (dir, diag) in [(0usize, 3usize), (3, 2)] {
                if let Some(ai) = flat.nei(f, ci, dir) {
                    if src[ai] + 2 < src[f] {
                        src[f] = src[ai] + 2;
                    }
                    let aci = flat.ncol(ci, dir);
                    if let Some(aai) = flat.nei(ai, aci, diag)
                        && src[aai] + 3 < src[f]
                    {
                        src[f] = src[aai] + 3;
                    }
                }
            }
        }
    }
    // Pass 2: dirs 2 (+x) and 1 (+z), diagonals through them,
    // columns in reverse order (spans within a column never connect
    // to each other, so their order cannot matter).
    for ci in (0..flat.w * flat.h).rev() {
        for si in 0..flat.counts[ci] {
            let f = flat.offsets[ci] + si;
            for (dir, diag) in [(2usize, 1usize), (1, 0)] {
                if let Some(ai) = flat.nei(f, ci, dir) {
                    if src[ai] + 2 < src[f] {
                        src[f] = src[ai] + 2;
                    }
                    let aci = flat.ncol(ci, dir);
                    if let Some(aai) = flat.nei(ai, aci, diag)
                        && src[aai] + 3 < src[f]
                    {
                        src[f] = src[aai] + 3;
                    }
                }
            }
        }
    }
    let max_dist = src.iter().copied().max().unwrap_or(0);
    (src, max_dist)
}

/// Upstream `boxBlur` with threshold 1: spans at distance <= 2 pass
/// through; deeper spans take the 9-tap mean over the connection
/// graph (a missing cardinal contributes the centre twice, a missing
/// diagonal the centre once), rounded as `(d + 5) / 9`.
fn box_blur(flat: &FlatChf, src: &[u32]) -> Vec<u32> {
    let mut dst = vec![0u32; src.len()];
    for ci in 0..flat.w * flat.h {
        for si in 0..flat.counts[ci] {
            let f = flat.offsets[ci] + si;
            let cd = src[f];
            if cd <= 2 {
                dst[f] = cd;
                continue;
            }
            let mut d = i64::from(cd);
            for dir in 0..4 {
                match flat.nei(f, ci, dir) {
                    Some(ai) => {
                        d += i64::from(src[ai]);
                        let aci = flat.ncol(ci, dir);
                        let dir2 = (dir + 1) & 0x3;
                        match flat.nei(ai, aci, dir2) {
                            Some(ai2) => d += i64::from(src[ai2]),
                            None => d += i64::from(cd),
                        }
                    }
                    None => d += i64::from(cd) * 2,
                }
            }
            dst[f] = ((d + 5) / 9) as u32;
        }
    }
    dst
}

/// A span queued for region expansion (upstream `LevelStackEntry`).
#[derive(Debug, Clone, Copy)]
struct LevelEntry {
    x: i64,
    z: i64,
    /// Flat span index, or -1 once consumed.
    index: i64,
}

/// Upstream `expandRegions`: synchronous sweeps in which every
/// unclaimed stack span adopts the neighbouring region with the
/// smallest flood distance + 2; stops when a sweep claims nothing,
/// or after `max_iter` sweeps at a positive level. With `fill_stack`
/// the stack is first filled with every unclaimed span at or above
/// `level`.
#[allow(clippy::too_many_arguments)]
fn expand_regions(
    flat: &FlatChf,
    dist: &[u32],
    reg: &mut [u32],
    src_dist: &mut [u32],
    stack: &mut Vec<LevelEntry>,
    max_iter: i32,
    level: u32,
    fill_stack: bool,
) {
    if fill_stack {
        stack.clear();
        for ci in 0..flat.w * flat.h {
            let x = (ci % flat.w) as i64;
            let z = (ci / flat.w) as i64;
            for si in 0..flat.counts[ci] {
                let f = flat.offsets[ci] + si;
                if dist[f] >= level && reg[f] == 0 && flat.area[f] != AREA_NULL {
                    stack.push(LevelEntry {
                        x,
                        z,
                        index: f as i64,
                    });
                }
            }
        }
    } else {
        for e in stack.iter_mut() {
            if e.index >= 0 && reg[e.index as usize] != 0 {
                e.index = -1;
            }
        }
    }
    let mut dirty: Vec<(usize, u32, u32)> = Vec::new();
    let mut iter = 0;
    while !stack.is_empty() {
        dirty.clear();
        let mut failed = 0usize;
        for e in stack.iter_mut() {
            if e.index < 0 {
                failed += 1;
                continue;
            }
            let i = e.index as usize;
            let ci = (e.z as usize) * flat.w + e.x as usize;
            let mut r = reg[i];
            let mut d2 = 0xffffu32;
            for dir in 0..4 {
                if let Some(ai) = flat.nei(i, ci, dir) {
                    if flat.area[ai] != flat.area[i] {
                        continue;
                    }
                    if reg[ai] > 0 && (reg[ai] & BORDER_REG) == 0 {
                        let nd = src_dist[ai] + 2;
                        if nd < d2 {
                            r = reg[ai];
                            d2 = nd;
                        }
                    }
                }
            }
            if r != 0 {
                e.index = -1;
                dirty.push((i, r, d2));
            } else {
                failed += 1;
            }
        }
        for &(i, r, d2) in &dirty {
            reg[i] = r;
            src_dist[i] = d2;
        }
        if failed == stack.len() {
            break;
        }
        if level > 0 {
            iter += 1;
            if iter >= max_iter {
                break;
            }
        }
    }
}

/// Upstream `floodRegion`: flood a new region from a seed span over
/// same-area spans at distance >= level - 2. A flooded span that
/// turns out to touch a different existing region (cardinally or
/// diagonally) is unmarked and left for expansion instead. Returns
/// true when at least one span stayed flooded.
#[allow(clippy::too_many_arguments)]
fn flood_region(
    flat: &FlatChf,
    dist: &[u32],
    reg: &mut [u32],
    src_dist: &mut [u32],
    x: i64,
    z: i64,
    i: usize,
    level: u32,
    r: u32,
    stack: &mut Vec<LevelEntry>,
) -> bool {
    let area = flat.area[i];
    stack.clear();
    stack.push(LevelEntry {
        x,
        z,
        index: i as i64,
    });
    reg[i] = r;
    src_dist[i] = 0;
    let lev = level.saturating_sub(2);
    let mut count = 0usize;
    while let Some(e) = stack.pop() {
        let ci_span = e.index as usize;
        let cci = (e.z as usize) * flat.w + e.x as usize;
        // Check if any neighbour (8-connected) already has a
        // different valid region set.
        let mut ar = 0u32;
        'dirs: for dir in 0..4 {
            if let Some(ai) = flat.nei(ci_span, cci, dir) {
                if flat.area[ai] != area {
                    continue 'dirs;
                }
                let nr = reg[ai];
                if nr & BORDER_REG != 0 {
                    continue 'dirs;
                }
                if nr != 0 && nr != r {
                    ar = nr;
                    break 'dirs;
                }
                let aci = flat.ncol(cci, dir);
                let dir2 = (dir + 1) & 0x3;
                if let Some(ai2) = flat.nei(ai, aci, dir2) {
                    if flat.area[ai2] != area {
                        continue 'dirs;
                    }
                    let nr2 = reg[ai2];
                    if nr2 != 0 && nr2 != r {
                        ar = nr2;
                        break 'dirs;
                    }
                }
            }
        }
        if ar != 0 {
            reg[ci_span] = 0;
            continue;
        }
        count += 1;
        // Expand neighbours.
        for dir in 0..4 {
            if let Some(ai) = flat.nei(ci_span, cci, dir) {
                if flat.area[ai] != area {
                    continue;
                }
                if dist[ai] >= lev && reg[ai] == 0 {
                    reg[ai] = r;
                    src_dist[ai] = 0;
                    stack.push(LevelEntry {
                        x: e.x + UDX[dir],
                        z: e.z + UDZ[dir],
                        index: ai as i64,
                    });
                }
            }
        }
    }
    count > 0
}

/// Upstream `sortCellsByLevel` with one level bit per stack
/// (the call in `rcBuildRegions` passes shift 1, 8 stacks).
fn sort_cells_by_level(
    flat: &FlatChf,
    dist: &[u32],
    reg: &[u32],
    start_level: u32,
    stacks: &mut [Vec<LevelEntry>; 8],
) {
    let start_level = i64::from(start_level >> 1);
    for s in stacks.iter_mut() {
        s.clear();
    }
    for ci in 0..flat.w * flat.h {
        let x = (ci % flat.w) as i64;
        let z = (ci / flat.w) as i64;
        for si in 0..flat.counts[ci] {
            let f = flat.offsets[ci] + si;
            if flat.area[f] == AREA_NULL || reg[f] != 0 {
                continue;
            }
            let level = i64::from(dist[f] >> 1);
            let mut sid = start_level - level;
            if sid >= 8 {
                continue;
            }
            if sid < 0 {
                sid = 0;
            }
            stacks[sid as usize].push(LevelEntry {
                x,
                z,
                index: f as i64,
            });
        }
    }
}

/// Upstream `appendStacks`: carry the still-unclaimed entries of
/// the previous level's stack into the current one.
fn append_stacks(src: &[LevelEntry], dst: &mut Vec<LevelEntry>, reg: &[u32]) {
    for e in src {
        if e.index < 0 || reg[e.index as usize] != 0 {
            continue;
        }
        dst.push(*e);
    }
}

/// Upstream `rcBuildRegions` (border size 0): the watershed over
/// the blurred post-erosion distance field.
fn build_regions_watershed(flat: &FlatChf, min_area: i32, merge_area: i32) -> Vec<u32> {
    let n = flat.area.len();
    let (raw, max_dist) = distance_field(flat);
    let dist = box_blur(flat, &raw);
    let mut reg = vec![0u32; n];
    let mut src_dist = vec![0u32; n];
    let mut region_id = 1u32;
    let mut level = (max_dist + 1) & !1u32;
    let mut stacks: [Vec<LevelEntry>; 8] = Default::default();
    let mut flood_stack: Vec<LevelEntry> = Vec::new();
    let mut sid: i32 = -1;
    while level > 0 {
        level = level.saturating_sub(2);
        sid = (sid + 1) & 7;
        if sid == 0 {
            sort_cells_by_level(flat, &dist, &reg, level, &mut stacks);
        } else {
            let prev_entries = stacks[(sid - 1) as usize].clone();
            append_stacks(&prev_entries, &mut stacks[sid as usize], &reg);
        }
        expand_regions(
            flat,
            &dist,
            &mut reg,
            &mut src_dist,
            &mut stacks[sid as usize],
            8,
            level,
            false,
        );
        for e in stacks[sid as usize].iter() {
            if e.index >= 0 && reg[e.index as usize] == 0 {
                let seeded = flood_region(
                    flat,
                    &dist,
                    &mut reg,
                    &mut src_dist,
                    e.x,
                    e.z,
                    e.index as usize,
                    level,
                    region_id,
                    &mut flood_stack,
                );
                if seeded {
                    region_id += 1;
                }
            }
        }
    }
    // Anything still unclaimed at level 0 joins by expansion.
    let mut stack: Vec<LevelEntry> = Vec::new();
    expand_regions(flat, &dist, &mut reg, &mut src_dist, &mut stack, 64, 0, true);
    let mut max_id = region_id;
    merge_and_filter_regions(flat, min_area, merge_area, &mut max_id, &mut reg);
    reg
}

/// One row of the upstream `rcRegion` table: regions are indexed by
/// their initial id; merges rewrite `id` fields in place exactly as
/// the source does.
#[derive(Debug, Clone, Default)]
struct Region {
    span_count: i32,
    id: u32,
    area_type: u8,
    remap: bool,
    visited: bool,
    overlap: bool,
    /// Neighbouring region ids around the contour, in walk order
    /// (0 for open space).
    connections: Vec<u32>,
    /// Region ids of spans stacked in the same columns.
    floors: Vec<u32>,
}

fn add_unique_floor(reg: &mut Region, n: u32) {
    if !reg.floors.contains(&n) {
        reg.floors.push(n);
    }
}

/// Upstream `removeAdjacentNeighbours`: drop cyclically adjacent
/// duplicate connections.
fn remove_adjacent_neighbours(connections: &mut Vec<u32>) {
    let mut i = 0;
    while i < connections.len() && connections.len() > 1 {
        let ni = (i + 1) % connections.len();
        if connections[i] == connections[ni] {
            connections.remove(i);
        } else {
            i += 1;
        }
    }
}

fn replace_neighbour(reg: &mut Region, old_id: u32, new_id: u32) {
    let mut changed = false;
    for c in reg.connections.iter_mut() {
        if *c == old_id {
            *c = new_id;
            changed = true;
        }
    }
    for f in reg.floors.iter_mut() {
        if *f == old_id {
            *f = new_id;
        }
    }
    if changed {
        remove_adjacent_neighbours(&mut reg.connections);
    }
}

/// Upstream `canMergeWithRegion`: same area type, at most one
/// shared contour connection, and no floor relation.
fn can_merge(rega: &Region, regb: &Region) -> bool {
    if rega.area_type != regb.area_type {
        return false;
    }
    let n = rega.connections.iter().filter(|&&c| c == regb.id).count();
    if n > 1 {
        return false;
    }
    !rega.floors.contains(&regb.id)
}

/// Upstream `mergeRegions`: splice the two contour connection
/// lists at their mutual entries; `a` absorbs `b`. Returns false
/// when the regions do not share a contour connection.
fn merge_regions(regions: &mut [Region], a: usize, b: usize) -> bool {
    let aid = regions[a].id;
    let bid = regions[b].id;
    let acon = regions[a].connections.clone();
    let bcon = regions[b].connections.clone();
    let insa = match acon.iter().position(|&c| c == bid) {
        Some(p) => p,
        None => return false,
    };
    let insb = match bcon.iter().position(|&c| c == aid) {
        Some(p) => p,
        None => return false,
    };
    let mut merged = Vec::with_capacity(acon.len() + bcon.len());
    if !acon.is_empty() {
        for k in 0..acon.len() - 1 {
            merged.push(acon[(insa + 1 + k) % acon.len()]);
        }
    }
    if !bcon.is_empty() {
        for k in 0..bcon.len() - 1 {
            merged.push(bcon[(insb + 1 + k) % bcon.len()]);
        }
    }
    remove_adjacent_neighbours(&mut merged);
    regions[a].connections = merged;
    let bfloors = regions[b].floors.clone();
    for f in bfloors {
        add_unique_floor(&mut regions[a], f);
    }
    regions[a].span_count += regions[b].span_count;
    regions[b].span_count = 0;
    regions[b].connections.clear();
    true
}

/// Upstream `isRegionConnectedToBorder`: a null neighbour on the
/// contour means the region touches open space / the tile edge.
fn is_connected_to_border(reg: &Region) -> bool {
    reg.connections.contains(&0)
}

/// Upstream `isSolidEdge`: the edge in direction `dir` borders a
/// different region (or open space).
fn is_solid_edge(flat: &FlatChf, reg: &[u32], f: usize, ci: usize, dir: usize) -> bool {
    let r = match flat.nei(f, ci, dir) {
        Some(ai) => reg[ai],
        None => 0,
    };
    r != reg[f]
}

/// Upstream `walkContour`: walk the region boundary from a solid
/// edge, collecting the neighbouring region ids in walk order.
fn walk_contour(
    flat: &FlatChf,
    reg: &[u32],
    x0: i64,
    z0: i64,
    i0: usize,
    dir0: usize,
    cont: &mut Vec<u32>,
) {
    let mut dir = dir0;
    let (mut x, mut z, mut i) = (x0, z0, i0);
    let ci0 = (z0 as usize) * flat.w + x0 as usize;
    let mut cur_reg = match flat.nei(i, ci0, dir) {
        Some(ai) => reg[ai],
        None => 0,
    };
    cont.push(cur_reg);
    let mut iter = 0;
    loop {
        iter += 1;
        if iter >= 40000 {
            break;
        }
        let ci = (z as usize) * flat.w + x as usize;
        if is_solid_edge(flat, reg, i, ci, dir) {
            let r = match flat.nei(i, ci, dir) {
                Some(ai) => reg[ai],
                None => 0,
            };
            if r != cur_reg {
                cur_reg = r;
                cont.push(cur_reg);
            }
            dir = (dir + 1) & 0x3; // Rotate CW
        } else {
            match flat.nei(i, ci, dir) {
                Some(ai) => {
                    x += UDX[dir];
                    z += UDZ[dir];
                    i = ai;
                }
                None => return, // Should not happen.
            }
            dir = (dir + 3) & 0x3; // Rotate CCW
        }
        if i == i0 && dir == dir0 {
            break;
        }
    }
    // Remove adjacent duplicates.
    if cont.len() > 1 {
        let mut j = 0;
        while j < cont.len() {
            let nj = (j + 1) % cont.len();
            if cont[j] == cont[nj] {
                cont.remove(j);
            } else {
                j += 1;
            }
        }
    }
}

/// Upstream `mergeAndFilterRegions`: build the region connection
/// table by contour walking, remove connected groups smaller than
/// `min_region_area`, merge small regions into their smallest
/// mergeable neighbour until fixpoint, then compress ids.
/// `max_region_id` enters as the next unassigned id and leaves as
/// the final region count.
fn merge_and_filter_regions(
    flat: &FlatChf,
    min_region_area: i32,
    merge_region_size: i32,
    max_region_id: &mut u32,
    reg: &mut [u32],
) {
    let nreg = (*max_region_id + 1) as usize;
    let mut regions: Vec<Region> = (0..nreg)
        .map(|i| Region {
            id: i as u32,
            ..Default::default()
        })
        .collect();

    // Find the edge of each region and its contour connections.
    for ci in 0..flat.w * flat.h {
        let x = (ci % flat.w) as i64;
        let z = (ci / flat.w) as i64;
        let base = flat.offsets[ci];
        let cnt = flat.counts[ci];
        for si in 0..cnt {
            let f = base + si;
            let r = reg[f];
            if r == 0 || (r as usize) >= nreg {
                continue;
            }
            let ru = r as usize;
            regions[ru].span_count += 1;
            // Floors: the other spans stacked in this column.
            for sj in 0..cnt {
                if sj == si {
                    continue;
                }
                let floor_id = reg[base + sj];
                if floor_id == 0 || (floor_id as usize) >= nreg {
                    continue;
                }
                if floor_id == r {
                    regions[ru].overlap = true;
                }
                add_unique_floor(&mut regions[ru], floor_id);
            }
            if !regions[ru].connections.is_empty() {
                continue;
            }
            regions[ru].area_type = flat.area[f];
            let mut ndir: Option<usize> = None;
            for dir in 0..4 {
                if is_solid_edge(flat, reg, f, ci, dir) {
                    ndir = Some(dir);
                    break;
                }
            }
            if let Some(dir) = ndir {
                let mut cont = std::mem::take(&mut regions[ru].connections);
                walk_contour(flat, reg, x, z, f, dir, &mut cont);
                regions[ru].connections = cont;
            }
        }
    }

    // Remove too small regions: a connected group (over contour
    // connections) below the minimum area is killed whole, unless
    // it connects to a tile border.
    let mut stack: Vec<usize> = Vec::new();
    let mut trace: Vec<usize> = Vec::new();
    for i in 0..nreg {
        if regions[i].id == 0 || (regions[i].id & BORDER_REG) != 0 {
            continue;
        }
        if regions[i].span_count == 0 || regions[i].visited {
            continue;
        }
        let mut connects_to_border = false;
        let mut span_count = 0i32;
        stack.clear();
        trace.clear();
        regions[i].visited = true;
        stack.push(i);
        while let Some(ri) = stack.pop() {
            span_count += regions[ri].span_count;
            trace.push(ri);
            for k in 0..regions[ri].connections.len() {
                let conn = regions[ri].connections[k];
                if (conn & BORDER_REG) != 0 {
                    connects_to_border = true;
                    continue;
                }
                let nei = conn as usize;
                if regions[nei].visited {
                    continue;
                }
                if regions[nei].id == 0 || (regions[nei].id & BORDER_REG) != 0 {
                    continue;
                }
                stack.push(nei);
                regions[nei].visited = true;
            }
        }
        if span_count < min_region_area && !connects_to_border {
            for &t in &trace {
                regions[t].span_count = 0;
                regions[t].id = 0;
            }
        }
    }

    // Merge too small regions into neighbour regions.
    loop {
        let mut merge_count = 0;
        for i in 0..nreg {
            if regions[i].id == 0 || (regions[i].id & BORDER_REG) != 0 {
                continue;
            }
            if regions[i].overlap || regions[i].span_count == 0 {
                continue;
            }
            if regions[i].span_count > merge_region_size && is_connected_to_border(&regions[i]) {
                continue;
            }
            // Find the smallest neighbour region that connects to
            // this one and can merge both ways.
            let mut smallest = i32::MAX;
            let mut merge_id = regions[i].id;
            for k in 0..regions[i].connections.len() {
                let conn = regions[i].connections[k];
                if (conn & BORDER_REG) != 0 {
                    continue;
                }
                let m = conn as usize;
                if regions[m].id == 0
                    || (regions[m].id & BORDER_REG) != 0
                    || regions[m].overlap
                {
                    continue;
                }
                if regions[m].span_count < smallest
                    && can_merge(&regions[i], &regions[m])
                    && can_merge(&regions[m], &regions[i])
                {
                    smallest = regions[m].span_count;
                    merge_id = regions[m].id;
                }
            }
            if merge_id != regions[i].id {
                let old_id = regions[i].id;
                if merge_regions(&mut regions, merge_id as usize, i) {
                    // Fix up regions pointing to the merged region.
                    for reg_j in regions.iter_mut() {
                        if reg_j.id == 0 || (reg_j.id & BORDER_REG) != 0 {
                            continue;
                        }
                        if reg_j.id == old_id {
                            reg_j.id = merge_id;
                        }
                        replace_neighbour(reg_j, old_id, merge_id);
                    }
                    merge_count += 1;
                }
            }
        }
        if merge_count == 0 {
            break;
        }
    }

    // Compress region ids.
    for r in regions.iter_mut() {
        r.remap = r.id != 0 && (r.id & BORDER_REG) == 0;
    }
    let mut reg_id_gen = 0u32;
    for i in 0..nreg {
        if !regions[i].remap {
            continue;
        }
        let old_id = regions[i].id;
        reg_id_gen += 1;
        for reg_j in regions[i..].iter_mut() {
            if reg_j.id == old_id {
                reg_j.id = reg_id_gen;
                reg_j.remap = false;
            }
        }
    }
    *max_region_id = reg_id_gen;

    // Remap the spans.
    for f in 0..reg.len() {
        if (reg[f] & BORDER_REG) == 0 {
            reg[f] = regions[reg[f] as usize].id;
        }
    }
}

/// One monotone sweep row-run (upstream `rcSweepSpan`).
#[derive(Debug, Clone, Copy, Default)]
struct SweepSpan {
    id: u32,
    /// North contacts made by this run.
    ns: u32,
    /// The single north region touched, 0 for none, `NULL_NEI` for
    /// more than one.
    nei: u32,
}

/// Upstream `rcBuildRegionsMonotone` (border size 0): sweep rows,
/// joining spans westward into row runs; a run adopts the previous
/// row's region only when it is that region's sole contact this
/// row, otherwise it takes a fresh id. The shared merge/filter
/// pass finishes the partition.
fn build_regions_monotone(flat: &FlatChf, min_area: i32, merge_area: i32) -> Vec<u32> {
    let n = flat.area.len();
    let mut reg = vec![0u32; n];
    let mut id = 1u32;
    let mut sweeps: Vec<SweepSpan> = Vec::new();
    for z in 0..flat.h {
        let mut prev = vec![0i32; id as usize + 1];
        let mut rid = 1u32;
        for x in 0..flat.w {
            let ci = x + z * flat.w;
            for si in 0..flat.counts[ci] {
                let f = flat.offsets[ci] + si;
                if flat.area[f] == AREA_NULL {
                    continue;
                }
                // -x: continue the west neighbour's run.
                let mut previd = 0u32;
                if let Some(ai) = flat.nei(f, ci, 0)
                    && (reg[ai] & BORDER_REG) == 0
                    && flat.area[ai] == flat.area[f]
                {
                    previd = reg[ai];
                }
                if previd == 0 {
                    previd = rid;
                    rid += 1;
                    if sweeps.len() <= previd as usize {
                        sweeps.resize(previd as usize + 1, SweepSpan::default());
                    }
                    sweeps[previd as usize] = SweepSpan {
                        id: 0,
                        ns: 0,
                        nei: 0,
                    };
                }
                // -z: record the north region this run touches.
                if let Some(ai) = flat.nei(f, ci, 3)
                    && reg[ai] != 0
                    && (reg[ai] & BORDER_REG) == 0
                    && flat.area[ai] == flat.area[f]
                {
                    let nr = reg[ai];
                    let sw = &mut sweeps[previd as usize];
                    if sw.nei == 0 || sw.nei == nr {
                        sw.nei = nr;
                        sw.ns += 1;
                        prev[nr as usize] += 1;
                    } else {
                        sw.nei = NULL_NEI;
                    }
                }
                reg[f] = previd;
            }
        }
        // Create unique ids for this row's runs.
        for li in 1..rid {
            let sw = sweeps[li as usize];
            if sw.nei != NULL_NEI && sw.nei != 0 && prev[sw.nei as usize] == sw.ns as i32 {
                sweeps[li as usize].id = sw.nei;
            } else {
                sweeps[li as usize].id = id;
                id += 1;
            }
        }
        // Remap this row's local ids to the unique ids.
        for x in 0..flat.w {
            let ci = x + z * flat.w;
            for si in 0..flat.counts[ci] {
                let f = flat.offsets[ci] + si;
                if reg[f] > 0 && reg[f] < rid {
                    reg[f] = sweeps[reg[f] as usize].id;
                }
            }
        }
    }
    let mut max_id = id;
    merge_and_filter_regions(flat, min_area, merge_area, &mut max_id, &mut reg);
    reg
}

/// A traced region contour: a closed loop of world-space vertices.
#[derive(Debug, Clone, PartialEq)]
pub struct Contour {
    /// Region id this contour bounds.
    pub region: u32,
    /// Area id of the region.
    pub area: u8,
    /// Loop vertices in order (not repeating the first point).
    pub verts: Vec<V3>,
}

/// Trace one contour per region: boundary edges on the cell grid are
/// chained into loops, the longest loop is kept, collinear points are
/// removed, and the loop is simplified under the error bound.
pub fn build_contours(chf: &CompactHeightfield, cfg: &Config) -> Vec<Contour> {
    let (w, h) = (chf.width, chf.height);
    let in_region = |x: i64, z: i64, r: u32| -> bool {
        if x < 0 || z < 0 || x as usize >= w || z as usize >= h {
            return false;
        }
        chf.spans[x as usize + z as usize * w]
            .iter()
            .any(|c| c.reg == r && c.area != AREA_NULL)
    };
    let mut regions: Vec<u32> = Vec::new();
    for c in chf.spans.iter().flat_map(|col| col.iter()) {
        if c.reg != 0 && !regions.contains(&c.reg) {
            regions.push(c.reg);
        }
    }
    regions.sort_unstable();
    // Grid corner -> regions touching it (for shared-border stitching).
    let mut corner_regions: BTreeMap<(i64, i64), Vec<u32>> = BTreeMap::new();
    for z in 0..h as i64 {
        for x in 0..w as i64 {
            for c in &chf.spans[x as usize + z as usize * w] {
                if c.reg == 0 || c.area == AREA_NULL {
                    continue;
                }
                for corner in [(x, z), (x + 1, z), (x + 1, z + 1), (x, z + 1)] {
                    let entry = corner_regions.entry(corner).or_default();
                    if !entry.contains(&c.reg) {
                        entry.push(c.reg);
                    }
                }
            }
        }
    }
    let mut raw_loops: Vec<(u32, Vec<(i64, i64)>)> = Vec::new();
    let mut contours = Vec::new();
    for r in regions {
        // Directed boundary edges on grid corners: for cell (x,z) the
        // corners are (x,z),(x+1,z),(x+1,z+1),(x,z+1) in grid space.
        // Emit an edge whenever the neighbour across a side is outside.
        let mut edges: BTreeMap<(i64, i64), Vec<(i64, i64)>> = BTreeMap::new();
        let mut push = |a: (i64, i64), b: (i64, i64)| edges.entry(a).or_default().push(b);
        for z in 0..h as i64 {
            for x in 0..w as i64 {
                if !in_region(x, z, r) {
                    continue;
                }
                if !in_region(x, z - 1, r) {
                    push((x, z), (x + 1, z));
                }
                if !in_region(x + 1, z, r) {
                    push((x + 1, z), (x + 1, z + 1));
                }
                if !in_region(x, z + 1, r) {
                    push((x + 1, z + 1), (x, z + 1));
                }
                if !in_region(x - 1, z, r) {
                    push((x, z + 1), (x, z));
                }
            }
        }
        // Chain edges into ALL loops: a region can have several
        // outer loops (disconnected pieces) and hole loops (around
        // obstacles or other regions). Keeping only the longest loop
        // would let the outer triangulation swallow the holes.
        let mut loops: Vec<Vec<(i64, i64)>> = Vec::new();
        let mut starts: Vec<(i64, i64)> = edges.keys().copied().collect();
        starts.sort_unstable();
        for start in starts {
            // Each pass pops one more edge chain from this corner;
            // the loop ends when the corner's edge list is drained.
            #[allow(clippy::while_let_loop)]
            loop {
                let Some(nexts) = edges.get_mut(&start) else {
                    break;
                };
                let Some(first) = nexts.pop() else { break };
                let mut loop_pts = vec![start, first];
                let mut cur = first;
                let mut guard = 0usize;
                while cur != start && guard <= limits::CONTOUR_VERTS_MAX {
                    guard += 1;
                    let Some(ns) = edges.get_mut(&cur) else { break };
                    let Some(nxt) = ns.pop() else { break };
                    loop_pts.push(nxt);
                    cur = nxt;
                }
                if cur == start && loop_pts.len() >= 4 {
                    loop_pts.pop();
                    loops.push(loop_pts);
                } else {
                    break;
                }
            }
        }
        if loops.is_empty() {
            continue;
        }
        let area = chf
            .spans
            .iter()
            .flat_map(|col| col.iter())
            .find(|c| c.reg == r)
            .map_or(AREA_GROUND, |c| c.area);
        for l in &loops {
            raw_loops.push((r, l.clone()));
        }
        // World-convert + simplify each loop; classify by signed
        // area: the dominant sign is "outer", the opposite is holes.
        let mut world: Vec<(f32, Vec<V3>)> = Vec::new();
        for l in &loops {
            let mut verts: Vec<V3> = Vec::with_capacity(l.len());
            for &(gx, gz) in l {
                let y = corner_height(chf, gx, gz, r);
                verts.push([
                    chf.bmin[0] + gx as f32 * chf.cs,
                    y,
                    chf.bmin[2] + gz as f32 * chf.cs,
                ]);
            }
            let verts = simplify_contour(&verts, cfg.max_simplification_error, cfg.max_edge_len);
            if verts.len() >= 3 {
                let mut signed = 0.0f32;
                for i in 0..verts.len() {
                    let a = verts[i];
                    let b = verts[(i + 1) % verts.len()];
                    signed += a[0] * b[2] - b[0] * a[2];
                }
                world.push((signed, verts));
            }
        }
        if world.is_empty() {
            continue;
        }
        let dominant = world
            .iter()
            .max_by(|a, b| {
                a.0.abs()
                    .partial_cmp(&b.0.abs())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map_or(1.0, |(s, _)| s.signum());
        let mut outers: Vec<Vec<V3>> = Vec::new();
        let mut holes: Vec<Vec<V3>> = Vec::new();
        for (signed, verts) in world {
            if signed.signum() == dominant {
                outers.push(verts);
            } else {
                holes.push(verts);
            }
        }
        // Bridge each hole into the outer loop that contains it.
        for hole in holes {
            let probe = hole[0];
            let mut host: Option<usize> = None;
            for (oi, outer) in outers.iter().enumerate() {
                if crate::point_in_poly_xz(outer, probe) {
                    host = Some(oi);
                    break;
                }
            }
            let Some(oi) = host else { continue };
            let outer = &outers[oi];
            // Nearest (hole vertex, outer vertex) pair.
            let mut best_pair = (0usize, 0usize, f32::INFINITY);
            for (hi, hv) in hole.iter().enumerate() {
                for (ovi, ov) in outer.iter().enumerate() {
                    let d = (hv[0] - ov[0]).powi(2) + (hv[2] - ov[2]).powi(2);
                    if d < best_pair.2 {
                        best_pair = (hi, ovi, d);
                    }
                }
            }
            let (hi, ovi, _) = best_pair;
            let mut combined: Vec<V3> = Vec::with_capacity(outer.len() + hole.len() + 2);
            combined.extend_from_slice(&outer[..=ovi]);
            for k in 0..=hole.len() {
                combined.push(hole[(hi + k) % hole.len()]);
            }
            combined.push(outer[ovi]);
            combined.extend_from_slice(&outer[ovi + 1..]);
            outers[oi] = combined;
        }
        for verts in outers {
            if verts.len() >= 3 {
                contours.push(Contour {
                    region: r,
                    area,
                    verts,
                });
            }
        }
    }
    // Shared-border stitching: a corner where two regions meet may be
    // simplified away by one side and kept by the other, which would
    // leave the two borders with different vertex sets and no shared
    // edge. Insert a shared corner back into a contour only when it
    // lies within the error bound of one of the contour's edges.
    // The first form inserted every raw shared corner within that
    // bound, which re-inserted nearly every staircase corner and
    // undid the simplification (oracle parity D3: 9,316 of 10,073
    // verts).
    let tol = cfg.max_simplification_error + chf.cs * 0.5;
    // Candidate corners are restricted to vertices that survived
    // simplification in at least one contour: stitching then
    // converges both sides of a shared border to the union of the
    // two simplified chains (identical vertex sets, identical
    // sub-edges), instead of re-inserting every raw grid corner.
    let simp_points: std::collections::BTreeSet<(i64, i64)> = contours
        .iter()
        .flat_map(|c| c.verts.iter())
        .map(|v| {
            (
                ((v[0] - chf.bmin[0]) / chf.cs).round() as i64,
                ((v[2] - chf.bmin[2]) / chf.cs).round() as i64,
            )
        })
        .collect();
    let mut shared: Vec<(i64, i64)> = corner_regions
        .iter()
        .filter(|(_, rs)| rs.len() >= 2)
        .map(|(&p, _)| p)
        .collect();
    shared.sort_unstable();
    // Only corners that appear on some raw loop are border corners.
    let raw_points: std::collections::BTreeSet<(i64, i64)> = raw_loops
        .iter()
        .flat_map(|(_, l)| l.iter().copied())
        .collect();
    shared.retain(|p| raw_points.contains(p));
    shared.retain(|pt| simp_points.contains(pt));
    for contour in &mut contours {
        let r = contour.region;
        let mut insertions: Vec<(usize, f32, (i64, i64))> = Vec::new();
        for &(gx, gz) in &shared {
            let Some(rs) = corner_regions.get(&(gx, gz)) else {
                continue;
            };
            if !rs.contains(&r) {
                continue;
            }
            let p = [
                chf.bmin[0] + gx as f32 * chf.cs,
                corner_height(chf, gx, gz, r),
                chf.bmin[2] + gz as f32 * chf.cs,
            ];
            if contour
                .verts
                .iter()
                .any(|v| (v[0] - p[0]).abs() <= 1e-6 && (v[2] - p[2]).abs() <= 1e-6)
            {
                continue;
            }
            // Best edge: smallest distance, interior projection.
            let mut best_ins: Option<(usize, f32, f32)> = None;
            for e in 0..contour.verts.len() {
                let a = contour.verts[e];
                let b = contour.verts[(e + 1) % contour.verts.len()];
                let abx = b[0] - a[0];
                let abz = b[2] - a[2];
                let denom = abx * abx + abz * abz;
                if denom <= 1e-12 {
                    continue;
                }
                let t = (((p[0] - a[0]) * abx + (p[2] - a[2]) * abz) / denom).clamp(0.0, 1.0);
                let qx = a[0] + abx * t;
                let qz = a[2] + abz * t;
                let d = ((p[0] - qx).powi(2) + (p[2] - qz).powi(2)).sqrt();
                if d <= tol && t > 0.001 && t < 0.999 && best_ins.is_none_or(|(_, _, bd)| d < bd) {
                    best_ins = Some((e, t, d));
                }
            }
            if let Some((e, t, _)) = best_ins {
                insertions.push((e, t, (gx, gz)));
            }
        }
        insertions.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then(a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
        });
        if !insertions.is_empty() {
            let mut out: Vec<V3> = Vec::with_capacity(contour.verts.len() + insertions.len());
            for (e, &vert) in contour.verts.iter().enumerate() {
                out.push(vert);
                for (_, _, (gx, gz)) in insertions.iter().filter(|(ie, _, _)| *ie == e) {
                    out.push([
                        chf.bmin[0] + *gx as f32 * chf.cs,
                        corner_height(chf, *gx, *gz, r),
                        chf.bmin[2] + *gz as f32 * chf.cs,
                    ]);
                }
            }
            contour.verts = out;
        }
    }
    contours
}

fn corner_height(chf: &CompactHeightfield, gx: i64, gz: i64, region: u32) -> f32 {
    // Average the tops of region cells touching this corner.
    let mut sum = 0.0f32;
    let mut n = 0u32;
    for (dx, dz) in [(-1i64, -1i64), (0, -1), (-1, 0), (0, 0)] {
        let (x, z) = (gx + dx, gz + dz);
        if x >= 0 && z >= 0 && (x as usize) < chf.width && (z as usize) < chf.height {
            for c in &chf.spans[x as usize + z as usize * chf.width] {
                if c.reg == region {
                    sum += chf.bmin[1] + c.y as f32 * chf.ch;
                    n += 1;
                }
            }
        }
    }
    if n == 0 { chf.bmin[1] } else { sum / n as f32 }
}

/// Remove collinear points, then greedily remove the point whose
/// deviation is smallest while it stays within `max_error`; finally
/// split edges longer than `max_edge_len` (when > 0) at their midpoint
/// projected back onto the contour plane height of its endpoints.
pub fn simplify_contour(verts: &[V3], max_error: f32, max_edge_len: f32) -> Vec<V3> {
    if verts.len() < 4 {
        return verts.to_vec();
    }
    // Collinear removal (exact, in x/z).
    let mut pts: Vec<V3> = Vec::with_capacity(verts.len());
    for i in 0..verts.len() {
        let a = verts[(i + verts.len() - 1) % verts.len()];
        let b = verts[i];
        let c = verts[(i + 1) % verts.len()];
        let cr = cross2(b[0] - a[0], b[2] - a[2], c[0] - b[0], c[2] - b[2]);
        if cr.abs() > 1e-9 {
            pts.push(b);
        }
    }
    if pts.len() < 3 {
        return verts.to_vec();
    }
    // Bounded-error point removal.
    let err = max_error.max(0.0);
    loop {
        if pts.len() <= 3 {
            break;
        }
        let mut worst: Option<(usize, f32)> = None;
        for i in 0..pts.len() {
            let a = pts[(i + pts.len() - 1) % pts.len()];
            let b = pts[i];
            let c = pts[(i + 1) % pts.len()];
            let d = point_segment_dist_xz(b, a, c);
            if worst.is_none_or(|(_, wd)| d < wd) {
                worst = Some((i, d));
            }
        }
        match worst {
            Some((i, d)) if d <= err => {
                pts.remove(i);
            }
            _ => break,
        }
    }
    // Edge-length splitting.
    if max_edge_len > 0.0 {
        let mut out: Vec<V3> = Vec::new();
        for i in 0..pts.len() {
            let a = pts[i];
            let b = pts[(i + 1) % pts.len()];
            out.push(a);
            let len = ((b[0] - a[0]).powi(2) + (b[2] - a[2]).powi(2)).sqrt();
            if len > max_edge_len {
                let n = (len / max_edge_len).ceil() as usize;
                for k in 1..n {
                    let t = k as f32 / n as f32;
                    out.push([
                        a[0] + (b[0] - a[0]) * t,
                        a[1] + (b[1] - a[1]) * t,
                        a[2] + (b[2] - a[2]) * t,
                    ]);
                }
            }
        }
        pts = out;
    }
    pts
}

fn point_segment_dist_xz(p: V3, a: V3, b: V3) -> f32 {
    let abx = b[0] - a[0];
    let abz = b[2] - a[2];
    let denom = abx * abx + abz * abz;
    let t = if denom <= 1e-12 {
        0.0
    } else {
        (((p[0] - a[0]) * abx + (p[2] - a[2]) * abz) / denom).clamp(0.0, 1.0)
    };
    let qx = a[0] + abx * t;
    let qz = a[2] + abz * t;
    ((p[0] - qx).powi(2) + (p[2] - qz).powi(2)).sqrt()
}

/// One polygon in the polygon mesh.
#[derive(Debug, Clone, PartialEq)]
pub struct Poly {
    /// Indices into `PolyMesh::verts`.
    pub verts: Vec<u32>,
    /// Neighbour polygon index per edge (edge i runs from verts[i] to
    /// verts[i+1]); `None` is a boundary edge.
    pub neighbors: Vec<Option<u32>>,
    /// Region the polygon came from.
    pub region: u32,
    /// Area id.
    pub area: u8,
}

/// Polygon mesh + detail mesh: the generation pipeline's output.
#[derive(Debug, Clone, PartialEq)]
pub struct PolyMesh {
    /// Shared vertex list.
    pub verts: Vec<V3>,
    /// Polygons (triangles from contour triangulation).
    pub polys: Vec<Poly>,
    /// Detail triangles: three world-space vertices per triangle,
    /// heights sampled from the source mesh. Parallel to a fan over
    /// `polys` in order — one detail triangle per polygon here, since
    /// polygons are triangles.
    pub detail_tris: Vec<[V3; 3]>,
}

/// Triangulate contours (ear clipping) into a polygon mesh, wire
/// shared-edge neighbours, and build the detail mesh by sampling
/// source-mesh heights at each polygon vertex.
pub fn build_poly_mesh(contours: &[Contour], source: &TriMesh, cfg: &Config) -> Result<PolyMesh> {
    let mut verts: Vec<V3> = Vec::new();
    let mut vert_ids: BTreeMap<(i64, i64, i64), u32> = BTreeMap::new();
    // Vertices merge on x/z plus a height bucket of one cell height:
    // neighbouring contours can assign the shared corner slightly
    // different heights (per-region corner averaging), but distinct
    // levels over one x/z column (floor under a bridge) must never
    // merge. The detail mesh carries exact heights.
    let y_bucket = |y: f32| (y / cfg.cell_height).round() as i64;
    let mut intern = |v: V3, verts: &mut Vec<V3>| -> u32 {
        let key = (
            (v[0] * 10_000.0).round() as i64,
            y_bucket(v[1]),
            (v[2] * 10_000.0).round() as i64,
        );
        if let Some(&id) = vert_ids.get(&key) {
            return id;
        }
        let id = verts.len() as u32;
        verts.push(v);
        vert_ids.insert(key, id);
        id
    };
    let mut polys: Vec<Poly> = Vec::new();
    // Poly index range per contour, for the convex-merge pass.
    let mut contour_ranges: Vec<(usize, usize)> = Vec::new();
    for contour in contours {
        let range_start = polys.len();
        let tris = triangulate(&contour.verts);
        for tri in tris {
            if polys.len() >= limits::POLYS_MAX {
                return err("LNAV-TOO-MANY-POLYS", "polygon count over the cap");
            }
            let mut ids = Vec::with_capacity(3);
            for v in tri {
                ids.push(intern(v, &mut verts));
            }
            if ids[0] == ids[1] || ids[1] == ids[2] || ids[0] == ids[2] {
                continue;
            }
            polys.push(Poly {
                verts: ids,
                neighbors: vec![None; 3],
                region: contour.region,
                area: contour.area,
            });
        }
        contour_ranges.push((range_start, polys.len()));
    }
    // Convex merge (D3): greedily fuse same-contour triangle pairs
    // that share an edge into convex polygons of at most
    // `max_verts_per_poly` vertices, as upstream's poly-mesh build
    // does. Larger convex polys are what keep the A* centroid proxy
    // (D4) and the raycast seam behaviour (D5) close to the oracle.
    let max_v = (cfg.max_verts_per_poly as usize).max(3);
    for &(start, end) in &contour_ranges {
        merge_convex(&mut polys, start, end, &verts, max_v);
    }
    polys.retain(|p| !p.verts.is_empty());
    // T-junction repair: a merged polygon's long edge can span
    // several edges of the polygon across the border. Insert every
    // foreign vertex that lies exactly on a polygon edge (in x/z,
    // height within one cell height of the edge's interpolated
    // height) into that edge, so shared borders again consist of
    // identical vertex-to-vertex edges on both sides and the
    // exact-edge neighbour wiring below connects them.
    {
        let positions: Vec<V3> = verts.clone();
        let snapshot: Vec<Vec<u32>> = polys.iter().map(|p| p.verts.clone()).collect();
        for (i, poly) in polys.iter_mut().enumerate() {
            if poly.verts.is_empty() {
                continue;
            }
            let mut out: Vec<u32> = Vec::with_capacity(poly.verts.len() + 4);
            let n = poly.verts.len();
            for e in 0..n {
                let ia = poly.verts[e];
                let ib = poly.verts[(e + 1) % n];
                out.push(ia);
                let a = positions[ia as usize];
                let b = positions[ib as usize];
                let mut on: Vec<(f32, u32)> = Vec::new();
                for (j, other) in snapshot.iter().enumerate() {
                    if j == i {
                        continue;
                    }
                    for &iv in other {
                        if iv == ia || iv == ib || poly.verts.contains(&iv) {
                            continue;
                        }
                        let v = positions[iv as usize];
                        let abx = b[0] - a[0];
                        let abz = b[2] - a[2];
                        let denom = abx * abx + abz * abz;
                        if denom <= 1e-12 {
                            continue;
                        }
                        let t =
                            (((v[0] - a[0]) * abx + (v[2] - a[2]) * abz) / denom).clamp(0.0, 1.0);
                        if !(0.001..=0.999).contains(&t) {
                            continue;
                        }
                        let qx = a[0] + abx * t;
                        let qz = a[2] + abz * t;
                        let d = ((v[0] - qx).powi(2) + (v[2] - qz).powi(2)).sqrt();
                        let y_edge = a[1] + (b[1] - a[1]) * t;
                        if d <= 1e-4 && (v[1] - y_edge).abs() <= cfg.cell_height {
                            on.push((t, iv));
                        }
                    }
                }
                on.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
                on.dedup_by_key(|&mut (_, iv)| iv);
                for (_, iv) in on {
                    if out.last() != Some(&iv) {
                        out.push(iv);
                    }
                }
            }
            poly.verts = out;
        }
    }
    // Neighbour slots sized to each (possibly merged) polygon.
    for poly in &mut polys {
        poly.neighbors = vec![None; poly.verts.len()];
    }
    // Neighbours via shared undirected edges.
    let mut edge_owner: BTreeMap<(u32, u32), (u32, usize)> = BTreeMap::new();
    let mut pairs: Vec<(usize, usize, u32, usize)> = Vec::new();
    for (pi, poly) in polys.iter().enumerate() {
        for e in 0..poly.verts.len() {
            let a = poly.verts[e];
            let b = poly.verts[(e + 1) % poly.verts.len()];
            let key = (a.min(b), a.max(b));
            if let Some(&(other, oe)) = edge_owner.get(&key) {
                pairs.push((pi, e, other, oe));
            } else {
                edge_owner.insert(key, (pi as u32, e));
            }
        }
    }
    for (pi, e, other, oe) in pairs {
        polys[pi].neighbors[e] = Some(other);
        polys[other as usize].neighbors[oe] = Some(pi as u32);
    }
    // Fallback for edges the exact pass left unwired: link the
    // largest-overlap collinear opposite edge across the border.
    // Independent simplification can leave two sides of one border
    // as different chords of the same staircase (no identical
    // sub-edge), which the exact pass cannot pair; without this
    // link the corridor detours around a phantom wall (D4/D5
    // seam class).
    for i in 0..polys.len() {
        for e in 0..polys[i].verts.len() {
            if polys[i].neighbors[e].is_some() {
                continue;
            }
            let a = verts[polys[i].verts[e] as usize];
            let b = verts[polys[i].verts[(e + 1) % polys[i].verts.len()] as usize];
            let ab = (b[0] - a[0], b[2] - a[2]);
            let len2 = ab.0 * ab.0 + ab.1 * ab.1;
            if len2 <= 1e-12 {
                continue;
            }
            let mut best: Option<(f32, u32)> = None;
            for j in 0..polys.len() {
                if j == i {
                    continue;
                }
                for f in 0..polys[j].verts.len() {
                    let c = verts[polys[j].verts[f] as usize];
                    let d = verts[polys[j].verts[(f + 1) % polys[j].verts.len()] as usize];
                    let dc = (c[0] - d[0], c[2] - d[2]);
                    if dc.0 * ab.0 + dc.1 * ab.1 <= 0.0 {
                        continue;
                    }
                    let dist_line = |p: V3| -> f32 {
                        let ap = (p[0] - a[0], p[2] - a[2]);
                        (ab.0 * ap.1 - ab.1 * ap.0).abs() / len2.sqrt()
                    };
                    if dist_line(c) > 0.05 || dist_line(d) > 0.05 {
                        continue;
                    }
                    let tc = ((c[0] - a[0]) * ab.0 + (c[2] - a[2]) * ab.1) / len2;
                    let td = ((d[0] - a[0]) * ab.0 + (d[2] - a[2]) * ab.1) / len2;
                    let overlap = (tc.max(td).min(1.0) - tc.min(td).max(0.0)) * len2.sqrt();
                    if overlap > 0.05 && best.is_none_or(|(bo, _)| overlap > bo) {
                        best = Some((overlap, j as u32));
                    }
                }
            }
            if let Some((_, j)) = best {
                polys[i].neighbors[e] = Some(j);
            }
        }
    }
    // Detail mesh: sample source heights at each poly's vertices.
    let mut detail_tris = Vec::with_capacity(polys.len());
    for poly in &polys {
        // One representative detail triangle per polygon (its first
        // fan triangle), heights sampled from the source mesh.
        let mut tri = [V3::default(); 3];
        for (k, &vi) in poly.verts.iter().take(3).enumerate() {
            let v = verts[vi as usize];
            tri[k] = sample_height(source, v).unwrap_or(v);
        }
        detail_tris.push(tri);
    }
    Ok(PolyMesh {
        verts,
        polys,
        detail_tris,
    })
}

/// Height of the source mesh at (x, z): barycentric interpolation on
/// the first source triangle containing the point in x/z.
pub fn sample_height(source: &TriMesh, p: V3) -> Option<V3> {
    let mut best: Option<(f32, V3)> = None;
    for t in 0..source.indices.len() / 3 {
        let idx = &source.indices[t * 3..t * 3 + 3];
        let tri = [
            source.verts[idx[0] as usize],
            source.verts[idx[1] as usize],
            source.verts[idx[2] as usize],
        ];
        if crate::point_in_poly_xz(&tri, p) {
            return Some(crate::bary_y(&tri, p));
        }
        // Track the nearest centroid as a fallback candidate.
        let c = [
            (tri[0][0] + tri[1][0] + tri[2][0]) / 3.0,
            (tri[0][1] + tri[1][1] + tri[2][1]) / 3.0,
            (tri[0][2] + tri[1][2] + tri[2][2]) / 3.0,
        ];
        let d = (c[0] - p[0]).powi(2) + (c[2] - p[2]).powi(2);
        if best.is_none_or(|(bd, _)| d < bd) {
            best = Some((d, [p[0], c[1], p[2]]));
        }
    }
    best.map(|(_, v)| v)
}

/// Greedy convex merge over `polys[start..end]` (one contour's
/// triangles): repeatedly fuse a pair sharing an edge whose union
/// is XZ-convex with at most `max_v` distinct vertices. Fused-away
/// polygons are emptied and removed by the caller.
fn merge_convex(polys: &mut [Poly], start: usize, end: usize, verts: &[V3], max_v: usize) {
    fn union_loop(a: &[u32], b: &[u32]) -> Option<Vec<u32>> {
        // Shared edge x->y in `a`, y->x in `b`.
        for i in 0..a.len() {
            let (x, y) = (a[i], a[(i + 1) % a.len()]);
            for j in 0..b.len() {
                if b[j] == y && b[(j + 1) % b.len()] == x {
                    let mut out: Vec<u32> = Vec::with_capacity(a.len() + b.len() - 2);
                    // a from y back around to x (inclusive).
                    let mut k = (i + 1) % a.len();
                    loop {
                        out.push(a[k]);
                        if a[k] == x {
                            break;
                        }
                        k = (k + 1) % a.len();
                    }
                    // b from just after x back around to just
                    // before y (both endpoints already contributed
                    // by a's chain).
                    let mut k = (j + 2) % b.len();
                    while b[k] != y {
                        out.push(b[k]);
                        k = (k + 1) % b.len();
                    }
                    return Some(out);
                }
            }
        }
        None
    }
    fn convex_xz(loop_: &[u32], verts: &[V3]) -> bool {
        let n = loop_.len();
        if n < 3 {
            return false;
        }
        let mut sign = 0.0f32;
        for i in 0..n {
            let a = verts[loop_[i] as usize];
            let b = verts[loop_[(i + 1) % n] as usize];
            let c = verts[loop_[(i + 2) % n] as usize];
            let cr = cross2(b[0] - a[0], b[2] - a[2], c[0] - b[0], c[2] - b[2]);
            if cr.abs() <= 1e-9 {
                continue;
            }
            if sign == 0.0 {
                sign = cr;
            } else if (cr > 0.0) != (sign > 0.0) {
                return false;
            }
        }
        sign != 0.0
    }
    loop {
        let mut merged = false;
        'outer: for i in start..end {
            if polys[i].verts.is_empty() {
                continue;
            }
            for j in start..end {
                if j == i || polys[j].verts.is_empty() {
                    continue;
                }
                if polys[i].verts.len() + polys[j].verts.len() - 2 > max_v {
                    continue;
                }
                if let Some(u) = union_loop(&polys[i].verts, &polys[j].verts) {
                    let mut sorted = u.clone();
                    sorted.sort_unstable();
                    sorted.dedup();
                    if sorted.len() == u.len() && convex_xz(&u, verts) {
                        polys[i].verts = u;
                        polys[j].verts = Vec::new();
                        merged = true;
                        break 'outer;
                    }
                }
            }
        }
        if !merged {
            break;
        }
    }
}

/// Ear-clipping triangulation of a simple polygon (either winding).
pub fn triangulate(poly: &[V3]) -> Vec<[V3; 3]> {
    let n = poly.len();
    if n < 3 {
        return Vec::new();
    }
    if n == 3 {
        return vec![[poly[0], poly[1], poly[2]]];
    }
    let mut signed = 0.0f32;
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        signed += a[0] * b[2] - b[0] * a[2];
    }
    let mut idx: Vec<usize> = (0..n).collect();
    if signed < 0.0 {
        idx.reverse();
    }
    let mut tris = Vec::with_capacity(n - 2);
    let mut guard = 0usize;
    while idx.len() > 3 && guard <= n * n {
        guard += 1;
        let m = idx.len();
        let mut clipped = false;
        for i in 0..m {
            let (ia, ib, ic) = (idx[(i + m - 1) % m], idx[i], idx[(i + 1) % m]);
            let (a, b, c) = (poly[ia], poly[ib], poly[ic]);
            if cross2(b[0] - a[0], b[2] - a[2], c[0] - b[0], c[2] - b[2]) <= 1e-9 {
                continue;
            }
            let mut ear = true;
            for &j in &idx {
                if j == ia || j == ib || j == ic {
                    continue;
                }
                if crate::point_in_poly_xz(&[a, b, c], poly[j])
                    && !same_xz(poly[j], a)
                    && !same_xz(poly[j], b)
                    && !same_xz(poly[j], c)
                {
                    ear = false;
                    break;
                }
            }
            if ear {
                tris.push([a, b, c]);
                idx.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped {
            break;
        }
    }
    if idx.len() == 3 {
        tris.push([poly[idx[0]], poly[idx[1]], poly[idx[2]]]);
    } else if idx.len() > 3 {
        // Degenerate remainder: fan from the first remaining vertex.
        for i in 1..idx.len() - 1 {
            tris.push([poly[idx[0]], poly[idx[i]], poly[idx[i + 1]]]);
        }
    }
    tris
}

fn same_xz(a: V3, b: V3) -> bool {
    (a[0] - b[0]).abs() <= 1e-9 && (a[2] - b[2]).abs() <= 1e-9
}

/// Mark polygons whose centroid falls inside an axis-aligned box.
pub fn mark_box_area(mesh: &mut PolyMesh, bmin: V3, bmax: V3, area: u8) {
    let centroids: Vec<V3> = mesh.polys.iter().map(|p| poly_centroid(mesh, p)).collect();
    for (poly, c) in mesh.polys.iter_mut().zip(centroids) {
        let c = &c;
        if (bmin[0]..=bmax[0]).contains(&c[0])
            && (bmin[1]..=bmax[1]).contains(&c[1])
            && (bmin[2]..=bmax[2]).contains(&c[2])
        {
            poly.area = area;
        }
    }
}

/// Mark polygons whose centroid falls inside a vertical cylinder.
pub fn mark_cylinder_area(mesh: &mut PolyMesh, center: V3, radius: f32, height: f32, area: u8) {
    let centroids: Vec<V3> = mesh.polys.iter().map(|p| poly_centroid(mesh, p)).collect();
    for (poly, c) in mesh.polys.iter_mut().zip(centroids) {
        let c = &c;
        let d2 = (c[0] - center[0]).powi(2) + (c[2] - center[2]).powi(2);
        if d2 <= radius * radius && (c[1] - center[1]).abs() <= height * 0.5 {
            poly.area = area;
        }
    }
}

/// Mark polygons whose centroid falls inside a convex x/z polygon
/// extruded over `y_range`.
pub fn mark_convex_area(mesh: &mut PolyMesh, hull_xz: &[V3], y_range: (f32, f32), area: u8) {
    let centroids: Vec<V3> = mesh.polys.iter().map(|p| poly_centroid(mesh, p)).collect();
    for (poly, c) in mesh.polys.iter_mut().zip(centroids) {
        let c = &c;
        if (y_range.0..=y_range.1).contains(&c[1]) && crate::point_in_poly_xz(hull_xz, *c) {
            poly.area = area;
        }
    }
}

/// Centroid of a polygon in the poly mesh.
pub fn poly_centroid(mesh: &PolyMesh, poly: &Poly) -> V3 {
    let mut c = [0.0f32; 3];
    for &vi in &poly.verts {
        let v = mesh.verts[vi as usize];
        c[0] += v[0];
        c[1] += v[1];
        c[2] += v[2];
    }
    let n = poly.verts.len().max(1) as f32;
    [c[0] / n, c[1] / n, c[2] / n]
}

/// Full generation pipeline with a chosen region method.
pub fn build_poly_mesh_from_mesh(
    mesh: &TriMesh,
    cfg: &Config,
    method: RegionMethod,
) -> Result<PolyMesh> {
    cfg.validate()?;
    let tris = mesh.validate()?;
    if tris == 0 {
        return err("LNAV-EMPTY-MESH", "mesh has no triangles");
    }
    let mut areas = vec![AREA_NULL; tris];
    mark_walkable_triangles(mesh, cfg.walkable_slope_deg, &mut areas);
    let mut hf = rasterize(mesh, &areas, cfg)?;
    filter_spans(&mut hf, cfg);
    let mut chf = build_compact(&hf, cfg);
    segment_regions(&mut chf, cfg, method);
    let contours = build_contours(&chf, cfg);
    build_poly_mesh(&contours, mesh, cfg)
}
