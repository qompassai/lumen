//! Lane L3 gates: motion-guide parsing boundaries and the
//! guide-stabilised pose (soft clamp, hard lock, ground recompute).

use sprite_motion_core::geom::Point;
use sprite_motion_core::guide::{curve_value, guided, parse_guide};
use sprite_motion_core::pose::{Pose, rest, solve};
use sprite_motion_core::rig::RigData;

fn stance_rig() -> RigData {
    let joints = [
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
    .collect();
    RigData::bare(joints, 100.0)
}

fn doc(channels: &str) -> String {
    format!(r#"{{"format":"OpenSprite/curves-1","channels":{channels}}}"#)
}

#[test]
fn parse_refuses_each_boundary_violation() {
    let cases: Vec<String> = vec![
        // Equal key times: times must strictly increase.
        doc(r#"{"2":{"keys":[[0,0],[0,1]],"allowance":10}}"#),
        // A key that is not a [t, v] pair.
        doc(r#"{"2":{"keys":[[0,0,0]],"allowance":10}}"#),
        // Negative allowance.
        doc(r#"{"2":{"keys":[[0,0]],"allowance":-5}}"#),
        // Allowance past the 180 cap.
        doc(r#"{"2":{"keys":[[0,0]],"allowance":181}}"#),
        // Missing allowance.
        doc(r#"{"2":{"keys":[[0,0]]}}"#),
        // Non-canonical channel id.
        doc(r#"{"04":{"keys":[[0,0]],"allowance":10}}"#),
        // Channel 20 is the cycle phase: never guidable.
        doc(r#"{"20":{"keys":[[0,0]],"allowance":10}}"#),
        // Channel 22 does not exist in the guide id set.
        doc(r#"{"22":{"keys":[[0,0]],"allowance":10}}"#),
        // Angle-channel value past the 1080 bound.
        doc(r#"{"2":{"keys":[[0,1081]],"allowance":10}}"#),
        // Root-channel value past the 1.0 bound.
        doc(r#"{"0":{"keys":[[0,1.5]],"allowance":10}}"#),
        // Key time past the 86400 s cap.
        doc(r#"{"2":{"keys":[[86401,0]],"allowance":10}}"#),
        // Empty key list.
        doc(r#"{"2":{"keys":[],"allowance":10}}"#),
        // No channels at all.
        doc(r#"{}"#),
        // Unknown format tag.
        r#"{"format":"Other/curves-9","channels":{"2":{"keys":[[0,0]],"allowance":10}}}"#
            .to_string(),
    ];
    for (index, case) in cases.iter().enumerate() {
        assert!(
            parse_guide(case).is_err(),
            "case {index} must be refused: {case}"
        );
    }
}

#[test]
fn parse_accepts_the_boundary_values() {
    let guide = parse_guide(&doc(
        r#"{"21":{"keys":[[0,0]],"allowance":180},"0":{"keys":[[0,1],[86400,-1]],"allowance":0},"19":{"keys":[[0,1080],[10,-1080]],"allowance":45}}"#,
    ))
    .expect("boundary values parse");
    let ids: Vec<u8> = guide.channels.iter().map(|(id, _)| *id).collect();
    assert_eq!(
        ids,
        vec![0, 19, 21],
        "channels come back in ascending id order"
    );
    assert!(!guide.ground);
}

#[test]
fn curve_value_is_monotone_hermite_with_held_ends() {
    let keys = [[0.0, 0.0], [10.0, 100.0]];
    assert_eq!(curve_value(&keys, -5.0), 0.0);
    assert_eq!(curve_value(&keys, 15.0), 100.0);
    // Zero end slopes make the midpoint the smoothstep midpoint.
    assert!((curve_value(&keys, 5.0) - 50.0).abs() < 1e-9);
}

#[test]
fn soft_clamp_pulls_toward_the_curve_by_the_tanh_law() {
    let guide =
        parse_guide(&doc(r#"{"19":{"keys":[[0,0]],"allowance":30}}"#)).expect("guide parses");
    let rig = stance_rig();
    let mut pose = rest();
    pose[19] = 1.0;
    let out = guided(&pose, Some(&guide), 0.0, &rig);
    // limit = 30 deg = 0.5236 rad; value = limit * tanh(1 / limit).
    assert!(
        (out[19] - 0.500_67).abs() < 0.001,
        "soft-clamped torso: {}",
        out[19]
    );
    assert!(out[19] < pose[19] && out[19] > 0.0);
    assert_eq!(pose[19], 1.0, "the input pose is never mutated");
}

#[test]
fn zero_allowance_hard_locks_the_channel() {
    let guide =
        parse_guide(&doc(r#"{"19":{"keys":[[0,45]],"allowance":0}}"#)).expect("guide parses");
    let rig = stance_rig();
    let mut pose = rest();
    pose[19] = -2.0;
    let out = guided(&pose, Some(&guide), 0.0, &rig);
    let expected = 45.0_f64.to_radians();
    assert!(
        (out[19] - expected).abs() < 1e-12,
        "hard lock lands on the curve: {} vs {expected}",
        out[19]
    );
}

#[test]
fn ground_recompute_aligns_the_lower_foot_with_the_floor() {
    let text = r#"{"format":"OpenSprite/curves-1","ground":true,"channels":{"21":{"keys":[[0,0]],"allowance":0}}}"#;
    let guide = parse_guide(text).expect("guide parses");
    let rig = stance_rig();
    // Floating figure, left knee bent: the guide must recompute
    // root y so the lower (right) foot sits on the floor line.
    let mut pose: Pose = rest();
    pose[1] = -0.05;
    pose[12] = 0.5;
    let out = guided(&pose, Some(&guide), 0.0, &rig);
    assert!(
        (out[1] - 0.0).abs() < 1e-12,
        "root y recomputed to the floor, got {}",
        out[1]
    );
    let with_offsets: Pose = out
        .iter()
        .enumerate()
        .map(|(i, v)| v + if i < 19 { rig.offsets[i] } else { 0.0 })
        .collect();
    let q = solve(&rig.joints, &with_offsets, rig.height);
    let lower = (q[13].y - rig.joints[13].y).max(q[17].y - rig.joints[17].y);
    assert!(
        (lower - rig.ankle_shift).abs() < 1e-9,
        "the lower foot aligns with the floor line, residual {lower}"
    );
}

#[test]
fn no_guide_is_an_exact_passthrough() {
    let rig = stance_rig();
    let mut pose = rest();
    pose[3] = 0.25;
    let out = guided(&pose, None, 12.0, &rig);
    assert_eq!(out, pose);
}
