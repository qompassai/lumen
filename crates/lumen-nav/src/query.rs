//! Runtime navmesh: tiled data model, builder, and queries.

use crate::generate::PolyMesh;
use crate::limits;
use crate::{Result, V3, closest_point_on_poly_xz, cross2, err, point_in_poly_xz};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BinaryHeap};

/// Packed polygon reference: tile in the high 12 bits, polygon index
/// within the tile in the low 20 bits.
pub type PolyRef = u32;
const POLY_BITS: u32 = 20;
const POLY_MASK: u32 = (1 << POLY_BITS) - 1;

/// Pack a (tile, poly) pair into a reference; error past the caps.
pub fn make_ref(tile: u32, poly: u32) -> Result<PolyRef> {
    if tile >= (1 << 12) || poly > POLY_MASK {
        return err(
            "LNAV-REF-OVERFLOW",
            "tile/poly index past the packed reference caps",
        );
    }
    Ok((tile << POLY_BITS) | poly)
}
/// Tile part of a packed reference.
pub fn ref_tile(r: PolyRef) -> u32 {
    r >> POLY_BITS
}
/// Polygon part of a packed reference.
pub fn ref_poly(r: PolyRef) -> u32 {
    r & POLY_MASK
}

/// One runtime polygon.
#[derive(Debug, Clone, PartialEq)]
pub struct NavPoly {
    /// World-space vertices.
    pub verts: Vec<V3>,
    /// Neighbour reference per edge; `None` is a boundary or a
    /// cross-tile edge (see `NavMesh::links`).
    pub neighbors: Vec<Option<PolyRef>>,
    /// Area id.
    pub area: u8,
    /// Region id from generation.
    pub region: u32,
}

/// A cross-tile adjacency link.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Link {
    /// Polygon on this side.
    pub from: PolyRef,
    /// Edge index on `from`.
    pub edge: u8,
    /// Polygon across the tile boundary.
    pub to: PolyRef,
}

/// An off-mesh connection (jump, door, ladder): a direct edge between
/// the polygons nearest its two endpoints.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OffMeshConn {
    /// Start point.
    pub from: V3,
    /// End point.
    pub to: V3,
    /// Snap radius used to bind endpoints to polygons.
    pub radius: f32,
    /// Whether the edge can be traversed in both directions.
    pub bidirectional: bool,
    /// Area id charged for the connection.
    pub area: u8,
    /// Polygon bound to `from` (set by `NavMesh::add_offmesh`).
    pub from_poly: Option<PolyRef>,
    /// Polygon bound to `to`.
    pub to_poly: Option<PolyRef>,
}

/// One BV-tree node over a tile's polygon x/z bounds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BvNode {
    /// Min x/z of the node bounds.
    pub min: [f32; 2],
    /// Max x/z of the node bounds.
    pub max: [f32; 2],
    /// Left child node index, or -1 for a leaf.
    pub left: i32,
    /// Right child node index, or -1 for a leaf.
    pub right: i32,
    /// Polygon index for a leaf, or -1 for an interior node.
    pub poly: i32,
}

/// One navmesh tile: its polygons plus a BV-tree over them.
#[derive(Debug, Clone, PartialEq)]
pub struct Tile {
    /// Tile grid coordinate (x, z).
    pub coord: (i32, i32),
    /// Polygons local to this tile.
    pub polys: Vec<NavPoly>,
    /// BV-tree nodes; node 0 is the root when non-empty.
    pub bv: Vec<BvNode>,
}

/// The runtime navmesh.
#[derive(Debug, Clone, PartialEq)]
pub struct NavMesh {
    /// Tiles in deterministic (coord-sorted) order.
    pub tiles: Vec<Tile>,
    /// Cross-tile links.
    pub links: Vec<Link>,
    /// Off-mesh connections.
    pub offmesh: Vec<OffMeshConn>,
    /// Detail triangles per global polygon, in `iter_refs` order.
    pub detail_tris: Vec<[V3; 3]>,
}

