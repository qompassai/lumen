//! Plane geometry primitives shared by every module.
//!
//! Screen space throughout: x grows right, y grows down, angles are
//! radians measured with `atan2(dy, dx)` in that space.

/// A 2D point in pixel or normalised space, depending on context.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const fn new(x: f64, y: f64) -> Self {
        Point { x, y }
    }
}

/// Clamp `n` into `[lo, hi]` (SPEC-RE §0: the reference `clamp` defaults
/// to `[0, 1]`; call sites pass explicit bounds where they differ).
pub fn clamp(n: f64, lo: f64, hi: f64) -> f64 {
    n.max(lo).min(hi)
}

/// Clamp `n` into `[0, 1]`.
pub fn clamp01(n: f64) -> f64 {
    clamp(n, 0.0, 1.0)
}

/// Angle of the vector from `a` to `b`.
pub fn angle(a: Point, b: Point) -> f64 {
    (b.y - a.y).atan2(b.x - a.x)
}

/// Wrap an angle into `(-pi, pi]` via `atan2(sin, cos)`.
pub fn wrap(x: f64) -> f64 {
    x.sin().atan2(x.cos())
}

/// Euclidean distance between two points.
pub fn distance(a: Point, b: Point) -> f64 {
    (b.x - a.x).hypot(b.y - a.y)
}

/// Midpoint of two points.
pub fn midpoint(a: Point, b: Point) -> Point {
    Point::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0)
}

/// Smoothstep easing `t*t*(3-2t)`; `t` is clamped by callers as needed.
pub fn smoothstep(t: f64) -> f64 {
    t * t * (3.0 - 2.0 * t)
}
