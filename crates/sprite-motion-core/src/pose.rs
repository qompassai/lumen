//! Pose and clip model, FK solve, interpolation, and preset generators.
//!
//! A pose is a vector of channels (SPEC-RE §0). Channels 0/1 are the root
//! position as fractions of character height; channels 2..=18 rotate each
//! joint's incoming bone relative to the canonical stance; channel 19 is
//! the torso; channel 20 is a cyclic phase. Extensions: 21 = prop angle,
//! 22 = stride-view amount (23-channel poses), 23 = cel id / 32
//! (24-channel poses), 21..=24 = tail links on 25-channel animal poses.

use crate::geom::{Point, angle, clamp, clamp01, distance, smoothstep, wrap};

/// A pose: one `f64` per channel. Length is 21, 22, 23, 24, or 25
/// depending on the extension channels present.
pub type Pose = Vec<f64>;

/// Joint names for the 19-joint humanoid rig, in channel order.
pub const JOINTS: [&str; 19] = [
    "Pelvis",
    "Neck",
    "Head",
    "Left shoulder",
    "Left elbow",
    "Left wrist",
    "Left hand",
    "Right shoulder",
    "Right elbow",
    "Right wrist",
    "Right hand",
    "Left hip",
    "Left knee",
    "Left ankle",
    "Left foot",
    "Right hip",
    "Right knee",
    "Right ankle",
    "Right foot",
];

/// Parent joint per joint (SPEC-RE §1.1). Joint 0 is its own parent.
pub const PARENTS: [usize; 19] = [
    0, 0, 1, 1, 3, 4, 5, 1, 7, 8, 9, 0, 11, 12, 13, 0, 15, 16, 17,
];

/// The canonical stance (`kai`): 19 joint positions in a 1200-unit space.
pub const KAI: [[f64; 2]; 19] = [
    [680.0, 638.0],
    [664.0, 298.0],
    [669.0, 155.0],
    [533.0, 375.0],
    [449.0, 524.0],
    [418.0, 653.0],
    [419.0, 711.0],
    [805.0, 380.0],
    [854.0, 532.0],
    [906.0, 652.0],
    [913.0, 711.0],
    [592.0, 656.0],
    [521.0, 888.0],
    [448.0, 1107.0],
    [399.0, 1210.0],
    [754.0, 656.0],
    [781.0, 894.0],
    [816.0, 1110.0],
    [893.0, 1214.0],
];

/// The canonical stance as points.
pub fn stance() -> Vec<Point> {
    KAI.iter().map(|&[x, y]| Point::new(x, y)).collect()
}

/// A rest pose: 21 zero channels.
pub fn rest() -> Pose {
    vec![0.0; 21]
}

/// A named clip: poses plus a non-destructive trim window
/// (`start..=end`) and a loop-blend length in frames.
#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    /// Provenance tag: `"video"`, `"camera"`, or `"recorded"` when set.
    pub source: Option<String>,
    pub name: String,
    pub fps: f64,
    pub frames: Vec<Pose>,
    pub start: usize,
    pub end: usize,
    pub blend: usize,
}

/// Build a clip with the full range as its trim window and no blend.
pub fn make_clip(name: &str, fps: f64, frames: Vec<Pose>) -> Clip {
    let end = frames.len().saturating_sub(1);
    Clip {
        source: None,
        name: name.to_string(),
        fps,
        frames,
        start: 0,
        end,
        blend: 0,
    }
}

/// Interpolate two poses. Channels 0/1 are linear; all others are
/// wrap-aware angular lerps. On 24-channel poses channel 23 (the cel id)
/// is stepped, never interpolated: `t < 0.5` keeps `a`, else `b`.
pub fn mix(a: &Pose, b: &Pose, t: f64) -> Pose {
    assert_eq!(a.len(), b.len(), "mix requires equal-length poses");
    a.iter()
        .enumerate()
        .map(|(i, &v)| {
            if a.len() == 24 && i == 23 {
                if t < 0.5 { v } else { b[i] }
            } else if i < 2 {
                v + (b[i] - v) * t
            } else {
                v + wrap(b[i] - v) * t
            }
        })
        .collect()
}

/// The exported pose at frame `i`: the raw pose with the loop blend
/// applied. With blend length `l = min(blend, floor(window/2))`, frames
/// within `l` of the window end blend toward the window's first frame
/// with a smoothstep weight.
pub fn frame(c: &Clip, i: i64) -> Pose {
    let n = c.end - c.start + 1;
    let i = clamp(i as f64, 0.0, c.frames.len().saturating_sub(1) as f64) as usize;
    let l = c.blend.min(n / 2);
    let t = if l > 0 && i <= c.end {
        clamp01(1.0 - (c.end - i + 1) as f64 / (l + 1) as f64)
    } else {
        0.0
    };
    if t > 0.0 {
        mix(&c.frames[i], &c.frames[c.start], smoothstep(t))
    } else {
        c.frames[i].clone()
    }
}

