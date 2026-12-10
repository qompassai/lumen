//! Vector math and the numeric constants of the mechanism.
//!
//! A faithful port of the original add-on's `utils.py` helpers and
//! `constants.py` values. All coordinates are armature-local: the
//! original add-on's apply paths convert world to armature space at
//! their boundary, and every rule below the boundary is local. The
//! Blender-side consumer owns the world transform, so this crate is
//! purely local-space — with an identity armature transform the two
//! agree exactly, which is how the parity fixtures are measured.

/// Smallest length the mechanism treats as non-degenerate.
pub const EPSILON: f64 = 1e-8;
/// `EPSILON` squared, the comparison form used by the plane helpers.
pub const EPSILON_SQ: f64 = EPSILON * EPSILON;
/// Sine threshold below which a direction counts as parallel.
pub const PARALLEL_SIN: f64 = 1e-4;
/// `PARALLEL_SIN` squared.
pub const PARALLEL_SIN_SQ: f64 = PARALLEL_SIN * PARALLEL_SIN;
/// Head-to-parent-tail distance ratio that still counts as connected.
pub const CONNECT_RATIO: f64 = 1e-4;
/// A chain element shorter than this fraction of the chain is noise.
pub const MIN_ELEMENT_RATIO: f64 = 1e-5;
/// Bend a fresh guide starts with (the first midpoint offset ratio).
pub const DEFAULT_BEND: f64 = 0.22;
/// Control-widget scale relative to the average guide element length.
pub const CONTROL_SCALE_RATIO: f64 = 0.2;
/// Name of the control widget object the consumer maintains.
pub const WIDGET_OBJECT_NAME: &str = "boneGuide_control";
/// Custom property carrying a bone's persistent guide id.
pub const ID_PROPERTY: &str = "bone_guide_id";
/// Custom property carrying the id of a bone's symmetry sibling.
pub const SIBLING_ID_PROPERTY: &str = "bone_guide_id_sibling";

/// A point or direction in armature-local space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Vec3 {
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    pub const ZERO: Vec3 = Vec3::new(0.0, 0.0, 0.0);
    pub const X: Vec3 = Vec3::new(1.0, 0.0, 0.0);
    pub const Y: Vec3 = Vec3::new(0.0, 1.0, 0.0);
    pub const Z: Vec3 = Vec3::new(0.0, 0.0, 1.0);

    // Named after the mathutils operations they mirror; the port
    // deliberately keeps method form instead of operator traits so
    // call sites read like the original's vector expressions.
    #[allow(clippy::should_implement_trait)]
    pub fn add(self, other: Vec3) -> Vec3 {
        Vec3::new(self.x + other.x, self.y + other.y, self.z + other.z)
    }

    #[allow(clippy::should_implement_trait)]
    pub fn sub(self, other: Vec3) -> Vec3 {
        Vec3::new(self.x - other.x, self.y - other.y, self.z - other.z)
    }

    pub fn scale(self, factor: f64) -> Vec3 {
        Vec3::new(self.x * factor, self.y * factor, self.z * factor)
    }

    #[allow(clippy::should_implement_trait)]
    pub fn neg(self) -> Vec3 {
        Vec3::new(-self.x, -self.y, -self.z)
    }

    pub fn dot(self, other: Vec3) -> f64 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    pub fn cross(self, other: Vec3) -> Vec3 {
        Vec3::new(
            self.y * other.z - self.z * other.y,
            self.z * other.x - self.x * other.z,
            self.x * other.y - self.y * other.x,
        )
    }

    pub fn length_squared(self) -> f64 {
        self.dot(self)
    }

    pub fn length(self) -> f64 {
        self.length_squared().sqrt()
    }

    /// Blender `Vector.normalized()` semantics: a zero vector
    /// normalises to itself instead of producing NaNs.
    pub fn normalized(self) -> Vec3 {
        let len = self.length();
        if len == 0.0 {
            return Vec3::ZERO;
        }
        self.scale(1.0 / len)
    }

    /// Coordinate by axis index (X=0, Y=1, Z=2).
    pub fn coord(self, index: usize) -> f64 {
        match index {
            0 => self.x,
            1 => self.y,
            _ => self.z,
        }
    }

    /// Copy with one coordinate replaced.
    pub fn with_coord(self, index: usize, value: f64) -> Vec3 {
        match index {
            0 => Vec3::new(value, self.y, self.z),
            1 => Vec3::new(self.x, value, self.z),
            _ => Vec3::new(self.x, self.y, value),
        }
    }

    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }
}

