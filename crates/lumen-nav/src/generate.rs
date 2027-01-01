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
/// a span when the clipped piece has positive x/z area, spanning the
/// piece's y range in voxels. Overlapping spans in a column merge,
/// keeping the area of the higher span.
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
    for col in &mut hf.spans {
        merge_spans(col);
    }
    Ok(hf)
}

fn rasterize_triangle(hf: &mut Heightfield, tri: [V3; 3], area: u8) {
    let (cs, ch) = (hf.cs, hf.ch);
    let minx = tri.iter().map(|v| v[0]).fold(f32::INFINITY, f32::min);
    let maxx = tri.iter().map(|v| v[0]).fold(f32::NEG_INFINITY, f32::max);
    let minz = tri.iter().map(|v| v[2]).fold(f32::INFINITY, f32::min);
    let maxz = tri.iter().map(|v| v[2]).fold(f32::NEG_INFINITY, f32::max);
    let x0 = (((minx - hf.bmin[0]) / cs).floor() as i64).max(0);
    let x1 = (((maxx - hf.bmin[0]) / cs).floor() as i64).min(hf.width as i64 - 1);
    let z0 = (((minz - hf.bmin[2]) / cs).floor() as i64).max(0);
    let z1 = (((maxz - hf.bmin[2]) / cs).floor() as i64).min(hf.height as i64 - 1);
    if x0 > x1 || z0 > z1 {
        return;
    }
    for z in z0..=z1 {
        for x in x0..=x1 {
            let cx0 = hf.bmin[0] + x as f32 * cs;
            let cz0 = hf.bmin[2] + z as f32 * cs;
            let clipped = clip_to_cell(tri, cx0, cz0, cx0 + cs, cz0 + cs);
            if polygon_area_xz(&clipped) <= 1e-7 {
                continue;
            }
            let ymin = clipped.iter().map(|v| v[1]).fold(f32::INFINITY, f32::min);
            let ymax = clipped
                .iter()
                .map(|v| v[1])
                .fold(f32::NEG_INFINITY, f32::max);
            let smin = (((ymin - hf.bmin[1]) / ch).floor() as i64).max(0) as u32;
            let mut smax = (((ymax - hf.bmin[1]) / ch).ceil() as i64).max(0) as u32;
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

/// Clip a 3D polygon to an x/z rectangle, interpolating y on cuts.
fn clip_to_cell(tri: [V3; 3], x0: f32, z0: f32, x1: f32, z1: f32) -> Vec<V3> {
    // Half-planes: (axis, bound, keep_greater)
    let planes = [
        (0usize, x0, true),
        (0, x1, false),
        (2, z0, true),
        (2, z1, false),
    ];
    let mut poly: Vec<V3> = tri.to_vec();
    for (axis, bound, keep_greater) in planes {
        if poly.is_empty() {
            break;
        }
        let inside = |p: V3| {
            if keep_greater {
                p[axis] >= bound - 1e-9
            } else {
                p[axis] <= bound + 1e-9
            }
        };
        let mut out = Vec::with_capacity(poly.len() + 1);
        for i in 0..poly.len() {
            let a = poly[i];
            let b = poly[(i + 1) % poly.len()];
            let (ain, bin) = (inside(a), inside(b));
            if ain {
                out.push(a);
            }
            if ain != bin {
                let t = (bound - a[axis]) / (b[axis] - a[axis]);
                out.push([
                    a[0] + (b[0] - a[0]) * t,
                    a[1] + (b[1] - a[1]) * t,
                    a[2] + (b[2] - a[2]) * t,
                ]);
            }
        }
        poly = out;
    }
    poly
}

fn polygon_area_xz(poly: &[V3]) -> f32 {
    let mut a = 0.0f32;
    for i in 0..poly.len() {
        let p = poly[i];
        let q = poly[(i + 1) % poly.len()];
        a += p[0] * q[2] - q[0] * p[2];
    }
    (a * 0.5).abs()
}

fn merge_spans(col: &mut Vec<Span>) {
    col.sort_by_key(|s| (s.smin, s.smax));
    let mut out: Vec<Span> = Vec::with_capacity(col.len());
    for s in col.drain(..) {
        if let Some(last) = out.last_mut()
            && s.smin <= last.smax
        {
            if s.smax > last.smax {
                last.smax = s.smax;
                last.area = s.area;
            }
            continue;
        }
        out.push(s);
    }
    *col = out;
}

/// Span filters, applied in place to a solid heightfield.
///
/// - Ledge: a walkable span whose top drops to every neighbour column
///   by more than the climb, with no traversable neighbour span, is a
///   ledge edge and is cleared.
/// - Low-hanging: a non-walkable span sitting within climb above a
///   walkable span's top (a low step or obstacle lip) becomes walkable.
/// - Low-headroom: a walkable span with another span above it leaving
///   less than the walkable height of clearance is cleared.
pub fn filter_spans(hf: &mut Heightfield, cfg: &Config) {
    let climb = cfg.voxels_y(cfg.walkable_climb);
    let headroom = cfg.voxels_y(cfg.walkable_height);
    let (w, h) = (hf.width, hf.height);
    // Low-hanging first (can only add walkable spans), then headroom,
    // then ledges — the classic pipeline order.
    for z in 0..h {
        for x in 0..w {
            let col = &mut hf.spans[x + z * w];
            for i in 0..col.len() {
                if col[i].area == AREA_NULL && i > 0 {
                    let below = col[i - 1];
                    if below.area != AREA_NULL
                        && col[i].smax <= below.smax.saturating_add(climb.max(1))
                    {
                        col[i].area = below.area;
                    }
                }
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
                if let Some(above) = col_snapshot.get(i + 1)
                    && above.smin.saturating_sub(s.smax) < headroom
                {
                    col[i].area = AREA_NULL;
                    continue;
                }
                // Ledge: no neighbour column offers a traversable step.
                let mut traversable = false;
                let mut any_neighbour = false;
                for (dx, dz) in [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)] {
                    if let Some(ncol) = at(x as i64 + dx, z as i64 + dz) {
                        any_neighbour = true;
                        for ns in ncol {
                            let step = (ns.smax as i64 - s.smax as i64).abs();
                            if step <= climb as i64
                                && ns.smin <= s.smax.saturating_add(climb)
                                && s.smin <= ns.smax.saturating_add(climb)
                            {
                                traversable = true;
                            }
                        }
                    }
                }
                if any_neighbour && !traversable {
                    col[i].area = AREA_NULL;
                }
            }
        }
    }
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
    // Connections: per span, per direction, the neighbour span with
    // the smallest step within the climb.
    for z in 0..h {
        for x in 0..w {
            let ci = x + z * w;
            for si in 0..spans[ci].len() {
                let y = spans[ci][si].y;
                for (d, (dx, dz)) in DIRS.iter().enumerate() {
                    let (nx, nz) = (x as i64 + dx, z as i64 + dz);
                    if nx < 0 || nz < 0 || nx as usize >= w || nz as usize >= h {
                        continue;
                    }
                    let ncol = &spans[nx as usize + nz as usize * w];
                    let mut best: Option<(u32, i32)> = None;
                    for (ni, ns) in ncol.iter().enumerate() {
                        let step = (ns.y as i64 - y as i64).unsigned_abs() as u32;
                        if step <= climb && best.is_none_or(|(bs, _)| step < bs) {
                            best = Some((step, ni as i32));
                        }
                    }
                    if let Some((_, ni)) = best {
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
/// Walkable spans with `AREA_NULL` after erosion never join a
/// region. Small regions merge into their longest-border neighbour,
/// or are discarded when smaller than `min_region_area` with no
/// neighbour to take them.
pub fn segment_regions(chf: &mut CompactHeightfield, cfg: &Config, method: RegionMethod) {
    let (w, _h) = (chf.width, chf.height);
    let offsets = span_offsets(&chf.spans);
    let total = *offsets.last().unwrap_or(&0);
    let mut reg = vec![0u32; total];
    let mut next_id = 1u32;
    let walkable = |chf: &CompactHeightfield, f: usize| -> bool {
        let (ci, si) = locate(&offsets, f);
        chf.spans[ci][si].area != AREA_NULL
    };
    let neighbours = |chf: &CompactHeightfield, f: usize| -> Vec<usize> {
        let (ci, si) = locate(&offsets, f);
        let (x, z) = (ci % w, ci / w);
        let mut out = Vec::with_capacity(4);
        for (d, (dx, dz)) in DIRS.iter().enumerate() {
            let c = chf.spans[ci][si].con[d];
            if c >= 0 {
                let nci = (x as i64 + dx) as usize + (z as i64 + dz) as usize * w;
                out.push(offsets[nci] + c as usize);
            }
        }
        out
    };
    match method {
        RegionMethod::Monotone => {
            // Monotone region growing (D6), the upstream sweep
            // semantics: walk rows in +z; each row's walkable spans
            // form runs of east/west-connected spans; a run joins
            // the region of a connected run in the previous row
            // (longest x-overlap wins; ties to the lowest id), or
            // starts a new region. Regions are therefore monotone
            // in z — every row meets a region in one connected
            // run-set — unlike the scanline connected-components
            // labelling this arm used before, which produced the
            // whole connected component as one region and made the
            // two arms differ only by the watershed's distance
            // seeding.
            let h = chf.height;
            // runs per row: Vec of (x_start, x_end, Vec<flat>).
            let mut prev_runs: Vec<(usize, usize, u32)> = Vec::new();
            for z in 0..h {
                // Collect this row's spans sorted by x, grouped into
                // runs by east/west connections.
                let mut row_spans: Vec<usize> = Vec::new();
                for x in 0..w {
                    let ci = x + z * w;
                    for si in 0..chf.spans[ci].len() {
                        let f = offsets[ci] + si;
                        if walkable(chf, f) {
                            row_spans.push(f);
                        }
                    }
                }
                // Union spans in this row linked east/west.
                let mut run_of: std::collections::BTreeMap<usize, usize> =
                    std::collections::BTreeMap::new();
                let mut runs: Vec<Vec<usize>> = Vec::new();
                for &f in &row_spans {
                    if run_of.contains_key(&f) {
                        continue;
                    }
                    let rid = runs.len();
                    let mut stack = vec![f];
                    run_of.insert(f, rid);
                    let mut members = Vec::new();
                    while let Some(cur) = stack.pop() {
                        members.push(cur);
                        let (ci, si) = locate(&offsets, cur);
                        for d in [0usize, 2usize] {
                            let c = chf.spans[ci][si].con[d];
                            if c >= 0 {
                                let (dx, dz) = DIRS[d];
                                let nci = (ci % w) as i64 + dx;
                                let nz = (ci / w) as i64 + dz;
                                if nz as usize == z && nci >= 0 && (nci as usize) < w {
                                    let nf = offsets[nci as usize + nz as usize * w] + c as usize;
                                    if walkable(chf, nf) && !run_of.contains_key(&nf) {
                                        run_of.insert(nf, rid);
                                        stack.push(nf);
                                    }
                                }
                            }
                        }
                    }
                    runs.push(members);
                }
                // Assign regions: for each run, the connected
                // previous-row runs' regions, scored by x-overlap.
                let mut cur_runs: Vec<(usize, usize, u32)> = Vec::new();
                for members in &runs {
                    let (mut x0, mut x1) = (usize::MAX, 0usize);
                    for &f in members {
                        let (ci, _) = locate(&offsets, f);
                        x0 = x0.min(ci % w);
                        x1 = x1.max(ci % w);
                    }
                    // Previous-row region via north connections.
                    let mut scores: std::collections::BTreeMap<u32, usize> =
                        std::collections::BTreeMap::new();
                    for &f in members {
                        let (ci, si) = locate(&offsets, f);
                        let c = chf.spans[ci][si].con[3];
                        if c >= 0 && z > 0 {
                            let nci = ci - w;
                            let nf = offsets[nci] + c as usize;
                            if reg[nf] != 0 {
                                *scores.entry(reg[nf]).or_default() += 1;
                            }
                        }
                    }
                    let chosen = scores
                        .iter()
                        .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))
                        .map(|(r, _)| *r);
                    let id = match chosen {
                        Some(r) if !cur_runs.iter().any(|&(_, _, cr)| cr == r) => r,
                        _ => {
                            let v = next_id;
                            next_id += 1;
                            v
                        }
                    };
                    for &f in members {
                        reg[f] = id;
                    }
                    cur_runs.push((x0, x1, id));
                }
                prev_runs = cur_runs;
            }
            let _ = prev_runs;
        }
        RegionMethod::Watershed => {
            // The watershed runs on a box-blurred copy of the
            // chamfer field (the upstream split: the raw field
            // erodes, the blurred field seeds regions — D1). Blur =
            // mean of a span's own distance and its connected
            // cardinal neighbours' distances.
            let src: Vec<u32> = (0..total)
                .map(|f| {
                    let mut sum =
                        chf.spans[locate(&offsets, f).0][locate(&offsets, f).1].dist as u64;
                    let mut n = 1u64;
                    for nf in neighbours(chf, f) {
                        let (nci, nsi) = locate(&offsets, nf);
                        sum += chf.spans[nci][nsi].dist as u64;
                        n += 1;
                    }
                    (sum / n) as u32
                })
                .collect();
            // Seeds: connected components of the max distance level;
            // then expand level by level from high distance to low,
            // adopting the lowest neighbouring region id.
            let max_dist = (0..total)
                .filter(|&f| walkable(chf, f))
                .map(|f| src[f])
                .max()
                .unwrap_or(0);
            let mut level = max_dist as i64;
            while level >= 0 {
                let mut changed = true;
                while changed {
                    changed = false;
                    for f in 0..total {
                        if !walkable(chf, f) || reg[f] != 0 {
                            continue;
                        }
                        if src[f] as i64 != level {
                            continue;
                        }
                        let mut adopt = 0u32;
                        for nf in neighbours(chf, f) {
                            if reg[nf] != 0 && (adopt == 0 || reg[nf] < adopt) {
                                adopt = reg[nf];
                            }
                        }
                        if adopt != 0 {
                            reg[f] = adopt;
                            changed = true;
                        }
                    }
                }
                // Unclaimed spans at this level seed new regions,
                // flooded over same-level connected spans. (Flat
                // span indices are the loop's currency: neighbours
                // are addressed by index, not by item.)
                #[allow(clippy::needless_range_loop)]
                for f in 0..total {
                    if !walkable(chf, f) || reg[f] != 0 {
                        continue;
                    }
                    if src[f] as i64 != level {
                        continue;
                    }
                    let id = next_id;
                    next_id += 1;
                    let mut stack = vec![f];
                    reg[f] = id;
                    while let Some(cur) = stack.pop() {
                        for nf in neighbours(chf, cur) {
                            let (nci, nsi) = locate(&offsets, nf);
                            if reg[nf] == 0
                                && chf.spans[nci][nsi].area != AREA_NULL
                                && src[nf] as i64 == level
                            {
                                reg[nf] = id;
                                stack.push(nf);
                            }
                        }
                    }
                }
                level -= 1;
            }
        }
    }
    // Merge or discard small regions.
    let mut sizes: BTreeMap<u32, u32> = BTreeMap::new();
    for &r in &reg {
        if r != 0 {
            *sizes.entry(r).or_default() += 1;
        }
    }
    for _pass in 0..8 {
        let small: Vec<u32> = sizes
            .iter()
            .filter(|(_, s)| **s < cfg.merge_region_area.max(1))
            .map(|(r, _)| *r)
            .collect();
        if small.is_empty() {
            break;
        }
        let mut progressed = false;
        for r in small {
            let mut borders: BTreeMap<u32, u32> = BTreeMap::new();
            for f in 0..total {
                if reg[f] != r {
                    continue;
                }
                for nf in neighbours(chf, f) {
                    let n = reg[nf];
                    if n != 0 && n != r {
                        *borders.entry(n).or_default() += 1;
                    }
                }
            }
            let target = borders.iter().max_by_key(|(_, len)| *len).map(|(t, _)| *t);
            match target {
                Some(t) => {
                    for v in reg.iter_mut() {
                        if *v == r {
                            *v = t;
                        }
                    }
                    let sz = sizes.remove(&r).unwrap_or(0);
                    *sizes.entry(t).or_default() += sz;
                    progressed = true;
                }
                None => {
                    if sizes.get(&r).copied().unwrap_or(0) < cfg.min_region_area.max(1) {
                        for v in reg.iter_mut() {
                            if *v == r {
                                *v = 0;
                            }
                        }
                        sizes.remove(&r);
                        progressed = true;
                    }
                }
            }
        }
        if !progressed {
            break;
        }
    }
    // Compact ids to 1..=n in first-seen order for determinism.
    let mut remap: BTreeMap<u32, u32> = BTreeMap::new();
    let mut fresh = 1u32;
    for v in reg.iter_mut() {
        if *v != 0 {
            let id = *remap.entry(*v).or_insert_with(|| {
                let f = fresh;
                fresh += 1;
                f
            });
            *v = id;
        }
    }
    for (ci, col) in chf.spans.iter_mut().enumerate() {
        for (si, cell) in col.iter_mut().enumerate() {
            cell.reg = reg[offsets[ci] + si];
            if cell.reg == 0 {
                cell.area = AREA_NULL;
            }
        }
    }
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