impl NavMesh {
    /// Total polygon count across tiles.
    pub fn poly_count(&self) -> usize {
        self.tiles.iter().map(|t| t.polys.len()).sum()
    }
    /// Iterate every polygon reference in deterministic order.
    pub fn iter_refs(&self) -> impl Iterator<Item = PolyRef> + '_ {
        self.tiles.iter().enumerate().flat_map(|(ti, t)| {
            (0..t.polys.len()).map(move |pi| ((ti as u32) << POLY_BITS) | pi as u32)
        })
    }
    /// Look up a polygon by reference.
    pub fn poly(&self, r: PolyRef) -> Option<&NavPoly> {
        self.tiles
            .get(ref_tile(r) as usize)?
            .polys
            .get(ref_poly(r) as usize)
    }
    fn poly_index(&self, r: PolyRef) -> Option<usize> {
        // Global dense index in iter_refs order (for search arrays).
        let mut base = 0usize;
        for (ti, t) in self.tiles.iter().enumerate() {
            if ti as u32 == ref_tile(r) {
                let p = ref_poly(r) as usize;
                return if p < t.polys.len() {
                    Some(base + p)
                } else {
                    None
                };
            }
            base += t.polys.len();
        }
        None
    }
    fn ref_at_index(&self, mut idx: usize) -> Option<PolyRef> {
        for (ti, t) in self.tiles.iter().enumerate() {
            if idx < t.polys.len() {
                return Some(((ti as u32) << POLY_BITS) | idx as u32);
            }
            idx -= t.polys.len();
        }
        None
    }
    /// Add an off-mesh connection, binding each endpoint to the
    /// nearest polygon within `radius` (error when unbound).
    pub fn add_offmesh(&mut self, mut conn: OffMeshConn) -> Result<usize> {
        let half = [conn.radius, conn.radius * 4.0, conn.radius];
        let a = self.find_nearest_poly(conn.from, half).ok_or_else(|| {
            crate::NavError::new("LNAV-OFFMESH-UNBOUND", "off-mesh start off mesh")
        })?;
        let b = self
            .find_nearest_poly(conn.to, half)
            .ok_or_else(|| crate::NavError::new("LNAV-OFFMESH-UNBOUND", "off-mesh end off mesh"))?;
        conn.from_poly = Some(a.0);
        conn.to_poly = Some(b.0);
        if self.offmesh.len() >= 65_536 {
            return err("LNAV-TOO-MANY-OFFMESH", "off-mesh connection cap reached");
        }
        self.offmesh.push(conn);
        Ok(self.offmesh.len() - 1)
    }

    /// Nearest polygon to `point` whose closest point lies within the
    /// `half_extents` box around the point. Uses each tile's BV-tree.
    /// Returns the reference and the closest point on the polygon.
    pub fn find_nearest_poly(&self, point: V3, half_extents: V3) -> Option<(PolyRef, V3)> {
        let mut best: Option<(f32, PolyRef, V3)> = None;
        for (ti, tile) in self.tiles.iter().enumerate() {
            let mut stack: Vec<usize> = if tile.bv.is_empty() {
                Vec::new()
            } else {
                vec![0]
            };
            let mut candidates: Vec<usize> = Vec::new();
            while let Some(ni) = stack.pop() {
                let node = tile.bv[ni];
                if point[0] + half_extents[0] < node.min[0]
                    || point[0] - half_extents[0] > node.max[0]
                    || point[2] + half_extents[2] < node.min[1]
                    || point[2] - half_extents[2] > node.max[1]
                {
                    continue;
                }
                if node.poly >= 0 {
                    candidates.push(node.poly as usize);
                } else {
                    if node.left >= 0 {
                        stack.push(node.left as usize);
                    }
                    if node.right >= 0 {
                        stack.push(node.right as usize);
                    }
                }
            }
            if tile.bv.is_empty() {
                candidates = (0..tile.polys.len()).collect();
            }
            for pi in candidates {
                let poly = &tile.polys[pi];
                let q = closest_point_on_poly_xz(&poly.verts, point);
                let dx = (q[0] - point[0]).abs();
                let dy = (q[1] - point[1]).abs();
                let dz = (q[2] - point[2]).abs();
                if dx > half_extents[0] || dy > half_extents[1] || dz > half_extents[2] {
                    continue;
                }
                // A polygon the point stands *on* (inside in x/z)
                // always beats a merely-near polygon: score standing
                // candidates by height difference only, in a class
                // below every non-standing score.
                let over = point_in_poly_xz(&poly.verts, point);
                let d = if over {
                    dy * dy - 1.0e9
                } else {
                    dx * dx + dy * dy + dz * dz
                };
                let r = ((ti as u32) << POLY_BITS) | pi as u32;
                if best.is_none_or(|(bd, _, _)| d < bd) {
                    best = Some((d, r, q));
                }
            }
        }
        best.map(|(_, r, q)| (r, q))
    }

    /// Closest point on a named polygon to `point`.
    pub fn closest_point_on_poly(&self, r: PolyRef, point: V3) -> Option<V3> {
        let p = self.poly(r)?;
        Some(closest_point_on_poly_xz(&p.verts, point))
    }

    /// Height (y) of the mesh at `point` on polygon `r`, from the
    /// detail triangle when present, else the polygon plane.
    pub fn height_at(&self, r: PolyRef, point: V3) -> Option<f32> {
        let idx = self.poly_index(r)?;
        if let Some(tri) = self.detail_tris.get(idx)
            && point_in_poly_xz(tri, point)
        {
            return Some(crate::bary_y(tri, point)[1]);
        }
        self.closest_point_on_poly(r, point).map(|q| q[1])
    }

    /// Neighbours of `r` for the path search, in edge order (then
    /// links, then off-mesh connections — the order first-discovery
    /// node positions are decided in). Each entry carries the node
    /// position a Detour search reaching the neighbour from `r`
    /// would carry: the shared edge's midpoint for polygon and
    /// link steps (`getEdgeMidPoint`), or the far endpoint for an
    /// off-mesh step, with the near endpoint as a via point so the
    /// step is charged through both connection endpoints.
    fn search_neighbours(&self, r: PolyRef) -> Vec<(PolyRef, V3, Option<V3>)> {
        fn mid(a: V3, b: V3) -> V3 {
            [
                (a[0] + b[0]) / 2.0,
                (a[1] + b[1]) / 2.0,
                (a[2] + b[2]) / 2.0,
            ]
        }
        let mut out = Vec::new();
        if let Some(p) = self.poly(r) {
            for (e, &n) in p.neighbors.iter().enumerate() {
                if let Some(n) = n {
                    out.push((n, mid(p.verts[e], p.verts[(e + 1) % p.verts.len()]), None));
                }
            }
            for link in &self.links {
                if link.from == r {
                    let e = link.edge as usize;
                    if e < p.verts.len() {
                        out.push((
                            link.to,
                            mid(p.verts[e], p.verts[(e + 1) % p.verts.len()]),
                            None,
                        ));
                    }
                }
            }
        }
        for conn in &self.offmesh {
            match (conn.from_poly, conn.to_poly) {
                (Some(a), Some(b)) if a == r => out.push((b, conn.to, Some(conn.from))),
                (Some(a), Some(b)) if b == r && conn.bidirectional => {
                    out.push((a, conn.from, Some(conn.to)))
                }
                _ => {}
            }
        }
        out
    }

    /// A* path search over the polygon graph. Returns the polygon
    /// corridor from start to goal (inclusive), or `None` when no
    /// route exists. Start/goal points are snapped to the mesh.
    pub fn find_path(&self, start: V3, end: V3) -> Option<Vec<PolyRef>> {
        let mut search = SlicedSearch::new(self, start, end).ok()?;
        match search.run_to_completion(self) {
            Ok(true) => search.take_path(self),
            _ => None,
        }
    }

    /// Straightened waypoint path: A* corridor + funnel pass.
    /// Returns world-space waypoints from `start` to `end`.
    pub fn find_straight_path(&self, start: V3, end: V3) -> Option<Vec<V3>> {
        let corridor = self.find_path(start, end)?;
        let half = [1.0, 4.0, 1.0];
        let (_, s) = self.find_nearest_poly(start, half)?;
        let (_, e) = self.find_nearest_poly(end, half)?;
        Some(funnel(self, &corridor, s, e))
    }

    /// Raycast from `start` toward `end` across the mesh. Returns the
    /// hit parameter t in [0,1] along the segment (1.0 = reached the
    /// end on-mesh) and the hit point; the visited corridor is in
    /// `visited` when a hit stops the walk early.
    pub fn raycast(&self, start: V3, end: V3) -> Option<RaycastHit> {
        let half = [1.0, 4.0, 1.0];
        let (mut cur, _) = self.find_nearest_poly(start, half)?;
        let mut visited = vec![cur];
        // Walk from the raw start: when the start snaps in from
        // outside the polygon, the segment first *enters* through
        // the snapped edge, and the walk must see that crossing.
        let mut from_point = start;
        let mut steps = 0usize;
        let mut jumps = 0usize;
        loop {
            steps += 1;
            if steps > limits::TRAVERSAL_STEPS_MAX {
                return None;
            }
            let poly = self.poly(cur)?;
            if point_in_poly_xz(&poly.verts, end) {
                let hit = closest_point_on_poly_xz(&poly.verts, end);
                return Some(RaycastHit {
                    t: 1.0,
                    point: hit,
                    visited,
                });
            }
            // Polygons are triangles (convex): the segment's exit
            // from this polygon is its *largest*-t edge crossing.
            // (The smallest-t crossing is the entry, which the walk
            // must not bounce back through; a corner-clipping
            // segment whose exit leads back to the previous polygon
            // ends the walk as a hit at that crossing.)
            let mut best: Option<(f32, usize, V3)> = None;
            for e in 0..poly.verts.len() {
                let a = poly.verts[e];
                let b = poly.verts[(e + 1) % poly.verts.len()];
                if let Some((t, q)) = segment_cross_xz(from_point, end, a, b) {
                    if dist_xz(from_point, q) < 1e-5 {
                        continue;
                    }
                    if best.is_none_or(|(bt, _, _)| t > bt) {
                        best = Some((t, e, q));
                    }
                }
            }
            let (t, edge, q) = best?;
            let total = dist_xz(start, end);
            let travelled = dist_xz(start, q);
            let overall_t = if total > 1e-9 {
                (travelled / total).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let _ = t;
            let next = poly.neighbors[edge].or_else(|| {
                self.links
                    .iter()
                    .find(|l| l.from == cur && l.edge as usize == edge)
                    .map(|l| l.to)
            });
            match next {
                Some(next) if !visited.contains(&next) => {
                    cur = next;
                    visited.push(cur);
                    from_point = q;
                }
                _ => {
                    // Height-aware seam jump (D5): the exit edge may
                    // border a polygon whose triangulation shares no
                    // exact edge with this one (a within-climb
                    // height step between independently triangulated
                    // regions). Probe just past the crossing along
                    // the ray; if a polygon stands there whose
                    // surface height at the probe is within one
                    // climb step of this polygon's height at the
                    // crossing, continue the walk across the seam —
                    // the Detour behaviour on a merged polymesh,
                    // where no seam exists.
                    let jumped = if jumps < 8 {
                        let dxz = dist_xz(start, end);
                        let (ux, uz) = if dxz > 1e-9 {
                            ((end[0] - start[0]) / dxz, (end[2] - start[2]) / dxz)
                        } else {
                            (0.0, 0.0)
                        };
                        let probe = [q[0] + ux * 0.15, q[1], q[2] + uz * 0.15];
                        self.find_nearest_poly(probe, [0.4, 2.0, 0.4])
                            .and_then(|(np, _)| {
                                if np == cur || visited.contains(&np) {
                                    return None;
                                }
                                let h_here = self.height_at(cur, q)?;
                                let h_there = self.height_at(np, probe)?;
                                if (h_there - h_here).abs() <= 0.5 {
                                    Some(np)
                                } else {
                                    None
                                }
                            })
                    } else {
                        None
                    };
                    match jumped {
                        Some(np) => {
                            jumps += 1;
                            cur = np;
                            visited.push(cur);
                            from_point = q;
                        }
                        None => {
                            return Some(RaycastHit {
                                t: overall_t,
                                point: q,
                                visited,
                            });
                        }
                    }
                }
            }
        }
    }

    /// Move from `start` by `delta` (x/z used), clamped to the mesh:
    /// crosses into neighbour polygons where possible and slides
    /// along boundary edges otherwise. Returns the end point on-mesh.
    pub fn move_along_surface(&self, start: V3, delta: V3) -> Option<V3> {
        let half = [1.0, 4.0, 1.0];
        let (mut cur, mut pos) = self.find_nearest_poly(start, half)?;
        let mut remaining = [delta[0], delta[2]];
        let mut entry_edge: Option<usize> = None;
        for _ in 0..64 {
            if (remaining[0].abs() + remaining[1].abs()) <= 1e-9 {
                break;
            }
            let poly = self.poly(cur)?.clone();
            let target = [pos[0] + remaining[0], pos[2] + remaining[1]];
            if point_in_poly_xz(&poly.verts, [target[0], pos[1], target[1]]) {
                let tp = [target[0], pos[1], target[1]];
                pos = closest_point_on_poly_xz(&poly.verts, tp);
                break;
            }
            // Earliest exit edge along the movement (skipping the
            // entry edge, whose t ~ 0 crossings bounce the walk).
            let mut best: Option<(f32, usize, V3)> = None;
            for e in 0..poly.verts.len() {
                if Some(e) == entry_edge {
                    continue;
                }
                let a = poly.verts[e];
                let b = poly.verts[(e + 1) % poly.verts.len()];
                if let Some((t, q)) = segment_cross_xz(pos, [target[0], pos[1], target[1]], a, b) {
                    if dist_xz(pos, q) < 1e-5 {
                        continue;
                    }
                    if best.is_none_or(|(bt, _, _)| t < bt) {
                        best = Some((t, e, q));
                    }
                }
            }
            let Some((t, edge, q)) = best else {
                pos = closest_point_on_poly_xz(&poly.verts, [target[0], pos[1], target[1]]);
                break;
            };
            let used = [remaining[0] * t, remaining[1] * t];
            remaining = [remaining[0] - used[0], remaining[1] - used[1]];
            pos = q;
            let next = poly.neighbors[edge].or_else(|| {
                self.links
                    .iter()
                    .find(|l| l.from == cur && l.edge as usize == edge)
                    .map(|l| l.to)
            });
            match next {
                Some(n) => {
                    let prev = cur;
                    cur = n;
                    entry_edge = self.poly(cur).and_then(|np| {
                        np.neighbors
                            .iter()
                            .position(|&nb| nb == Some(prev))
                            .or_else(|| {
                                self.links
                                    .iter()
                                    .find(|l| l.from == cur && l.to == prev)
                                    .map(|l| l.edge as usize)
                            })
                    });
                }
                None => {
                    // Slide: project the remainder onto the edge direction.
                    entry_edge = Some(edge);
                    let a = poly.verts[edge];
                    let b = poly.verts[(edge + 1) % poly.verts.len()];
                    let ex = b[0] - a[0];
                    let ez = b[2] - a[2];
                    let denom = ex * ex + ez * ez;
                    if denom <= 1e-12 {
                        break;
                    }
                    let s = (remaining[0] * ex + remaining[1] * ez) / denom;
                    remaining = [ex * s, ez * s];
                    if (remaining[0].abs() + remaining[1].abs()) <= 1e-9 {
                        break;
                    }
                }
            }
        }
        Some(pos)
    }

    /// Deterministic text dump of the whole navmesh (the crate's own
    /// debug surface; GRILL.md mechanism 14 disposition).
    pub fn dump(&self) -> String {
        let mut out = String::new();
        out.push_str("lumen-nav dump v1\n");
        out.push_str(&format!(
            "tiles {} polys {} links {} offmesh {}\n",
            self.tiles.len(),
            self.poly_count(),
            self.links.len(),
            self.offmesh.len()
        ));
        for r in self.iter_refs() {
            let p = self.poly(r).expect("ref from iter_refs");
            out.push_str(&format!(
                "poly {} area {} region {} verts",
                r, p.area, p.region
            ));
            for v in &p.verts {
                out.push_str(&format!(" ({:.4},{:.4},{:.4})", v[0], v[1], v[2]));
            }
            out.push_str(" neighbors");
            for n in &p.neighbors {
                match n {
                    Some(n) => out.push_str(&format!(" {n}")),
                    None => out.push_str(" -"),
                }
            }
            out.push('\n');
        }
        for l in &self.links {
            out.push_str(&format!("link {} edge {} -> {}\n", l.from, l.edge, l.to));
        }
        for (i, c) in self.offmesh.iter().enumerate() {
            out.push_str(&format!(
                "offmesh {} ({:.4},{:.4},{:.4}) -> ({:.4},{:.4},{:.4}) bidir {} area {}\n",
                i,
                c.from[0],
                c.from[1],
                c.from[2],
                c.to[0],
                c.to[1],
                c.to[2],
                c.bidirectional,
                c.area
            ));
        }
        out
    }
}