/// Monotone Hermite interpolation between frames at fractional progress.
/// Samples are taken through [`frame`] (so the loop blend applies), with
/// wraparound indexing when `loop_` is set. 24-channel clips expose whole
/// frames only. Keys are exact at integer playhead positions.
pub fn between(c: &Clip, i: usize, progress: f64, loop_: bool) -> Pose {
    if c.frames[i].len() == 24 {
        return frame(c, i as i64);
    }
    if progress <= 0.0 || i < c.start || i > c.end || c.start == c.end || (i == c.end && !loop_) {
        return frame(c, i as i64);
    }
    let n = (c.end - c.start + 1) as i64;
    let at = |j: i64| -> Pose {
        if loop_ {
            frame(c, (c.start as i64) + (j - c.start as i64).rem_euclid(n))
        } else {
            frame(c, clamp(j as f64, c.start as f64, c.end as f64) as i64)
        }
    };
    let a = at(i as i64 - 1);
    let b = at(i as i64);
    let d = at(i as i64 + 1);
    let e = at(i as i64 + 2);
    let t = clamp01(progress);
    let slope = |x: f64, y: f64| {
        if x * y > 0.0 {
            2.0 * x * y / (x + y)
        } else {
            0.0
        }
    };
    b.iter()
        .enumerate()
        .map(|(k, &v)| {
            let delta = |x: f64| if k < 2 { x } else { wrap(x) };
            let gap = delta(d[k] - v);
            let m0 = slope(delta(v - a[k]), gap);
            let m1 = slope(gap, delta(e[k] - d[k]));
            v + smoothstep(t) * gap + t * (1.0 - t) * ((1.0 - t) * m0 - t * m1)
        })
        .collect()
}

/// Periodic monotone-Hermite evaluation over a key track. `f` is a cycle
/// fraction; the tangent is continuous at the seam.
pub fn cycle(f: f64, keys: &[f64]) -> f64 {
    let n = keys.len();
    assert!(n >= 2, "cycle requires at least two keys");
    let x = (f - f.floor()) * n as f64;
    let i = x.floor() as usize;
    let u = x - i as f64;
    let a = keys[(i + n - 1) % n];
    let b = keys[i];
    let c = keys[(i + 1) % n];
    let d = keys[(i + 2) % n];
    let slope = |l: f64, r: f64| {
        if l * r <= 0.0 {
            0.0
        } else {
            2.0 * l * r / (l + r)
        }
    };
    b + (c - b) * smoothstep(u)
        + u * (1.0 - u) * ((1.0 - u) * slope(b - a, c - b) - u * slope(c - b, d - c))
}

/// Stride-view (side-projection) amount of a pose: channel 22 on
/// 23-channel poses, clamped to `[0, 1]`; zero otherwise.
pub fn stride_view(p: &Pose) -> f64 {
    if p.len() == 23 { clamp01(p[22]) } else { 0.0 }
}

/// Forward kinematics: solve joint positions for bind joints `r` under
/// pose `p`, with root channels scaled by height `h`. Rotation-only:
/// every bone keeps its bind length exactly. Shoulders and hips rotate
/// with the torso channel plus their own; the neck takes the torso
/// channel alone. Stride-view narrows the transverse bind offsets of the
/// hips (full) and shoulders (half).
pub fn solve(r: &[Point], p: &Pose, h: f64) -> Vec<Point> {
    assert!(p.len() >= 20, "solve requires at least 20 channels");
    assert_eq!(r.len(), 19, "solve is defined over the 19-joint rig");
    let profile = stride_view(p);
    let mut xy = Vec::with_capacity(r.len());
    xy.push(Point::new(r[0].x + p[0] * h, r[0].y + p[1] * h));
    for i in 1..r.len() {
        let j = PARENTS[i];
        let width = if i == 11 || i == 15 {
            1.0 - profile
        } else if i == 3 || i == 7 {
            1.0 - profile * 0.5
        } else {
            1.0
        };
        let a = (r[i].x - r[j].x) * width;
        let b = r[i].y - r[j].y;
        let t = if i == 1 {
            p[19]
        } else if [3, 7, 11, 15].contains(&i) {
            p[19] + p[i]
        } else {
            p[i]
        };
        xy.push(Point::new(
            xy[j].x + a * t.cos() - b * t.sin(),
            xy[j].y + a * t.sin() + b * t.cos(),
        ));
    }
    xy
}

