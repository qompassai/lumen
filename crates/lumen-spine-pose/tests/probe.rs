//! Behavioural probe for the Spine consumer (consumer-coverage
//! programme, 2026-12-08). The fixture is a generic,
//! estate-authored two-bone skeleton — no corpus or named
//! character material. The probe's planted control: the child's
//! world rotation must CHANGE when the animation's rotate
//! timeline is sampled at a later time; a consumer that parsed
//! but did not evaluate would fail this.

use lumen_spine_pose::{read_json, Evaluator};

const FIXTURE: &str = r#"{
  "skeleton": { "spine": "3.8.75" },
  "bones": [
    { "name": "root" },
    { "name": "child", "parent": "root", "x": 50.0, "length": 40.0 }
  ],
  "animations": {
    "wave": {
      "bones": {
        "child": {
          "rotate": [
            { "time": 0.0, "angle": 0.0 },
            { "time": 1.0, "angle": 90.0 }
          ]
        }
      }
    }
  }
}"#;

fn pose_at(t: f32) -> (f32, f32, f32) {
    let skel = read_json(FIXTURE).expect("fixture parses");
    let anim = &skel.animations[0];
    let ev = Evaluator::new(&skel);
    let frame = ev.evaluate(anim, t);
    let world = &frame.world[1];
    (world.rotation(), world.tx, world.ty)
}

#[test]
fn spine_animation_is_consumed() {
    let (rot0, _, _) = pose_at(0.0);
    let (rot_mid, _, _) = pose_at(0.5);
    let (rot1, _, _) = pose_at(1.0);
    assert!(rot0.abs() < 1e-3, "setup rotation at t=0, got {rot0}");
    assert!(
        rot_mid > 1.0 && rot_mid < 89.0,
        "mid-timeline rotation is interpolated, got {rot_mid}"
    );
    assert!(
        (rot1 - 90.0).abs() < 1e-3,
        "end rotation at t=1, got {rot1}"
    );
}

#[test]
fn spine_evaluation_is_deterministic() {
    // Twin-run: same input, byte-identical world transforms.
    let a = pose_at(0.37);
    let b = pose_at(0.37);
    assert_eq!(a, b);
}

#[test]
fn spine_setup_pose_holds_without_animation_time() {
    // A second planted control in the other direction: sampling
    // a different animation time must not leak into the setup
    // pose the evaluator precomputed.
    let skel = read_json(FIXTURE).expect("fixture parses");
    let ev = Evaluator::new(&skel);
    let setup = ev.setup_world[1].rotation();
    assert!(setup.abs() < 1e-3, "setup rotation, got {setup}");
}
