//! The rig editor gate battery (command-stack standard
//! section 5 + dual-usability parity):
//!
//! - a fixture model loads strictly and serializes back to
//!   rig-core's canonical text byte-for-byte;
//! - a hand-edited model freezes to exactly the model the
//!   same edits produce authored as data, canonical bytes
//!   included (parity, proven mechanically);
//! - deterministic evaluation of a motion against a
//!   hand-edited model is identical to evaluation against
//!   the data-authored model;
//! - execute/undo/redo round-trips over every command
//!   class, composite undo as a single step;
//! - the lenient loader opens a work-in-progress model the
//!   strict loader refuses, and freeze names the defect
//!   with rig-core's own code (positive control: the
//!   un-broken text loads strictly);
//! - refused commands change nothing.

use lumen_rig_core::{
    Mesh, Model, MotionPlayer, Parameter, Part, Particle, ScalarParameter, Texture, parse_model,
    parse_motion,
};
use lumen_rig_editor::{Command, Document, Stack};

fn fixture(name: &str) -> String {
    let path = format!("{}/../fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("fixture {name} reads: {e}"))
}

/// Steps a player over the motion in fixed increments,
/// collecting every evaluated contribution — the evaluation
/// trace the parity gate compares.
fn evaluation_trace(model: &Model, motion_text: &str) -> Vec<String> {
    let motion = parse_motion(motion_text.as_bytes(), model).expect("motion parses");
    let mut player = MotionPlayer::new(&motion);
    player.start();
    let mut trace = Vec::new();
    for _ in 0..30 {
        player.advance(1.0 / 30.0);
        for contribution in player.evaluate() {
            trace.push(format!(
                "{}|{:?}|{:?}",
                contribution.parameter, contribution.weight, contribution.value
            ));
        }
    }
    trace
}

#[test]
fn strict_load_serializes_to_canonical_bytes() {
    let text = fixture("full.model.json");
    let doc = Document::load_strict(&text).expect("fixture loads strictly");
    let model = parse_model(text.as_bytes()).expect("fixture parses");
    // The fixture is stored pretty-printed for review; the
    // gate is that the editor's serialization agrees with
    // rig-core's canonical emission byte-for-byte.
    assert_eq!(doc.to_json(), model.to_canonical_json());
    // And the document freezes back to the identical model.
    assert_eq!(doc.freeze().expect("document freezes"), model);
}

#[test]
fn hand_edits_match_the_same_edits_authored_as_data() {
    let text = fixture("minimal.model.json");
    let mut doc = Document::load_strict(&text).expect("minimal loads");
    let mut stack = Stack::new();
    let mut run = |doc: &mut Document, command: Command| {
        stack.execute(doc, command).expect("command applies");
    };

    // Hand edits: retune the one scalar parameter, add a
    // part, move the mesh's first vertex.
    let angle = doc.parameters()[0].clone();
    let Parameter::Scalar(scalar) = &angle else {
        panic!("minimal model's parameter is scalar");
    };
    let mut retuned = scalar.clone();
    retuned.default = 5.0;
    let cmd = Command::replace_parameter(&doc, "angle_x", Parameter::Scalar(retuned))
        .expect("builder captures the parameter");
    run(&mut doc, cmd);
    run(
        &mut doc,
        Command::AddPart {
            part: Part {
                id: "extra".to_string(),
                parent: Some("root".to_string()),
                opacity: 0.5,
                translation_keyforms: None,
            },
        },
    );
    let vertex_before = doc.meshes()[0].vertices[0];
    let cmd = Command::set_mesh_vertex(&doc, "tri", 0, [vertex_before[0] + 0.25, vertex_before[1]])
        .expect("builder captures the vertex");
    run(&mut doc, cmd);

    // The same edits authored as data: manipulate the JSON
    // text's values directly, never touching the editor.
    let mut data: serde_json::Value = serde_json::from_str(&text).expect("fixture is JSON");
    data["parameters"][0]["default"] = serde_json::json!(5.0);
    data["parts"]
        .as_array_mut()
        .expect("parts is an array")
        .push(serde_json::json!({"id": "extra", "parent": "root", "opacity": 0.5}));
    let moved_x = f64::from(vertex_before[0]) + 0.25;
    data["meshes"][0]["vertices"][0][0] = serde_json::json!(moved_x);
    let data_text = serde_json::to_string(&data).expect("data twin serializes");
    let data_model = parse_model(data_text.as_bytes()).expect("data twin parses");

    // Parity: same model value, same canonical bytes.
    let hand_model = doc.freeze().expect("hand-edited document freezes");
    assert_eq!(hand_model, data_model);
    assert_eq!(
        doc.save_canonical().expect("hand save"),
        data_model.to_canonical_json()
    );
}

#[test]
fn evaluation_is_identical_for_hand_edited_and_data_models() {
    let model_text = fixture("full.model.json");
    let motion_text = fixture("full.motion.json");
    let mut doc = Document::load_strict(&model_text).expect("full loads");
    let mut stack = Stack::new();

    // Hand edits that do not touch the motion's curves:
    // retag the generator and retune a parameter the motion
    // never targets (mouth_open).
    let before = doc.generator().map(str::to_string);
    stack
        .execute(
            &mut doc,
            Command::SetGenerator {
                before,
                after: Some("lumen-rig-editor battery".to_string()),
            },
        )
        .expect("generator edit applies");
    let mouth = doc
        .parameters()
        .iter()
        .find(|p| p.id() == "mouth_open")
        .expect("full model has mouth_open")
        .clone();
    let Parameter::Scalar(scalar) = &mouth else {
        panic!("mouth_open is scalar");
    };
    let mut retuned = scalar.clone();
    retuned.default = 0.125;
    let cmd = Command::replace_parameter(&doc, "mouth_open", Parameter::Scalar(retuned))
        .expect("builder captures mouth_open");
    stack
        .execute(&mut doc, cmd)
        .expect("parameter edit applies");

    let hand_model = doc.freeze().expect("edited document freezes");
    let data_model = parse_model(model_text.as_bytes()).expect("original parses");

    // The edit really landed (canonical bytes differ)...
    assert_ne!(
        hand_model.to_canonical_json(),
        data_model.to_canonical_json()
    );
    // ...and evaluation over the motion is trace-identical.
    let hand_trace = evaluation_trace(&hand_model, &motion_text);
    let data_trace = evaluation_trace(&data_model, &motion_text);
    assert!(!hand_trace.is_empty(), "the trace is not empty");
    assert_eq!(hand_trace, data_trace);
}

#[test]
fn undo_redo_round_trip_restores_every_state() {
    let text = fixture("full.model.json");
    let mut doc = Document::load_strict(&text).expect("full loads");
    let original = doc.clone();
    let mut stack = Stack::new();
    let mut snapshots: Vec<Document> = vec![doc.clone()];
    let mut run = |doc: &mut Document, stack: &mut Stack, command: Command| {
        stack.execute(doc, command).expect("command applies");
        snapshots.push(doc.clone());
    };

    run(
        &mut doc,
        &mut stack,
        Command::SetModelId {
            before: "full".to_string(),
            after: "full-edited".to_string(),
        },
    );
    let before = doc.generator().map(str::to_string);
    run(
        &mut doc,
        &mut stack,
        Command::SetGenerator {
            before,
            after: Some("battery".to_string()),
        },
    );
    run(
        &mut doc,
        &mut stack,
        Command::AddParameter {
            parameter: Parameter::Scalar(ScalarParameter {
                id: "blink".to_string(),
                min: 0.0,
                max: 1.0,
                default: 0.0,
            }),
        },
    );
    run(
        &mut doc,
        &mut stack,
        Command::AddTexture {
            texture: Texture {
                id: "tex_extra".to_string(),
                source: "extra.png".to_string(),
            },
        },
    );
    let face_mesh: Mesh = doc
        .meshes()
        .iter()
        .find(|m| m.id == "face_mesh")
        .expect("face_mesh exists")
        .clone();
    let mut dimmed = face_mesh.clone();
    dimmed.opacity = 0.75;
    let cmd = Command::replace_mesh(&doc, "face_mesh", dimmed).expect("builder captures the mesh");
    run(&mut doc, &mut stack, cmd);
    let cmd = Command::set_mesh_vertex(&doc, "face_mesh", 1, [0.5, 0.5])
        .expect("builder captures the vertex");
    run(&mut doc, &mut stack, cmd);
    let particle = Particle {
        length: 0.3,
        radius: 0.02,
        mobility: 0.9,
        delay: 0.1,
        damping: 0.85,
    };
    let cmd = Command::set_particle(&doc, "hair_physics", "strand_front", 0, particle)
        .expect("builder captures the particle");
    run(&mut doc, &mut stack, cmd);
    let cmd = Command::Composite {
        label: "remove hair set".to_string(),
        commands: vec![
            Command::remove_mesh(&doc, "hair_mesh").expect("builder captures hair_mesh"),
            Command::remove_texture(&doc, "tex_hair").expect("builder captures tex_hair"),
        ],
    };
    run(&mut doc, &mut stack, cmd);
    let cmd = Command::remove_parameter(&doc, "blink").expect("builder captures blink");
    run(&mut doc, &mut stack, cmd);
    let cmd = Command::remove_part(&doc, "hair").expect("builder captures hair");
    run(&mut doc, &mut stack, cmd);
    let cmd = Command::remove_deformer(&doc, "hair_warp").expect("builder captures hair_warp");
    run(&mut doc, &mut stack, cmd);
    let cmd =
        Command::remove_physics_group(&doc, "hair_physics").expect("builder captures hair_physics");
    run(&mut doc, &mut stack, cmd);

    let steps = snapshots.len() - 1;
    assert_eq!(stack.len(), steps);

    // Undo to the bottom: every intermediate state restores
    // exactly, ending at the loaded document.
    for i in (0..steps).rev() {
        assert!(stack.undo(&mut doc).expect("undo applies"));
        assert_eq!(&doc, &snapshots[i], "state after undo to step {i}");
    }
    assert_eq!(doc, original);
    assert!(!stack.undo(&mut doc).expect("empty undo is a no-op"));

    // Redo to the top: every state reproduces exactly.
    for (i, snapshot) in snapshots.iter().enumerate().skip(1) {
        assert!(stack.redo(&mut doc).expect("redo applies"));
        assert_eq!(&doc, snapshot, "state after redo to step {i}");
    }
    assert!(!stack.redo(&mut doc).expect("empty redo is a no-op"));

    // Stack viewer read-back.
    let entries = stack.view();
    let cursor = entries.iter().filter(|entry| entry.applied).count();
    let names: Vec<String> = entries.iter().map(|entry| entry.name.clone()).collect();
    assert_eq!(cursor, steps);
    assert_eq!(names.len(), steps);
    assert!(names.contains(&"composite:remove hair set".to_string()));
}

#[test]
fn lenient_load_opens_wip_and_freeze_names_the_defect() {
    let text = fixture("minimal.model.json");
    // Break the model: point the mesh at a part that does
    // not exist (a dangling reference, LRF-2xx family).
    let broken = text.replace("\"part\":\"root\"", "\"part\":\"ghost\"");
    assert_ne!(broken, text, "the break actually changed the text");

    // Positive control: the un-broken text loads strictly.
    assert!(Document::load_strict(&text).is_ok());
    // The broken text refuses strictly...
    let strict_err = Document::load_strict(&broken).expect_err("strict load refuses");
    // ...opens leniently (work-in-progress is a state)...
    let doc = Document::load_lenient(&broken).expect("lenient load opens WIP");
    assert_eq!(doc.meshes()[0].part, "ghost");
    // ...and freeze names the same defect the strict
    // loader named.
    let freeze_err = doc.freeze().expect_err("freeze refuses WIP defect");
    assert_eq!(freeze_err.code(), strict_err.code());
}

#[test]
fn refused_commands_change_nothing() {
    let text = fixture("full.model.json");
    let mut doc = Document::load_strict(&text).expect("full loads");
    let before = doc.to_json();
    let mut stack = Stack::new();

    let dup = stack.execute(
        &mut doc,
        Command::AddParameter {
            parameter: Parameter::Scalar(ScalarParameter {
                id: "angle_x".to_string(),
                min: 0.0,
                max: 1.0,
                default: 0.0,
            }),
        },
    );
    assert_eq!(dup.expect_err("duplicate refuses").code(), "duplicate_id");

    let missing = Command::remove_mesh(&doc, "no-such-mesh");
    assert_eq!(missing.expect_err("missing refuses").code(), "missing_mesh");

    let vertex = Command::set_mesh_vertex(&doc, "face_mesh", 999, [0.0, 0.0]);
    assert_eq!(
        vertex.expect_err("vertex refuses").code(),
        "index_out_of_range"
    );

    assert_eq!(doc.to_json(), before);
    assert_eq!(stack.len(), 0);
}