/// Two-link inverse kinematics over the chain `i-1, i, i+1` of bind
/// joints `r`: writes channels `i` and `i+1` of `p` so the chain reaches
/// toward the target offset `(x, y)` from joint `i-1`. `pole` (+1/-1)
/// picks which way the middle joint folds. Reach is clamped so
/// impossible targets never stretch a limb; a degenerate chain (zero
/// bone length) leaves the pose untouched.
pub fn reach(r: &[Point], p: &mut Pose, i: usize, x: f64, y: f64, pole: f64) {
    let a = distance(r[i - 1], r[i]);
    let b = distance(r[i], r[i + 1]);
    if a == 0.0 || b == 0.0 {
        return;
    }
    let d = clamp(x.hypot(y), (a - b).abs() + 1e-5, a + b - 1e-5);
    let dir = y.atan2(x);
    let upper = dir + pole * clamp((d * d + a * a - b * b) / (2.0 * d * a), -1.0, 1.0).acos();
    let lower = dir - pole * clamp((d * d + b * b - a * a) / (2.0 * d * b), -1.0, 1.0).acos();
    p[i] = wrap(upper - angle(r[i - 1], r[i]));
    p[i + 1] = wrap(lower - angle(r[i], r[i + 1]));
}

/// Procedural gait generator (walk when `run` is false, run otherwise)
/// at cycle fraction `f`. Produces a 23-channel pose with stride-view
/// amount 0.78.
fn stride(f: f64, run: bool) -> Pose {
    let stance = stance();
    let t = f * 2.0 * std::f64::consts::PI;
    let mut p = rest();
    p[20] = t;
    p.push(0.0);
    p.push(0.78);
    // The pelvis drops after contact, then rises over the support foot.
    p[0] = 0.009 * (t - 0.2).sin();
    p[1] = cycle(
        2.0 * f,
        if run {
            &[15.0, 49.0, 51.0, 16.0, -26.0, -21.0]
        } else {
            &[58.0, 60.0, 39.0, 16.0, 15.0, 39.0]
        },
    ) / 1200.0;
    p[19] = (if run { 0.23 } else { 0.064 }) + 0.022 * (2.0 * t - 0.6).sin() + 0.015 * t.cos();
    p[2] = (if run { 0.1 } else { 0.016 }) + 0.025 * (2.0 * t - 1.1).sin();
    for side in 0..2usize {
        let i = 4 + side * 4;
        let s = f + side as f64 * 0.5;
        let phase = s * 2.0 * std::f64::consts::PI;
        let swing = (phase - 0.24).cos();
        // The upper arms counter the thighs. The forearm trails the reversal.
        let upper = std::f64::consts::FRAC_PI_2
            + (if run { 0.86 } else { 0.64 }) * swing
            + if side == 1 { -0.04 } else { 0.04 };
        let lower = upper - (if run { 1.06 } else { 0.43 }) + 0.13 * (phase - 1.06).cos();
        p[i] = upper - angle(stance[i - 1], stance[i]);
        p[i + 1] = lower - angle(stance[i], stance[i + 1]);
        p[i + 2] = p[i + 1] + 0.07 * phase.sin();
        p[i - 1] = -p[19] + 0.055 * (t + 0.42).sin();
        p[i + 7] = -p[19] - 0.045 * t.sin();
    }
    let hips = solve(&stance, &p, 1200.0);
    for side in 0..2usize {
        let i = 12 + side * 4;
        let s = f + side as f64 * 0.5;
        let dx = cycle(
            s,
            if run {
                &[
                    185.0, 95.0, -16.0, -127.0, -232.0, -290.0, -287.0, -231.0, -135.0, -5.0,
                    119.0, 188.0,
                ]
            } else {
                &[
                    199.0, 154.0, 86.0, 17.0, -52.0, -121.0, -186.0, -205.0, -148.0, -41.0, 86.0,
                    178.0,
                ]
            },
        );
        let lift = cycle(
            s,
            if run {
                &[
                    0.0, 0.0, 0.0, 0.0, 20.0, 88.0, 176.0, 242.0, 245.0, 186.0, 100.0, 38.0,
                ]
            } else {
                &[
                    0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 9.0, 53.0, 92.0, 86.0, 46.0, 15.0,
                ]
            },
        );
        reach(
            &stance,
            &mut p,
            i,
            dx + stance[0].x - hips[i - 1].x,
            1102.0 - lift - hips[i - 1].y,
            -1.0,
        );
        // Both boots roll from heel to toe along the direction of travel.
        p[i + 2] = cycle(
            s,
            &[-0.12, 0.0, 0.0, 0.24, if run { 0.7 } else { 0.38 }, 0.05],
        );
    }
    p
}

