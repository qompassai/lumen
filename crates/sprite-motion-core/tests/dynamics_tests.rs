//! Lane L3 gates: contact hysteresis on the measurement clock,
//! prediction-lead expiry, and the frozen-domain foot re-anchor.
//!
//! The contact gates observe planting the way a consumer must:
//! through `Dynamics::render`'s pelvis correction. A probe pose
//! raised 2% of rig height (ankles inside the hysteresis band)
//! renders at root y ≈ 0 when the feet are locked (the pelvis
//! correction pulls the figure back to the floor) and at root
//! y ≈ −0.02 when they are not.

use sprite_motion_core::dynamics::{DEFAULT_FEEL, Dynamics};
use sprite_motion_core::frozen::{self, ClipSource, FrozenClip, FrozenPose, PoseExt, RigKind};
use sprite_motion_core::geom::Point;
use sprite_motion_core::pose::{Clip, Pose, make_clip, rest, solve};
use sprite_motion_core::rig::RigData;
use sprite_motion_core::tracking::Key;

/// The canonical stance at height 100: ankles on y = 95.
fn stance_joints() -> Vec<Point> {
    [
        (50.0, 55.0),
        (50.0, 30.0),
        (50.0, 18.0),
        (42.0, 32.0),
        (34.0, 48.0),
        (28.0, 64.0),
        (26.0, 72.0),
        (58.0, 32.0),
        (66.0, 48.0),
        (72.0, 64.0),
        (74.0, 72.0),
        (44.0, 57.0),
        (43.0, 76.0),
        (43.0, 95.0),
        (47.0, 97.0),
        (56.0, 57.0),
        (57.0, 76.0),
        (57.0, 95.0),
        (61.0, 97.0),
    ]
    .iter()
    .map(|&(x, y)| Point::new(x, y))
    .collect()
}

fn rig100() -> RigData {
    RigData::bare(stance_joints(), 100.0)
}

fn points_for(rig: &RigData, pose: &Pose) -> Vec<Key> {
    solve(&rig.joints, pose, rig.height)
        .iter()
        .map(|p| Key {
            x: p.x,
            y: p.y,
            score: 1.0,
        })
        .collect()
}

fn measure(dyn_: &mut Dynamics, rig: &RigData, goal: &Pose, points: &[Key], t: f64) {
    dyn_.measure(goal, t, points, rig, Some(95.0), 100.0, 0.5);
}

/// Lock both feet: rest samples, low and slow, from t = 0 past the
/// 55 ms dwell (the dwell clock starts at the second sample).
fn lock_feet(dyn_: &mut Dynamics, rig: &RigData) {
    let goal = rest();
    let points = points_for(rig, &goal);
    for t in [0.0, 33.0, 66.0, 99.0, 132.0] {
        measure(dyn_, rig, &goal, &points, t);
    }
}

/// The probe: raise the figure 2% in two gentle steps (foot speed
/// 0.3 of scale/s, under the 0.5 release speed; lift 0.02, inside
/// the 0.019–0.037 hysteresis band), then render until the springs
/// settle and report the final root y. Locked feet pull it to ≈ 0;
/// unlocked feet leave it at ≈ −0.02.
fn probe(dyn_: &mut Dynamics, rig: &RigData, t: f64) -> f64 {
    let mut half = rest();
    half[1] = -0.01;
    let half_points = points_for(rig, &half);
    measure(dyn_, rig, &half, &half_points, t);
    let mut raised = rest();
    raised[1] = -0.02;
    let raised_points = points_for(rig, &raised);
    measure(dyn_, rig, &raised, &raised_points, t + 33.0);
    let mut out = rest();
    for k in 1..=30 {
        out = dyn_.render(t + 33.0 + 33.0 * f64::from(k), DEFAULT_FEEL, false);
    }
    out[1]
}

#[test]
fn contact_locks_after_dwell_and_holds_through_the_band() {
    let rig = rig100();
    let mut dyn_ = Dynamics::default();
    lock_feet(&mut dyn_, &rig);
    let root_y = probe(&mut dyn_, &rig, 165.0);
    assert!(
        root_y.abs() < 0.002,
        "locked feet must pull the raised probe back to the floor, got root y {root_y}"
    );
}

#[test]
fn contact_needs_the_full_55ms_dwell() {
    let rig = rig100();
    let mut dyn_ = Dynamics::default();
    let goal = rest();
    let points = points_for(&rig, &goal);
    // Two samples only: the dwell clock starts at t = 33 and the
    // probe arrives at t = 66, 33 ms in — short of 55 ms.
    measure(&mut dyn_, &rig, &goal, &points, 0.0);
    measure(&mut dyn_, &rig, &goal, &points, 33.0);
    let root_y = probe(&mut dyn_, &rig, 66.0);
    assert!(
        (root_y + 0.02).abs() < 0.002,
        "a 33 ms dwell must not lock, got root y {root_y}"
    );
}

