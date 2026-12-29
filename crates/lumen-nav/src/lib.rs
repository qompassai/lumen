//! lumen-nav — clean-room navmesh generation + runtime query for lumen.
//!
//! Generation: triangle mesh -> solid heightfield (slope-marked spans)
//! -> span filters -> compact heightfield (erosion + distance field)
//! -> region segmentation (watershed or monotone) -> contours with
//! bounded simplification error -> polygon mesh + detail mesh.
//! Runtime: tiled navmesh with cross-tile links, per-tile BV-trees and
//! off-mesh connections; A* over the polygon graph, funnel straight
//! path, raycast, move-along-surface, nearest-poly / closest-point,
//! and a sliced (budget-bounded) search.
//!
//! Clean-room: implemented from mechanism descriptions only
//! (Recast Navigation grill, SFW leg, 2026-12-29). No upstream code.
//! Residual, named: the layer-based region partition for multi-storey
//! spaces is not built — watershed and monotone cover the fleet's
//! single-storey consumers; the layer variant is the re-entry item
//! when a multi-storey title arrives (GRILL.md mechanism 4).

#![forbid(unsafe_code)]

pub mod generate;
pub mod query;

use std::fmt;

/// World-space point/vector.
pub type V3 = [f32; 3];

/// Area id for "not walkable".
pub const AREA_NULL: u8 = 0;
/// Area id for generic walkable ground.
pub const AREA_GROUND: u8 = 1;

/// Hard caps (Tiger Style: every loop and allocation is bounded).
pub mod limits {
    /// Max input triangles per build.
    pub const TRIANGLES_MAX: usize = 4_000_000;
    /// Max heightfield cells (width * depth) per build.
    pub const CELLS_MAX: usize = 16_000_000;
    /// Max spans retained per heightfield column.
    pub const SPANS_PER_COLUMN_MAX: usize = 255;
    /// Max vertices in one traced contour.
    pub const CONTOUR_VERTS_MAX: usize = 8192;
    /// Max polygons per navmesh.
    pub const POLYS_MAX: usize = 1_000_000;
    /// Max A* node expansions per (sliced or whole) search.
    pub const SEARCH_NODES_MAX: usize = 1_000_000;
    /// Max funnel output waypoints.
    pub const PATH_POINTS_MAX: usize = 65_536;
    /// Max raycast / move-along-surface polygon crossings.
    pub const TRAVERSAL_STEPS_MAX: usize = 100_000;
}

/// Typed error for every fallible lumen-nav operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NavError {
    code: &'static str,
    message: String,
}

impl NavError {
    /// Build an error with a stable machine-readable code.
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
    /// Stable machine-readable error code.
    pub fn code(&self) -> &'static str {
        self.code
    }
}

impl fmt::Display for NavError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}
impl std::error::Error for NavError {}

/// Result alias for lumen-nav operations.
pub type Result<T> = std::result::Result<T, NavError>;

pub(crate) fn err<T>(code: &'static str, message: impl Into<String>) -> Result<T> {
    Err(NavError::new(code, message))
}

/// An indexed triangle mesh: the generation input.
#[derive(Debug, Clone, PartialEq)]
pub struct TriMesh {
    /// Vertex positions.
    pub verts: Vec<V3>,
    /// Triangle indices, three per triangle.
    pub indices: Vec<u32>,
}

