//! Quadruped (animal) rigs: a 23-joint skeleton — the 19 body joints
//! of the shared solve plus a four-link tail appended in FK — and
//! procedural gait generators. (SPEC-RE §7.)
//!
//! The reference's procedural pixel-art animal painter is not ported:
//! it is built-in character artwork, and estate animal characters are
//! drawn from their own art. The rig, the FK, and the gait generators
//! are the portable mechanisms, and they are ported exactly.
//!
//! Clippy adjudication for this module (L2 cure): the gait generator
//! is one faithful port of the reference's single procedural routine
//! (splitting it would obscure the parity reading), and its numeric
//! casts and short names mirror the spec's notation, as in `rig`.
#![allow(
    clippy::cast_precision_loss,
    clippy::many_single_char_names,
    clippy::too_many_lines
)]

use crate::geom::Point;
use crate::pose::{Clip, Pose, cycle, make_clip, reach, rest, solve};

/// Joint names for the 23-joint animal rig, in channel order.
pub const ANIMAL_JOINTS: [&str; 23] = [
    "Pelvis",
    "Chest",
    "Head",
    "Front shoulder · near",
    "Front elbow · near",
    "Front wrist · near",
    "Front paw · near",
    "Front shoulder · far",
    "Front elbow · far",
    "Front wrist · far",
    "Front paw · far",
    "Back hip · near",
    "Back knee · near",
    "Back hock · near",
    "Back paw · near",
    "Back hip · far",
    "Back knee · far",
    "Back hock · far",
    "Back paw · far",
    "Tail base",
    "Tail middle",
    "Tail bend",
    "Tail tip",
];

/// Parent joint per animal joint: the humanoid table for the body,
/// then the tail chain (base from the pelvis, then sequential).
pub const ANIMAL_PARENTS: [usize; 23] = [
    0, 0, 1, 1, 3, 4, 5, 1, 7, 8, 9, 0, 11, 12, 13, 0, 15, 16, 17, 0, 19, 20, 21,
];

/// The animal rest stance: 19 body points in a 124-unit space.
#[must_use]
pub fn animal_rest() -> Vec<Point> {
    [
        [62.0, 66.0],
        [99.0, 65.0],
        [112.0, 58.0],
        [99.0, 66.0],
        [94.0, 78.0],
        [99.0, 90.0],
        [104.0, 91.0],
        [96.0, 66.0],
        [90.0, 78.0],
        [94.0, 90.0],
        [99.0, 91.0],
        [64.0, 66.0],
        [72.0, 78.0],
        [63.0, 90.0],
        [68.0, 91.0],
        [60.0, 66.0],
        [68.0, 78.0],
        [57.0, 90.0],
        [62.0, 91.0],
    ]
    .iter()
    .map(|&[x, y]| Point::new(x, y))
    .collect()
}

/// The animal span (its height unit).
pub const SPAN: f64 = 124.0;

/// Tail link length in span units.
pub const TAIL_LINK: f64 = 11.0;

/// Solve all 23 animal points for bind joints `r` under pose `p`: the
/// 19 body points through the shared FK solve at the animal span,
/// then the four tail links appended from channels 21..=24, each
/// [`TAIL_LINK`] units at its channel angle, extending backwards from
/// its parent.
#[must_use]
pub fn animal_points(r: &[Point], p: &Pose) -> Vec<Point> {
    let mut q = solve(r, p, SPAN);
    for i in 19..23 {
        let a = q[ANIMAL_PARENTS[i]];
        let t = p.get(i + 2).copied().unwrap_or(0.0);
        q.push(Point::new(
            a.x - TAIL_LINK * t.cos(),
            a.y - TAIL_LINK * t.sin(),
        ));
    }
    q
}

