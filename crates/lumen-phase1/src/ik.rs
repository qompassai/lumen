//! Spec-level IK solvers (Phase 1): two-bone analytic IK and
//! chain IK (deterministic fixed-iteration CCD). These are
//! blending INPUTS: the compiler solves them from the spec,
//! never per-clip authoring. All solvers are pure functions —
//! same inputs, same outputs, byte-identical records.

use serde::{Deserialize, Serialize};

pub type V3 = [f64; 3];

pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
pub fn norm(a: V3) -> f64 {
    dot(a, a).sqrt()
}
pub fn unit(a: V3) -> V3 {
    let n = norm(a);
    if n < 1e-12 {
        [0.0, 0.0, 0.0]
    } else {
        scale(a, 1.0 / n)
    }
}
pub fn dist(a: V3, b: V3) -> f64 {
    norm(sub(a, b))
}

/// A two-bone IK constraint as spec data.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TwoBoneConstraint {
    pub root: V3,
    pub len_a: f64,
    pub len_b: f64,
    pub target: V3,
    /// Pole: the direction the middle joint bends toward.
    pub pole: V3,
}

/// The solved two-bone pose.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TwoBoneSolution {
    pub mid: V3,
    pub end: V3,
    /// Distance from `end` to the target (0 when reachable).
    pub residual: f64,
}

/// Analytic two-bone IK: law of cosines in the plane spanned
/// by (root -> target) and the pole direction. The target is
/// clamped to the reachable sphere; the residual reports the
/// clamp distance honestly.
pub fn solve_two_bone(c: &TwoBoneConstraint) -> TwoBoneSolution {
    let to_target = sub(c.target, c.root);
    let reach = (c.len_a + c.len_b).max(1e-12);
    let d_raw = norm(to_target);
    let d = d_raw.min(reach).max((c.len_a - c.len_b).abs() + 1e-12);
    let axis = if d_raw < 1e-12 {
        [1.0, 0.0, 0.0]
    } else {
        unit(to_target)
    };
    let end = add(c.root, scale(axis, d));
    // cos angle at root between axis and the a-bone.
    let cos_a =
        ((c.len_a * c.len_a + d * d - c.len_b * c.len_b) / (2.0 * c.len_a * d)).clamp(-1.0, 1.0);
    let proj = c.len_a * cos_a;
    let h = (c.len_a * c.len_a - proj * proj).max(0.0).sqrt();
    // Bend direction: pole component perpendicular to axis.
    let pole_perp = sub(c.pole, scale(axis, dot(c.pole, axis)));
    let bend = if norm(pole_perp) < 1e-9 {
        // Degenerate pole: pick any stable perpendicular.
        let a = if axis[0].abs() < 0.9 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        unit(cross(axis, a))
    } else {
        unit(pole_perp)
    };
    let mid = add(add(c.root, scale(axis, proj)), scale(bend, h));
    TwoBoneSolution {
        mid,
        end,
        residual: (d_raw - d).abs(),
    }
}

/// A chain IK constraint as spec data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChainConstraint {
    pub base: V3,
    /// Initial joint positions (positions[0] should equal base).
    pub positions: Vec<V3>,
    /// Segment lengths between consecutive joints.
    pub lengths: Vec<f64>,
    pub target: V3,
}

/// Fixed iteration count: the solver NEVER iterates to a
/// data-dependent stop, so the result is a pure function of
/// the inputs (determinism contract, DESIGN §4).
pub const CHAIN_ITERATIONS: usize = 32;

/// Deterministic chain IK by cyclic coordinate descent with a
/// FIXED iteration count. Rotations use the exact axis/angle
/// between segment and target directions in f64.
pub fn solve_chain(c: &ChainConstraint) -> Vec<V3> {
    let n = c.positions.len();
    assert!(n >= 2, "chain needs at least 2 joints");
    assert_eq!(c.lengths.len(), n - 1, "one length per segment");
    let mut p = c.positions.clone();
    p[0] = c.base;
    for _ in 0..CHAIN_ITERATIONS {
        // Backward-forward CCD sweeps, root-outward order fixed.
        for i in (0..n - 1).rev() {
            let end = p[n - 1];
            let joint = p[i];
            let v_end = sub(end, joint);
            let v_tgt = sub(c.target, joint);
            if norm(v_end) < 1e-12 || norm(v_tgt) < 1e-12 {
                continue;
            }
            let axis_raw = cross(unit(v_end), unit(v_tgt));
            let s = norm(axis_raw);
            if s < 1e-12 {
                continue;
            }
            let axis = scale(axis_raw, 1.0 / s);
            let cos = dot(unit(v_end), unit(v_tgt)).clamp(-1.0, 1.0);
            let angle = cos.acos();
            // Rodrigues rotation of every downstream joint.
            for j in i + 1..n {
                p[j] = rotate_about(p[j], joint, axis, angle);
            }
        }
        // Re-pin segment lengths exactly after each sweep.
        for i in 0..n - 1 {
            let dir = unit(sub(p[i + 1], p[i]));
            p[i + 1] = add(p[i], scale(dir, c.lengths[i]));
        }
        p[0] = c.base;
    }
    p
}

fn rotate_about(p: V3, origin: V3, axis: V3, angle: f64) -> V3 {
    let v = sub(p, origin);
    let (c, s) = (angle.cos(), angle.sin());
    let term = add(
        add(scale(v, c), scale(cross(axis, v), s)),
        scale(axis, dot(axis, v) * (1.0 - c)),
    );
    add(origin, term)
}