impl TriMesh {
    /// Validate bounds and finiteness; returns the triangle count.
    pub fn validate(&self) -> Result<usize> {
        if !self.indices.len().is_multiple_of(3) {
            return err("LNAV-BAD-INDICES", "index count is not a multiple of 3");
        }
        let tris = self.indices.len() / 3;
        if tris > limits::TRIANGLES_MAX {
            return err(
                "LNAV-TOO-MANY-TRIANGLES",
                "triangle count over the build cap",
            );
        }
        for v in &self.verts {
            if !v.iter().all(|c| c.is_finite()) {
                return err("LNAV-NONFINITE-VERT", "vertex coordinate is not finite");
            }
        }
        for &i in &self.indices {
            if (i as usize) >= self.verts.len() {
                return err(
                    "LNAV-INDEX-OUT-OF-RANGE",
                    "triangle index past the vertex list",
                );
            }
        }
        Ok(tris)
    }
    /// Axis-aligned bounds of the vertex set; error on an empty mesh.
    pub fn bounds(&self) -> Result<(V3, V3)> {
        let mut it = self.verts.iter();
        let Some(first) = it.next() else {
            return err("LNAV-EMPTY-MESH", "mesh has no vertices");
        };
        let mut lo = *first;
        let mut hi = *first;
        for v in it {
            for a in 0..3 {
                lo[a] = lo[a].min(v[a]);
                hi[a] = hi[a].max(v[a]);
            }
        }
        Ok((lo, hi))
    }
}

/// Generation + runtime build configuration. All lengths in world units,
/// angles in degrees. Validated by [`Config::validate`] before any work.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// Heightfield cell size in x/z (world units). Must be > 0.
    pub cell_size: f32,
    /// Heightfield cell height in y (world units). Must be > 0.
    pub cell_height: f32,
    /// Slopes at or above this angle are unwalkable.
    pub walkable_slope_deg: f32,
    /// Minimum headroom (world units) for a span to stay walkable.
    pub walkable_height: f32,
    /// Max step height (world units) between traversable spans.
    pub walkable_climb: f32,
    /// Agent radius (world units): walkable area is eroded by this.
    pub walkable_radius: f32,
    /// Contours longer than this are split (0 = no split limit).
    pub max_edge_len: f32,
    /// Contour simplification error bound (world units).
    pub max_simplification_error: f32,
    /// Regions smaller than this (cells) merge into a neighbour or vanish.
    pub min_region_area: u32,
    /// Regions smaller than this (cells) merge into a neighbour if possible.
    pub merge_region_area: u32,
    /// Max vertices per polygon (3..=64); triangles always satisfy this.
    pub max_verts_per_poly: u32,
    /// Detail-mesh height sampling step (world units); 0 = per-vertex only.
    pub detail_sample_dist: f32,
    /// Detail-mesh height error tolerated (world units).
    pub detail_sample_error: f32,
    /// Runtime tile size in x/z (world units); 0 = one single tile.
    pub tile_size: f32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            cell_size: 0.3,
            cell_height: 0.2,
            walkable_slope_deg: 45.0,
            walkable_height: 2.0,
            walkable_climb: 0.4,
            walkable_radius: 0.6,
            max_edge_len: 12.0,
            max_simplification_error: 1.3,
            min_region_area: 8,
            merge_region_area: 20,
            max_verts_per_poly: 6,
            detail_sample_dist: 6.0,
            detail_sample_error: 1.0,
            tile_size: 0.0,
        }
    }
}

impl Config {
    /// Validate every field; hostile configs are typed errors, never panics.
    pub fn validate(&self) -> Result<()> {
        let bad = |field: &str| err("LNAV-BAD-CONFIG", format!("invalid config field: {field}"));
        if !self.cell_size.is_finite() || self.cell_size <= 0.0 {
            return bad("cell_size");
        }
        if !self.cell_height.is_finite() || self.cell_height <= 0.0 {
            return bad("cell_height");
        }
        if !self.walkable_slope_deg.is_finite() || !(0.0..=90.0).contains(&self.walkable_slope_deg)
        {
            return bad("walkable_slope_deg");
        }
        if !self.walkable_height.is_finite() || self.walkable_height < 0.0 {
            return bad("walkable_height");
        }
        if !self.walkable_climb.is_finite() || self.walkable_climb < 0.0 {
            return bad("walkable_climb");
        }
        if !self.walkable_radius.is_finite() || self.walkable_radius < 0.0 {
            return bad("walkable_radius");
        }
        if !self.max_edge_len.is_finite() || self.max_edge_len < 0.0 {
            return bad("max_edge_len");
        }
        if !self.max_simplification_error.is_finite() || self.max_simplification_error < 0.0 {
            return bad("max_simplification_error");
        }
        if !(3..=64).contains(&self.max_verts_per_poly) {
            return bad("max_verts_per_poly");
        }
        if !self.detail_sample_dist.is_finite() || self.detail_sample_dist < 0.0 {
            return bad("detail_sample_dist");
        }
        if !self.detail_sample_error.is_finite() || self.detail_sample_error < 0.0 {
            return bad("detail_sample_error");
        }
        if !self.tile_size.is_finite() || self.tile_size < 0.0 {
            return bad("tile_size");
        }
        Ok(())
    }
    /// Agent radius expressed in heightfield cells (rounded up).
    pub fn radius_cells(&self) -> u32 {
        (self.walkable_radius / self.cell_size).ceil() as u32
    }
    /// A length in world units expressed in cell-height voxels (rounded up).
    pub fn voxels_y(&self, len: f32) -> u32 {
        (len / self.cell_height).ceil() as u32
    }
}