/// Project a point onto the plane through `origin` with unit `normal`.
pub fn project_to_plane(co: Vec3, origin: Vec3, normal: Vec3) -> Vec3 {
    co.sub(normal.scale(co.sub(origin).dot(normal)))
}

/// Project a direction onto the plane perpendicular to unit `normal`
/// and normalise it. `None` when the direction is degenerate or
/// (near-)parallel to the normal.
pub fn project_direction_to_plane(direction: Vec3, normal: Vec3) -> Option<Vec3> {
    if direction.length_squared() < EPSILON_SQ {
        return None;
    }
    let projected = direction.sub(normal.scale(direction.dot(normal)));
    if projected.length_squared() < direction.length_squared() * PARALLEL_SIN_SQ {
        return None;
    }
    Some(projected.normalized())
}

/// Normal of the plane spanned by unit `axis` and `offset`, or `None`
/// when the offset is degenerate or (near-)parallel to the axis.
pub fn plane_normal_from_axis(axis: Vec3, offset: Vec3) -> Option<Vec3> {
    if offset.length_squared() < EPSILON_SQ {
        return None;
    }
    let normal = axis.cross(offset);
    if normal.length_squared() < offset.length_squared() * PARALLEL_SIN_SQ {
        return None;
    }
    Some(normal.normalized())
}

/// A deterministic unit vector perpendicular to `direction`: the
/// coordinate axis least aligned with it, projected onto the plane
/// perpendicular to it; `(1, 0, 0)` if even that fails.
pub fn safe_perpendicular(direction: Vec3) -> Vec3 {
    let mut axes = [Vec3::X, Vec3::Y, Vec3::Z];
    // Stable sort by absolute alignment, as the original's Python
    // `sorted` over (X, Y, Z): ties keep the X, Y, Z order.
    axes.sort_by(|a, b| {
        direction
            .dot(*a)
            .abs()
            .partial_cmp(&direction.dot(*b).abs())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    for axis in axes {
        if let Some(projected) = project_direction_to_plane(axis, direction) {
            return projected;
        }
    }
    Vec3::X
}

/// Total length of a point chain (sum of consecutive distances).
pub fn chain_length(points: &[Vec3]) -> f64 {
    points
        .windows(2)
        .map(|pair| pair[1].sub(pair[0]).length())
        .sum()
}

/// The shortest element length a chain of these points resolves:
/// `max(total * MIN_ELEMENT_RATIO, EPSILON)`.
pub fn minimum_element_length(points: &[Vec3]) -> f64 {
    (chain_length(points) * MIN_ELEMENT_RATIO).max(EPSILON)
}

/// Index of the interior point whose cumulative distance along the
/// chain is closest to half the total length. `None` for chains of
/// two or fewer points; the middle index for a zero-length chain.
pub fn closest_halfway_point_index(points: &[Vec3]) -> Option<usize> {
    if points.len() <= 2 {
        return None;
    }
    let total = chain_length(points);
    if total <= EPSILON {
        return Some(points.len() / 2);
    }
    let half = total * 0.5;
    let mut best: Option<usize> = None;
    let mut best_diff = f64::INFINITY;
    let mut cumulative = 0.0;
    for i in 1..points.len() - 1 {
        cumulative += points[i].sub(points[i - 1]).length();
        let diff = (cumulative - half).abs();
        if diff < best_diff {
            best_diff = diff;
            best = Some(i);
        }
    }
    best
}
