//! Controls for the FBX animation conversion (`fbx::to_source_motion`,
//! KC3): the rung that turns the scene reader's carried curves into the
//! retarget core's SourceMotion. Scenes are built directly from the
//! reader's public types (the reader's own parsing is gated by
//! fbx_controls.rs); the conversion contract is what is on trial here:
//! tick->frame conversion at the declared rate, step-hold sampling with
//! rest fill, and refusal by name for an animated joint the profile
//! does not declare.

use serde_json::json;

use lumen_ingest::fbx::{
    FBX_TICKS_PER_SECOND, FbxAnimLayer, FbxAnimStack, FbxCurve, FbxNode, FbxScene, to_source_motion,
};
use lumen_ingest::math::EulerOrder;
use lumen_ingest::profile::Profile;

fn profile() -> Profile {
    let doc = json!({
        "format": "lumen-ingest-profile/1",
        "name": "fbx-motion-test",
        "version": 1,
        "ecosystem": "test profile for the FBX motion conversion controls",
        "frame": {"x": "left", "y": "up", "z": "forward", "handedness": "right"},
        "unit_meters": 1.0,
        "segment_convention": "proximal",
        "sources": ["fbx_motion.rs test fixture"],
        "notes": "test-only",
        "joints": [
            {"name": "Root", "parent": null, "class": "required",
             "rest_offset": [0.0, 0.0, 0.0], "rest_rotation": [0.0, 0.0, 0.0, 1.0]},
            {"name": "Bone", "parent": "Root", "class": "required",
             "rest_offset": [0.0, 1.0, 0.0], "rest_rotation": [0.0, 0.0, 0.0, 1.0]}
        ],
        "morphs": []
    });
    Profile::from_value(&doc).expect("test profile parses")
}

fn node(id: i64, name: &str, parent: Option<usize>) -> FbxNode {
    FbxNode {
        id,
        name: name.to_string(),
        class: "LimbNode".to_string(),
        parent,
        translation: [0.0, 1.0, 0.0],
        rotation_euler_deg: [0.0, 0.0, 0.0],
        pre_rotation_euler_deg: [0.0, 0.0, 0.0],
        scaling: [1.0, 1.0, 1.0],
        rotation_order: EulerOrder::Xyz,
        rest_world_position: [0.0, 0.0, 0.0],
        geometry: None,
        materials: Vec::new(),
    }
}

fn scene(curves: Vec<FbxCurve>) -> FbxScene {
    FbxScene {
        version: 7400,
        up_axis: Some(1),
        unit_scale_factor: Some(1.0),
        nodes: vec![node(100, "Root", None), node(101, "Bone", Some(0))],
        geometries: Vec::new(),
        materials: Vec::new(),
        skins: Vec::new(),
        animations: vec![FbxAnimStack {
            name: "Take 001".to_string(),
            layers: vec![FbxAnimLayer {
                name: "BaseLayer".to_string(),
                curves,
            }],
        }],
    }
}

fn curve(property: &str, component: &str, times: Vec<i64>, values: Vec<f32>) -> FbxCurve {
    FbxCurve {
        target: Some(1),
        property: property.to_string(),
        component: component.to_string(),
        times,
        values,
    }
}

#[test]
fn translation_curve_converts_at_declared_rate() {
    let second = FBX_TICKS_PER_SECOND as i64;
    let scene = scene(vec![curve(
        "Lcl Translation",
        "d|Y",
        vec![0, second],
        vec![0.0, 2.5],
    )]);
    let read = to_source_motion(&scene, &profile(), 0, 30.0).expect("conversion succeeds");
    assert_eq!(read.stack_name, "Take 001");
    assert_eq!(read.motion.profile, "fbx-motion-test");
    assert_eq!(read.motion.frame_time, 1.0 / 30.0);
    assert_eq!(read.motion.joints.len(), 1);
    let channel = &read.motion.joints[0];
    assert_eq!(channel.joint, "Bone");
    assert_eq!(channel.keys.len(), 2);
    // Frame 0: key value on Y, X/Z filled from the rest translation.
    assert_eq!(channel.keys[0].frame, 0);
    assert_eq!(channel.keys[0].translation, Some([0.0, 0.0, 0.0]));
    assert_eq!(channel.keys[0].rotation, None);
    // One second at 30 fps lands on frame 30 exactly.
    assert_eq!(channel.keys[1].frame, 30);
    assert_eq!(channel.keys[1].translation, Some([0.0, 2.5, 0.0]));
    // The step-hold / rest-fill loss is named, never silent.
    assert!(read.losses.iter().any(|l| l.contains("step-hold")));
}

#[test]
fn rotation_curve_carries_the_nodes_euler_order() {
    let scene = scene(vec![curve("Lcl Rotation", "d|X", vec![0], vec![45.0])]);
    let read = to_source_motion(&scene, &profile(), 0, 24.0).expect("conversion succeeds");
    let key = &read.motion.joints[0].keys[0];
    assert_eq!(key.translation, None);
    match key.rotation {
        Some(lumen_ingest::motion::RotationKey::Euler {
            angles,
            order,
            degrees,
        }) => {
            assert_eq!(angles, [45.0, 0.0, 0.0]);
            assert_eq!(order, EulerOrder::Xyz);
            assert!(degrees);
        }
        other => panic!("expected an Euler rotation key, got {other:?}"),
    }
}

#[test]
fn animated_joint_outside_the_profile_refuses_by_name() {
    let mut scene = scene(vec![curve("Lcl Translation", "d|Y", vec![0], vec![1.0])]);
    scene.nodes[1].name = "NotInProfile".to_string();
    let err = to_source_motion(&scene, &profile(), 0, 30.0)
        .expect_err("an undeclared animated joint must refuse");
    assert_eq!(err.code(), "LMN-ING-UNKNOWN-JOINT");
    assert!(err.message().contains("NotInProfile"), "{}", err.message());
}

#[test]
fn scaling_curves_are_a_named_loss_never_carried() {
    let scene = scene(vec![curve("Lcl Scaling", "d|X", vec![0], vec![2.0])]);
    let read = to_source_motion(&scene, &profile(), 0, 30.0).expect("conversion succeeds");
    assert!(read.motion.joints.is_empty());
    assert!(read.losses.iter().any(|l| l.contains("Lcl Scaling")));
}

#[test]
fn bad_frame_rate_and_bad_stack_index_refuse() {
    let scene = scene(vec![]);
    let err = to_source_motion(&scene, &profile(), 0, 0.0).expect_err("zero rate must refuse");
    assert_eq!(err.code(), "LMN-ING-FBX-FRAME");
    let err = to_source_motion(&scene, &profile(), 7, 30.0).expect_err("bad stack must refuse");
    assert_eq!(err.code(), "LMN-ING-FBX-UNSUPPORTED");
}
