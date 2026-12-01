//! Planted controls for the deformer (verifier clause): every
//! claim the crate makes is paired with a control the verifier
//! must catch — computed displacement, rigidity pinning, limit
//! reporting, chain FK, determinism, and validation refusals.

use lumen_plastic::{
    AngleKey, Animation, Bone, BoneTrack, Mesh, Puppet, RootKey, SourceBinding, VertexWeights,
    WeightEntry,
};

fn source() -> SourceBinding {
    SourceBinding {
        asset_id: "trial/character".to_string(),
        sha256: "0".repeat(64),
        width: 200,
        height: 200,
    }
}

fn bone(id: &str, parent: Option<u32>, head: [f64; 2], min: f64, max: f64) -> Bone {
    Bone {
        id: id.to_string(),
        parent,
        rest_head: head,
        rest_angle: 0.0,
        length: 10.0,
        angle_min: min,
        angle_max: max,
    }
}

fn single_bone_puppet(offset: f64, rigidity: f64, min: f64, max: f64) -> Puppet {
    let mut puppet = Puppet::blank("control", source());
    puppet.mesh = Mesh {
        vertices: vec![[10.0, 0.0]],
        triangles: vec![],
    };
    puppet.bones = vec![bone("root", None, [0.0, 0.0], min, max)];
    puppet.weights = vec![VertexWeights {
        entries: vec![WeightEntry {
            bone: 0,
            weight: 1.0,
        }],
    }];
    puppet.rigidity = vec![rigidity];
    puppet.animation = Animation {
        bone_tracks: vec![BoneTrack {
            bone: 0,
            keys: vec![AngleKey { frame: 0, offset }],
        }],
        root_keys: vec![],
    };
    puppet.validate().expect("control puppet validates");
    puppet
}