/// Preset pose generator: frame `k` of `n` for `kind` in
/// {Idle, Walk, Run, Jump, Attack}. Unknown kinds fall through to the
/// Attack branch, as in the reference.
pub fn example(kind: &str, k: i64, n: i64) -> Pose {
    let stance = stance();
    let f = k as f64 / n as f64;
    let t = f * 2.0 * std::f64::consts::PI;
    let s = t.sin();
    let c = t.cos();
    let mut p = rest();
    p[20] = t;
    match kind {
        "Idle" => {
            p[1] = 0.006 * s;
            p[19] = 0.016 * s;
            p[2] = -0.03 * c;
            p[4] = 0.046 * s;
            p[5] = 0.055 * s;
            p[8] = -0.05 * s;
            p[9] = -0.05 * s;
            p[11] = -p[19];
            p[15] = -p[19];
            let root_drop = p[1] * 1200.0;
            for i in [12usize, 16] {
                reach(
                    &stance,
                    &mut p,
                    i,
                    stance[i + 1].x - stance[i - 1].x,
                    stance[i + 1].y - stance[i - 1].y - 12.0 - root_drop,
                    if i == 12 { 1.0 } else { -1.0 },
                );
            }
        }
        "Walk" => return stride(f + 0.5, false),
        "Run" => return stride(f + 0.5, true),
        "Jump" => {
            let air = cycle(
                f,
                &[0.0, 0.0, 0.23, 0.67, 0.92, 1.0, 0.91, 0.65, 0.22, 0.0, 0.0],
            );
            let squat = (-(((f - 0.12) / 0.07) * ((f - 0.12) / 0.07))).exp()
                + (-(((f - 0.84) / 0.065) * ((f - 0.84) / 0.065))).exp();
            p[1] = 0.063 * squat - 0.208 * air;
            p[19] = 0.23 * squat - 0.1 * air;
            p[2] = -0.15 * air + 0.09 * squat;
            p[4] = 1.44 * air + 0.24 * squat;
            p[5] = 2.15 * air + 0.6 * squat;
            p[8] = -1.56 * air;
            p[9] = -2.34 * air - 0.3 * squat;
            p[12] = 0.43 * air + 0.42 * squat;
            p[13] = 0.7 * air - 0.35 * squat;
            p[16] = -0.85 * air - 0.55 * squat;
            p[17] = 0.58 * air + 0.33 * squat;
            p[14] = 0.25 * air;
            p[18] = 0.2 * air;
        }
        _ => {
            let strike = (-(((f - 0.47) / 0.16) * ((f - 0.47) / 0.16))).exp();
            let prep = (-(((f - 0.22) / 0.14) * ((f - 0.22) / 0.14))).exp();
            p[0] = 0.072 * strike - 0.03 * prep;
            p[1] = 0.023 * strike;
            p[19] = 0.43 * strike - 0.24 * prep;
            p[2] = 0.09 * strike;
            p[4] = 0.66 * strike + 0.39 * prep;
            p[5] = -1.6 * strike - 0.72 * prep;
            p[8] = -1.16 * strike + 0.43 * prep;
            p[9] = -1.2 * strike - 1.65 * prep;
            p[12] = 0.14 * strike;
            p[13] = 0.15 * strike;
            p[16] = -0.38 * strike;
            p[17] = 0.62 * strike;
        }
    }
    p[6] = p[5];
    p[10] = p[9];
    p
}

/// The pose for cel `id`: ids 0..=9 are Idle cels, 10..=22 are Walk
/// cels. The underlying motion channels are retained so the same clip
/// still drives an uploaded human character; channel 23 carries the
/// cel id / 32.
pub fn cel_pose(id: i64) -> Pose {
    let walk = id >= 10;
    let mut p = example(
        if walk { "Walk" } else { "Idle" },
        if walk { id - 10 - 3 } else { id },
        if walk { 13 } else { 10 },
    );
    while p.len() < 23 {
        p.push(0.0);
    }
    p.push(id as f64 / 32.0);
    p
}

/// The five preset clips: Idle (10 fps, 10 cel frames), Walk (10 fps,
/// 13 cel frames), Run (24 fps, 14), Jump (24 fps, 30), Attack
/// (24 fps, 22).
pub fn examples() -> Vec<Clip> {
    ["Idle", "Walk", "Run", "Jump", "Attack"]
        .iter()
        .enumerate()
        .map(|(i, &name)| {
            if i < 2 {
                let count = if i == 1 { 13 } else { 10 };
                let offset = if i == 1 { 10 } else { 0 };
                make_clip(
                    name,
                    10.0,
                    (0..count).map(|k| cel_pose(k + offset)).collect(),
                )
            } else {
                let n = [0, 0, 14, 30, 22][i];
                make_clip(name, 24.0, (0..n).map(|k| example(name, k, n)).collect())
            }
        })
        .collect()
}
