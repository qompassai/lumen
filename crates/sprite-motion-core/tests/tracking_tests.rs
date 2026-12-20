//! Lane L3 gates: the motion solver's calibration-dependent
//! holds (A16) and the offline tracking surface — a planted
//! stance tracked from landmark fixtures holds sub-pixel, and
//! malformed intake is refused by name.

use sprite_motion_core::frozen;
use sprite_motion_core::geom::Point;
use sprite_motion_core::pose::solve;
use sprite_motion_core::rig::RigData;
use sprite_motion_core::tracking::{
    CalibrationMode, Key, Landmark, MotionSolver, Sample, track_frames,
};

/// The canonical stance at height 100 on a 200x100 canvas.
fn stance_joints() -> Vec<Point> {
    [
        (100.0, 55.0),
        (100.0, 30.0),
        (100.0, 18.0),
        (92.0, 32.0),
        (84.0, 48.0),
        (78.0, 64.0),
        (76.0, 72.0),
        (108.0, 32.0),
        (116.0, 48.0),
        (122.0, 64.0),
        (124.0, 72.0),
        (94.0, 57.0),
        (93.0, 76.0),
        (93.0, 95.0),
        (97.0, 97.0),
        (106.0, 57.0),
        (107.0, 76.0),
        (107.0, 95.0),
        (111.0, 97.0),
    ]
    .iter()
    .map(|&(x, y)| Point::new(x, y))
    .collect()
}

fn rig() -> RigData {
    RigData::bare(stance_joints(), 100.0)
}

fn bind_sample(rig: &RigData) -> Sample {
    Sample {
        points: rig
            .joints
            .iter()
            .map(|p| Key {
                x: p.x,
                y: p.y,
                score: 1.0,
            })
            .collect(),
        landmarks: Vec::new(),
        tilt: None,
    }
}

fn calibrated_solver(rig: &RigData) -> MotionSolver {
    let mut solver = MotionSolver::default();
    solver.calibrate(&bind_sample(rig), Some(CalibrationMode::T));
    solver
}

fn rotate(v: Point, radians: f64) -> Point {
    let (sin, cos) = radians.sin_cos();
    Point::new(v.x * cos - v.y * sin, v.x * sin + v.y * cos)
}

#[test]
fn foreshortened_bone_holds_exactly() {
    let rig = rig();
    let joints = &rig.joints;
    let mut solver = calibrated_solver(&rig);
    let mut sample = bind_sample(&rig);
    // Wrist pulled to 10% of its calibrated forearm length: under
    // the 0.17 foreshortening bound, the channel holds.
    let elbow = joints[5];
    let wrist = joints[6];
    sample.points[6] = Key {
        x: elbow.x + (wrist.x - elbow.x) * 0.1,
        y: elbow.y + (wrist.y - elbow.y) * 0.1,
        score: 1.0,
    };
    let pose = solver.apply(&sample, &rig, 0.55, 0.5, 33.0);
    assert_eq!(
        pose[6], 0.0,
        "foreshortened forearm channel holds at the prior value"
    );
}

#[test]
fn overstretched_bone_holds_exactly() {
    let rig = rig();
    let joints = &rig.joints;
    let mut solver = calibrated_solver(&rig);
    let mut sample = bind_sample(&rig);
    // Wrist pushed to 3x its calibrated length: past the 2.65
    // bound, the channel holds.
    let elbow = joints[5];
    let wrist = joints[6];
    sample.points[6] = Key {
        x: elbow.x + (wrist.x - elbow.x) * 3.0,
        y: elbow.y + (wrist.y - elbow.y) * 3.0,
        score: 1.0,
    };
    let pose = solver.apply(&sample, &rig, 0.55, 0.5, 33.0);
    assert_eq!(
        pose[6], 0.0,
        "overstretched forearm channel holds at the prior value"
    );
}