pub(crate) fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub(crate) fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
/// Signed 2D cross product in the x/z plane.
pub(crate) fn cross2(ax: f32, az: f32, bx: f32, bz: f32) -> f32 {
    ax * bz - az * bx
}
/// Point-in-convex-polygon test in the x/z plane (either winding).
pub(crate) fn point_in_poly_xz(poly: &[V3], p: V3) -> bool {
    if poly.len() < 3 {
        return false;
    }
    let mut sign = 0i32;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        let c = cross2(b[0] - a[0], b[2] - a[2], p[0] - a[0], p[2] - a[2]);
        if c.abs() <= 1e-9 {
            continue;
        }
        let s = if c > 0.0 { 1 } else { -1 };
        if sign == 0 {
            sign = s;
        } else if sign != s {
            return false;
        }
    }
    true
}
/// Closest point to `p` on the x/z polygon (y taken from the nearest
/// edge/vertex, planar-interpolated across the fan when inside).
pub(crate) fn closest_point_on_poly_xz(poly: &[V3], p: V3) -> V3 {
    if point_in_poly_xz(poly, p) {
        // Planar y through the fan triangle that contains p in x/z.
        for i in 1..poly.len().saturating_sub(1) {
            let tri = [poly[0], poly[i], poly[i + 1]];
            if point_in_poly_xz(&tri, p) {
                return bary_y(&tri, p);
            }
        }
        return [p[0], poly[0][1], p[2]];
    }
    let mut best: Option<(f32, V3)> = None;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        let q = closest_point_on_segment_xz(a, b, p);
        let d = (q[0] - p[0]).powi(2) + (q[2] - p[2]).powi(2);
        if best.is_none_or(|(bd, _)| d < bd) {
            best = Some((d, q));
        }
    }
    best.map_or(p, |(_, q)| q)
}
pub(crate) fn closest_point_on_segment_xz(a: V3, b: V3, p: V3) -> V3 {
    let abx = b[0] - a[0];
    let abz = b[2] - a[2];
    let denom = abx * abx + abz * abz;
    let t = if denom <= 1e-12 {
        0.0
    } else {
        (((p[0] - a[0]) * abx + (p[2] - a[2]) * abz) / denom).clamp(0.0, 1.0)
    };
    [a[0] + abx * t, a[1] + (b[1] - a[1]) * t, a[2] + abz * t]
}
pub(crate) fn bary_y(tri: &[V3; 3], p: V3) -> V3 {
    let (a, b, c) = (tri[0], tri[1], tri[2]);
    let denom = cross2(b[0] - a[0], b[2] - a[2], c[0] - a[0], c[2] - a[2]);
    if denom.abs() <= 1e-12 {
        return [p[0], a[1], p[2]];
    }
    let w1 = cross2(p[0] - a[0], p[2] - a[2], c[0] - a[0], c[2] - a[2]) / denom;
    let w2 = cross2(b[0] - a[0], b[2] - a[2], p[0] - a[0], p[2] - a[2]) / denom;
    let w0 = 1.0 - w1 - w2;
    [p[0], w0 * a[1] + w1 * b[1] + w2 * c[1], p[2]]
}