/// Result of a raycast.
#[derive(Debug, Clone, PartialEq)]
pub struct RaycastHit {
    /// Parameter along the start->end segment where the walk stopped.
    pub t: f32,
    /// World point where the walk stopped.
    pub point: V3,
    /// Polygons visited, in order.
    pub visited: Vec<PolyRef>,
}

fn dist3(a: V3, b: V3) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}
fn dist_xz(a: V3, b: V3) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// Segment (p->q) vs segment (a->b) crossing in x/z; returns the
/// parameter along p->q and the crossing point (y lerped along p->q).
fn segment_cross_xz(p: V3, q: V3, a: V3, b: V3) -> Option<(f32, V3)> {
    let r = (q[0] - p[0], q[2] - p[2]);
    let s = (b[0] - a[0], b[2] - a[2]);
    let denom = cross2(r.0, r.1, s.0, s.1);
    if denom.abs() <= 1e-12 {
        return None;
    }
    let qp = (a[0] - p[0], a[2] - p[2]);
    let t = cross2(qp.0, qp.1, s.0, s.1) / denom;
    let u = cross2(qp.0, qp.1, r.0, r.1) / denom;
    if (1e-9..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
        Some((
            t,
            [p[0] + r.0 * t, p[1] + (q[1] - p[1]) * t, p[2] + r.1 * t],
        ))
    } else {
        None
    }
}