fn close(a: [f64; 2], b: [f64; 2]) -> bool {
    (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9
}

#[test]
fn weighted_vertex_displaces_by_the_computed_amount() {
    // A vertex at (10, 0), weighted fully to a bone at the origin
    // rotated +90 degrees, must land at (0, 10): the rotation
    // about the bone head, computed mechanically.
    let puppet = single_bone_puppet(std::f64::consts::FRAC_PI_2, 0.0, -3.0, 3.0);
    let eval = puppet.evaluate(0);
    assert!(
        close(eval.vertices[0], [0.0, 10.0]),
        "got {:?}",
        eval.vertices[0]
    );
    assert!(eval.limit_events.is_empty());
}

#[test]
fn rigidity_full_vertex_does_not_displace() {
    // The same rotation with rigidity 1.0: the vertex is pinned
    // exactly — bitwise, not approximately.
    let puppet = single_bone_puppet(std::f64::consts::FRAC_PI_2, 1.0, -3.0, 3.0);
    let eval = puppet.evaluate(0);
    assert_eq!(eval.vertices[0], [10.0, 0.0]);
}

#[test]
fn rigidity_half_vertex_displaces_halfway() {
    let puppet = single_bone_puppet(std::f64::consts::FRAC_PI_2, 0.5, -3.0, 3.0);
    let eval = puppet.evaluate(0);
    assert!(
        close(eval.vertices[0], [5.0, 5.0]),
        "got {:?}",
        eval.vertices[0]
    );
}

#[test]
fn angle_limit_clamp_is_reported_and_applied() {
    // Track requests 0.5 rad; limits are [-0.1, 0.1]. The
    // evaluation must apply 0.1 and report the clamp with both
    // values — never silently exceed, never silently clamp.
    let puppet = single_bone_puppet(0.5, 0.0, -0.1, 0.1);
    let eval = puppet.evaluate(0);
    assert_eq!(eval.limit_events.len(), 1);
    let event = &eval.limit_events[0];
    assert_eq!(event.bone, 0);
    assert_eq!(event.frame, 0);
    assert_eq!(event.requested, 0.5);
    assert_eq!(event.applied, 0.1);
    let expected = [10.0 * 0.1f64.cos(), 10.0 * 0.1f64.sin()];
    assert!(
        close(eval.vertices[0], expected),
        "got {:?}",
        eval.vertices[0]
    );
}

#[test]
fn child_bone_head_follows_parent_chain() {
    // Parent at origin rotates +90 degrees; the child's rest head
    // sits at (10, 0) relative to it, so the posed child head is
    // (0, 10), and the child's own delta accumulates.
    let mut puppet = Puppet::blank("chain", source());
    puppet.mesh = Mesh {
        vertices: vec![[20.0, 0.0]],
        triangles: vec![],
    };
    puppet.bones = vec![
        bone("parent", None, [0.0, 0.0], -3.0, 3.0),
        bone("child", Some(0), [10.0, 0.0], -3.0, 3.0),
    ];
    puppet.weights = vec![VertexWeights {
        entries: vec![WeightEntry {
            bone: 1,
            weight: 1.0,
        }],
    }];
    puppet.rigidity = vec![0.0];
    puppet.animation = Animation {
        bone_tracks: vec![BoneTrack {
            bone: 0,
            keys: vec![AngleKey {
                frame: 0,
                offset: std::f64::consts::FRAC_PI_2,
            }],
        }],
        root_keys: vec![],
    };
    puppet.validate().unwrap();
    let eval = puppet.evaluate(0);
    assert!(
        close(eval.bones[1].head, [0.0, 10.0]),
        "head {:?}",
        eval.bones[1].head
    );
    // Vertex bound to the child at rest (20, 0): relative to the
    // child head (10, 0) it is (10, 0); the chain delta is +90
    // degrees, so it lands at child head + (0, 10) = (0, 20).
    assert!(
        close(eval.vertices[0], [0.0, 20.0]),
        "got {:?}",
        eval.vertices[0]
    );
}

#[test]
fn root_track_translates_root_bones() {
    let mut puppet = single_bone_puppet(0.0, 0.0, -3.0, 3.0);
    puppet.animation.root_keys = vec![
        RootKey {
            frame: 0,
            offset: [0.0, 0.0],
        },
        RootKey {
            frame: 10,
            offset: [0.0, -4.0],
        },
    ];
    puppet.validate().unwrap();
    let eval = puppet.evaluate(5);
    assert!(
        close(eval.vertices[0], [10.0, -2.0]),
        "got {:?}",
        eval.vertices[0]
    );
}

#[test]
fn twin_run_is_byte_identical() {
    let mut puppet = single_bone_puppet(0.3, 0.25, -1.0, 1.0);
    puppet.freeze().unwrap();
    let bytes_a = puppet.to_canonical_bytes();
    let bytes_b = puppet.to_canonical_bytes();
    assert_eq!(bytes_a, bytes_b);
    let render = |p: &Puppet| -> String {
        let mut out = String::new();
        for frame in 0..24 {
            let eval = p.evaluate(frame);
            for v in &eval.vertices {
                out.push_str(&lumen_plastic::canonical::fmt_f64(v[0]));
                out.push(',');
                out.push_str(&lumen_plastic::canonical::fmt_f64(v[1]));
                out.push(';');
            }
            out.push('|');
        }
        out
    };
    assert_eq!(render(&puppet), render(&puppet));
    // And the frozen bytes round-trip to the identical document.
    let reparsed = Puppet::from_bytes(&bytes_a).unwrap();
    assert_eq!(reparsed.to_canonical_bytes(), bytes_a);
}

#[test]
fn validation_refusals_carry_their_codes() {
    // Weight sum off 1.
    let mut bad = single_bone_puppet(0.0, 0.0, -1.0, 1.0);
    bad.weights[0].entries[0].weight = 0.5;
    assert_eq!(bad.validate().unwrap_err().code(), "PLASTIC-WEIGHT-SUM");
    // Parent that does not precede the bone.
    let mut bad = single_bone_puppet(0.0, 0.0, -1.0, 1.0);
    bad.bones[0].parent = Some(0);
    assert_eq!(bad.validate().unwrap_err().code(), "PLASTIC-BONE-PARENT");
    // Limits excluding the rest offset.
    let mut bad = single_bone_puppet(0.0, 0.0, -1.0, 1.0);
    bad.bones[0].angle_min = 0.2;
    assert_eq!(bad.validate().unwrap_err().code(), "PLASTIC-BONE-LIMITS");
    // Rigidity out of range.
    let mut bad = single_bone_puppet(0.0, 0.0, -1.0, 1.0);
    bad.rigidity[0] = 1.5;
    assert_eq!(bad.validate().unwrap_err().code(), "PLASTIC-RIGIDITY-RANGE");
    // Tampered freeze.
    let mut frozen = single_bone_puppet(0.0, 0.0, -1.0, 1.0);
    frozen.freeze().unwrap();
    frozen.name = "tampered".to_string();
    assert_eq!(
        frozen.verify_freeze().unwrap_err().code(),
        "PLASTIC-FREEZE-HASH"
    );
}
