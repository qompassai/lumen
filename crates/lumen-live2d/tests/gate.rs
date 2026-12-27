//! The crate gate: the E2ERig-shaped flat rig (the estate
//! C2 fixture's shape) written, loaded, swept, and rendered
//! end to end; the companion evaluations (motion, expression,
//! physics); the spec round-trip; and the named refusals.
//! Specimens from other lanes (fathom's own fixture output,
//! the census corpus) are exercised by the brokered gate
//! script in the seat, not committed as fixtures.

use std::path::PathBuf;

use lumen_live2d::eval::{
    ParamState, PhysicsState, apply_expression, apply_motion, evaluate, step_physics,
};
use lumen_live2d::moc3::parse_moc3;
use lumen_live2d::render::render;
use lumen_live2d::spec::{Spec, spec_from_model};
use lumen_live2d::write::write_model_set;
use lumen_live2d::{load_model_set, load_model_set_named};
use lumen_render::AtlasImage;
use serde_json::{Value, json};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lumen-live2d-gate-{}-{name}", std::process::id()));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).expect("clear scratch");
    }
    std::fs::create_dir_all(&dir).expect("create scratch");
    dir
}

/// A quad's (uvs, indices, base positions) around a centre.
fn quad(cx: f32, cy: f32, half: f32) -> (Vec<f32>, Vec<i32>, Vec<f32>) {
    let uvs = vec![0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0];
    let indices = vec![0, 1, 2, 0, 2, 3];
    let positions = vec![
        cx - half,
        cy - half,
        cx + half,
        cy - half,
        cx + half,
        cy + half,
        cx - half,
        cy + half,
    ];
    (uvs, indices, positions)
}

/// The E2ERig-shaped spec: ArtMeshEye bound by ParamAngleX
/// (3 keys) × ParamEyeLOpen (2 keys) = 6 keyforms, each
/// angle step translating +0.25 in x and the closed-eye key
/// dimming opacity to 0.2; ArtMeshBody unbound.
fn e2e_spec() -> Value {
    let (body_uvs, body_indices, body_positions) = quad(0.0, 0.35, 0.8);
    let (eye_uvs, eye_indices, eye_base) = quad(0.0, -0.35, 0.3);
    let mut eye_keyforms = Vec::new();
    for angle in 0..3 {
        for eye in 0..2 {
            let shift = 0.25 * angle as f32;
            let positions: Vec<f32> = eye_base
                .iter()
                .enumerate()
                .map(|(index, value)| {
                    if index % 2 == 0 {
                        value + shift
                    } else {
                        *value
                    }
                })
                .collect();
            eye_keyforms.push(json!({
                "positions": positions,
                "opacity": if eye == 0 { 0.2 } else { 1.0 },
                "draw_order": 200.0,
            }));
        }
    }
    json!({
        "name": "E2ERig",
        "canvas": {"pixels_per_unit": 100.0, "width": 200.0, "height": 200.0},
        "textures": ["E2ERig.1024/texture_00.png"],
        "parts": [
            {"id": "PartBody", "parent": -1},
            {"id": "PartFace", "parent": 0}
        ],
        "parameters": [
            {"id": "ParamAngleX", "min": -30.0, "max": 30.0, "default": 0.0},
            {"id": "ParamEyeLOpen", "min": 0.0, "max": 1.0, "default": 1.0},
            {"id": "ParamMouthOpenY", "min": 0.0, "max": 1.0, "default": 0.0}
        ],
        "drawables": [
            {
                "id": "ArtMeshBody", "part": 0, "texture": 0, "flags": 0,
                "uvs": body_uvs, "indices": body_indices, "masks": [],
                "keyforms": [{"positions": body_positions, "opacity": 1.0, "draw_order": 100.0}]
            },
            {
                "id": "ArtMeshEye", "part": 1, "texture": 0, "flags": 0,
                "uvs": eye_uvs, "indices": eye_indices, "masks": [],
                "keyforms": eye_keyforms
            }
        ],
        "bindings": [
            {"parameter": 0, "drawable": 1, "keys": [-30.0, 0.0, 30.0]},
            {"parameter": 1, "drawable": 1, "keys": [0.0, 1.0]}
        ],
        "draw_order_groups": [
            {"min": 0, "max": 1000, "objects": [
                {"type": "drawable", "index": 0},
                {"type": "drawable", "index": 1}
            ]}
        ],
        "groups": {"eye_blink": ["ParamEyeLOpen"], "lip_sync": ["ParamMouthOpenY"]}
    })
}