/// Procedural animal gait pose: frame fraction `f` of `name` in
/// {Idle, Walk, Run, Jump, Pounce}. Produces a 25-channel pose
/// (21 base + 4 tail channels). Legs are placed with the two-link IK
/// [`reach`] against the pre-leg solved stance; tail links wave on
/// per-link phase offsets.
#[must_use]
pub fn animal_pose(name: &str, f: f64) -> Pose {
    let rest_points = animal_rest();
    let t = f * 2.0 * std::f64::consts::PI;
    let mut p = rest();
    p.resize(25, 0.0);
    let run = name == "Run";
    let walk = name == "Walk";
    let jump = name == "Jump";
    let pounce = name == "Pounce";
    let air = if jump || pounce {
        cycle(
            f,
            &[
                0.0, 0.0, 0.0, 0.15, 0.63, 0.92, 1.0, 0.87, 0.51, 0.06, 0.0, 0.0,
            ],
        )
    } else {
        0.0
    };
    let coil = if jump || pounce {
        cycle(
            f,
            &[0.0, 0.45, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.9, 0.5, 0.0],
        )
    } else {
        0.0
    };
    p[20] = t;
    // Collected, push-off, extension, forepaw landing, gathering.
    let rise = if run {
        cycle(f, &[1.0, 4.0, -2.0, -6.0, -5.0, -2.0, 1.0, 3.0])
    } else {
        0.0
    };
    let tilt = if run {
        cycle(f, &[0.0, -0.1, -0.12, 0.0, 0.13, 0.1, 0.0, -0.03])
    } else {
        0.0
    };
    p[0] = (if pounce {
        cycle(
            f,
            &[
                0.0, -3.0, -7.0, -3.0, 5.0, 13.0, 16.0, 14.0, 11.0, 8.0, 5.0, 2.0,
            ],
        )
    } else {
        0.0
    }) / SPAN;
    p[1] = (if run {
        rise
    } else if walk {
        1.35 + 1.2 * (2.0 * t).sin()
    } else {
        2.0 + t.sin() + 7.0 * coil - (if jump { 31.0 } else { 15.0 }) * air
    }) / SPAN;
    p[19] =
        tilt + (if walk {
            0.04 * (2.0 * t).cos()
        } else {
            0.026 * (t - 1.1).sin()
        }) + 0.075 * coil
            - 0.32 * (t - std::f64::consts::PI * 0.85).sin() * air;
    p[2] = 0.07 * (t - 0.7).sin() - 0.08 * air + 0.12 * coil;
    let q = solve(&rest_points, &p, SPAN);
    for (leg, i) in [4usize, 8, 12, 16].iter().enumerate() {
        let i = *i;
        let front = leg < 2;
        let near = leg % 2 == 0;
        let mut x = if front { 0.0 } else { -2.0 };
        let mut lift = 0.0;
        let mut curl = 0.0;
        if walk {
            // Four independent contacts. Hind paw follows the forepaw on its side.
            let s = f + if near { 0.0 } else { 0.5 } + if front { 0.0 } else { 0.21 };
            x += cycle(
                s,
                &[10.0, 7.0, 3.0, -1.0, -5.0, -9.0, -11.0, -6.0, 3.0, 9.0],
            );
            lift = cycle(s, &[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 2.0, 7.0, 6.0, 2.0]);
            curl = cycle(s, &[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.45, 0.77, 0.15, 0.0]);
        } else if run {
            let s = f + if near { 0.0 } else { 0.09 };
            x += cycle(
                s,
                if front {
                    &[-12.0, -7.0, 5.0, 16.0, 20.0, 11.0, 3.0, -6.0]
                } else {
                    &[13.0, 5.0, -7.0, -20.0, -23.0, -14.0, 0.0, 11.0]
                },
            );
            lift = cycle(
                s,
                if front {
                    &[7.0, 13.0, 15.0, 12.0, 3.0, 0.0, 0.0, 1.0]
                } else {
                    &[2.0, 0.0, 0.0, 6.0, 12.0, 13.0, 11.0, 8.0]
                },
            );
            curl = cycle(
                s,
                if front {
                    &[1.1, 1.4, 0.8, 0.0, 0.0, 0.0, 0.0, 0.2]
                } else {
                    &[0.0, 0.0, 0.0, 0.6, 1.2, 0.9, 0.5, 0.2]
                },
            );
        } else if jump || pounce {
            x += air * (if front { 18.0 } else { -17.0 }) * (if near { 1.0 } else { 0.62 });
            lift = air * (if front { 10.0 } else { 6.0 }) + (if near { 0.0 } else { 2.0 }) * air;
            curl = air * (if front { 0.25 } else { 0.75 });
        }
        let ground = 90.0 - (if jump { 31.0 } else { 15.0 }) * air;
        reach(
            &rest_points,
            &mut p,
            i,
            x,
            ground - q[i - 1].y - lift,
            if front { 1.0 } else { -1.0 },
        );
        p[i + 2] = curl;
    }
    for i in 0..4usize {
        p[21 + i] = (if run {
            0.12 + 0.34 * (t - 1.25 - i as f64 * 0.65).sin()
        } else {
            0.45 + 0.35 * (t - i as f64 * 0.53).sin()
                + 0.32 * (i as f64 * 1.72 + 0.3 * t).sin() * air
        }) + (if run {
            0.0
        } else {
            0.36 * (i as f64 * 1.6).sin()
        }) + 0.16 * coil;
    }
    p
}

/// The five animal preset clips, all at 24 fps: Idle 48, Walk 24,
/// Run 14, Jump 28, Pounce 22 frames.
#[must_use]
pub fn animal_examples() -> Vec<Clip> {
    ["Idle", "Walk", "Run", "Jump", "Pounce"]
        .iter()
        .enumerate()
        .map(|(idx, &name)| {
            let count = [48usize, 24, 14, 28, 22][idx];
            make_clip(
                name,
                24.0,
                (0..count)
                    .map(|k| animal_pose(name, k as f64 / count as f64))
                    .collect(),
            )
        })
        .collect()
}
