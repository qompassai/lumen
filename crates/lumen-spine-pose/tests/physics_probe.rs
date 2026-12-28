//! Behavioural probe for physics-constraint application in the
//! evaluator (B2, 2026-12-27). The fixture is a generic,
//! estate-authored two-bone skeleton — no corpus or named
//! character material. Planted controls: a physics bone must
//! LAG its driver while the driver moves, must SETTLE back to
//! the unconstrained pose once the driver holds, and a gravity
//! force must pull an unmoving bone off its baseline. Twin-run
//! pose hashes must be identical (the sim replays from t=0 at a
//! fixed step, so determinism is exact, not approximate).

use lumen_spine_pose::{read_json, Evaluator, PoseFrame};

const LAG_FIXTURE: &str = r#"{
  "skeleton": { "spine": "4.2.38" },
  "bones": [
    { "name": "root" },
    { "name": "hair", "parent": "root", "x": 10.0, "length": 30.0 }
  ],
  "physics": [
    { "name": "hair-phys", "order": 0, "bone": "hair",
      "x": 1.0, "inertia": 1.0, "strength": 50.0, "damping": 4.0,
      "mass": 1.0, "wind": 0.0, "gravity": 0.0, "mix": 1.0,
      "limit": 5000.0, "fps": 60.0 }
  ],
  "animations": {
    "swing": {
      "bones": {
        "root": {
          "translate": [
            { "time": 0.0, "x": 0.0, "y": 0.0 },
            { "time": 0.5, "x": 100.0, "y": 0.0 },
            { "time": 2.0, "x": 100.0, "y": 0.0 }
          ]
        }
      }
    }
  }
}"#;

const GRAVITY_FIXTURE: &str = r#"{
  "skeleton": { "spine": "4.2.38" },
  "bones": [
    { "name": "root" },
    { "name": "hair", "parent": "root", "x": 10.0, "length": 30.0 }
  ],
  "physics": [
    { "name": "hair-phys", "order": 0, "bone": "hair",
      "y": 1.0, "inertia": 1.0, "strength": 50.0, "damping": 1.0,
      "mass": 1.0, "wind": 0.0, "gravity": -600.0, "mix": 1.0,
      "limit": 5000.0, "fps": 60.0 }
  ],
  "animations": { "still": { "bones": {} } }
}"#;

fn pose_hash(frame: &PoseFrame) -> u64 {
    // FNV-1a over the world matrices' bit patterns.
    let mut h: u64 = 0xcbf29ce484222325;
    for m in &frame.world {
        for v in [m.a, m.b, m.c, m.d, m.tx, m.ty] {
            for b in v.to_bits().to_le_bytes() {
                h ^= b as u64;
                h = h.wrapping_mul(0x100000001b3);
            }
        }
    }
    h
}

#[test]
fn physics_bone_lags_the_driver() {
    let skel = read_json(LAG_FIXTURE).expect("fixture parses");
    assert_eq!(skel.physics.len(), 1, "physics constraint carried");
    let anim = &skel.animations[0];
    let ev = Evaluator::new(&skel);
    let baseline = ev.evaluate(anim, 0.5);
    let phys = ev.evaluate_physics(anim, 0.5);
    let lag = baseline.world[1].tx - phys.world[1].tx;
    assert!(
        lag > 1.0,
        "hair lags the moving root by a visible margin, lag={lag}"
    );
    assert!(
        phys.local[1].x < baseline.local[1].x,
        "the lag lives in the bone's local x offset"
    );
}

#[test]
fn physics_twin_run_pose_hash_identical() {
    let skel = read_json(LAG_FIXTURE).expect("fixture parses");
    let anim = &skel.animations[0];
    let ev = Evaluator::new(&skel);
    let a = ev.evaluate_physics(anim, 0.5);
    let b = ev.evaluate_physics(anim, 0.5);
    assert_eq!(pose_hash(&a), pose_hash(&b), "twin-run hashes differ");
    assert_ne!(
        pose_hash(&a),
        pose_hash(&ev.evaluate(anim, 0.5)),
        "physics pose must differ from the carried-only baseline"
    );
}

#[test]
fn physics_at_time_zero_is_the_baseline() {
    let skel = read_json(LAG_FIXTURE).expect("fixture parses");
    let anim = &skel.animations[0];
    let ev = Evaluator::new(&skel);
    assert_eq!(
        pose_hash(&ev.evaluate_physics(anim, 0.0)),
        pose_hash(&ev.evaluate(anim, 0.0))
    );
}

#[test]
fn physics_settles_back_to_the_unconstrained_pose() {
    let skel = read_json(LAG_FIXTURE).expect("fixture parses");
    let anim = &skel.animations[0];
    let ev = Evaluator::new(&skel);
    // The driver stops at t=0.5; by t=2.0 the spring has settled.
    let baseline = ev.evaluate(anim, 2.0);
    let phys = ev.evaluate_physics(anim, 2.0);
    let residual = (baseline.world[1].tx - phys.world[1].tx).abs();
    assert!(
        residual < 2.0,
        "offset settles once the driver holds, residual={residual}"
    );
}

#[test]
fn gravity_pulls_an_unmoving_bone_off_baseline() {
    let skel = read_json(GRAVITY_FIXTURE).expect("fixture parses");
    let anim = &skel.animations[0];
    let ev = Evaluator::new(&skel);
    let baseline = ev.evaluate(anim, 1.0);
    let phys = ev.evaluate_physics(anim, 1.0);
    let drop = baseline.world[1].ty - phys.world[1].ty;
    assert!(drop > 3.0, "gravity drops the bone, drop={drop}");
    let again = ev.evaluate_physics(anim, 1.0);
    assert_eq!(pose_hash(&phys), pose_hash(&again));
}