/// The companion-carrying variant: a physics3 document, one
/// linear motion, one expression (the FixtureRig shape).
fn fixture_spec() -> Value {
    let mut spec = e2e_spec();
    spec["physics"] = json!({
        "Version": 3,
        "Meta": {"PhysicsSettingCount": 1, "TotalInputCount": 1, "TotalOutputCount": 1, "VertexCount": 2},
        "PhysicsSettings": [{
            "Id": "PhysicsSetting1",
            "Input": [{"Source": {"Target": "Parameter", "Id": "ParamAngleX"}, "Weight": 100, "Type": "X", "Reflect": false}],
            "Output": [{"Destination": {"Target": "Parameter", "Id": "ParamEyeLOpen"}, "VertexIndex": 1, "Scale": 1, "Weight": 100, "Type": "X", "Reflect": false}],
            "Vertices": [
                {"Position": {"X": 0, "Y": 0}, "Mobility": 1, "Delay": 1, "Acceleration": 1, "Radius": 0},
                {"Position": {"X": 0, "Y": -1}, "Mobility": 1, "Delay": 1, "Acceleration": 1, "Radius": 1}
            ],
            "Normalization": {
                "Position": {"Minimum": -30, "Default": 0, "Maximum": 30},
                "Angle": {"Minimum": -30, "Default": 0, "Maximum": 30}
            }
        }]
    });
    spec["motions"] = json!([{
        "group": "Idle", "name": "motion1", "file": "motion1.motion3.json",
        "document": {
            "Version": 3,
            "Meta": {"Duration": 1.0, "Fps": 60.0, "Loop": false, "CurveCount": 1},
            "Curves": [{"Target": "Parameter", "Id": "ParamAngleX", "Segments": [0, 0, 0, 1, 30]}]
        }
    }]);
    spec["expressions"] = json!([{
        "name": "smile", "file": "smile.exp3.json",
        "document": {
            "Type": "Live2D Expression",
            "Parameters": [{"Id": "ParamMouthOpenY", "Value": 0.7, "Blend": "Overwrite"}]
        }
    }]);
    spec
}

fn white_texture() -> AtlasImage {
    AtlasImage::from_rgba(64, 64, vec![255_u8; 64 * 64 * 4]).expect("texture builds")
}

/// The maximum vertex displacement between two poses of
/// one drawable.
fn max_displacement(a: &[f32], b: &[f32]) -> f32 {
    a.as_chunks::<2>()
        .0
        .iter()
        .zip(b.as_chunks::<2>().0.iter())
        .map(|(p, q)| {
            let dx = p[0] - q[0];
            let dy = p[1] - q[1];
            (dx * dx + dy * dy).sqrt()
        })
        .fold(0.0, f32::max)
}

#[test]
fn write_load_sweep_render_round_trip() {
    let dir = scratch("roundtrip");
    let out = dir.join("model");
    let spec = Spec::parse(&e2e_spec()).expect("spec parses");
    let report = write_model_set(&spec, &out).expect("write succeeds");
    assert_eq!(report.files.len(), 2, "{report:?}");

    let set = load_model_set(&out).expect("model loads");
    assert_eq!(set.moc.parts.len(), 2);
    assert_eq!(set.moc.parameters.len(), 3);
    assert_eq!(set.moc.drawables.len(), 2);
    assert_eq!(set.moc.bindings.len(), 2);
    assert!(
        set.moc.keys_recovered,
        "lumen's writer emits binding keys, so its reader recovers them"
    );

    // The sweep: ParamAngleX -30 -> +30 moves the eye by
    // exactly the authored 2 x 0.25; the body never moves.
    let pose_at = |angle: f32| {
        let mut state = ParamState::defaults(&set.moc);
        state
            .set(&set.moc, "ParamAngleX", angle)
            .expect("set angle");
        evaluate(&set.moc, &state)
    };
    let low = pose_at(-30.0);
    let high = pose_at(30.0);
    let eye_move = max_displacement(&low[1].positions, &high[1].positions);
    assert!((eye_move - 0.5).abs() < 1e-6, "eye moved {eye_move}");
    assert_eq!(max_displacement(&low[0].positions, &high[0].positions), 0.0);
    // Midpoint interpolation is exact on the authored grid.
    let mid = pose_at(0.0);
    assert!((mid[1].positions[0] - (low[1].positions[0] + 0.25)).abs() < 1e-6);
    // The closed-eye key dims opacity to the authored 0.2.
    let mut closed = ParamState::defaults(&set.moc);
    closed.set(&set.moc, "ParamEyeLOpen", 0.0).expect("set eye");
    let closed_pose = evaluate(&set.moc, &closed);
    assert!(
        (closed_pose[1].opacity - 0.2).abs() < 1e-6,
        "{}",
        closed_pose[1].opacity
    );

    // Render: non-blank and twin-run byte-identical.
    let textures = vec![white_texture()];
    let defaults = ParamState::defaults(&set.moc);
    let posed = evaluate(&set.moc, &defaults);
    let first = render(&set.moc, &posed, &textures, 200, 200, [0, 0, 0, 0]).expect("renders");
    assert!(
        first.non_background_pixels > 1_000,
        "{}",
        first.non_background_pixels
    );
    let second = render(&set.moc, &posed, &textures, 200, 200, [0, 0, 0, 0]).expect("renders");
    assert_eq!(first.frame.hash(), second.frame.hash());

    // Spec round-trip: extraction recovers the bindings'
    // keys exactly (the writer emitted them), and a
    // re-emitted model poses identically.
    let extracted = spec_from_model(&set).expect("extraction succeeds");
    assert_eq!(extracted.bindings.len(), 2);
    assert_eq!(extracted.bindings[0].keys, vec![-30.0, 0.0, 30.0]);
    assert_eq!(extracted.bindings[1].keys, vec![0.0, 1.0]);
    let out2 = dir.join("model2");
    write_model_set(&extracted, &out2).expect("re-write succeeds");
    let set2 = load_model_set(&out2).expect("re-load succeeds");
    let mut state = ParamState::defaults(&set.moc);
    state.set(&set.moc, "ParamAngleX", 12.5).expect("set");
    state.set(&set.moc, "ParamEyeLOpen", 0.25).expect("set");
    assert_eq!(evaluate(&set.moc, &state), evaluate(&set2.moc, &state));

    std::fs::remove_dir_all(&dir).expect("cleanup");
}

