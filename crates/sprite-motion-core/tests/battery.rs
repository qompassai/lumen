//! The estate battery: a port of the upstream test checklist
//! (tests/motion.mjs, read as text, never executed) — groups A–I —
//! plus the estate-added coverage SPEC-EXPORT names as gaps (guide
//! validation boundaries, soft-clamp and ground behaviour).
//!
//! Group J (project banks / character migration) is not ported: it
//! tests the reference app's project persistence layer, which the
//! estate does not adopt (estate projects live in estate formats).
//! Group H1 (preset upgrade on restore) is the same layer. Both are
//! recorded as REFERENCE-only in the programme record.
//!
//! Where the upstream asserts reference identity (shared pose arrays,
//! identical state objects), the Rust port asserts value equality —
//! the estate core is value-semantics throughout.

use sprite_motion_core::animal::{ANIMAL_PARENTS, animal_examples, animal_points, animal_rest};
use sprite_motion_core::dynamics::{DEFAULT_FEEL, Dynamics, Feel};
use sprite_motion_core::edit::{Operation, Selection, change_pose, change_range, editable};
use sprite_motion_core::geom::{Point, distance, wrap};
use sprite_motion_core::guide::{Curve, Guide, guided, parse_guide};
use sprite_motion_core::pose::{
    Clip, PARENTS, Pose, between, cel_pose, example, examples, frame, make_clip, mix, rest, solve,
    stance,
};
use sprite_motion_core::rig::RigData;
use sprite_motion_core::tracking::{
    CalibrationCollector, CalibrationMode, Guidance, Key, Landmark, MotionSolver, OneEuro, Sample,
    guidance, read_pose,
};

const COORDS: [[f64; 2]; 19] = [
    [0.0, 52.0],
    [0.0, 24.0],
    [0.0, 12.0],
    [-10.0, 24.0],
    [-26.0, 24.0],
    [-41.0, 24.0],
    [-46.0, 24.0],
    [10.0, 24.0],
    [26.0, 24.0],
    [41.0, 24.0],
    [46.0, 24.0],
    [-6.0, 52.0],
    [-9.0, 73.0],
    [-11.0, 93.0],
    [-15.0, 96.0],
    [6.0, 52.0],
    [9.0, 73.0],
    [11.0, 93.0],
    [15.0, 96.0],
];

fn f_marks() -> Vec<Landmark> {
    (0..33)
        .map(|i| Landmark {
            x: (i + 1) as f64 / 34.0,
            y: i as f64 / 36.0,
            visibility: Some(0.93),
        })
        .collect()
}

fn f_points(mode: CalibrationMode) -> Vec<Key> {
    COORDS
        .iter()
        .enumerate()
        .map(|(i, &[x0, y0])| {
            let (mut x, mut y) = (x0, y0);
            if mode == CalibrationMode::A && [4, 5, 6, 8, 9, 10].contains(&i) {
                let d = (x.abs() - 10.0) * std::f64::consts::FRAC_1_SQRT_2;
                x = x.signum() * (10.0 + d);
                y += d;
            }
            Key {
                x: x / 100.0 + 0.5,
                y: y / 100.0,
                score: 1.0,
            }
        })
        .collect()
}

fn f_rig() -> RigData {
    let joints = COORDS
        .iter()
        .enumerate()
        .map(|(i, &[x, y])| Point::new(x * 0.6, if i == 2 { -10.0 } else { y * 0.67 + 29.0 }))
        .collect();
    RigData::bare(joints, 100.0)
}

fn sample(points: Vec<Key>) -> Sample {
    Sample {
        points,
        landmarks: Vec::new(),
        tilt: None,
    }
}

// ---------------------------------------------------------------------------
// Group A — pose reading and mirroring
// ---------------------------------------------------------------------------

#[test]
fn group_a_read_pose_and_mirroring() {
    let marks = f_marks();
    let left = read_pose(&marks, 1.7, false);
    let right = read_pose(&marks, 1.7, true);
    assert_eq!(left.landmarks.len(), 33);
    assert_eq!(right.points.len(), 19);
    assert!((left.points[3].x + right.points[7].x - 1.7).abs() < 1e-9);
}

// ---------------------------------------------------------------------------
// Groups B–E, per stance
// ---------------------------------------------------------------------------

