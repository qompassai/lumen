//! Generation pipeline: mesh -> heightfield -> filters -> compact
//! heightfield -> regions -> contours -> polygon mesh + detail mesh.

use crate::limits;
use crate::{AREA_GROUND, AREA_NULL, Config, Result, TriMesh, V3, cross, err, sub};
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
    /// Span top voxel per flat span.
    y: Vec<u32>,
    /// Region id per flat span.
    reg: Vec<u32>,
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
        let mut y = Vec::with_capacity(total);
        let mut reg = Vec::with_capacity(total);
        for col in &chf.spans {
            for s in col {
                area.push(s.area);
                y.push(s.y);
                reg.push(s.reg);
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
            y,
            reg,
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

/// A traced region contour, in heightfield grid space.
///
/// Round 3: this type is a faithful port of upstream `rcContour`
/// (RecastContour.cpp, pinned oracle commit b4acaf06). The round-1/2
/// type carried one world-space loop per region with holes bridged
/// into it, which cannot represent what upstream produces: a region
/// may yield several contours, a contour may be a *hole* loop of its
/// region (merged into the region's outline by `mergeRegionHoles`),
/// and a region whose simplified loop collapses below three vertices
/// (the thin enclosed strips 88/89/92 on the parity fixture) yields
/// no contour at all. Vertices are four grid ints per point
/// `(x, y, z, r)`: `y` is a voxel height and `r` packs the neighbour
/// region id in the low 16 bits plus the border-vertex / area-border
/// flags, exactly as upstream packs them.
#[derive(Debug, Clone, PartialEq)]
pub struct Contour {
    /// Region id this contour bounds.
    pub region: u32,
    /// Area id of the region.
    pub area: u8,
    /// Simplified contour vertices, four grid ints per vertex.
    pub verts: Vec<[i32; 4]>,
    /// Raw contour vertices, four grid ints per vertex.
    pub raw: Vec<[i32; 4]>,
}

/// Upstream `RC_BORDER_VERTEX`: the vertex lies on a tile border and
/// is removed again by the poly-mesh build.
const RC_BORDER_VERTEX: i32 = 0x10000;
/// Upstream `RC_AREA_BORDER`: the edge after the vertex borders a
/// different area id.
const RC_AREA_BORDER: i32 = 0x20000;
/// Upstream `RC_CONTOUR_REG_MASK`: the neighbour-region part of the
/// packed fourth contour int.
const RC_CONTOUR_REG_MASK: i32 = 0xffff;
/// Upstream `RC_CONTOUR_TESS_WALL_EDGES` (the `rcBuildContours`
/// default build flag).
const CONTOUR_TESS_WALL_EDGES: i32 = 0x01;
/// Upstream `RC_CONTOUR_TESS_AREA_EDGES`.
const CONTOUR_TESS_AREA_EDGES: i32 = 0x02;

/// Upstream `getCornerHeight`: the corner height is the maximum span
/// top over the spans touching the corner in direction `dir` /
/// `dir+1`; the corner is a border vertex when two same exterior
/// (border-region) cells in a row are followed by two interior cells
/// of one area, with no zero region among the four.
fn get_corner_height(flat: &FlatChf, x: i64, z: i64, ci: usize, f: usize, dir: usize) -> (i32, bool) {
    let _ = (x, z);
    let mut ch = flat.y[f] as i32;
    let dirp = (dir + 1) & 0x3;
    let mut regs = [0u32; 4];
    regs[0] = flat.reg[f] | ((flat.area[f] as u32) << 16);
    if let Some(ai) = flat.nei(f, ci, dir) {
        ch = ch.max(flat.y[ai] as i32);
        regs[1] = flat.reg[ai] | ((flat.area[ai] as u32) << 16);
        let aci = flat.ncol(ci, dir);
        if let Some(ai2) = flat.nei(ai, aci, dirp) {
            ch = ch.max(flat.y[ai2] as i32);
            regs[2] = flat.reg[ai2] | ((flat.area[ai2] as u32) << 16);
        }
    }
    if let Some(ai) = flat.nei(f, ci, dirp) {
        ch = ch.max(flat.y[ai] as i32);
        regs[3] = flat.reg[ai] | ((flat.area[ai] as u32) << 16);
        let aci = flat.ncol(ci, dirp);
        if let Some(ai2) = flat.nei(ai, aci, dir) {
            ch = ch.max(flat.y[ai2] as i32);
            regs[2] = flat.reg[ai2] | ((flat.area[ai2] as u32) << 16);
        }
    }
    let mut is_border_vertex = false;
    for j in 0..4 {
        let (a, b, c, d) = (j, (j + 1) & 0x3, (j + 2) & 0x3, (j + 3) & 0x3);
        let two_same_exts = (regs[a] & regs[b] & BORDER_REG) != 0 && regs[a] == regs[b];
        let two_ints = ((regs[c] | regs[d]) & BORDER_REG) == 0;
        let ints_same_area = (regs[c] >> 16) == (regs[d] >> 16);
        let no_zeros = regs[a] != 0 && regs[b] != 0 && regs[c] != 0 && regs[d] != 0;
        if two_same_exts && two_ints && ints_same_area && no_zeros {
            is_border_vertex = true;
            break;
        }
    }
    (ch, is_border_vertex)
}

/// Upstream `walkContour`: walk one boundary loop of the span at
/// `(x, z)` / flat index `f`, consuming visited edges from `flags`.
#[allow(clippy::too_many_arguments)]
fn trace_contour(
    flat: &FlatChf,
    x0: i64,
    z0: i64,
    ci0: usize,
    f0: usize,
    flags: &mut [u8],
    points: &mut Vec<[i32; 4]>,
) {
    let mut dir = 0usize;
    while (flags[f0] & (1 << dir)) == 0 {
        dir += 1;
    }
    let start_dir = dir;
    let start_f = f0;
    let area = flat.area[f0];
    let (mut x, mut z, mut ci, mut f) = (x0, z0, ci0, f0);
    let mut iter = 0i32;
    loop {
        iter += 1;
        if iter >= 40000 {
            break;
        }
        if (flags[f] & (1 << dir)) != 0 {
            let (py, is_border_vertex) = get_corner_height(flat, x, z, ci, f, dir);
            let mut px = x;
            let mut pz = z;
            match dir {
                0 => pz += 1,
                1 => {
                    px += 1;
                    pz += 1;
                }
                2 => px += 1,
                _ => {}
            }
            let mut r = 0i32;
            if let Some(ai) = flat.nei(f, ci, dir) {
                r = flat.reg[ai] as i32;
                if area != flat.area[ai] {
                    r |= RC_AREA_BORDER;
                }
            }
            if is_border_vertex {
                r |= RC_BORDER_VERTEX;
            }
            points.push([px as i32, py, pz as i32, r]);
            flags[f] &= !(1 << dir);
            dir = (dir + 1) & 0x3;
        } else {
            let Some(ai) = flat.nei(f, ci, dir) else {
                return;
            };
            let nci = flat.ncol(ci, dir);
            x += UDX[dir];
            z += UDZ[dir];
            ci = nci;
            f = ai;
            dir = (dir + 3) & 0x3;
        }
        if f == start_f && dir == start_dir {
            break;
        }
    }
}

/// Upstream `distancePtSeg` (2D, squared distance, integer inputs).
fn distance_pt_seg_2d(x: i32, z: i32, px: i32, pz: i32, qx: i32, qz: i32) -> f32 {
    let pqx = (qx - px) as f32;
    let pqz = (qz - pz) as f32;
    let dx = (x - px) as f32;
    let dz = (z - pz) as f32;
    let d = pqx * pqx + pqz * pqz;
    let mut t = pqx * dx + pqz * dz;
    if d > 0.0 {
        t /= d;
    }
    let t = t.clamp(0.0, 1.0);
    let dx = px as f32 + t * pqx - x as f32;
    let dz = pz as f32 + t * pqz - z as f32;
    dx * dx + dz * dz
}

/// Upstream `simplifyContour`: seed the simplified loop with every
/// raw point where the neighbour region or area-border flag changes
/// (or, with no connections at all, with the lower-left and
/// upper-right raw points), then subdivide segments at their maximum
/// deviation point until every raw point is within `max_error`
/// (grid units) of the simplified loop; finally split over-long
/// wall/area edges at their raw midpoint. The fourth int of a
/// simplified point is its raw index during the process and is
/// rewritten at the end to the packed neighbour/flags form.
pub fn simplify_contour(
    points: &[[i32; 4]],
    max_error: f32,
    max_edge_len: i32,
    build_flags: i32,
) -> Vec<[i32; 4]> {
    let pn = points.len();
    if pn == 0 {
        return Vec::new();
    }
    let mut simplified: Vec<[i32; 4]> = Vec::new();
    let has_connections = points
        .iter()
        .any(|p| (p[3] & RC_CONTOUR_REG_MASK) != 0);
    if has_connections {
        for i in 0..pn {
            let ii = (i + 1) % pn;
            let different_regs =
                (points[i][3] & RC_CONTOUR_REG_MASK) != (points[ii][3] & RC_CONTOUR_REG_MASK);
            let area_borders =
                (points[i][3] & RC_AREA_BORDER) != (points[ii][3] & RC_AREA_BORDER);
            if different_regs || area_borders {
                simplified.push([points[i][0], points[i][1], points[i][2], i as i32]);
            }
        }
    }
    if simplified.is_empty() {
        let (mut llx, mut lly, mut llz, mut lli) =
            (points[0][0], points[0][1], points[0][2], 0usize);
        let (mut urx, mut ury, mut urz, mut uri) =
            (points[0][0], points[0][1], points[0][2], 0usize);
        for (i, p) in points.iter().enumerate() {
            let (x, y, z) = (p[0], p[1], p[2]);
            if x < llx || (x == llx && z < llz) {
                llx = x;
                lly = y;
                llz = z;
                lli = i;
            }
            if x > urx || (x == urx && z > urz) {
                urx = x;
                ury = y;
                urz = z;
                uri = i;
            }
        }
        simplified.push([llx, lly, llz, lli as i32]);
        simplified.push([urx, ury, urz, uri as i32]);
    }
    // Subdivide until all raw points are within the error bound.
    let mut i = 0usize;
    while i < simplified.len() {
        let ii = (i + 1) % simplified.len();
        let (mut ax, mut az) = (simplified[i][0], simplified[i][2]);
        let ai = simplified[i][3];
        let (mut bx, mut bz) = (simplified[ii][0], simplified[ii][2]);
        let bi = simplified[ii][3];
        let mut maxd = 0.0f32;
        let mut maxi = -1i32;
        let (cinc, mut ci, endi);
        if bx > ax || (bx == ax && bz > az) {
            cinc = 1i32;
            ci = (ai + cinc) % pn as i32;
            endi = bi;
        } else {
            cinc = pn as i32 - 1;
            ci = (bi + cinc) % pn as i32;
            endi = ai;
            std::mem::swap(&mut ax, &mut bx);
            std::mem::swap(&mut az, &mut bz);
        }
        if (points[ci as usize][3] & RC_CONTOUR_REG_MASK) == 0
            || (points[ci as usize][3] & RC_AREA_BORDER) != 0
        {
            while ci != endi {
                let d = distance_pt_seg_2d(
                    points[ci as usize][0],
                    points[ci as usize][2],
                    ax,
                    az,
                    bx,
                    bz,
                );
                if d > maxd {
                    maxd = d;
                    maxi = ci;
                }
                ci = (ci + cinc) % pn as i32;
            }
        }
        if maxi != -1 && maxd > (max_error * max_error) {
            simplified.insert(
                i + 1,
                [
                    points[maxi as usize][0],
                    points[maxi as usize][1],
                    points[maxi as usize][2],
                    maxi,
                ],
            );
        } else {
            i += 1;
        }
    }
    // Split too long edges.
    if max_edge_len > 0 && (build_flags & (CONTOUR_TESS_WALL_EDGES | CONTOUR_TESS_AREA_EDGES)) != 0
    {
        let mut i = 0usize;
        while i < simplified.len() {
            let ii = (i + 1) % simplified.len();
            let (ax, az) = (simplified[i][0], simplified[i][2]);
            let ai = simplified[i][3];
            let (bx, bz) = (simplified[ii][0], simplified[ii][2]);
            let bi = simplified[ii][3];
            let mut maxi = -1i32;
            let ci = (ai + 1) % pn as i32;
            let mut tess = false;
            if (build_flags & CONTOUR_TESS_WALL_EDGES) != 0
                && (points[ci as usize][3] & RC_CONTOUR_REG_MASK) == 0
            {
                tess = true;
            }
            if (build_flags & CONTOUR_TESS_AREA_EDGES) != 0
                && (points[ci as usize][3] & RC_AREA_BORDER) != 0
            {
                tess = true;
            }
            if tess {
                let dx = bx - ax;
                let dz = bz - az;
                if dx * dx + dz * dz > max_edge_len * max_edge_len {
                    let n = if bi < ai {
                        bi + pn as i32 - ai
                    } else {
                        bi - ai
                    };
                    if n > 1 {
                        if bx > ax || (bx == ax && bz > az) {
                            maxi = (ai + n / 2) % pn as i32;
                        } else {
                            maxi = (ai + (n + 1) / 2) % pn as i32;
                        }
                    }
                }
            }
            if maxi != -1 {
                simplified.insert(
                    i + 1,
                    [
                        points[maxi as usize][0],
                        points[maxi as usize][1],
                        points[maxi as usize][2],
                        maxi,
                    ],
                );
            } else {
                i += 1;
            }
        }
    }
    for s in simplified.iter_mut() {
        let ai = (s[3] + 1) % pn as i32;
        let bi = s[3];
        s[3] = (points[ai as usize][3] & (RC_CONTOUR_REG_MASK | RC_AREA_BORDER))
            | (points[bi as usize][3] & RC_BORDER_VERTEX);
    }
    simplified
}

/// Upstream `calcAreaOfPolygon2D`: twice the signed area, halved
/// with the upstream `(area + 1) / 2` rounding; only the sign is
/// consumed (negative winding marks a hole).
fn calc_area_of_polygon_2d(verts: &[[i32; 4]]) -> i32 {
    let n = verts.len();
    let mut area = 0i64;
    for i in 0..n {
        let j = if i == 0 { n - 1 } else { i - 1 };
        area += i64::from(verts[i][0]) * i64::from(verts[j][2])
            - i64::from(verts[j][0]) * i64::from(verts[i][2]);
    }
    ((area + 1) / 2) as i32
}

fn prev_i(i: usize, n: usize) -> usize {
    if i == 0 {
        n - 1
    } else {
        i - 1
    }
}

fn next_i(i: usize, n: usize) -> usize {
    if i + 1 < n {
        i + 1
    } else {
        0
    }
}

/// Upstream `area2` over grid contour points (x/z only).
fn area2(a: &[i32; 4], b: &[i32; 4], c: &[i32; 4]) -> i32 {
    (b[0] - a[0]) * (c[2] - a[2]) - (c[0] - a[0]) * (b[2] - a[2])
}

fn left_p(a: &[i32; 4], b: &[i32; 4], c: &[i32; 4]) -> bool {
    area2(a, b, c) < 0
}

fn left_on_p(a: &[i32; 4], b: &[i32; 4], c: &[i32; 4]) -> bool {
    area2(a, b, c) <= 0
}

fn collinear_p(a: &[i32; 4], b: &[i32; 4], c: &[i32; 4]) -> bool {
    area2(a, b, c) == 0
}

fn intersect_prop(a: &[i32; 4], b: &[i32; 4], c: &[i32; 4], d: &[i32; 4]) -> bool {
    if collinear_p(a, b, c) || collinear_p(a, b, d) || collinear_p(c, d, a) || collinear_p(c, d, b) {
        return false;
    }
    (left_p(a, b, c) ^ left_p(a, b, d)) && (left_p(c, d, a) ^ left_p(c, d, b))
}

fn between_p(a: &[i32; 4], b: &[i32; 4], c: &[i32; 4]) -> bool {
    if !collinear_p(a, b, c) {
        return false;
    }
    if a[0] != b[0] {
        ((a[0] <= c[0]) && (c[0] <= b[0])) || ((a[0] >= c[0]) && (c[0] >= b[0]))
    } else {
        ((a[2] <= c[2]) && (c[2] <= b[2])) || ((a[2] >= c[2]) && (c[2] >= b[2]))
    }
}

fn intersect_p(a: &[i32; 4], b: &[i32; 4], c: &[i32; 4], d: &[i32; 4]) -> bool {
    if intersect_prop(a, b, c, d) {
        return true;
    }
    between_p(a, b, c) || between_p(a, b, d) || between_p(c, d, a) || between_p(c, d, b)
}

fn vequal_p(a: &[i32; 4], b: &[i32; 4]) -> bool {
    a[0] == b[0] && a[2] == b[2]
}

/// Upstream `intersectSegContour`: does segment `d0..d1` intersect
/// any edge of the contour `verts`, skipping edges incident to
/// vertex index `i` (negative skips nothing)?
fn intersect_seg_contour(d0: &[i32; 4], d1: &[i32; 4], i: i32, verts: &[[i32; 4]]) -> bool {
    let n = verts.len();
    for k in 0..n {
        let k1 = next_i(k, n);
        if i == k as i32 || i == k1 as i32 {
            continue;
        }
        let p0 = &verts[k];
        let p1 = &verts[k1];
        if vequal_p(d0, p0) || vequal_p(d1, p0) || vequal_p(d0, p1) || vequal_p(d1, p1) {
            continue;
        }
        if intersect_p(d0, d1, p0, p1) {
            return true;
        }
    }
    false
}

/// Upstream contour `inCone` (the RecastContour.cpp variant, over a
/// raw vertex, not an index).
fn in_cone_pt(i: usize, verts: &[[i32; 4]], pj: &[i32; 4]) -> bool {
    let n = verts.len();
    let pi = &verts[i];
    let pi1 = &verts[next_i(i, n)];
    let pin1 = &verts[prev_i(i, n)];
    if left_on_p(pin1, pi, pi1) {
        return left_p(pi, pj, pin1) && left_p(pj, pi, pi1);
    }
    !(left_on_p(pi, pj, pi1) && left_on_p(pj, pi, pin1))
}

/// Upstream `removeDegenerateSegments`: drop points equal in x/z
/// to their successor.
fn remove_degenerate_segments(simplified: &mut Vec<[i32; 4]>) {
    let mut npts = simplified.len();
    let mut i = 0usize;
    while i < npts {
        let ni = next_i(i, npts);
        if vequal_p(&simplified[i], &simplified[ni]) {
            simplified.remove(i);
            npts -= 1;
        }
        i += 1;
    }
}

/// Upstream `mergeContours`: splice contour `b` into contour `a`
/// at vertices `ia` / `ib`; `b` is emptied.
fn merge_contours(contours: &mut [Contour], a: usize, b: usize, ia: usize, ib: usize) {
    if a == b {
        return;
    }
    let bverts = contours[b].verts.clone();
    let av = contours[a].verts.clone();
    let mut verts: Vec<[i32; 4]> = Vec::with_capacity(av.len() + bverts.len() + 2);
    for i in 0..=av.len() {
        verts.push(av[(ia + i) % av.len()]);
    }
    for i in 0..=bverts.len() {
        verts.push(bverts[(ib + i) % bverts.len()]);
    }
    contours[a].verts = verts;
    contours[b].verts = Vec::new();
}

/// Upstream `findLeftMostVertex`.
fn find_leftmost_vertex(contour: &Contour) -> (i32, i32, usize) {
    let mut minx = contour.verts[0][0];
    let mut minz = contour.verts[0][2];
    let mut leftmost = 0usize;
    for (i, v) in contour.verts.iter().enumerate().skip(1) {
        if v[0] < minx || (v[0] == minx && v[2] < minz) {
            minx = v[0];
            minz = v[2];
            leftmost = i;
        }
    }
    (minx, minz, leftmost)
}

/// Upstream `mergeRegionHoles`: merge a region's hole contours
/// into its outline, holes in left-to-right order, each through
/// the shortest non-intersecting diagonal from a hole vertex that
/// lies in the cone of an outline vertex.
///
/// One upstream read is not reproduced: the intersection test
/// passes `diags[i].vert` (the *hole* index applied to the
/// diagonal array) as the skip vertex, which reads past the
/// populated diagonals when a hole has few candidates. We pass
/// the diagonal slot at the hole's position when one exists and
/// skip nothing otherwise; the parity fixture walks no hole
/// contours at any arm, so this path is fidelity-bounded, not
/// number-tuned.
fn merge_region_holes(contours: &mut [Contour], outline: usize, holes: Vec<usize>) {
    // Sort holes from left to right.
    let mut hole_info: Vec<(i32, i32, usize, usize)> = holes
        .iter()
        .map(|&hi| {
            let (minx, minz, leftmost) = find_leftmost_vertex(&contours[hi]);
            (minx, minz, leftmost, hi)
        })
        .collect();
    hole_info.sort_by(|a, b| {
        if a.0 == b.0 {
            a.1.cmp(&b.1)
        } else {
            a.0.cmp(&b.0)
        }
    });
    let nholes = hole_info.len();
    for (hpos, &(_, _, leftmost0, hole_idx)) in hole_info.iter().enumerate() {
        let mut index = -1i32;
        let mut best_vertex = leftmost0;
        let hole_nverts = contours[hole_idx].verts.len();
        for _ in 0..hole_nverts {
            // Find potential diagonals.
            let mut diags: Vec<(usize, i32)> = Vec::new();
            {
                let corner = contours[hole_idx].verts[best_vertex];
                let outline_verts = contours[outline].verts.clone();
                for j in 0..outline_verts.len() {
                    if in_cone_pt(j, &outline_verts, &corner) {
                        let dx = outline_verts[j][0] - corner[0];
                        let dz = outline_verts[j][2] - corner[2];
                        diags.push((j, dx * dx + dz * dz));
                    }
                }
            }
            diags.sort_by_key(|&(_, d)| d);
            index = -1;
            for &(vert, _) in &diags {
                let pt = contours[outline].verts[vert];
                let corner = contours[hole_idx].verts[best_vertex];
                let skip = if hpos < diags.len() {
                    diags[hpos].0 as i32
                } else {
                    -1
                };
                let outline_clone = contours[outline].verts.clone();
                let mut intersect = intersect_seg_contour(&pt, &corner, skip, &outline_clone);
                for &(_, _, _, other) in hole_info.iter().skip(hpos) {
                    if intersect {
                        break;
                    }
                    let hv = contours[other].verts.clone();
                    intersect |= intersect_seg_contour(&pt, &corner, -1, &hv);
                }
                let _ = nholes;
                if !intersect {
                    index = vert as i32;
                    break;
                }
            }
            if index != -1 {
                break;
            }
            best_vertex = (best_vertex + 1) % hole_nverts;
        }
        if index == -1 {
            continue;
        }
        merge_contours(contours, outline, hole_idx, index as usize, best_vertex);
    }
}

/// Build all region contours: upstream `rcBuildContours` with the
/// default build flag `RC_CONTOUR_TESS_WALL_EDGES`. The error bound
/// is in grid units and the edge-length cap converts from world
/// units exactly as the oracle harness converts it
/// (`(int)(edgeLen / cs)`); border size is zero in lumen builds.
pub fn build_contours(chf: &CompactHeightfield, cfg: &Config) -> Vec<Contour> {
    let flat = FlatChf::build(chf);
    let (w, h) = (flat.w, flat.h);
    let total = flat.area.len();
    let mut flags = vec![0u8; total];
    for z in 0..h {
        for x in 0..w {
            let ci = x + z * w;
            for si in 0..flat.counts[ci] {
                let f = flat.offsets[ci] + si;
                let reg = flat.reg[f];
                if reg == 0 || (reg & BORDER_REG) != 0 {
                    flags[f] = 0;
                    continue;
                }
                let mut res = 0u8;
                for dir in 0..4 {
                    let mut r = 0u32;
                    if let Some(ai) = flat.nei(f, ci, dir) {
                        r = flat.reg[ai];
                    }
                    if r == reg {
                        res |= 1 << dir;
                    }
                }
                flags[f] = res ^ 0xf;
            }
        }
    }
    let max_edge_len = (cfg.max_edge_len / cfg.cell_size) as i32;
    let mut contours: Vec<Contour> = Vec::new();
    let mut verts: Vec<[i32; 4]> = Vec::with_capacity(256);
    for z in 0..h {
        for x in 0..w {
            let ci = x + z * w;
            for si in 0..flat.counts[ci] {
                let f = flat.offsets[ci] + si;
                if flags[f] == 0 || flags[f] == 0xf {
                    flags[f] = 0;
                    continue;
                }
                let reg = flat.reg[f];
                if reg == 0 || (reg & BORDER_REG) != 0 {
                    continue;
                }
                let area = flat.area[f];
                verts.clear();
                trace_contour(&flat, x as i64, z as i64, ci, f, &mut flags, &mut verts);
                let mut simplified = simplify_contour(
                    &verts,
                    cfg.max_simplification_error,
                    max_edge_len,
                    CONTOUR_TESS_WALL_EDGES,
                );
                remove_degenerate_segments(&mut simplified);
                if simplified.len() >= 3 {
                    contours.push(Contour {
                        region: reg,
                        area,
                        verts: simplified,
                        raw: verts.clone(),
                    });
                }
            }
        }
    }
    // Merge holes into their region's outline, if any.
    if !contours.is_empty() {
        let winding: Vec<i32> = contours
            .iter()
            .map(|c| {
                if calc_area_of_polygon_2d(&c.verts) < 0 {
                    -1
                } else {
                    1
                }
            })
            .collect();
        if winding.iter().any(|&w| w < 0) {
            let mut outlines: BTreeMap<u32, usize> = BTreeMap::new();
            let mut holes: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
            for (i, c) in contours.iter().enumerate() {
                if winding[i] > 0 {
                    outlines.insert(c.region, i);
                } else {
                    holes.entry(c.region).or_default().push(i);
                }
            }
            for (reg, hole_idxs) in holes {
                if let Some(&oi) = outlines.get(&reg) {
                    merge_region_holes(&mut contours, oi, hole_idxs);
                }
            }
        }
    }
    contours
}

// ---------------------------------------------------------------------
// Faithful ports of the upstream Recast poly-mesh machinery
// (RecastMesh.cpp, pinned oracle commit b4acaf06): the ear-clipping
// triangulator over grid contours, the best-value convex merge, the
// border-vertex removal with hole re-triangulation, and the edge
// adjacency build. Internal vertices are grid `u16` triples and
// polygons are `nvp`-wide rows padded with `RC_MESH_NULL_IDX`,
// exactly as upstream lays them out; conversion to world space
// happens once, at the end of `build_poly_mesh`.
// ---------------------------------------------------------------------

/// Upstream `RC_MESH_NULL_IDX`.
const MESH_NULL: u16 = 0xffff;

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
    /// Shared vertex list (world space).
    pub verts: Vec<V3>,
    /// Polygons.
    pub polys: Vec<Poly>,
    /// Detail sub-mesh per polygon, in `polys` order:
    /// `(detail vertex base, detail vertex count, detail triangle
    /// base, detail triangle count)` — upstream `rcPolyMeshDetail`
    /// `meshes` rows.
    pub detail_meshes: Vec<[u32; 4]>,
    /// Detail-mesh vertices (world space).
    pub detail_verts: Vec<V3>,
    /// Detail-mesh triangles: three vertex indices local to the
    /// sub-mesh, plus the upstream detail edge-flag byte.
    pub detail_tris: Vec<[u8; 4]>,
}

/// Working poly mesh in grid space (upstream `rcPolyMesh` layout).
struct GridMesh {
    verts: Vec<[u16; 3]>,
    /// `nvp`-wide vertex rows padded with `MESH_NULL`.
    polys: Vec<Vec<u16>>,
    regs: Vec<u32>,
    areas: Vec<u8>,
    nvp: usize,
}

fn count_poly_verts(p: &[u16]) -> usize {
    p.iter().position(|&v| v == MESH_NULL).unwrap_or(p.len())
}

/// Upstream `computeVertexHash` (bucket count 4096).
fn vertex_hash(x: u16, y: u16, z: u16) -> usize {
    let n = 0x8da6b343u32
        .wrapping_mul(u32::from(x))
        .wrapping_add(0xd8163841u32.wrapping_mul(u32::from(y)))
        .wrapping_add(0xcb1ab31fu32.wrapping_mul(u32::from(z)));
    (n & (4096 - 1)) as usize
}

/// Upstream `addVertex`: an existing vertex matches on x/z exactly
/// and on y within two voxels (the hash itself ignores y).
fn add_vertex(
    x: u16,
    y: u16,
    z: u16,
    verts: &mut Vec<[u16; 3]>,
    first_vert: &mut [i32],
    next_vert: &mut Vec<i32>,
) -> u16 {
    let bucket = vertex_hash(x, 0, z);
    let mut i = first_vert[bucket];
    while i != -1 {
        let v = verts[i as usize];
        if v[0] == x && (i32::from(v[1]) - i32::from(y)).abs() <= 2 && v[2] == z {
            return i as u16;
        }
        i = next_vert[i as usize];
    }
    let id = verts.len();
    verts.push([x, y, z]);
    if next_vert.len() <= id {
        next_vert.resize(id + 1, 0);
    }
    next_vert[id] = first_vert[bucket];
    first_vert[bucket] = id as i32;
    id as u16
}

/// Upstream `diagonalie` over contour indices (flag bit masked).
fn diagonalie(i: usize, j: usize, verts: &[[i32; 4]], indices: &[u32]) -> bool {
    let n = indices.len();
    let d0 = &verts[(indices[i] & 0x0fff_ffff) as usize];
    let d1 = &verts[(indices[j] & 0x0fff_ffff) as usize];
    for k in 0..n {
        let k1 = next_i(k, n);
        if !((k == i) || (k1 == i) || (k == j) || (k1 == j)) {
            let p0 = &verts[(indices[k] & 0x0fff_ffff) as usize];
            let p1 = &verts[(indices[k1] & 0x0fff_ffff) as usize];
            if vequal_p(d0, p0) || vequal_p(d1, p0) || vequal_p(d0, p1) || vequal_p(d1, p1) {
                continue;
            }
            if intersect_p(d0, d1, p0, p1) {
                return false;
            }
        }
    }
    true
}

fn in_cone_idx(i: usize, j: usize, verts: &[[i32; 4]], indices: &[u32]) -> bool {
    let n = indices.len();
    let pi = &verts[(indices[i] & 0x0fff_ffff) as usize];
    let pj = &verts[(indices[j] & 0x0fff_ffff) as usize];
    let pi1 = &verts[(indices[next_i(i, n)] & 0x0fff_ffff) as usize];
    let pin1 = &verts[(indices[prev_i(i, n)] & 0x0fff_ffff) as usize];
    if left_on_p(pin1, pi, pi1) {
        return left_p(pi, pj, pin1) && left_p(pj, pi, pi1);
    }
    !(left_on_p(pi, pj, pi1) && left_on_p(pj, pi, pin1))
}

fn diagonal(i: usize, j: usize, verts: &[[i32; 4]], indices: &[u32]) -> bool {
    in_cone_idx(i, j, verts, indices) && diagonalie(i, j, verts, indices)
}

fn diagonalie_loose(i: usize, j: usize, verts: &[[i32; 4]], indices: &[u32]) -> bool {
    let n = indices.len();
    let d0 = &verts[(indices[i] & 0x0fff_ffff) as usize];
    let d1 = &verts[(indices[j] & 0x0fff_ffff) as usize];
    for k in 0..n {
        let k1 = next_i(k, n);
        if !((k == i) || (k1 == i) || (k == j) || (k1 == j)) {
            let p0 = &verts[(indices[k] & 0x0fff_ffff) as usize];
            let p1 = &verts[(indices[k1] & 0x0fff_ffff) as usize];
            if vequal_p(d0, p0) || vequal_p(d1, p0) || vequal_p(d0, p1) || vequal_p(d1, p1) {
                continue;
            }
            if intersect_prop(d0, d1, p0, p1) {
                return false;
            }
        }
    }
    true
}

fn in_cone_loose(i: usize, j: usize, verts: &[[i32; 4]], indices: &[u32]) -> bool {
    let n = indices.len();
    let pi = &verts[(indices[i] & 0x0fff_ffff) as usize];
    let pj = &verts[(indices[j] & 0x0fff_ffff) as usize];
    let pi1 = &verts[(indices[next_i(i, n)] & 0x0fff_ffff) as usize];
    let pin1 = &verts[(indices[prev_i(i, n)] & 0x0fff_ffff) as usize];
    if left_on_p(pin1, pi, pi1) {
        return left_on_p(pi, pj, pin1) && left_on_p(pj, pi, pi1);
    }
    !(left_on_p(pi, pj, pi1) && left_on_p(pj, pi, pin1))
}

fn diagonal_loose(i: usize, j: usize, verts: &[[i32; 4]], indices: &[u32]) -> bool {
    in_cone_loose(i, j, verts, indices) && diagonalie_loose(i, j, verts, indices)
}

/// Upstream `triangulate` (RecastMesh.cpp): shortest-ear clipping
/// with the loose-diagonal recovery. Returns the triangles as local
/// contour indices; a failed triangulation returns the triangles
/// gathered so far with `bad` set (upstream returns `-ntris`).
fn triangulate_contour(verts: &[[i32; 4]], indices: &mut Vec<u32>) -> (Vec<[i32; 3]>, bool) {
    let mut tris: Vec<[i32; 3]> = Vec::new();
    let mut n = indices.len();
    for i in 0..n {
        let i1 = next_i(i, n);
        let i2 = next_i(i1, n);
        if diagonal(i, i2, verts, indices) {
            indices[i1] |= 0x8000_0000;
        }
    }
    while n > 3 {
        let mut min_len = -1i32;
        let mut mini = -1i32;
        for i in 0..n {
            let i1 = next_i(i, n);
            if (indices[i1] & 0x8000_0000) != 0 {
                let p0 = &verts[(indices[i] & 0x0fff_ffff) as usize];
                let p2 = &verts[(indices[next_i(i1, n)] & 0x0fff_ffff) as usize];
                let dx = p2[0] - p0[0];
                let dy = p2[2] - p0[2];
                let len = dx * dx + dy * dy;
                if min_len < 0 || len < min_len {
                    min_len = len;
                    mini = i as i32;
                }
            }
        }
        if mini == -1 {
            // Loose recovery (overlapping-segment contours).
            min_len = -1;
            mini = -1;
            for i in 0..n {
                let i1 = next_i(i, n);
                let i2 = next_i(i1, n);
                if diagonal_loose(i, i2, verts, indices) {
                    let p0 = &verts[(indices[i] & 0x0fff_ffff) as usize];
                    let p2 = &verts[(indices[next_i(i2, n)] & 0x0fff_ffff) as usize];
                    let dx = p2[0] - p0[0];
                    let dy = p2[2] - p0[2];
                    let len = dx * dx + dy * dy;
                    if min_len < 0 || len < min_len {
                        min_len = len;
                        mini = i as i32;
                    }
                }
            }
            if mini == -1 {
                return (tris, true);
            }
        }
        let i = mini as usize;
        let i1 = next_i(i, n);
        let i2 = next_i(i1, n);
        tris.push([
            (indices[i] & 0x0fff_ffff) as i32,
            (indices[i1] & 0x0fff_ffff) as i32,
            (indices[i2] & 0x0fff_ffff) as i32,
        ]);
        // Remove P[i1].
        indices.remove(i1);
        n -= 1;
        let mut i1m = i1;
        if i1m >= n {
            i1m = 0;
        }
        let im = prev_i(i1m, n);
        if diagonal(prev_i(im, n), i1m, verts, indices) {
            indices[im] |= 0x8000_0000;
        } else {
            indices[im] &= 0x0fff_ffff;
        }
        if diagonal(im, next_i(i1m, n), verts, indices) {
            indices[i1m] |= 0x8000_0000;
        } else {
            indices[i1m] &= 0x0fff_ffff;
        }
    }
    if n == 3 {
        tris.push([
            (indices[0] & 0x0fff_ffff) as i32,
            (indices[1] & 0x0fff_ffff) as i32,
            (indices[2] & 0x0fff_ffff) as i32,
        ]);
    }
    (tris, false)
}

/// Upstream `uleft` over grid mesh vertices.
fn uleft(a: &[u16; 3], b: &[u16; 3], c: &[u16; 3]) -> bool {
    (i32::from(b[0]) - i32::from(a[0])) * (i32::from(c[2]) - i32::from(a[2]))
        - (i32::from(c[0]) - i32::from(a[0])) * (i32::from(b[2]) - i32::from(a[2]))
        < 0
}

/// Upstream `getPolyMergeValue`: the squared shared-edge length
/// when `pa`/`pb` share an edge and the union stays convex and
/// within `nvp`, else -1. Writes the shared edge indices.
fn get_poly_merge_value(
    pa: &[u16],
    pb: &[u16],
    verts: &[[u16; 3]],
    ea_out: &mut i32,
    eb_out: &mut i32,
    nvp: usize,
) -> i32 {
    let na = count_poly_verts(pa);
    let nb = count_poly_verts(pb);
    if na + nb - 2 > nvp {
        return -1;
    }
    let mut ea = -1i32;
    let mut eb = -1i32;
    for i in 0..na {
        let mut va0 = pa[i];
        let mut va1 = pa[(i + 1) % na];
        if va0 > va1 {
            std::mem::swap(&mut va0, &mut va1);
        }
        for j in 0..nb {
            let mut vb0 = pb[j];
            let mut vb1 = pb[(j + 1) % nb];
            if vb0 > vb1 {
                std::mem::swap(&mut vb0, &mut vb1);
            }
            if va0 == vb0 && va1 == vb1 {
                ea = i as i32;
                eb = j as i32;
                break;
            }
        }
    }
    if ea == -1 || eb == -1 {
        return -1;
    }
    let (ea_u, eb_u) = (ea as usize, eb as usize);
    let va = pa[(ea_u + na - 1) % na];
    let vb = pa[ea_u];
    let vc = pb[(eb_u + 2) % nb];
    if !uleft(&verts[va as usize], &verts[vb as usize], &verts[vc as usize]) {
        return -1;
    }
    let va = pb[(eb_u + nb - 1) % nb];
    let vb = pb[eb_u];
    let vc = pa[(ea_u + 2) % na];
    if !uleft(&verts[va as usize], &verts[vb as usize], &verts[vc as usize]) {
        return -1;
    }
    let va = pa[ea_u];
    let vb = pa[(ea_u + 1) % na];
    let dx = i32::from(verts[va as usize][0]) - i32::from(verts[vb as usize][0]);
    let dy = i32::from(verts[va as usize][2]) - i32::from(verts[vb as usize][2]);
    *ea_out = ea;
    *eb_out = eb;
    dx * dx + dy * dy
}

/// Upstream `mergePolyVerts`: rewrite `pa` as the merged loop.
fn merge_poly_verts(pa: &mut [u16], pb: &[u16], ea: usize, eb: usize, nvp: usize) {
    let na = count_poly_verts(pa);
    let nb = count_poly_verts(pb);
    let mut tmp = vec![MESH_NULL; nvp];
    let mut n = 0usize;
    for i in 0..na - 1 {
        tmp[n] = pa[(ea + 1 + i) % na];
        n += 1;
    }
    for i in 0..nb - 1 {
        tmp[n] = pb[(eb + 1 + i) % nb];
        n += 1;
    }
    pa.copy_from_slice(&tmp);
}

/// The shared best-merge loop of upstream `rcBuildPolyMesh` and
/// `removeVertex`: repeatedly fuse the pair with the largest
/// positive merge value. `regs`/`areas` are the caller's parallel
/// arrays for the local polygon list (may be empty when unused).
fn merge_polys_best(polys: &mut Vec<Vec<u16>>, verts: &[[u16; 3]], nvp: usize) {
    if nvp <= 3 {
        return;
    }
    loop {
        let mut best_merge_val = 0i32;
        let (mut best_pa, mut best_pb, mut best_ea, mut best_eb) = (0usize, 0usize, 0i32, 0i32);
        if polys.len() < 2 {
            break;
        }
        for j in 0..polys.len() - 1 {
            for k in j + 1..polys.len() {
                let (mut ea, mut eb) = (0i32, 0i32);
                let v = get_poly_merge_value(&polys[j], &polys[k], verts, &mut ea, &mut eb, nvp);
                if v > best_merge_val {
                    best_merge_val = v;
                    best_pa = j;
                    best_pb = k;
                    best_ea = ea;
                    best_eb = eb;
                }
            }
        }
        if best_merge_val > 0 {
            let pb = polys[best_pb].clone();
            merge_poly_verts(
                &mut polys[best_pa],
                &pb,
                best_ea as usize,
                best_eb as usize,
                nvp,
            );
            polys.swap_remove(best_pb);
        } else {
            break;
        }
    }
}

/// Upstream `canRemoveVertex`.
fn can_remove_vertex(mesh: &GridMesh, rem: u16) -> bool {
    let nvp = mesh.nvp;
    let mut num_remaining_edges = 0i32;
    for p in &mesh.polys {
        let nv = count_poly_verts(p);
        let mut num_removed = 0i32;
        let mut num_verts = 0i32;
        for &v in p.iter().take(nv) {
            if v == rem {
                num_removed += 1;
            }
            num_verts += 1;
        }
        if num_removed > 0 {
            num_remaining_edges += num_verts - (num_removed + 1);
        }
    }
    if num_remaining_edges <= 2 {
        return false;
    }
    // Edges (rem, other, share count).
    let mut edges: Vec<[i32; 3]> = Vec::new();
    for p in &mesh.polys {
        let nv = count_poly_verts(p);
        for j in 0..nv {
            let k = if j == 0 { nv - 1 } else { j - 1 };
            if p[j] == rem || p[k] == rem {
                let (mut a, mut b) = (i32::from(p[j]), i32::from(p[k]));
                if b == i32::from(rem) {
                    std::mem::swap(&mut a, &mut b);
                }
                let mut exists = false;
                for e in edges.iter_mut() {
                    if e[1] == b {
                        e[2] += 1;
                        exists = true;
                    }
                }
                if !exists {
                    edges.push([a, b, 1]);
                }
            }
        }
    }
    let _ = nvp;
    let num_open_edges = edges.iter().filter(|e| e[2] < 2).count();
    num_open_edges <= 2
}

/// Upstream `removeVertex`: delete every polygon touching `rem`,
/// re-triangulate the hole left behind and merge it back into
/// polygons. Returns false on the upstream error paths.
fn remove_vertex(mesh: &mut GridMesh, rem: u16, max_tris: usize) -> bool {
    let nvp = mesh.nvp;
    let mut num_removed_verts = 0usize;
    for p in &mesh.polys {
        let nv = count_poly_verts(p);
        for &v in p.iter().take(nv) {
            if v == rem {
                num_removed_verts += 1;
            }
        }
    }
    // Edges not touching the removed vertex: (a, b, reg, area).
    let mut edges: Vec<[i32; 4]> = Vec::new();
    let mut i = 0usize;
    while i < mesh.polys.len() {
        let has_rem = {
            let p = &mesh.polys[i];
            let nv = count_poly_verts(p);
            p.iter().take(nv).any(|&v| v == rem)
        };
        if has_rem {
            let p = mesh.polys[i].clone();
            let nv = count_poly_verts(&p);
            for j in 0..nv {
                let k = if j == 0 { nv - 1 } else { j - 1 };
                if p[j] != rem && p[k] != rem {
                    edges.push([
                        i32::from(p[k]),
                        i32::from(p[j]),
                        mesh.regs[i] as i32,
                        i32::from(mesh.areas[i]),
                    ]);
                }
            }
            mesh.polys.swap_remove(i);
            mesh.regs.swap_remove(i);
            mesh.areas.swap_remove(i);
        } else {
            i += 1;
        }
    }
    let _ = num_removed_verts;
    // Remove the vertex itself and shift indices down.
    mesh.verts.remove(rem as usize);
    for p in mesh.polys.iter_mut() {
        let nv = count_poly_verts(p);
        for v in p.iter_mut().take(nv) {
            if *v > rem {
                *v -= 1;
            }
        }
    }
    for e in edges.iter_mut() {
        if e[0] > i32::from(rem) {
            e[0] -= 1;
        }
        if e[1] > i32::from(rem) {
            e[1] -= 1;
        }
    }
    if edges.is_empty() {
        return true;
    }
    // Chain the edges into the hole loop.
    let mut hole: Vec<i32> = Vec::new();
    let mut hreg: Vec<i32> = Vec::new();
    let mut harea: Vec<i32> = Vec::new();
    hole.push(edges[0][0]);
    hreg.push(edges[0][2]);
    harea.push(edges[0][3]);
    let mut nedges = edges.len();
    while nedges > 0 {
        let mut matched = false;
        let mut idx = 0usize;
        while idx < nedges {
            let (ea, eb, r, a) = (edges[idx][0], edges[idx][1], edges[idx][2], edges[idx][3]);
            let mut add = false;
            if hole[0] == eb {
                hole.insert(0, ea);
                hreg.insert(0, r);
                harea.insert(0, a);
                add = true;
            } else if hole[hole.len() - 1] == ea {
                hole.push(eb);
                hreg.push(r);
                harea.push(a);
                add = true;
            }
            if add {
                edges[idx] = edges[nedges - 1];
                nedges -= 1;
                matched = true;
            } else {
                idx += 1;
            }
        }
        if !matched {
            break;
        }
    }
    // Triangulate the hole.
    let nhole = hole.len();
    let mut tverts: Vec<[i32; 4]> = Vec::with_capacity(nhole);
    for &pi in &hole {
        let v = mesh.verts[pi as usize];
        tverts.push([i32::from(v[0]), i32::from(v[1]), i32::from(v[2]), 0]);
    }
    let mut thole: Vec<u32> = (0..nhole as u32).collect();
    let (tris, _bad) = triangulate_contour(&tverts, &mut thole);
    // Build initial polygons from the hole triangles.
    let mut polys: Vec<Vec<u16>> = Vec::new();
    let mut pregs: Vec<u32> = Vec::new();
    let mut pareas: Vec<u8> = Vec::new();
    for t in &tris {
        if t[0] != t[1] && t[0] != t[2] && t[1] != t[2] {
            let mut p = vec![MESH_NULL; nvp];
            p[0] = hole[t[0] as usize] as u16;
            p[1] = hole[t[1] as usize] as u16;
            p[2] = hole[t[2] as usize] as u16;
            if hreg[t[0] as usize] != hreg[t[1] as usize]
                || hreg[t[1] as usize] != hreg[t[2] as usize]
            {
                pregs.push(0); // RC_MULTIPLE_REGS
            } else {
                pregs.push(hreg[t[0] as usize] as u32);
            }
            pareas.push(harea[t[0] as usize] as u8);
            polys.push(p);
        }
    }
    if polys.is_empty() {
        return true;
    }
    // Merge polygons, tracking regs/areas alongside.
    if nvp > 3 {
        loop {
            let mut best_merge_val = 0i32;
            let (mut best_pa, mut best_pb, mut best_ea, mut best_eb) = (0usize, 0usize, 0i32, 0i32);
            if polys.len() < 2 {
                break;
            }
            for j in 0..polys.len() - 1 {
                for k in j + 1..polys.len() {
                    let (mut ea, mut eb) = (0i32, 0i32);
                    let v =
                        get_poly_merge_value(&polys[j], &polys[k], &mesh.verts, &mut ea, &mut eb, nvp);
                    if v > best_merge_val {
                        best_merge_val = v;
                        best_pa = j;
                        best_pb = k;
                        best_ea = ea;
                        best_eb = eb;
                    }
                }
            }
            if best_merge_val > 0 {
                let pb = polys[best_pb].clone();
                merge_poly_verts(&mut polys[best_pa], &pb, best_ea as usize, best_eb as usize, nvp);
                if pregs[best_pa] != pregs[best_pb] {
                    pregs[best_pa] = 0; // RC_MULTIPLE_REGS
                }
                polys.swap_remove(best_pb);
                pregs.swap_remove(best_pb);
                pareas.swap_remove(best_pb);
            } else {
                break;
            }
        }
    }
    // Store polygons.
    for (idx, p) in polys.iter().enumerate() {
        if mesh.polys.len() >= max_tris {
            break;
        }
        mesh.polys.push(p.clone());
        mesh.regs.push(pregs[idx]);
        mesh.areas.push(pareas[idx]);
        if mesh.polys.len() > max_tris {
            return false;
        }
    }
    true
}

/// Upstream `buildMeshAdjacency`: neighbour polygon per edge, in
/// the same layout discipline (first writer wins a directed edge,
/// the reverse pass completes pairs whose first half is still
/// self-owned).
fn build_mesh_adjacency(polys: &[Vec<u16>], nverts: usize, nvp: usize) -> Vec<Vec<Option<u32>>> {
    struct EdgeRec {
        vert: [u16; 2],
        poly_edge: [u16; 2],
        poly: [u16; 2],
    }
    let max_edge_count = polys.len() * nvp;
    let mut first_edge = vec![MESH_NULL; nverts + max_edge_count];
    let mut edges: Vec<EdgeRec> = Vec::new();
    for (i, t) in polys.iter().enumerate() {
        for j in 0..nvp {
            if t[j] == MESH_NULL {
                break;
            }
            let v0 = t[j];
            let v1 = if j + 1 >= nvp || t[j + 1] == MESH_NULL {
                t[0]
            } else {
                t[j + 1]
            };
            if v0 < v1 {
                let e = edges.len();
                edges.push(EdgeRec {
                    vert: [v0, v1],
                    poly: [i as u16, i as u16],
                    poly_edge: [j as u16, 0],
                });
                // nextEdge lives in first_edge[nverts + e].
                first_edge[nverts + e] = first_edge[v0 as usize];
                first_edge[v0 as usize] = e as u16;
            }
        }
    }
    for (i, t) in polys.iter().enumerate() {
        for j in 0..nvp {
            if t[j] == MESH_NULL {
                break;
            }
            let v0 = t[j];
            let v1 = if j + 1 >= nvp || t[j + 1] == MESH_NULL {
                t[0]
            } else {
                t[j + 1]
            };
            if v0 > v1 {
                let mut e = first_edge[v1 as usize];
                while e != MESH_NULL {
                    let edge = &mut edges[e as usize];
                    if edge.vert[1] == v0 && edge.poly[0] == edge.poly[1] {
                        edge.poly[1] = i as u16;
                        edge.poly_edge[1] = j as u16;
                        break;
                    }
                    e = first_edge[nverts + e as usize];
                }
            }
        }
    }
    let mut adj: Vec<Vec<Option<u32>>> = polys
        .iter()
        .map(|p| vec![None; count_poly_verts(p)])
        .collect();
    for e in &edges {
        if e.poly[0] != e.poly[1] {
            adj[e.poly[0] as usize][e.poly_edge[0] as usize] = Some(u32::from(e.poly[1]));
            adj[e.poly[1] as usize][e.poly_edge[1] as usize] = Some(u32::from(e.poly[0]));
        }
    }
    adj
}

/// Build the polygon mesh from contours: upstream
/// `rcBuildPolyMesh` followed by `rcBuildPolyMeshDetail`. The
/// compact heightfield supplies the detail stage's height data and
/// the world frame (its `bmin`, cell size and cell height are the
/// contour set's frame upstream).
pub fn build_poly_mesh(
    contours: &[Contour],
    chf: &CompactHeightfield,
    cfg: &Config,
) -> Result<PolyMesh> {
    let nvp = (cfg.max_verts_per_poly as usize).max(3);
    let mut max_vertices = 0usize;
    let mut max_tris = 0usize;
    let mut max_verts_per_cont = 0usize;
    for c in contours {
        if c.verts.len() < 3 {
            continue;
        }
        max_vertices += c.verts.len();
        max_tris += c.verts.len() - 2;
        max_verts_per_cont = max_verts_per_cont.max(c.verts.len());
    }
    if max_vertices >= 0xfffe {
        return err(
            "LNAV-TOO-MANY-VERTS",
            "poly mesh vertex count over the upstream limit",
        );
    }
    let mut vflags = vec![0u8; max_vertices.max(1)];
    let mut mesh = GridMesh {
        verts: Vec::with_capacity(max_vertices),
        polys: Vec::new(),
        regs: Vec::new(),
        areas: Vec::new(),
        nvp,
    };
    let mut first_vert = vec![-1i32; 4096];
    let mut next_vert: Vec<i32> = Vec::new();
    let _ = max_verts_per_cont;
    for cont in contours {
        if cont.verts.len() < 3 {
            continue;
        }
        let mut indices: Vec<u32> = (0..cont.verts.len() as u32).collect();
        let (tris, _bad) = triangulate_contour(&cont.verts, &mut indices);
        // Add and merge vertices.
        let mut mapped: Vec<u16> = Vec::with_capacity(cont.verts.len());
        for v in &cont.verts {
            let id = add_vertex(
                v[0] as u16,
                v[1] as u16,
                v[2] as u16,
                &mut mesh.verts,
                &mut first_vert,
                &mut next_vert,
            );
            if (v[3] & RC_BORDER_VERTEX) != 0 {
                vflags[id as usize] = 1;
            }
            mapped.push(id);
        }
        // Build initial polygons.
        let mut polys: Vec<Vec<u16>> = Vec::new();
        for t in &tris {
            if t[0] != t[1] && t[0] != t[2] && t[1] != t[2] {
                let mut p = vec![MESH_NULL; nvp];
                p[0] = mapped[t[0] as usize];
                p[1] = mapped[t[1] as usize];
                p[2] = mapped[t[2] as usize];
                polys.push(p);
            }
        }
        if polys.is_empty() {
            continue;
        }
        merge_polys_best(&mut polys, &mesh.verts, nvp);
        for p in polys {
            mesh.polys.push(p);
            mesh.regs.push(cont.region);
            mesh.areas.push(cont.area);
            if mesh.polys.len() > max_tris {
                return err("LNAV-TOO-MANY-POLYS", "polygon count over the cap");
            }
        }
    }
    // Remove edge (border) vertices.
    let mut i = 0usize;
    while i < mesh.verts.len() {
        if vflags[i] != 0 {
            if !can_remove_vertex(&mesh, i as u16) {
                i += 1;
                continue;
            }
            if !remove_vertex(&mut mesh, i as u16, max_tris) {
                return err(
                    "LNAV-REMOVE-VERTEX",
                    "failed to remove a border vertex",
                );
            }
            // Fix up vertex flags (mesh.verts already shrank).
            for j in i..mesh.verts.len() {
                vflags[j] = vflags[j + 1];
            }
            continue;
        }
        i += 1;
    }
    if mesh.polys.len() >= limits::POLYS_MAX {
        return err("LNAV-TOO-MANY-POLYS", "polygon count over the cap");
    }
    // Adjacency.
    let adj = build_mesh_adjacency(&mesh.polys, mesh.verts.len(), nvp);
    // Detail mesh (upstream rcBuildPolyMeshDetail over the chf).
    let (detail_meshes, detail_verts, detail_tris) = build_poly_mesh_detail(&mesh, chf, cfg);
    // Convert to world space.
    let (cs, ch) = (chf.cs, chf.ch);
    let verts: Vec<V3> = mesh
        .verts
        .iter()
        .map(|v| {
            [
                chf.bmin[0] + f32::from(v[0]) * cs,
                chf.bmin[1] + f32::from(v[1]) * ch,
                chf.bmin[2] + f32::from(v[2]) * cs,
            ]
        })
        .collect();
    let mut polys: Vec<Poly> = Vec::with_capacity(mesh.polys.len());
    for (idx, p) in mesh.polys.iter().enumerate() {
        let nv = count_poly_verts(p);
        polys.push(Poly {
            verts: p.iter().take(nv).map(|&v| u32::from(v)).collect(),
            neighbors: adj[idx].clone(),
            region: mesh.regs[idx],
            area: mesh.areas[idx],
        });
    }
    Ok(PolyMesh {
        verts,
        polys,
        detail_meshes,
        detail_verts,
        detail_tris,
    })
}

// ---------------------------------------------------------------------
// Faithful port of upstream Recast's detail-mesh machinery
// (RecastMeshDetail.cpp, pinned oracle commit b4acaf06): the height
// patch flood from the compact heightfield, the Delaunay hull
// triangulation, and per-polygon detail tessellation. Lumen builds
// carry no border size, so the upstream border offsets are zero
// throughout. The sample distance / error convert from the estate
// config exactly as the oracle harness converts them
// (`cs * detailSampleDist`, `ch * detailSampleMaxError`, with a
// sub-0.9 distance disabling sampling).
// ---------------------------------------------------------------------

/// Upstream `RC_UNSET_HEIGHT`.
const UNSET_HEIGHT: u16 = 0xffff;

/// Upstream `rcHeightPatch`: a window of span-top heights over the
/// compact heightfield, in voxel units.
struct HeightPatch {
    data: Vec<u16>,
    xmin: i32,
    ymin: i32,
    width: i32,
    height: i32,
}

fn vdot2(a: &[f32; 3], b: &[f32; 3]) -> f32 {
    a[0] * b[0] + a[2] * b[2]
}

fn vdist_sq2(p: &[f32; 3], q: &[f32; 3]) -> f32 {
    let dx = q[0] - p[0];
    let dy = q[2] - p[2];
    dx * dx + dy * dy
}

fn vdist2(p: &[f32; 3], q: &[f32; 3]) -> f32 {
    vdist_sq2(p, q).sqrt()
}

fn vcross2(p1: &[f32; 3], p2: &[f32; 3], p3: &[f32; 3]) -> f32 {
    let u1 = p2[0] - p1[0];
    let v1 = p2[2] - p1[2];
    let u2 = p3[0] - p1[0];
    let v2 = p3[2] - p1[2];
    u1 * v2 - v1 * u2
}

fn circum_circle(p1: &[f32; 3], p2: &[f32; 3], p3: &[f32; 3]) -> ([f32; 3], f32, bool) {
    const EPS: f32 = 1e-6;
    let v1 = [0.0f32; 3];
    let v2 = [p2[0] - p1[0], p2[1] - p1[1], p2[2] - p1[2]];
    let v3 = [p3[0] - p1[0], p3[1] - p1[1], p3[2] - p1[2]];
    let cp = vcross2(&v1, &v2, &v3);
    if cp.abs() > EPS {
        let v1_sq = vdot2(&v1, &v1);
        let v2_sq = vdot2(&v2, &v2);
        let v3_sq = vdot2(&v3, &v3);
        let mut c = [0.0f32; 3];
        c[0] = (v1_sq * (v2[2] - v3[2]) + v2_sq * (v3[2] - v1[2]) + v3_sq * (v1[2] - v2[2]))
            / (2.0 * cp);
        c[2] = (v1_sq * (v3[0] - v2[0]) + v2_sq * (v1[0] - v3[0]) + v3_sq * (v2[0] - v1[0]))
            / (2.0 * cp);
        let r = vdist2(&c, &v1);
        c = [c[0] + p1[0], c[1] + p1[1], c[2] + p1[2]];
        return (c, r, true);
    }
    (*p1, 0.0, false)
}

fn dist_pt_tri(p: &[f32; 3], a: &[f32; 3], b: &[f32; 3], c: &[f32; 3]) -> f32 {
    let v0 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let v1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let v2 = [p[0] - a[0], p[1] - a[1], p[2] - a[2]];
    let dot00 = vdot2(&v0, &v0);
    let dot01 = vdot2(&v0, &v1);
    let dot02 = vdot2(&v0, &v2);
    let dot11 = vdot2(&v1, &v1);
    let dot12 = vdot2(&v1, &v2);
    let inv_denom = 1.0 / (dot00 * dot11 - dot01 * dot01);
    let u = (dot11 * dot02 - dot01 * dot12) * inv_denom;
    let v = (dot00 * dot12 - dot01 * dot02) * inv_denom;
    const EPS: f32 = 1e-4;
    if u >= -EPS && v >= -EPS && (u + v) <= 1.0 + EPS {
        let y = a[1] + v0[1] * u + v1[1] * v;
        return (y - p[1]).abs();
    }
    f32::MAX
}

fn distance_pt_seg_3d(pt: &[f32; 3], p: &[f32; 3], q: &[f32; 3]) -> f32 {
    let pqx = q[0] - p[0];
    let pqy = q[1] - p[1];
    let pqz = q[2] - p[2];
    let dx0 = pt[0] - p[0];
    let dy0 = pt[1] - p[1];
    let dz0 = pt[2] - p[2];
    let d = pqx * pqx + pqy * pqy + pqz * pqz;
    let mut t = pqx * dx0 + pqy * dy0 + pqz * dz0;
    if d > 0.0 {
        t /= d;
    }
    let t = t.clamp(0.0, 1.0);
    let dx = p[0] + t * pqx - pt[0];
    let dy = p[1] + t * pqy - pt[1];
    let dz = p[2] + t * pqz - pt[2];
    dx * dx + dy * dy + dz * dz
}

fn distance_pt_seg_2d_detail(pt: &[f32; 3], p: &[f32; 3], q: &[f32; 3]) -> f32 {
    let pqx = q[0] - p[0];
    let pqz = q[2] - p[2];
    let dx0 = pt[0] - p[0];
    let dz0 = pt[2] - p[2];
    let d = pqx * pqx + pqz * pqz;
    let mut t = pqx * dx0 + pqz * dz0;
    if d > 0.0 {
        t /= d;
    }
    let t = t.clamp(0.0, 1.0);
    let dx = p[0] + t * pqx - pt[0];
    let dz = p[2] + t * pqz - pt[2];
    dx * dx + dz * dz
}

fn dist_to_tri_mesh(p: &[f32; 3], verts: &[[f32; 3]], tris: &[[i32; 4]]) -> f32 {
    let mut dmin = f32::MAX;
    for t in tris {
        let va = &verts[t[0] as usize];
        let vb = &verts[t[1] as usize];
        let vc = &verts[t[2] as usize];
        let d = dist_pt_tri(p, va, vb, vc);
        if d < dmin {
            dmin = d;
        }
    }
    if dmin == f32::MAX {
        return -1.0;
    }
    dmin
}

fn dist_to_poly(verts: &[[f32; 3]], p: &[f32; 3]) -> f32 {
    let nvert = verts.len();
    let mut dmin = f32::MAX;
    let mut c = false;
    for i in 0..nvert {
        let j = if i == 0 { nvert - 1 } else { i - 1 };
        let vi = &verts[i];
        let vj = &verts[j];
        if ((vi[2] > p[2]) != (vj[2] > p[2]))
            && (p[0] < (vj[0] - vi[0]) * (p[2] - vi[2]) / (vj[2] - vi[2]) + vi[0])
        {
            c = !c;
        }
        dmin = dmin.min(distance_pt_seg_2d_detail(p, vj, vi));
    }
    if c {
        -dmin
    } else {
        dmin
    }
}

/// Upstream `getHeight`: patch height at a point, with the spiral
/// search over unset cells bounded by whole rings.
fn get_height(fx: f32, fy: f32, fz: f32, ics: f32, ch: f32, radius: i32, hp: &HeightPatch) -> u16 {
    let mut ix = (fx * ics + 0.01).floor() as i32;
    let mut iz = (fz * ics + 0.01).floor() as i32;
    ix = (ix - hp.xmin).clamp(0, hp.width - 1);
    iz = (iz - hp.ymin).clamp(0, hp.height - 1);
    let mut h = hp.data[(ix + iz * hp.width) as usize];
    if h == UNSET_HEIGHT {
        let (mut x, mut z, mut dx, mut dz) = (1i32, 0i32, 1i32, 0i32);
        let max_size = radius * 2 + 1;
        let max_iter = max_size * max_size - 1;
        let mut next_ring_iter_start = 8;
        let mut next_ring_iters = 16;
        let mut dmin = f32::MAX;
        for i in 0..max_iter {
            let nx = ix + x;
            let nz = iz + z;
            if nx >= 0 && nz >= 0 && nx < hp.width && nz < hp.height {
                let nh = hp.data[(nx + nz * hp.width) as usize];
                if nh != UNSET_HEIGHT {
                    let d = (f32::from(nh) * ch - fy).abs();
                    if d < dmin {
                        h = nh;
                        dmin = d;
                    }
                }
            }
            if i + 1 == next_ring_iter_start {
                if h != UNSET_HEIGHT {
                    break;
                }
                next_ring_iter_start += next_ring_iters;
                next_ring_iters += 8;
            }
            if (x == z) || ((x < 0) && (x == -z)) || ((x > 0) && (x == 1 - z)) {
                let tmp = dx;
                dx = -dz;
                dz = tmp;
            }
            x += dx;
            z += dz;
        }
    }
    h
}

const EV_UNDEF: i32 = -1;
const EV_HULL: i32 = -2;

fn find_edge(edges: &[[i32; 4]], s: i32, t: i32) -> i32 {
    for (i, e) in edges.iter().enumerate() {
        if (e[0] == s && e[1] == t) || (e[0] == t && e[1] == s) {
            return i as i32;
        }
    }
    EV_UNDEF
}

fn add_edge(edges: &mut Vec<[i32; 4]>, max_edges: usize, s: i32, t: i32, l: i32, r: i32) -> i32 {
    if edges.len() >= max_edges {
        return EV_UNDEF;
    }
    let e = find_edge(edges, s, t);
    if e == EV_UNDEF {
        edges.push([s, t, l, r]);
        return (edges.len() - 1) as i32;
    }
    EV_UNDEF
}

fn update_left_face(e: &mut [i32; 4], s: i32, t: i32, f: i32) {
    if e[0] == s && e[1] == t && e[2] == EV_UNDEF {
        e[2] = f;
    } else if e[1] == s && e[0] == t && e[3] == EV_UNDEF {
        e[3] = f;
    }
}

fn overlap_seg_seg_2d(a: &[f32; 3], b: &[f32; 3], c: &[f32; 3], d: &[f32; 3]) -> i32 {
    let a1 = vcross2(a, b, d);
    let a2 = vcross2(a, b, c);
    if a1 * a2 < 0.0 {
        let a3 = vcross2(c, d, a);
        let a4 = a3 + a2 - a1;
        if a3 * a4 < 0.0 {
            return 1;
        }
    }
    0
}

fn overlap_edges(pts: &[[f32; 3]], edges: &[[i32; 4]], s1: i32, t1: i32) -> bool {
    for e in edges {
        let (s0, t0) = (e[0], e[1]);
        if s0 == s1 || s0 == t1 || t0 == s1 || t0 == t1 {
            continue;
        }
        if overlap_seg_seg_2d(
            &pts[s0 as usize],
            &pts[t0 as usize],
            &pts[s1 as usize],
            &pts[t1 as usize],
        ) != 0
        {
            return true;
        }
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn complete_facet(
    pts: &[[f32; 3]],
    npts: usize,
    edges: &mut Vec<[i32; 4]>,
    max_edges: usize,
    nfaces: &mut i32,
    e: usize,
) {
    const EPS: f32 = 1e-5;
    let edge = edges[e];
    let (s, t);
    if edge[2] == EV_UNDEF {
        s = edge[0];
        t = edge[1];
    } else if edge[3] == EV_UNDEF {
        s = edge[1];
        t = edge[0];
    } else {
        return;
    }
    let mut pt = npts as i32;
    let mut c = [0.0f32; 3];
    let mut r = -1.0f32;
    for u in 0..npts {
        let u = u as i32;
        if u == s || u == t {
            continue;
        }
        if vcross2(&pts[s as usize], &pts[t as usize], &pts[u as usize]) > EPS {
            if r < 0.0 {
                pt = u;
                let (cc, rr, _) = circum_circle(&pts[s as usize], &pts[t as usize], &pts[u as usize]);
                c = cc;
                r = rr;
                continue;
            }
            let d = vdist2(&c, &pts[u as usize]);
            let tol = 0.001f32;
            if d > r * (1.0 + tol) {
                continue;
            } else if d < r * (1.0 - tol) {
                pt = u;
                let (cc, rr, _) = circum_circle(&pts[s as usize], &pts[t as usize], &pts[u as usize]);
                c = cc;
                r = rr;
            } else {
                if overlap_edges(pts, edges, s, u) {
                    continue;
                }
                if overlap_edges(pts, edges, t, u) {
                    continue;
                }
                pt = u;
                let (cc, rr, _) = circum_circle(&pts[s as usize], &pts[t as usize], &pts[u as usize]);
                c = cc;
                r = rr;
            }
        }
    }
    if (pt as usize) < npts {
        let f = *nfaces;
        {
            let mut ed = edges[e];
            update_left_face(&mut ed, s, t, f);
            edges[e] = ed;
        }
        let e1 = find_edge(edges, pt, s);
        if e1 == EV_UNDEF {
            add_edge(edges, max_edges, pt, s, f, EV_UNDEF);
        } else {
            let mut ed = edges[e1 as usize];
            update_left_face(&mut ed, pt, s, f);
            edges[e1 as usize] = ed;
        }
        let e2 = find_edge(edges, t, pt);
        if e2 == EV_UNDEF {
            add_edge(edges, max_edges, t, pt, f, EV_UNDEF);
        } else {
            let mut ed = edges[e2 as usize];
            update_left_face(&mut ed, t, pt, f);
            edges[e2 as usize] = ed;
        }
        *nfaces += 1;
    } else {
        let mut ed = edges[e];
        update_left_face(&mut ed, s, t, EV_HULL);
        edges[e] = ed;
    }
}

fn delaunay_hull(
    npts: usize,
    pts: &[[f32; 3]],
    hull: &[i32],
    tris: &mut Vec<[i32; 4]>,
    edges: &mut Vec<[i32; 4]>,
) {
    let mut nfaces = 0i32;
    let max_edges = npts * 10;
    edges.clear();
    let nhull = hull.len();
    for i in 0..nhull {
        let j = if i == 0 { nhull - 1 } else { i - 1 };
        add_edge(edges, max_edges, hull[j], hull[i], EV_HULL, EV_UNDEF);
    }
    let mut current_edge = 0usize;
    while current_edge < edges.len() {
        if edges[current_edge][2] == EV_UNDEF {
            complete_facet(pts, npts, edges, max_edges, &mut nfaces, current_edge);
        }
        if edges[current_edge][3] == EV_UNDEF {
            complete_facet(pts, npts, edges, max_edges, &mut nfaces, current_edge);
        }
        current_edge += 1;
    }
    tris.clear();
    tris.resize(nfaces as usize, [-1; 4]);
    for e in edges.iter() {
        if e[3] >= 0 {
            let t = &mut tris[e[3] as usize];
            if t[0] == -1 {
                t[0] = e[0];
                t[1] = e[1];
            } else if t[0] == e[1] {
                t[2] = e[0];
            } else if t[1] == e[0] {
                t[2] = e[1];
            }
        }
        if e[2] >= 0 {
            let t = &mut tris[e[2] as usize];
            if t[0] == -1 {
                t[0] = e[1];
                t[1] = e[0];
            } else if t[0] == e[0] {
                t[2] = e[1];
            } else if t[1] == e[1] {
                t[2] = e[0];
            }
        }
    }
    let mut i = 0usize;
    while i < tris.len() {
        let t = tris[i];
        if t[0] == -1 || t[1] == -1 || t[2] == -1 {
            let last = tris[tris.len() - 1];
            tris[i] = last;
            tris.pop();
        } else {
            i += 1;
        }
    }
}

fn poly_min_extent(verts: &[[f32; 3]]) -> f32 {
    let nverts = verts.len();
    let mut min_dist = f32::MAX;
    for i in 0..nverts {
        let ni = (i + 1) % nverts;
        let p1 = &verts[i];
        let p2 = &verts[ni];
        let mut max_edge_dist = 0.0f32;
        for (j, vj) in verts.iter().enumerate() {
            if j == i || j == ni {
                continue;
            }
            let d = distance_pt_seg_2d_detail(vj, p1, p2);
            max_edge_dist = max_edge_dist.max(d);
        }
        min_dist = min_dist.min(max_edge_dist);
    }
    min_dist.sqrt()
}

fn triangulate_hull(verts: &[[f32; 3]], hull: &[i32], nin: usize, tris: &mut Vec<[i32; 4]>) {
    let nhull = hull.len();
    if nhull == 0 {
        return;
    }
    let mut start = 0usize;
    let mut left = 1usize;
    let mut right = nhull - 1;
    let mut dmin = f32::MAX;
    for i in 0..nhull {
        if hull[i] as usize >= nin {
            continue;
        }
        let pi = prev_i(i, nhull);
        let ni = next_i(i, nhull);
        let pv = &verts[hull[pi] as usize];
        let cv = &verts[hull[i] as usize];
        let nv = &verts[hull[ni] as usize];
        let d = vdist2(pv, cv) + vdist2(cv, nv) + vdist2(nv, pv);
        if d < dmin {
            start = i;
            left = ni;
            right = pi;
            dmin = d;
        }
    }
    tris.push([hull[start], hull[left], hull[right], 0]);
    while next_i(left, nhull) != right {
        let nleft = next_i(left, nhull);
        let nright = prev_i(right, nhull);
        let cvleft = &verts[hull[left] as usize];
        let nvleft = &verts[hull[nleft] as usize];
        let cvright = &verts[hull[right] as usize];
        let nvright = &verts[hull[nright] as usize];
        let dleft = vdist2(cvleft, nvleft) + vdist2(nvleft, cvright);
        let dright = vdist2(cvright, nvright) + vdist2(cvleft, nvright);
        if dleft < dright {
            tris.push([hull[left], hull[nleft], hull[right], 0]);
            left = nleft;
        } else {
            tris.push([hull[left], hull[nright], hull[right], 0]);
            right = nright;
        }
    }
}

fn get_jitter_x(i: i32) -> f32 {
    (((i as u32).wrapping_mul(0x8da6b343) & 0xffff) as f32 / 65535.0) * 2.0 - 1.0
}

fn get_jitter_y(i: i32) -> f32 {
    (((i as u32).wrapping_mul(0xd8163841) & 0xffff) as f32 / 65535.0) * 2.0 - 1.0
}

fn on_hull(a: i32, b: i32, hull: &[i32]) -> bool {
    let nhull = hull.len();
    if a as usize >= nhull || b as usize >= nhull {
        return false;
    }
    for i in 0..nhull {
        let j = if i == 0 { nhull - 1 } else { i - 1 };
        if a == hull[j] && b == hull[i] {
            return true;
        }
    }
    false
}

fn set_tri_flags(tris: &mut [[i32; 4]], hull: &[i32]) {
    const DETAIL_EDGE_BOUNDARY: i32 = 0x1;
    for t in tris.iter_mut() {
        let (a, b, c) = (t[0], t[1], t[2]);
        let mut flags = 0i32;
        if on_hull(a, b, hull) {
            flags |= DETAIL_EDGE_BOUNDARY;
        }
        if on_hull(b, c, hull) {
            flags |= DETAIL_EDGE_BOUNDARY << 2;
        }
        if on_hull(c, a, hull) {
            flags |= DETAIL_EDGE_BOUNDARY << 4;
        }
        t[3] = flags;
    }
}

/// Upstream `seedArrayWithPolyCenter`: walk from the span closest
/// to a polygon vertex towards the polygon centre over the
/// connection graph, recording visited cells, then seed the patch
/// with the centre span's height. (Border size is zero.)
#[allow(clippy::too_many_arguments)]
fn seed_array_with_poly_center(
    flat: &FlatChf,
    poly: &[u16],
    verts: &[[u16; 3]],
    hp: &mut HeightPatch,
    array: &mut Vec<[i32; 3]>,
) {
    const OFFSET: [(i32, i32); 9] = [
        (0, 0),
        (-1, -1),
        (0, -1),
        (1, -1),
        (1, 0),
        (1, 1),
        (0, 1),
        (-1, 1),
        (-1, 0),
    ];
    let mut start_cell_x = 0i32;
    let mut start_cell_y = 0i32;
    let mut start_span_index = -1i32;
    let mut dmin = i32::from(UNSET_HEIGHT);
    for &pj in poly {
        if dmin <= 0 {
            break;
        }
        for &(ox, oz) in OFFSET.iter() {
            if dmin <= 0 {
                break;
            }
            let ax = i32::from(verts[pj as usize][0]) + ox;
            let ay = i32::from(verts[pj as usize][1]);
            let az = i32::from(verts[pj as usize][2]) + oz;
            if ax < hp.xmin || ax >= hp.xmin + hp.width || az < hp.ymin || az >= hp.ymin + hp.height
            {
                continue;
            }
            let ci = ax as usize + az as usize * flat.w;
            for si in 0..flat.counts[ci] {
                if dmin <= 0 {
                    break;
                }
                let f = flat.offsets[ci] + si;
                let d = (ay - flat.y[f] as i32).abs();
                if d < dmin {
                    start_cell_x = ax;
                    start_cell_y = az;
                    start_span_index = f as i32;
                    dmin = d;
                }
            }
        }
    }
    if start_span_index == -1 {
        // Upstream asserts here; fail soft by filling the patch
        // with the first polygon vertex height (a case upstream
        // cannot survive either).
        let y0 = if poly.is_empty() {
            0
        } else {
            verts[poly[0] as usize][1]
        };
        for v in hp.data.iter_mut() {
            *v = y0;
        }
        array.clear();
        return;
    }
    let npoly = poly.len() as i32;
    let mut pcx = 0i32;
    let mut pcy = 0i32;
    for &pj in poly {
        pcx += i32::from(verts[pj as usize][0]);
        pcy += i32::from(verts[pj as usize][2]);
    }
    pcx /= npoly;
    pcy /= npoly;
    array.clear();
    array.push([start_cell_x, start_cell_y, start_span_index]);
    for v in hp.data.iter_mut() {
        *v = 0;
    }
    let mut dirs = [0i32, 1, 2, 3];
    let (mut cx, mut cy, mut ci) = (-1i32, -1i32, -1i32);
    loop {
        if array.is_empty() {
            break;
        }
        let top = array.pop().unwrap_or([0, 0, -1]);
        cx = top[0];
        cy = top[1];
        ci = top[2];
        if cx == pcx && cy == pcy {
            break;
        }
        let direct_dir = if cx == pcx {
            // rcGetDirForOffset(0, +/-1): upstream dirs 1 / 3.
            if pcy > cy { 1 } else { 3 }
        } else if pcx > cx {
            2
        } else {
            0
        };
        dirs.swap(direct_dir as usize, 3);
        let f = ci as usize;
        let cci = cx as usize + cy as usize * flat.w;
        for &dir in dirs.iter() {
            let Some(ai) = flat.nei(f, cci, dir as usize) else {
                continue;
            };
            let new_x = cx + UDX[dir as usize] as i32;
            let new_y = cy + UDZ[dir as usize] as i32;
            let hpx = new_x - hp.xmin;
            let hpy = new_y - hp.ymin;
            if hpx < 0 || hpx >= hp.width || hpy < 0 || hpy >= hp.height {
                continue;
            }
            if hp.data[(hpx + hpy * hp.width) as usize] != 0 {
                continue;
            }
            hp.data[(hpx + hpy * hp.width) as usize] = 1;
            array.push([new_x, new_y, ai as i32]);
        }
        dirs.swap(direct_dir as usize, 3);
    }
    array.clear();
    array.push([cx, cy, ci]);
    for v in hp.data.iter_mut() {
        *v = UNSET_HEIGHT;
    }
    if ci >= 0 {
        let cs_y = flat.y[ci as usize] as u16;
        let hx = (cx - hp.xmin) as usize;
        let hy = (cy - hp.ymin) as usize;
        if hx < hp.width as usize && hy < hp.height as usize {
            hp.data[hx + hy * hp.width as usize] = cs_y;
        }
    }
}

/// Upstream `getHeightData`: fill the height patch for one
/// polygon — same-region span heights first, then a BFS flood over
/// connections from the region-border seeds (or the centre seed).
fn get_height_data(
    flat: &FlatChf,
    poly: &[u16],
    verts: &[[u16; 3]],
    hp: &mut HeightPatch,
    queue: &mut Vec<[i32; 3]>,
    region: u32,
) {
    queue.clear();
    for v in hp.data.iter_mut() {
        *v = UNSET_HEIGHT;
    }
    let mut empty = true;
    // RC_MULTIPLE_REGS is 0 upstream.
    if region != 0 {
        for hy in 0..hp.height {
            let y = hp.ymin + hy;
            for hx in 0..hp.width {
                let x = hp.xmin + hx;
                let ci = x as usize + y as usize * flat.w;
                for si in 0..flat.counts[ci] {
                    let f = flat.offsets[ci] + si;
                    if flat.reg[f] == region {
                        hp.data[(hx + hy * hp.width) as usize] = flat.y[f] as u16;
                        empty = false;
                        let mut border = false;
                        for dir in 0..4 {
                            if let Some(ai) = flat.nei(f, ci, dir)
                                && flat.reg[ai] != region
                            {
                                border = true;
                                break;
                            }
                        }
                        if border {
                            queue.push([x, y, f as i32]);
                        }
                        break;
                    }
                }
            }
        }
    }
    if empty {
        seed_array_with_poly_center(flat, poly, verts, hp, queue);
    }
    const RETRACT_SIZE: usize = 256;
    let mut head = 0usize;
    while head < queue.len() {
        let (cx, cy, ci) = (queue[head][0], queue[head][1], queue[head][2]);
        head += 1;
        if head >= RETRACT_SIZE {
            head = 0;
            if queue.len() > RETRACT_SIZE {
                queue.drain(..RETRACT_SIZE);
            } else {
                queue.clear();
                break;
            }
        }
        let f = ci as usize;
        let cci = cx as usize + cy as usize * flat.w;
        for dir in 0..4 {
            let Some(ai) = flat.nei(f, cci, dir) else {
                continue;
            };
            let ax = cx + UDX[dir] as i32;
            let ay = cy + UDZ[dir] as i32;
            let hx = ax - hp.xmin;
            let hy = ay - hp.ymin;
            if hx < 0 || hx >= hp.width || hy < 0 || hy >= hp.height {
                continue;
            }
            if hp.data[(hx + hy * hp.width) as usize] != UNSET_HEIGHT {
                continue;
            }
            hp.data[(hx + hy * hp.width) as usize] = flat.y[ai] as u16;
            queue.push([ax, ay, ai as i32]);
        }
    }
}

/// Upstream `buildPolyDetail`: tessellate one polygon's detail
/// sub-mesh. `verts` accumulates the sub-mesh vertices (starting
/// with the polygon's own, in mesh-local coordinates) and returns
/// the vertex count; triangles land in `tris` as local indices
/// plus a flag word.
#[allow(clippy::too_many_arguments)]
fn build_poly_detail(
    input: &[[f32; 3]],
    sample_dist: f32,
    sample_max_error: f32,
    height_search_radius: i32,
    chf_cs: f32,
    chf_ch: f32,
    hp: &HeightPatch,
    verts: &mut Vec<[f32; 3]>,
    tris: &mut Vec<[i32; 4]>,
    edges: &mut Vec<[i32; 4]>,
    samples: &mut Vec<[i32; 4]>,
) -> usize {
    const MAX_VERTS: usize = 127;
    const MAX_TRIS: usize = 255;
    const MAX_VERTS_PER_EDGE: usize = 32;
    let nin = input.len();
    let mut nverts = nin;
    verts.clear();
    verts.extend_from_slice(input);
    edges.clear();
    tris.clear();
    let cs = chf_cs;
    let ics = 1.0 / cs;
    let min_extent = poly_min_extent(verts);
    let mut hull: Vec<i32> = Vec::with_capacity(MAX_VERTS);
    // Tessellate outlines.
    if sample_dist > 0.0 {
        for i in 0..nin {
            let j = if i == 0 { nin - 1 } else { i - 1 };
            let (mut vj, mut vi) = (input[j], input[i]);
            let mut swapped = false;
            if (vj[0] - vi[0]).abs() < 1e-6 {
                if vj[2] > vi[2] {
                    std::mem::swap(&mut vj, &mut vi);
                    swapped = true;
                }
            } else if vj[0] > vi[0] {
                std::mem::swap(&mut vj, &mut vi);
                swapped = true;
            }
            let dx = vi[0] - vj[0];
            let dy = vi[1] - vj[1];
            let dz = vi[2] - vj[2];
            let d = (dx * dx + dz * dz).sqrt();
            let mut nn = 1 + (d / sample_dist).floor() as i32;
            if nn >= MAX_VERTS_PER_EDGE as i32 {
                nn = MAX_VERTS_PER_EDGE as i32 - 1;
            }
            if nverts + nn as usize >= MAX_VERTS {
                nn = MAX_VERTS as i32 - 1 - nverts as i32;
            }
            if nn < 0 {
                nn = 0;
            }
            let mut edge: Vec<[f32; 3]> = Vec::with_capacity(MAX_VERTS_PER_EDGE + 1);
            for k in 0..=nn {
                let u = k as f32 / nn as f32;
                let mut pos = [vj[0] + dx * u, vj[1] + dy * u, vj[2] + dz * u];
                pos[1] = f32::from(get_height(
                    pos[0],
                    pos[1],
                    pos[2],
                    ics,
                    chf_ch,
                    height_search_radius,
                    hp,
                )) * chf_ch;
                edge.push(pos);
            }
            // Simplify samples.
            let mut idx: Vec<i32> = vec![0, nn];
            let mut k = 0usize;
            while k + 1 < idx.len() {
                let a = idx[k];
                let b = idx[k + 1];
                let va = edge[a as usize];
                let vb = edge[b as usize];
                let mut maxd = 0.0f32;
                let mut maxi = -1i32;
                for m in a + 1..b {
                    let dev = distance_pt_seg_3d(&edge[m as usize], &va, &vb);
                    if dev > maxd {
                        maxd = dev;
                        maxi = m;
                    }
                }
                if maxi != -1 && maxd > sample_max_error * sample_max_error {
                    idx.insert(k + 1, maxi);
                } else {
                    k += 1;
                }
            }
            hull.push(j as i32);
            if swapped {
                for kk in (1..idx.len() - 1).rev() {
                    let pos = edge[idx[kk] as usize];
                    if verts.len() <= nverts {
                        verts.push(pos);
                    } else {
                        verts[nverts] = pos;
                    }
                    hull.push(nverts as i32);
                    nverts += 1;
                }
            } else {
                for kk in 1..idx.len() - 1 {
                    let pos = edge[idx[kk] as usize];
                    if verts.len() <= nverts {
                        verts.push(pos);
                    } else {
                        verts[nverts] = pos;
                    }
                    hull.push(nverts as i32);
                    nverts += 1;
                }
            }
        }
    }
    if min_extent < sample_dist * 2.0 {
        triangulate_hull(verts, &hull, nin, tris);
        set_tri_flags(tris, &hull);
        return nverts;
    }
    triangulate_hull(verts, &hull, nin, tris);
    if tris.is_empty() {
        return nverts;
    }
    if sample_dist > 0.0 {
        // Sample locations in a grid over the polygon bounds.
        let mut bmin = input[0];
        let mut bmax = input[0];
        for p in input.iter().skip(1) {
            for a in 0..3 {
                bmin[a] = bmin[a].min(p[a]);
                bmax[a] = bmax[a].max(p[a]);
            }
        }
        let x0 = (bmin[0] / sample_dist).floor() as i32;
        let x1 = (bmax[0] / sample_dist).ceil() as i32;
        let z0 = (bmin[2] / sample_dist).floor() as i32;
        let z1 = (bmax[2] / sample_dist).ceil() as i32;
        samples.clear();
        for z in z0..z1 {
            for x in x0..x1 {
                let pt = [
                    x as f32 * sample_dist,
                    (bmax[1] + bmin[1]) * 0.5,
                    z as f32 * sample_dist,
                ];
                if dist_to_poly(input, &pt) > -sample_dist / 2.0 {
                    continue;
                }
                let h = get_height(pt[0], pt[1], pt[2], ics, chf_ch, height_search_radius, hp);
                samples.push([x, h as i32, z, 0]);
            }
        }
        let nsamples = samples.len();
        for _ in 0..nsamples {
            if nverts >= MAX_VERTS {
                break;
            }
            let mut bestpt = [0.0f32; 3];
            let mut bestd = 0.0f32;
            let mut besti = -1i32;
            for (i, s) in samples.iter().enumerate() {
                if s[3] != 0 {
                    continue;
                }
                let pt = [
                    s[0] as f32 * sample_dist + get_jitter_x(i as i32) * cs * 0.1,
                    s[1] as f32 * chf_ch,
                    s[2] as f32 * sample_dist + get_jitter_y(i as i32) * cs * 0.1,
                ];
                if tris.is_empty() {
                    continue;
                }
                let d = dist_to_tri_mesh(&pt, &verts[..nverts], tris);
                if d < 0.0 {
                    continue;
                }
                if d > bestd {
                    bestd = d;
                    besti = i as i32;
                    bestpt = pt;
                }
            }
            if bestd <= sample_max_error || besti == -1 {
                break;
            }
            samples[besti as usize][3] = 1;
            if verts.len() <= nverts {
                verts.push(bestpt);
            } else {
                verts[nverts] = bestpt;
            }
            nverts += 1;
            edges.clear();
            tris.clear();
            delaunay_hull(nverts, &verts[..nverts], &hull, tris, edges);
        }
    }
    if tris.len() > MAX_TRIS {
        tris.truncate(MAX_TRIS);
    }
    set_tri_flags(tris, &hull);
    nverts
}

/// Upstream `rcBuildPolyMeshDetail` over the grid mesh and the
/// compact heightfield.
fn build_poly_mesh_detail(
    mesh: &GridMesh,
    chf: &CompactHeightfield,
    cfg: &Config,
) -> (Vec<[u32; 4]>, Vec<V3>, Vec<[u8; 4]>) {
    let mut meshes: Vec<[u32; 4]> = Vec::new();
    let mut dverts: Vec<V3> = Vec::new();
    let mut dtris: Vec<[u8; 4]> = Vec::new();
    if mesh.verts.is_empty() || mesh.polys.is_empty() {
        return (meshes, dverts, dtris);
    }
    let flat = FlatChf::build(chf);
    let nvp = mesh.nvp;
    let cs = chf.cs;
    let ch = chf.ch;
    let orig = chf.bmin;
    let height_search_radius = (cfg.max_simplification_error.ceil() as i32).max(1);
    let sample_dist = if cfg.detail_sample_dist < 0.9 {
        0.0
    } else {
        cs * cfg.detail_sample_dist
    };
    let sample_max_error = ch * cfg.detail_sample_error;
    // Bounds per polygon (grid x/z, expanded by one cell, clamped).
    let mut bounds: Vec<[i32; 4]> = Vec::with_capacity(mesh.polys.len());
    let mut maxhw = 0i32;
    let mut maxhh = 0i32;
    for p in &mesh.polys {
        let (mut xmin, mut xmax, mut ymin, mut ymax) =
            (chf.width as i32, 0i32, chf.height as i32, 0i32);
        for &pv in p.iter().take(nvp) {
            if pv == MESH_NULL {
                break;
            }
            let v = mesh.verts[pv as usize];
            xmin = xmin.min(i32::from(v[0]));
            xmax = xmax.max(i32::from(v[0]));
            ymin = ymin.min(i32::from(v[2]));
            ymax = ymax.max(i32::from(v[2]));
        }
        xmin = (xmin - 1).max(0);
        xmax = (xmax + 1).min(chf.width as i32);
        ymin = (ymin - 1).max(0);
        ymax = (ymax + 1).min(chf.height as i32);
        if xmin < xmax && ymin < ymax {
            maxhw = maxhw.max(xmax - xmin);
            maxhh = maxhh.max(ymax - ymin);
        }
        bounds.push([xmin, xmax, ymin, ymax]);
    }
    let mut hp = HeightPatch {
        data: vec![0; (maxhw * maxhh).max(0) as usize],
        xmin: 0,
        ymin: 0,
        width: 0,
        height: 0,
    };
    let mut edges: Vec<[i32; 4]> = Vec::with_capacity(64);
    let mut tris: Vec<[i32; 4]> = Vec::with_capacity(512);
    let mut samples: Vec<[i32; 4]> = Vec::with_capacity(512);
    let mut queue: Vec<[i32; 3]> = Vec::with_capacity(512);
    let mut verts_buf: Vec<[f32; 3]> = Vec::with_capacity(256);
    for (i, p) in mesh.polys.iter().enumerate() {
        let nv = count_poly_verts(p);
        let poly_grid = &p[..nv];
        let mut poly: Vec<[f32; 3]> = Vec::with_capacity(nv);
        for &pv in poly_grid {
            let v = mesh.verts[pv as usize];
            poly.push([
                f32::from(v[0]) * cs,
                f32::from(v[1]) * ch,
                f32::from(v[2]) * cs,
            ]);
        }
        hp.xmin = bounds[i][0];
        hp.ymin = bounds[i][2];
        hp.width = bounds[i][1] - bounds[i][0];
        hp.height = bounds[i][3] - bounds[i][2];
        let need = (hp.width * hp.height).max(0) as usize;
        if hp.data.len() < need {
            hp.data.resize(need, 0);
        }
        get_height_data(&flat, poly_grid, &mesh.verts, &mut hp, &mut queue, mesh.regs[i]);
        let nverts = build_poly_detail(
            &poly,
            sample_dist,
            sample_max_error,
            height_search_radius,
            cs,
            ch,
            &hp,
            &mut verts_buf,
            &mut tris,
            &mut edges,
            &mut samples,
        );
        // Move detail verts to world space (upstream adds one
        // cell height to y — "Is this offset necessary?" is
        // upstream's own comment; the offset is upstream behaviour
        // and is kept).
        let vb = dverts.len() as u32;
        for v in verts_buf.iter().take(nverts) {
            dverts.push([v[0] + orig[0], v[1] + orig[1] + ch, v[2] + orig[2]]);
        }
        let tb = dtris.len() as u32;
        for t in &tris {
            dtris.push([t[0] as u8, t[1] as u8, t[2] as u8, t[3] as u8]);
        }
        meshes.push([vb, nverts as u32, tb, tris.len() as u32]);
    }
    (meshes, dverts, dtris)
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
    build_poly_mesh(&contours, &chf, cfg)
}
