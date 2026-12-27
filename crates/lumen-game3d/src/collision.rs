//! Collision: world-space shape overlap (true sphere math)
//! and the axis-separated movement sweep of spec §6 step 5.
//!
//! Movement resolves on AABBs: a sphere collider's movement
//! box is its bounding AABB (a named reading — see the crate
//! docs); overlap tests use the true shapes.

use crate::math::{Aabb, Mat4, Vec3};
use crate::spec::Shape;
use std::ops::Sub;

/// A shape placed in world space.
#[derive(Debug, Clone, Copy)]
pub struct WorldShape {
    pub aabb: Aabb,
    /// (centre, radius) when the shape is a sphere.
    pub sphere: Option<(Vec3, f64)>,
}

impl WorldShape {
    pub fn of(shape: &Shape, world: Mat4) -> WorldShape {
        let aabb = shape.local_aabb().transformed(world);
        let sphere = match shape {
            Shape::Aabb { .. } => None,
            Shape::Sphere { c, r } => {
                let centre = world.transform_point(Vec3::new(c[0], c[1], c[2]));
                // Radius scales by the largest basis length of
                // the world matrix (exact for uniform scale).
                let m = &world.m;
                let sx = Vec3::new(m[0], m[1], m[2]).length();
                let sy = Vec3::new(m[4], m[5], m[6]).length();
                let sz = Vec3::new(m[8], m[9], m[10]).length();
                Some((centre, r * sx.max(sy).max(sz)))
            }
        };
        WorldShape { aabb, sphere }
    }
}

/// True-shape overlap test.
pub fn overlaps(a: &WorldShape, b: &WorldShape) -> bool {
    match (a.sphere, b.sphere) {
        (Some((ca, ra)), Some((cb, rb))) => ca.sub(cb).length() < ra + rb,
        (Some((c, r)), None) => sphere_aabb(c, r, b.aabb),
        (None, Some((c, r))) => sphere_aabb(c, r, a.aabb),
        (None, None) => a.aabb.overlaps(b.aabb),
    }
}

fn sphere_aabb(centre: Vec3, radius: f64, aabb: Aabb) -> bool {
    let closest = Vec3::new(
        centre.x.clamp(aabb.min.x, aabb.max.x),
        centre.y.clamp(aabb.min.y, aabb.max.y),
        centre.z.clamp(aabb.min.z, aabb.max.z),
    );
    centre.sub(closest).length() < radius
}

/// Sweep `moving` along one axis (0 = x, 1 = y, 2 = z) by
/// `delta`, clamped by the first obstacle contact along it.
/// Returns (allowed delta, contact?). Obstacles the box
/// already penetrates on the sweep axis are ignored for this
/// axis (the other axes resolve the exit), and an exact-fit
/// arrival counts as contact.
pub fn sweep_axis(moving: Aabb, axis: usize, delta: f64, obstacles: &[Aabb]) -> (f64, bool) {
    if delta == 0.0 {
        return (0.0, false);
    }
    let get = |v: Vec3| match axis {
        0 => v.x,
        1 => v.y,
        _ => v.z,
    };
    let mut allowed = delta;
    let mut contact = false;
    for obstacle in obstacles {
        // The obstacle must overlap the moving box's span on
        // both other axes (strict: resting face-to-face on a
        // third axis does not block the sweep).
        let others_overlap = [0usize, 1, 2].iter().filter(|&&a| a != axis).all(|&a| {
            let (lo_a, hi_a) = match a {
                0 => (moving.min.x, moving.max.x),
                1 => (moving.min.y, moving.max.y),
                _ => (moving.min.z, moving.max.z),
            };
            let (lo_b, hi_b) = match a {
                0 => (obstacle.min.x, obstacle.max.x),
                1 => (obstacle.min.y, obstacle.max.y),
                _ => (obstacle.min.z, obstacle.max.z),
            };
            lo_a < hi_b && lo_b < hi_a
        });
        if !others_overlap {
            continue;
        }
        let gap = if delta > 0.0 {
            get(obstacle.min) - get(moving.max)
        } else {
            get(obstacle.max) - get(moving.min)
        };
        // gap and delta share a sign convention: for delta > 0
        // the gap is positive when the obstacle is ahead; for
        // delta < 0 the gap is negative when ahead.
        let ahead = (delta > 0.0 && gap >= 0.0) || (delta < 0.0 && gap <= 0.0);
        if ahead && gap.abs() <= allowed.abs() {
            if gap.abs() < allowed.abs() {
                allowed = gap;
            }
            contact = true;
        }
    }
    (allowed, contact)
}