fn run_stance(mode: CalibrationMode) {
    let rig = f_rig();
    let points = f_points(mode);
    let mut driver = MotionSolver::default();
    driver.calibrate(&sample(points.clone()), Some(mode));

    // Group B — solver loop: finiteness, confidence hold, jitter, bones.
    let mut jitter = 0.0;
    let mut hold = 0.0;
    for i in 0..80 {
        let mut pts = points.clone();
        pts[5].y += if i % 2 == 1 { 0.002 } else { -0.002 };
        if i == 60 {
            pts[5].score = 0.1;
            pts[5].y = 0.94;
        }
        let pose = driver.apply(&sample(pts), &rig, 0.82, 0.5, 1000.0 + i as f64 * 33.0);
        assert!(pose.iter().all(|v| v.is_finite()), "B1 finite at {i}");
        if i == 60 {
            assert_eq!(pose[5], hold, "B2 confidence hold");
        }
        if i > 15 && i < 60 {
            jitter += (pose[5] - hold).abs();
        }
        hold = pose[5];
        let target = solve(&rig.joints, &pose, rig.height);
        for k in 1..19 {
            let j = PARENTS[k];
            let solved_len = distance(target[j], target[k]);
            let bind_len = distance(rig.joints[j], rig.joints[k]);
            assert!(
                (solved_len - bind_len).abs() < 1e-7,
                "B4 bone length joint {k}"
            );
        }
    }
    assert!(jitter / 44.0 < 0.012, "B3 jitter bound: {}", jitter / 44.0);

    // Group C — shoulder/hip roll in opposite senses.
    let mut roll = points.clone();
    roll[3].y -= 0.025;
    roll[7].y += 0.025;
    roll[11].y += 0.01;
    roll[15].y -= 0.01;
    for k in 0..25 {
        driver.apply(
            &sample(roll.clone()),
            &rig,
            0.55,
            0.5,
            4000.0 + k as f64 * 33.0,
        );
    }
    let rotated = solve(&rig.joints, &driver.pose, rig.height);
    assert!(
        rotated[3].y < rotated[7].y && rotated[11].y > rotated[15].y,
        "C1 opposing roll"
    );

    // Group D — fast-turn catch-up through the dynamics render.
    let mut abrupt = MotionSolver::default();
    abrupt.calibrate(&sample(points.clone()), Some(mode));
    let mut reach = points.clone();
    let arm = points[4];
    let wrist = points[5];
    let ang = (wrist.y - arm.y).atan2(wrist.x - arm.x) + 0.9;
    let len = distance(Point::new(arm.x, arm.y), Point::new(wrist.x, wrist.y));
    reach[5].x = arm.x + ang.cos() * len;
    reach[5].y = arm.y + ang.sin() * len;
    let base = abrupt.apply(&sample(points.clone()), &rig, 0.55, 0.5, 1.0)[5];
    abrupt.dynamics.render(18.0, DEFAULT_FEEL, true);
    let mut checkpoints = Vec::new();
    for k in 1..=8 {
        let t = 1.0 + (k as f64 * 1000.0) / 30.0;
        abrupt.apply(&sample(reach.clone()), &rig, 0.55, 0.5, t);
        let pose = abrupt.dynamics.render(t + 17.0, DEFAULT_FEEL, true);
        checkpoints.push(wrap(pose[5] - base));
        abrupt.dynamics.render(t + 33.0, DEFAULT_FEEL, true);
    }
    assert!(checkpoints[1] > 0.7, "D1 catch-up: {checkpoints:?}");
    assert!(
        (checkpoints[7] - 0.9).abs() < 0.03,
        "D2 settle: {checkpoints:?}"
    );
    assert!(
        checkpoints.iter().copied().fold(f64::MIN, f64::max) < 1.13,
        "D3 overshoot: {checkpoints:?}"
    );
    let mut lost = points.clone();
    lost[0].score = 0.0;
    abrupt.apply(&sample(lost), &rig, 0.55, 0.5, 400.0);
    let held = abrupt.dynamics.render(500.0, DEFAULT_FEEL, true);
    assert!(
        (wrap(held[5] - base) - 0.9).abs() < 0.03,
        "D4 lost-body hold"
    );

    // Group E — foot planting, drift resistance, jump release.
    let mut planted = Dynamics::default();
    let mut base_pose = rest();
    base_pose[14] = 0.7;
    for k in 1..=12 {
        let t = k as f64 * 33.0;
        planted.measure(&base_pose, t, &points, &rig, Some(0.93), 1.0, 0.5);
        let stance_pose = planted.render(t, DEFAULT_FEEL, false);
        if k > 8 {
            assert!(
                stance_pose[14].abs() < 0.05,
                "E1 plant at k={k}: {}",
                stance_pose[14]
            );
        }
    }
    let mut slide = base_pose.clone();
    slide[0] = 0.012;
    planted.measure(&slide, 429.0, &points, &rig, Some(0.93), 1.0, 0.5);
    let fixed = planted.render(429.0, DEFAULT_FEEL, false);
    let positions = solve(&rig.joints, &fixed, rig.height);
    for ankle in [13, 17] {
        assert!(
            distance(positions[ankle], rig.joints[ankle]) < 0.4,
            "E2 drift resistance ankle {ankle}"
        );
    }
    let mut jump = points.clone();
    jump[13].y -= 0.1;
    jump[17].y -= 0.1;
    slide[1] = -0.1;
    for k in 14..=17 {
        let t = k as f64 * 33.0;
        planted.measure(&slide, t, &jump, &rig, Some(0.93), 1.0, 0.5);
        let lifted = planted.render(t, DEFAULT_FEEL, false);
        if k == 17 {
            assert!(
                (lifted[14] - 0.7).abs() < 0.01,
                "E3 release foot: {}",
                lifted[14]
            );
            assert!(
                (lifted[1] + 0.1).abs() < 0.001,
                "E3 release root: {}",
                lifted[1]
            );
        }
    }

    // Group E4/E5 — follow-through across rates.
    for fps in [12.0, 24.0, 30.0, 60.0, 120.0] {
        let mut d = Dynamics::default();
        for k in 0..60 {
            let t = (k as f64 * 1000.0) / fps;
            let mut next = rest();
            let v = if k < 6 { 0.0 } else { 1.0 };
            next[4] = v;
            next[5] = v;
            next[6] = v;
            d.measure(&next, t, &points, &rig, Some(0.93), 1.0, 0.5);
            let weighted = d.render(
                t,
                Feel {
                    weight: 1.0,
                    plant: false,
                },
                false,
            );
            assert!(
                weighted.iter().all(|v| v.is_finite()),
                "E4 finite fps={fps} k={k}"
            );
            if k == 6 && fps >= 30.0 {
                assert!(weighted[4] > weighted[6], "E5 hand lag fps={fps}");
            }
            if k == 59 {
                assert!((weighted[6] - 1.0).abs() < 0.001, "E4 settle fps={fps}");
            }
            let target = solve(&rig.joints, &weighted, rig.height);
            for i in 1..19 {
                let j = PARENTS[i];
                let solved_len = distance(target[j], target[i]);
                let bind_len = distance(rig.joints[j], rig.joints[i]);
                assert!(
                    (solved_len - bind_len).abs() < 1e-6,
                    "E4 bone length fps={fps} joint {i}"
                );
            }
        }
    }
}