#[test]
fn contact_releases_on_lift_past_the_band() {
    let rig = rig100();
    let mut dyn_ = Dynamics::default();
    lock_feet(&mut dyn_, &rig);
    // Raise in 1-unit steps (speed 0.3, no drift): lifts 0.01..0.05.
    // The lock survives 0.03 and releases once lift passes 0.037.
    let goal = rest();
    for (step, t) in [165.0, 198.0, 231.0, 264.0, 297.0].into_iter().enumerate() {
        let mut lifted = rest();
        lifted[1] = -0.01 * (step + 1) as f64;
        let points = points_for(&rig, &lifted);
        measure(&mut dyn_, &rig, &goal, &points, t);
    }
    let root_y = probe(&mut dyn_, &rig, 330.0);
    assert!(
        (root_y + 0.02).abs() < 0.002,
        "lift past 0.037 must release the lock, got root y {root_y}"
    );
}

#[test]
fn contact_releases_on_drift_from_the_lock_point() {
    let rig = rig100();
    let mut dyn_ = Dynamics::default();
    lock_feet(&mut dyn_, &rig);
    // Slide both feet +x in gentle steps (speed <= 0.45 < 0.5):
    // cumulative drift 1, 2, 3, 4.5 units; the release bound is
    // 0.042 * 100 = 4.2 units from the lock point.
    let goal = rest();
    let base = points_for(&rig, &goal);
    for (step, t) in [165.0, 198.0, 231.0, 264.0].into_iter().enumerate() {
        let dx = [1.0, 2.0, 3.0, 4.5][step];
        let mut points = base.clone();
        for i in [13_usize, 17] {
            points[i].x += dx;
        }
        measure(&mut dyn_, &rig, &goal, &points, t);
    }
    let root_y = probe(&mut dyn_, &rig, 297.0);
    assert!(
        (root_y + 0.02).abs() < 0.002,
        "drift past 0.042 of scale must release the lock, got root y {root_y}"
    );
}

#[test]
fn contact_releases_on_speed() {
    let rig = rig100();
    let mut dyn_ = Dynamics::default();
    lock_feet(&mut dyn_, &rig);
    // One quick 2-unit step: speed 2 / 100 / 0.033 = 0.61 > 0.5,
    // while drift (2 < 4.2) and lift (0) stay inside their bounds.
    let goal = rest();
    let mut points = points_for(&rig, &goal);
    for i in [13_usize, 17] {
        points[i].x += 2.0;
    }
    measure(&mut dyn_, &rig, &goal, &points, 165.0);
    let root_y = probe(&mut dyn_, &rig, 198.0);
    assert!(
        (root_y + 0.02).abs() < 0.002,
        "foot speed past 0.5 must release the lock, got root y {root_y}"
    );
}

#[test]
fn prediction_lead_expires_when_input_stops() {
    let rig = rig100();
    let mut dyn_ = Dynamics::default();
    let points = points_for(&rig, &rest());
    // A root-x ramp at 0.3 units/s, measured at 30 fps.
    for k in 0..3 {
        let mut goal = rest();
        goal[0] = 0.01 * f64::from(k);
        dyn_.measure(&goal, 33.0 * f64::from(k), &points, &rig, None, 100.0, 0.5);
    }
    // Live render 10 ms after the last sample: the lead (22 ms of
    // the 0.3/s rate, inside the 21 ms root cap) puts channel 0
    // visibly ahead of the goal.
    let ahead = dyn_.render(76.0, DEFAULT_FEEL, true);
    assert!(
        ahead[0] > 0.0255 && ahead[0] < 0.0278,
        "live prediction must lead the goal, got {}",
        ahead[0]
    );
    // Half a second later the freshness has expired: the channel
    // settles on the goal exactly, no phantom lead remains.
    let mut settled = rest();
    for t in [566.0, 599.0, 632.0] {
        settled = dyn_.render(t, DEFAULT_FEEL, true);
    }
    assert!(
        (settled[0] - 0.02).abs() < 0.001,
        "expired prediction must settle on the goal, got {}",
        settled[0]
    );
}

// ---------------------------------------------------------------------------
// The frozen-domain re-anchor.
// ---------------------------------------------------------------------------

fn freeze(candidate: &Clip) -> FrozenClip {
    frozen::freeze_clip(candidate).expect("candidate freezes")
}

fn drift_candidate(frames: usize) -> Clip {
    let poses: Vec<Pose> = (0..frames)
        .map(|f| {
            let mut pose = rest();
            pose[1] = -0.001 * f as f64;
            pose
        })
        .collect();
    make_clip("drift", 30.0, poses)
}