/// The funnel (string-pulling) pass over a corridor's portals.
fn funnel(mesh: &NavMesh, corridor: &[PolyRef], start: V3, end: V3) -> Vec<V3> {
    // Portals: for each corridor step, the shared edge (left, right)
    // as seen walking from start to end.
    let mut portals: Vec<(V3, V3)> = Vec::with_capacity(corridor.len() + 1);
    portals.push((start, start));
    for w in corridor.windows(2) {
        let (a, b) = (w[0], w[1]);
        let Some(pa) = mesh.poly(a) else { continue };
        let edge = pa.neighbors.iter().position(|&n| n == Some(b)).or_else(|| {
            mesh.links
                .iter()
                .find(|l| l.from == a && l.to == b)
                .map(|l| l.edge as usize)
        });
        let Some(e) = edge else { continue };
        let v0 = pa.verts[e];
        let v1 = pa.verts[(e + 1) % pa.verts.len()];
        // Portal orientation comes from the polygon's own winding,
        // as in Detour's getPortalPoints: walking from `a` to `b`,
        // the shared edge's first vertex is the left point and its
        // second is the right. (The centroid-direction heuristic
        // this replaces flipped portals whose shared edge the
        // centroid line crossed, bending the funnel — round-4 D4
        // evidence, BUILD-NAV.md.)
        portals.push((v0, v1));
    }
    portals.push((end, end));
    // Classic funnel with an apex index.
    let mut out: Vec<V3> = vec![start];
    let (mut left_idx, mut right_idx) = (0usize, 0usize);
    let (mut apex_pt, mut left_pt, mut right_pt) = (start, start, start);
    let mut i = 1usize;
    let mut guard = 0usize;
    while i < portals.len() && guard <= limits::PATH_POINTS_MAX {
        guard += 1;
        let (l, r) = portals[i];
        // Right vertex.
        if cross2(
            r[0] - apex_pt[0],
            r[2] - apex_pt[2],
            right_pt[0] - apex_pt[0],
            right_pt[2] - apex_pt[2],
        ) <= 0.0
        {
            if apex_pt == r
                || cross2(
                    r[0] - apex_pt[0],
                    r[2] - apex_pt[2],
                    left_pt[0] - apex_pt[0],
                    left_pt[2] - apex_pt[2],
                ) >= 0.0
            {
                right_pt = r;
                right_idx = i;
            } else {
                // Left vertex becomes the new apex.
                if out.last() != Some(&left_pt) {
                    out.push(left_pt);
                }
                apex_pt = left_pt;
                let apex = left_idx;
                left_pt = apex_pt;
                right_pt = apex_pt;
                left_idx = apex;
                right_idx = apex;
                i = apex + 1;
                continue;
            }
        }
        // Left vertex.
        if cross2(
            l[0] - apex_pt[0],
            l[2] - apex_pt[2],
            left_pt[0] - apex_pt[0],
            left_pt[2] - apex_pt[2],
        ) >= 0.0
        {
            if apex_pt == l
                || cross2(
                    l[0] - apex_pt[0],
                    l[2] - apex_pt[2],
                    right_pt[0] - apex_pt[0],
                    right_pt[2] - apex_pt[2],
                ) <= 0.0
            {
                left_pt = l;
                left_idx = i;
            } else {
                if out.last() != Some(&right_pt) {
                    out.push(right_pt);
                }
                apex_pt = right_pt;
                let apex = right_idx;
                left_pt = apex_pt;
                right_pt = apex_pt;
                left_idx = apex;
                right_idx = apex;
                i = apex + 1;
                continue;
            }
        }
        i += 1;
    }
    if out.last() != Some(&end) {
        out.push(end);
    }
    out
}