#[test]
fn groups_b_to_e_stance_t() {
    run_stance(CalibrationMode::T);
}

#[test]
fn groups_b_to_e_stance_a() {
    run_stance(CalibrationMode::A);
}

// ---------------------------------------------------------------------------
// Group F — playback interpolation
// ---------------------------------------------------------------------------

#[test]
fn group_f_playback_interpolation() {
    let frames: Vec<Pose> = [3.0, 3.1, -3.1, -3.0]
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            let mut p = rest();
            p[0] = i as f64 * 0.02;
            p[4] = v;
            p
        })
        .collect();
    let c = make_clip("seam", 12.0, frames.clone());
    let tween = between(&c, 1, 0.5, false);
    assert!(
        (tween[4].abs() - std::f64::consts::PI).abs() < 0.001,
        "F1 seam"
    );
    assert!((tween[0] - 0.03).abs() < 1e-7, "F1 root linear");
    assert_eq!(between(&c, 1, 0.0, true), frames[1], "F2 key preservation");
    assert_eq!(between(&c, 3, 0.9, false), frames[3], "F3 endpoint");
}

// ---------------------------------------------------------------------------
// Group G — motion guide, plus estate-added validation boundaries
// ---------------------------------------------------------------------------

#[test]
fn group_g_motion_guide() {
    let raw = include_str!("fixtures/Ruby.guide.json");
    let walk = parse_guide(raw).expect("Ruby guide parses");
    assert_eq!(walk.format, "OpenSprite/curves-1");
    assert_eq!(walk.channels.len(), 19);
    let alias = parse_guide(&raw.replace("OpenSprite/", "SpriteRig/")).expect("alias parses");
    assert_eq!(alias.channels, walk.channels, "G2 alias identical channels");
    let err = parse_guide("{}").unwrap_err();
    assert!(err.to_string().contains("OpenSprite"), "G3: {err}");
    let bad_keys = "{\"format\":\"OpenSprite/curves-1\",\"channels\":{\"4\":{\"keys\":[[1,40],[0,60]],\"allowance\":0}}}";
    let err = parse_guide(bad_keys).unwrap_err();
    assert!(err.to_string().contains("keyframes"), "G4: {err}");

    let rig = f_rig();
    let neutral = rest();
    assert_eq!(
        guided(&neutral, None, 0.0, &rig),
        neutral,
        "G5 no-guide identity"
    );
    let locked = Guide {
        format: walk.format.clone(),
        channels: vec![(
            4,
            Curve {
                keys: vec![[0.0, 0.0], [1.0, 90.0]],
                allowance: 0.0,
            },
        )],
        ground: false,
    };
    let at_half = guided(&neutral, Some(&locked), 0.5, &rig);
    assert!(
        (at_half[4] - std::f64::consts::FRAC_PI_4).abs() < 1e-8,
        "G6 locked midpoint: {}",
        at_half[4]
    );
    assert_eq!(neutral[4], 0.0, "G6 input unmutated");
    let at_end = guided(&neutral, Some(&locked), 1.5, &rig);
    assert!(
        (at_end[4] - std::f64::consts::FRAC_PI_2).abs() < 1e-12,
        "G6 holds last key"
    );
}