#[test]
fn hand_channel_clamps_parent_relative_at_point_eight() {
    let rig = rig();
    let joints = &rig.joints;
    for (rotation, expected) in [(2.0, 0.8), (-2.0, -0.8), (0.5, 0.5)] {
        let mut solver = calibrated_solver(&rig);
        let mut sample = bind_sample(&rig);
        let elbow = joints[5];
        let span = Point::new(joints[6].x - elbow.x, joints[6].y - elbow.y);
        let turned = rotate(span, rotation);
        sample.points[6] = Key {
            x: elbow.x + turned.x,
            y: elbow.y + turned.y,
            score: 1.0,
        };
        let pose = solver.apply(&sample, &rig, 0.55, 0.5, 33.0);
        assert!(
            (pose[6] - expected).abs() < 1e-9,
            "rotation {rotation}: hand channel {} should settle at {expected}",
            pose[6]
        );
    }
}

/// Landmarks for the stance, built by inverting `read_pose`'s
/// index map: each MediaPipe landmark carries the rig joint that
/// the reader maps it to (sides swap through the reader's pairing,
/// face landmarks all sit on the head joint).
fn stance_landmarks(joints: &[Point]) -> Vec<Landmark> {
    let at = |joint: usize| -> Landmark {
        Landmark {
            x: joints[joint].x / 200.0,
            y: joints[joint].y / 100.0,
            visibility: Some(1.0),
        }
    };
    let mut marks = vec![at(2); 33];
    marks[11] = at(7);
    marks[12] = at(3);
    marks[13] = at(8);
    marks[14] = at(4);
    marks[15] = at(9);
    marks[16] = at(5);
    marks[17] = at(10);
    marks[18] = at(6);
    marks[19] = at(10);
    marks[20] = at(6);
    marks[21] = at(10);
    marks[22] = at(6);
    marks[23] = at(15);
    marks[24] = at(11);
    marks[25] = at(16);
    marks[26] = at(12);
    marks[27] = at(17);
    marks[28] = at(13);
    marks[29] = at(17);
    marks[30] = at(13);
    marks[31] = at(18);
    marks[32] = at(14);
    marks
}

#[test]
fn tracked_stance_holds_the_plant_within_a_pixel() {
    let rig = rig();
    let frames: Vec<Vec<Landmark>> = (0..6).map(|_| stance_landmarks(&rig.joints)).collect();
    let clip =
        track_frames(&rig, &frames, 30.0, "planted-stance", 2.0, 0.55, 0.5).expect("tracking runs");
    assert_eq!(clip.frames.len(), 6);
    assert_eq!(clip.source.as_deref(), Some("video"));
    assert!(clip.frames.iter().all(|frame| frame.len() == 21));
    // The last frame is solved and its ankles compared with the
    // bind ankles: the planted stance must hold sub-pixel through
    // the whole intake chain (reader, solver, dynamics plant).
    let solved = solve(&rig.joints, clip.frames.last().unwrap(), rig.height);
    for joint in [13_usize, 17] {
        let drift = ((solved[joint].x - rig.joints[joint].x).powi(2)
            + (solved[joint].y - rig.joints[joint].y).powi(2))
        .sqrt();
        assert!(
            drift < 1.0,
            "ankle {joint} drifted {drift} px from its plant"
        );
    }
    // And the tracked clip freezes: provenance and shape are valid
    // in the frozen model.
    assert!(frozen::freeze_clip(&clip).is_ok());
}

#[test]
fn track_frames_refusals_are_named() {
    let rig = rig();
    let good = stance_landmarks(&rig.joints);
    let cases: Vec<(Vec<Vec<Landmark>>, f64, f64)> = vec![
        (Vec::new(), 30.0, 2.0),
        (vec![good[..32].to_vec()], 30.0, 2.0),
        (vec![good.clone()], 0.0, 2.0),
        (vec![good.clone()], 241.0, 2.0),
        (vec![good.clone()], 30.0, 0.0),
    ];
    for (frames, fps, aspect) in cases {
        let error =
            track_frames(&rig, &frames, fps, "x", aspect, 0.55, 0.5).expect_err("must refuse");
        assert!(
            error.to_string().contains("track_frames"),
            "refusal carries the surface name: {error}"
        );
    }
    let mut nan_frame = good.clone();
    nan_frame[7].x = f64::NAN;
    let error =
        track_frames(&rig, &[nan_frame], 30.0, "x", 2.0, 0.55, 0.5).expect_err("must refuse");
    assert!(error.to_string().contains("not finite"));
}