#[test]
fn reanchor_pins_a_planted_foot_inside_the_plant_bound() {
    let rig = rig100();
    let mut clip = freeze(&drift_candidate(12));
    let report = frozen::reanchor_feet(&mut clip, &rig).expect("re-anchor runs");
    assert_eq!(report.frames_total, 12);
    assert_eq!(report.frames_planted, 12);
    assert_eq!(report.frames_adjusted, 11);
    assert_eq!(report.max_correction_milli, 11);
    assert!(
        (report.max_offset_before - 1.1).abs() < 0.01,
        "worst planted offset before: {}",
        report.max_offset_before
    );
    // The L3 gate: post-re-anchor drift against the 0.4-unit
    // foot-plant bound L1's quantum reasoning set — and against
    // the half-quantum the milli-unit root grain itself implies
    // (0.05 units at this height).
    assert!(
        report.max_drift_after < 0.4,
        "drift after {} breaches the 0.4-unit bound",
        report.max_drift_after
    );
    assert!(
        report.max_drift_after <= 0.051,
        "drift after {} exceeds half the root quantum",
        report.max_drift_after
    );
    let thawed = frozen::thaw_to_candidate(&clip);
    assert!(
        thawed.frames.iter().all(|frame| frame[1] == 0.0),
        "every planted frame's root returns to the anchor height"
    );
}

#[test]
fn reanchor_holds_half_quantum_at_production_height() {
    // The same fractional drift on a 1200-unit rig: the milli-unit
    // grain scales with height, so the residual bound is half a
    // quantum = 0.6 units.
    let joints: Vec<Point> = stance_joints()
        .iter()
        .map(|p| Point::new(p.x * 12.0, p.y * 12.0))
        .collect();
    let rig = RigData::bare(joints, 1200.0);
    let mut clip = freeze(&drift_candidate(12));
    let report = frozen::reanchor_feet(&mut clip, &rig).expect("re-anchor runs");
    assert_eq!(report.frames_planted, 12);
    assert!(
        (report.max_offset_before - 13.2).abs() < 0.1,
        "worst planted offset before: {}",
        report.max_offset_before
    );
    assert!(
        report.max_drift_after <= 0.65,
        "drift after {} exceeds half the root quantum at height 1200",
        report.max_drift_after
    );
    assert!(report.max_drift_after < report.max_offset_before);
}

#[test]
fn reanchor_leaves_airborne_clips_untouched() {
    let rig = rig100();
    let poses: Vec<Pose> = (0..6)
        .map(|_| {
            let mut pose = rest();
            pose[1] = -0.05;
            pose
        })
        .collect();
    let mut clip = freeze(&make_clip("airborne", 30.0, poses));
    let report = frozen::reanchor_feet(&mut clip, &rig).expect("re-anchor runs");
    assert_eq!(report.frames_planted, 0);
    assert_eq!(report.frames_adjusted, 0);
    let thawed = frozen::thaw_to_candidate(&clip);
    assert!(thawed.frames.iter().all(|frame| frame[1] == -0.05));
}

#[test]
fn reanchor_refuses_a_run_past_the_pelvis_bound() {
    let rig = rig100();
    // Frame 0 plants 1.8 units *below* the line (inside the plant
    // band); frame 1 plants 1.8 above it. Anchoring frame 1 to
    // frame 0 would take a 36 milli-unit root correction, past
    // the ±25 bound — refused by name, clip untouched.
    let poses: Vec<Pose> = [0.018, -0.018]
        .iter()
        .map(|&root_y| {
            let mut pose = rest();
            pose[1] = root_y;
            pose
        })
        .collect();
    let mut clip = freeze(&make_clip("snap", 30.0, poses));
    let error = frozen::reanchor_feet(&mut clip, &rig).expect_err("must refuse");
    assert!(
        error.to_string().contains("frame 1"),
        "refusal names the frame: {error}"
    );
    let thawed = frozen::thaw_to_candidate(&clip);
    assert_eq!(thawed.frames[0][1], 0.018, "a refused pass mutates nothing");
}

#[test]
fn reanchor_refusals_are_named() {
    let rig = rig100();
    let mut animal = FrozenClip {
        name: "animal".to_string(),
        source: ClipSource::Authored,
        kind: RigKind::Animal23,
        fps_milli: 30_000,
        frames: vec![FrozenPose {
            root: [0, 0],
            joints: [0; 17],
            torso: 0,
            phase: 0,
            ext: PoseExt::None,
        }],
        start: 0,
        end: 0,
        blend: 0,
    };
    assert!(frozen::reanchor_feet(&mut animal, &rig).is_err());

    let mut clip = freeze(&drift_candidate(4));
    let short_rig = RigData::bare(stance_joints()[..18].to_vec(), 100.0);
    assert!(frozen::reanchor_feet(&mut clip, &short_rig).is_err());

    let mut empty = freeze(&drift_candidate(4));
    empty.frames.clear();
    assert!(frozen::reanchor_feet(&mut empty, &rig).is_err());
}