#[test]
fn guide_validation_boundaries() {
    let doc =
        |channels: &str| format!("{{\"format\":\"OpenSprite/curves-1\",\"channels\":{channels}}}");
    // Channel 20 is not guidable.
    assert!(parse_guide(&doc("{\"20\":{\"keys\":[[0,0]],\"allowance\":0}}")).is_err());
    // Allowance above 180.
    assert!(parse_guide(&doc("{\"4\":{\"keys\":[[0,0]],\"allowance\":181}}")).is_err());
    // Root channel value bound is 1.
    assert!(parse_guide(&doc("{\"0\":{\"keys\":[[0,1.5]],\"allowance\":0}}")).is_err());
    // Angular channel value bound is 1080.
    assert!(parse_guide(&doc("{\"4\":{\"keys\":[[0,1081]],\"allowance\":0}}")).is_err());
    // Time bound 86400.
    assert!(parse_guide(&doc("{\"4\":{\"keys\":[[86401,0]],\"allowance\":0}}")).is_err());
    // Empty keys.
    assert!(parse_guide(&doc("{\"4\":{\"keys\":[],\"allowance\":0}}")).is_err());
    // Empty channels object.
    assert!(parse_guide(&doc("{}")).is_err());
    // Channel 21 is valid.
    assert!(parse_guide(&doc("{\"21\":{\"keys\":[[0,45]],\"allowance\":10}}")).is_ok());
}

#[test]
fn guide_soft_clamp_and_ground() {
    let rig = f_rig();
    // Soft clamp: channel 4 curve at 0 degrees, allowance 30 degrees.
    let soft = Guide {
        format: "OpenSprite/curves-1".to_string(),
        channels: vec![(
            4,
            Curve {
                keys: vec![[0.0, 0.0], [2.0, 0.0]],
                allowance: 30.0,
            },
        )],
        ground: false,
    };
    let mut pose = rest();
    pose[4] = 1.0;
    let out = guided(&pose, Some(&soft), 0.5, &rig);
    let limit = 30.0 * std::f64::consts::PI / 180.0;
    let expected = limit * (1.0f64 / limit).tanh();
    assert!((out[4] - expected).abs() < 1e-12, "tanh soft clamp");
    assert!(out[4] > 0.0 && out[4] < limit, "soft clamp bounds");

    // Ground: root y is recomputed so the lower foot meets the floor.
    let raw = include_str!("fixtures/Ruby.guide.json");
    let walk = parse_guide(raw).expect("Ruby guide parses");
    assert!(walk.ground);
    let grounded = guided(&rest(), Some(&walk), 0.5, &rig);
    let mut probe = grounded.clone();
    probe[1] = 0.0;
    let q = solve(&rig.joints, &probe, rig.height);
    let expected_y = (rig.ankle_shift
        - (q[13].y - rig.joints[13].y).max(q[17].y - rig.joints[17].y))
        / rig.height;
    assert!(
        (grounded[1] - expected_y).abs() < 1e-12,
        "ground root-y formula: got {} expected {expected_y}",
        grounded[1]
    );
}