/// Status of a sliced search update.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SliceStatus {
    /// Still searching.
    InProgress,
    /// Path found.
    Done,
    /// No path exists (or the node budget is exhausted).
    NotFound,
}

#[derive(Clone)]
struct HeapNode {
    f: f32,
    idx: usize,
}
impl PartialEq for HeapNode {
    fn eq(&self, other: &Self) -> bool {
        self.f == other.f && self.idx == other.idx
    }
}
impl Eq for HeapNode {}
impl PartialOrd for HeapNode {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for HeapNode {
    fn cmp(&self, other: &Self) -> Ordering {
        // Min-heap by f, tie-broken by dense index for determinism.
        other
            .f
            .partial_cmp(&self.f)
            .unwrap_or(Ordering::Equal)
            .then_with(|| other.idx.cmp(&self.idx))
    }
}

/// Heuristic scale of the path search (Detour's `H_SCALE`): the
/// heuristic is kept just under the true distance so equal-cost
/// ties resolve toward the goal.
const HEURISTIC_SCALE: f32 = 0.999;

/// A sliced (budget-bounded) A* search: construct, then call
/// `update` with a per-call node budget until it reports `Done` or
/// `NotFound`. Total expansions are capped by `SEARCH_NODES_MAX`.
///
/// The cost model is Detour's `findPath`: a node's position is the
/// start point for the start node and the shared edge's midpoint
/// for every other node, fixed at first discovery; cost accumulates
/// the distances between consecutive node positions, with the goal
/// node additionally charged the leg from its position to the end
/// point; the heuristic is the scaled distance from the node
/// position to the end point; updates compare total cost and may
/// reopen a closed node. (The centroid-to-centroid proxy this
/// replaces chose different corridors than the oracle on the
/// parity fixture — round-4 D4 evidence, BUILD-NAV.md.)
pub struct SlicedSearch {
    start_idx: usize,
    goal_idx: usize,
    end: V3,
    pos: Vec<V3>,
    cost: Vec<f32>,
    total: Vec<f32>,
    parent: Vec<i64>,
    state: Vec<u8>, // 0 unseen, 1 open, 2 closed
    open: BinaryHeap<HeapNode>,
    expanded: usize,
    status: SliceStatus,
}

impl SlicedSearch {
    /// Start a sliced search; endpoints snap to the mesh within a
    /// fixed search box (error when either is off-mesh).
    pub fn new(mesh: &NavMesh, start: V3, end: V3) -> Result<Self> {
        let half = [1.0, 4.0, 1.0];
        let (sr, _) = mesh
            .find_nearest_poly(start, half)
            .ok_or_else(|| crate::NavError::new("LNAV-START-OFF-MESH", "start point off mesh"))?;
        let (gr, _) = mesh
            .find_nearest_poly(end, half)
            .ok_or_else(|| crate::NavError::new("LNAV-GOAL-OFF-MESH", "goal point off mesh"))?;
        let n = mesh.poly_count();
        let mut pos = vec![[0.0; 3]; n];
        let mut cost = vec![f32::INFINITY; n];
        let mut total = vec![f32::INFINITY; n];
        let parent = vec![-1i64; n];
        let mut state = vec![0u8; n];
        let mut open = BinaryHeap::new();
        let si = mesh.poly_index(sr).unwrap_or(0);
        let gi = mesh.poly_index(gr).unwrap_or(0);
        pos[si] = start;
        cost[si] = 0.0;
        total[si] = dist3(start, end) * HEURISTIC_SCALE;
        state[si] = 1;
        open.push(HeapNode {
            f: total[si],
            idx: si,
        });
        Ok(Self {
            start_idx: si,
            goal_idx: gi,
            end,
            pos,
            cost,
            total,
            parent,
            state,
            open,
            expanded: 0,
            status: SliceStatus::InProgress,
        })
    }