#[test]
fn companions_motion_expression_physics() {
    let dir = scratch("companions");
    let out = dir.join("model");
    let spec = Spec::parse(&fixture_spec()).expect("spec parses");
    let report = write_model_set(&spec, &out).expect("write succeeds");
    assert_eq!(report.files.len(), 5, "{report:?}"); // moc3, model3, physics, motion, expression

    let set = load_model_set_named(&out, "E2ERig.model3.json").expect("model loads");
    assert!(set.physics.is_some());
    assert_eq!(set.motions.len(), 1);
    assert_eq!(set.expressions.len(), 1);

    // Motion: the linear curve reads 15 at t=0.5 and its
    // end value 30 at t=1.
    let mut state = ParamState::defaults(&set.moc);
    apply_motion(&set.moc, &mut state, &set.motions[0].document, 0.5).expect("motion applies");
    assert_eq!(state.get(&set.moc, "ParamAngleX").expect("get"), 15.0);
    apply_motion(&set.moc, &mut state, &set.motions[0].document, 1.0).expect("motion applies");
    assert_eq!(state.get(&set.moc, "ParamAngleX").expect("get"), 30.0);

    // Expression: overwrite sets the mouth parameter.
    apply_expression(&set.moc, &mut state, &set.expressions[0].document)
        .expect("expression applies");
    assert_eq!(state.get(&set.moc, "ParamMouthOpenY").expect("get"), 0.7);

    // Physics: with ParamAngleX held at -30 the strand's
    // free particle swings measurably, the output parameter
    // (ParamEyeLOpen, default 1) is driven below 0.5, and a
    // twin run lands on identical particle positions.
    let (_, physics_doc) = set.physics.as_ref().expect("physics present");
    let run = || {
        let mut state = ParamState::defaults(&set.moc);
        state.set(&set.moc, "ParamAngleX", -30.0).expect("set");
        let mut physics = PhysicsState::new();
        for _ in 0..60 {
            step_physics(&set.moc, &mut state, physics_doc, 1.0 / 60.0, &mut physics)
                .expect("physics steps");
        }
        (state, physics)
    };
    let (state, physics) = run();
    let positions = physics.positions(0);
    assert_eq!(positions.len(), 2);
    let moved = max_displacement(&[positions[1][0], positions[1][1]], &[0.0, -1.0]);
    assert!(moved > 0.2, "particle moved {moved}");
    let eye = state.get(&set.moc, "ParamEyeLOpen").expect("get");
    assert!(eye < 0.5, "physics drove ParamEyeLOpen to {eye}");
    let (_, physics2) = run();
    assert_eq!(
        physics.positions(0),
        physics2.positions(0),
        "twin run identical"
    );

    std::fs::remove_dir_all(&dir).expect("cleanup");
}

#[test]
fn refusals_are_named() {
    // A spec naming deformers is refused, naming them.
    let mut deformed = e2e_spec();
    deformed["deformers"] = json!([{"id": "WarpRoot"}]);
    let error = Spec::parse(&deformed).expect_err("deformer spec refused");
    assert!(error.message().contains("deformer"), "{error}");

    // A keyform count that is not the bindings' product is
    // refused.
    let mut mismatched = e2e_spec();
    mismatched["drawables"][1]["keyforms"]
        .as_array_mut()
        .expect("keyforms array")
        .pop();
    let error = Spec::parse(&mismatched).expect_err("product mismatch refused");
    assert!(error.message().contains("keyform"), "{error}");

    // A second write into a non-empty directory is refused.
    let dir = scratch("refusals");
    let out = dir.join("model");
    let spec = Spec::parse(&e2e_spec()).expect("spec parses");
    write_model_set(&spec, &out).expect("first write succeeds");
    let error = write_model_set(&spec, &out).expect_err("non-empty dir refused");
    assert!(error.message().contains("empty"), "{error}");

    // Garbage is not a moc3.
    assert!(parse_moc3(b"not a moc3 at all").is_err());

    std::fs::remove_dir_all(&dir).expect("cleanup");
}