// ---------------------------------------------------------------------------
// Group H — presets, seams, planted feet, animal links
// ---------------------------------------------------------------------------

fn stride_clip() -> Clip {
    make_clip(
        "Walk",
        24.0,
        (0..18).map(|k| example("Walk", k, 18)).collect(),
    )
}

#[test]
fn group_h_presets_and_animals() {
    let people = examples();
    // H2 cel presets.
    for (i, clip) in people[..2].iter().enumerate() {
        assert_eq!(clip.fps, 10.0);
        assert_eq!(clip.frames.len(), if i == 1 { 13 } else { 10 });
        for (j, p) in clip.frames.iter().enumerate() {
            assert_eq!(p[23] * 32.0, (j + if i == 1 { 10 } else { 0 }) as f64);
            assert_eq!(&between(clip, j, 0.7, true), p, "H2 cel whole frames");
        }
    }
    // H3 skeletal preset counts.
    assert_eq!(people[2].frames.len(), 14);
    assert_eq!(people[3].frames.len(), 30);
    assert_eq!(people[4].frames.len(), 22);
    let animals = animal_examples();
    assert_eq!(animals[0].frames.len(), 48);
    assert_eq!(animals[1].frames.len(), 24);
    assert_eq!(animals[2].frames.len(), 14);
    assert_eq!(animals[3].frames.len(), 28);
    assert_eq!(animals[4].frames.len(), 22);

    // H4 continuity + H5 animal links.
    let stride = stride_clip();
    let rest_points = animal_rest();
    let mut samples: Vec<&Clip> = vec![&stride];
    samples.extend(people[2..].iter());
    samples.extend(animals.iter());
    for clip in samples {
        assert_eq!(clip.fps, 24.0, "H3 fps {}", clip.name);
        for (i, p) in clip.frames.iter().enumerate() {
            let next = &clip.frames[(i + 1) % clip.frames.len()];
            for (j, &v) in p.iter().enumerate() {
                assert!(v.is_finite(), "H4 finite {} frame {i} ch {j}", clip.name);
                assert!(
                    wrap(v - next[j]).abs() < 1.0,
                    "H4 continuity {} frame {i} ch {j}",
                    clip.name
                );
            }
            assert!(
                between(clip, i, 0.5, true).iter().all(|v| v.is_finite()),
                "H4 between finite {} frame {i}",
                clip.name
            );
            if p.len() == 25 {
                let pts = animal_points(&rest_points, p);
                assert_eq!(pts.len(), 23, "H5 point count");
                for j in 1..pts.len() {
                    let ref_len = if j >= 19 {
                        11.0
                    } else {
                        distance(rest_points[ANIMAL_PARENTS[j]], rest_points[j])
                    };
                    let got = distance(pts[ANIMAL_PARENTS[j]], pts[j]);
                    assert!(
                        (got - ref_len).abs() < 1e-6,
                        "H5 link {j}: {got} vs {ref_len}"
                    );
                }
            }
        }
    }

    // H6 planted feet in the skeletal Walk against the kai rig.
    let r = stance();
    for (i, p) in stride.frames.iter().enumerate() {
        let q = solve(&r, p, 1200.0);
        let planted = if i < stride.frames.len() / 2 { 17 } else { 13 };
        assert!(
            (q[planted].y - 1102.0).abs() < 2.0,
            "H6 support height frame {i}: {}",
            q[planted].y
        );
        if i >= 1 && i % 9 != 0 {
            let prev = solve(&r, &stride.frames[i - 1], 1200.0);
            assert!(
                q[planted].x < prev[planted].x,
                "H6 support x decreases frame {i}"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Group I — frame editing and trim baking
// ---------------------------------------------------------------------------

#[test]
fn group_i_frame_editing() {
    let stride = stride_clip();
    let trim = Clip {
        start: 2,
        end: 12,
        blend: 3,
        ..stride.clone()
    };
    let baked = editable(&trim);
    assert_eq!(baked.blend, 0, "I1 blend cleared");
    for (i, expected) in baked.frames.iter().enumerate().take(13).skip(2) {
        assert_eq!(frame(&trim, i as i64), *expected, "I1 bake frame {i}");
    }
    assert_eq!(
        baked.frames[0], stride.frames[0],
        "I1 outside range untouched"
    );
    assert_eq!(
        baked.frames[17], stride.frames[17],
        "I1 outside range untouched"
    );

    let selection = Selection {
        clip: baked.clone(),
        index: 5,
        anchor: 3,
    };
    let cut = change_range(&selection, Operation::Delete);
    assert_eq!(cut.clip.end, 9, "I2 end drops");
    let expected: Vec<Pose> = baked.frames[..3]
        .iter()
        .chain(baked.frames[6..].iter())
        .cloned()
        .collect();
    assert_eq!(cut.clip.frames, expected, "I2 frames removed");

    let all = Selection {
        index: 2,
        anchor: 12,
        ..selection.clone()
    };
    assert_eq!(
        change_range(&all, Operation::Delete),
        all,
        "I3 delete-all no-op"
    );

    let dup = change_range(&selection, Operation::Duplicate);
    assert_eq!(dup.clip.end, 15, "I4 end rises");
    assert_eq!(
        dup.clip.frames[6..9],
        baked.frames[3..6],
        "I4 copies after selection"
    );

    let changed = change_pose(&dup, rest());
    assert_eq!(changed.clip.frames[8], rest(), "I5 pose replaced");
    // Upstream asserts the untouched pose array is shared by reference;
    // the estate core is value-semantics, so equality is the contract.
    assert_eq!(
        changed.clip.frames[5], stride.frames[5],
        "I5 untouched frame"
    );

    let smoothed = change_range(&selection, Operation::Smooth);
    assert_eq!(
        smoothed.clip.frames[4],
        mix(&stride.frames[2], &stride.frames[6], 0.5),
        "I6 smooth midpoint"
    );
    assert_eq!(
        smoothed.clip.frames[1], stride.frames[1],
        "I6 outside unchanged"
    );
}

// ---------------------------------------------------------------------------
// Supporting unit checks
// ---------------------------------------------------------------------------

#[test]
fn solve_rest_pose_is_identity_on_stance() {
    let r = stance();
    let q = solve(&r, &rest(), 1200.0);
    for (got, want) in q.iter().zip(r.iter()) {
        assert!((got.x - want.x).abs() < 1e-9 && (got.y - want.y).abs() < 1e-9);
    }
}

#[test]
fn cel_pose_ids() {
    assert_eq!(cel_pose(0).len(), 24);
    assert_eq!(cel_pose(22)[23] * 32.0, 22.0);
}

#[test]
fn one_euro_discontinuity_guard() {
    let mut f = OneEuro::default();
    assert_eq!(f.filter(0.0, 0.0, 0.55, true, 15.0), 0.0);
    // A one-frame 2 rad jump is held as a suspected landmark swap.
    assert_eq!(f.filter(2.0, 33.0, 0.55, true, 15.0), 0.0);
    // Corroboration near the pending value accepts the new level.
    let accepted = f.filter(2.05, 66.0, 0.55, true, 15.0);
    assert!(
        accepted > 0.3,
        "guard releases on corroboration: {accepted}"
    );
}

#[test]
fn calibration_collector_flow() {
    let points = f_points(CalibrationMode::T);
    assert_eq!(
        guidance(Some(&points), CalibrationMode::T, 0.5, 1.7, None),
        Guidance::Ready
    );
    let mut moved = points.clone();
    moved[0].x += 0.1;
    assert_eq!(
        guidance(Some(&moved), CalibrationMode::T, 0.5, 1.7, Some(&points)),
        Guidance::HoldStill
    );
    let mut collector = CalibrationCollector::new(CalibrationMode::T);
    for k in 0..8 {
        collector.offer(&sample(points.clone()), 1000.0 + k as f64 * 100.0, 0.5, 1.7);
    }
    assert_eq!(collector.progress(), 1.0);
    let mut solver = MotionSolver::default();
    assert!(collector.finish(&mut solver));
    assert_eq!(solver.calibration, Some(CalibrationMode::T));
    assert!(solver.scale > 0.0);
}