    /// Expand at most `budget` nodes against `mesh`.
    pub fn update(&mut self, mesh: &NavMesh, budget: usize) -> SliceStatus {
        if self.status != SliceStatus::InProgress {
            return self.status;
        }
        let mut spent = 0usize;
        while spent < budget {
            let Some(node) = self.open.pop() else {
                self.status = SliceStatus::NotFound;
                return self.status;
            };
            // Superseded heap entries (a better total was pushed
            // after this one) and already-closed nodes are free:
            // they do not consume budget.
            if self.state[node.idx] != 1 || node.f > self.total[node.idx] + 1e-6 {
                continue;
            }
            self.state[node.idx] = 2;
            self.expanded += 1;
            spent += 1;
            if self.expanded > limits::SEARCH_NODES_MAX {
                self.status = SliceStatus::NotFound;
                return self.status;
            }
            if node.idx == self.goal_idx {
                self.status = SliceStatus::Done;
                return self.status;
            }
            let Some(r) = mesh.ref_at_index(node.idx) else {
                continue;
            };
            let node_pos = self.pos[node.idx];
            let node_cost = self.cost[node.idx];
            let parent_idx = self.parent[node.idx];
            for (next, npos, via) in mesh.search_neighbours(r) {
                let Some(ni) = mesh.poly_index(next) else {
                    continue;
                };
                // The search does not expand back to the parent
                // polygon it was reached from.
                if parent_idx >= 0 && ni == parent_idx as usize {
                    continue;
                }
                // First discovery fixes the node position; a later,
                // cheaper arrival keeps it.
                if self.state[ni] == 0 {
                    self.pos[ni] = npos;
                }
                let step = match via {
                    Some(v) => dist3(node_pos, v) + dist3(v, self.pos[ni]),
                    None => dist3(node_pos, self.pos[ni]),
                };
                let (ncost, ntotal) = if ni == self.goal_idx {
                    // Goal leg: charge through the goal node's
                    // position to the end point itself, and carry
                    // no heuristic.
                    let c = node_cost + step + dist3(self.pos[ni], self.end);
                    (c, c)
                } else {
                    let c = node_cost + step;
                    (c, c + dist3(self.pos[ni], self.end) * HEURISTIC_SCALE)
                };
                // Updates compare total cost; an equal or worse
                // total leaves the node (open or closed) untouched,
                // a better one reopens it if it was closed.
                if self.state[ni] != 0 && ntotal >= self.total[ni] {
                    continue;
                }
                self.cost[ni] = ncost;
                self.total[ni] = ntotal;
                self.parent[ni] = node.idx as i64;
                self.state[ni] = 1;
                self.open.push(HeapNode { f: ntotal, idx: ni });
            }
        }
        self.status
    }

    /// Run updates until the search resolves.
    pub fn run_to_completion(&mut self, mesh: &NavMesh) -> Result<bool> {
        loop {
            match self.update(mesh, 4096) {
                SliceStatus::Done => return Ok(true),
                SliceStatus::NotFound => return Ok(false),
                SliceStatus::InProgress => {}
            }
        }
    }

    /// Take the found corridor (start -> goal order).
    pub fn take_path(&self, mesh: &NavMesh) -> Option<Vec<PolyRef>> {
        if self.status != SliceStatus::Done {
            return None;
        }
        let mut idx_path = Vec::new();
        let mut cur = self.goal_idx as i64;
        let mut guard = 0usize;
        while cur >= 0 && guard <= limits::SEARCH_NODES_MAX {
            guard += 1;
            idx_path.push(cur as usize);
            if cur as usize == self.start_idx {
                break;
            }
            cur = self.parent[cur as usize];
        }
        if idx_path.last() != Some(&self.start_idx) {
            return None;
        }
        idx_path.reverse();
        idx_path.iter().map(|&i| mesh.ref_at_index(i)).collect()
    }
}

/// Build the runtime navmesh from a generation `PolyMesh`. Polygons
/// are partitioned into tiles by centroid on a `tile_size` grid
/// (0 = a single tile); adjacency across a tile boundary becomes a
/// cross-tile `Link`, adjacency inside a tile stays on the polygon.
pub fn build_navmesh(pmesh: &PolyMesh, tile_size: f32) -> Result<NavMesh> {
    if pmesh.polys.len() > limits::POLYS_MAX {
        return err("LNAV-TOO-MANY-POLYS", "polygon count over the runtime cap");
    }
    // Assign tiles.
    let mut tile_of: Vec<(i32, i32)> = Vec::with_capacity(pmesh.polys.len());
    for poly in &pmesh.polys {
        let c = crate::generate::poly_centroid(pmesh, poly);
        let coord = if tile_size > 0.0 {
            (
                (c[0] / tile_size).floor() as i32,
                (c[2] / tile_size).floor() as i32,
            )
        } else {
            (0, 0)
        };
        tile_of.push(coord);
    }
    let mut coords: Vec<(i32, i32)> = tile_of.clone();
    coords.sort_unstable();
    coords.dedup();
    let tile_index: BTreeMap<(i32, i32), usize> =
        coords.iter().enumerate().map(|(i, &c)| (c, i)).collect();
    // Global poly index -> (tile idx, local idx)
    let mut local_of: Vec<(usize, u32)> = vec![(0, 0); pmesh.polys.len()];
    let mut counts: Vec<u32> = vec![0; coords.len()];
    for (gi, coord) in tile_of.iter().enumerate() {
        let ti = tile_index[coord];
        local_of[gi] = (ti, counts[ti]);
        counts[ti] += 1;
    }
    let ref_of = |gi: usize| -> Result<PolyRef> {
        let (ti, local) = local_of[gi];
        make_ref(ti as u32, local)
    };
    let mut tiles: Vec<Tile> = coords
        .iter()
        .map(|&coord| Tile {
            coord,
            polys: Vec::new(),
            bv: Vec::new(),
        })
        .collect();
    // Deterministic placement: iterate tiles, then locals.
    let mut dense: Vec<usize> = Vec::with_capacity(pmesh.polys.len());
    for (ti, _) in coords.iter().enumerate() {
        let mut locals: Vec<usize> = (0..pmesh.polys.len())
            .filter(|&gi| local_of[gi].0 == ti)
            .collect();
        locals.sort_by_key(|&gi| local_of[gi].1);
        for gi in locals {
            dense.push(gi);
            let poly = &pmesh.polys[gi];
            let verts: Vec<V3> = poly
                .verts
                .iter()
                .map(|&vi| pmesh.verts[vi as usize])
                .collect();
            tiles[ti].polys.push(NavPoly {
                verts,
                neighbors: vec![None; poly.verts.len()],
                area: poly.area,
                region: poly.region,
            });
        }
    }
    // Wire neighbours and cross-tile links.
    let mut links: Vec<Link> = Vec::new();
    for (gi, poly) in pmesh.polys.iter().enumerate() {
        let (ti, _) = local_of[gi];
        let from = ref_of(gi)?;
        for (e, n) in poly.neighbors.iter().enumerate() {
            let Some(n) = n else { continue };
            let (nti, _) = local_of[*n as usize];
            let to = ref_of(*n as usize)?;
            if nti == ti {
                tiles[ti].polys[local_of[gi].1 as usize].neighbors[e] = Some(to);
            } else {
                links.push(Link {
                    from,
                    edge: e as u8,
                    to,
                });
            }
        }
    }
    links.sort_by_key(|l| (l.from, l.edge));
    // Detail triangles in dense (iter_refs) order.
    // Representative detail triangle per polygon (its first detail
    // triangle, from the round-3 upstream detail mesh), keeping the
    // runtime height lookup's shape; polygons without detail
    // triangles fall back to their first fan triangle.
    let detail_tris: Vec<[V3; 3]> = dense
        .iter()
        .map(|&gi| {
            let m = pmesh.detail_meshes[gi];
            let (vb, tb) = (m[0] as usize, m[2] as usize);
            if m[3] > 0 {
                let t = pmesh.detail_tris[tb];
                [
                    pmesh.detail_verts[vb + t[0] as usize],
                    pmesh.detail_verts[vb + t[1] as usize],
                    pmesh.detail_verts[vb + t[2] as usize],
                ]
            } else {
                let p = &pmesh.polys[gi];
                [
                    pmesh.verts[p.verts[0] as usize],
                    pmesh.verts[p.verts[1] as usize],
                    pmesh.verts[p.verts[2] as usize],
                ]
            }
        })
        .collect();
    // BV trees.
    for tile in &mut tiles {
        tile.bv = build_bv(tile);
    }
    Ok(NavMesh {
        tiles,
        links,
        offmesh: Vec::new(),
        detail_tris,
    })
}

fn build_bv(tile: &Tile) -> Vec<BvNode> {
    if tile.polys.is_empty() {
        return Vec::new();
    }
    let mut items: Vec<usize> = (0..tile.polys.len()).collect();
    let mut nodes: Vec<BvNode> = Vec::new();
    build_bv_rec(tile, &mut items, &mut nodes);
    nodes
}

fn build_bv_rec(tile: &Tile, items: &mut [usize], nodes: &mut Vec<BvNode>) -> usize {
    let mut min = [f32::INFINITY; 2];
    let mut max = [f32::NEG_INFINITY; 2];
    for &pi in items.iter() {
        for v in &tile.polys[pi].verts {
            min[0] = min[0].min(v[0]);
            min[1] = min[1].min(v[2]);
            max[0] = max[0].max(v[0]);
            max[1] = max[1].max(v[2]);
        }
    }
    let my = nodes.len();
    nodes.push(BvNode {
        min,
        max,
        left: -1,
        right: -1,
        poly: -1,
    });
    if items.len() == 1 {
        nodes[my].poly = items[0] as i32;
        return my;
    }
    let axis = if (max[0] - min[0]) >= (max[1] - min[1]) {
        0
    } else {
        1
    };
    items.sort_by(|&a, &b| {
        let ca = poly_axis_center(&tile.polys[a], axis);
        let cb = poly_axis_center(&tile.polys[b], axis);
        ca.partial_cmp(&cb)
            .unwrap_or(Ordering::Equal)
            .then(a.cmp(&b))
    });
    let mid = items.len() / 2;
    let (lo, hi) = items.split_at_mut(mid);
    let left = build_bv_rec(tile, lo, nodes) as i32;
    let right = build_bv_rec(tile, hi, nodes) as i32;
    nodes[my].left = left;
    nodes[my].right = right;
    my
}

fn poly_axis_center(p: &NavPoly, axis: usize) -> f32 {
    let mut s = 0.0f32;
    for v in &p.verts {
        s += if axis == 0 { v[0] } else { v[2] };
    }
    s / p.verts.len().max(1) as f32
}

/// Convenience: full pipeline from source mesh to runtime navmesh.
pub fn build_from_mesh(
    mesh: &crate::TriMesh,
    cfg: &crate::Config,
    method: crate::generate::RegionMethod,
) -> Result<NavMesh> {
    let pmesh = crate::generate::build_poly_mesh_from_mesh(mesh, cfg, method)?;
    build_navmesh(&pmesh, cfg.tile_size)
}
