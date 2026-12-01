//! The editor gate battery (command-stack standard §5):
//! execute/undo/redo round-trips on every command class,
//! composite-group undo as a single step, the stack viewer
//! read-back, command serialisation, and the validator
//! refusals — a command whose result would fail the
//! multiplane validator is refused with the document and
//! the stack left exactly as they were.

use lumen_engine::multiplane::{CameraKey, LayerKey, parse_scene};
use lumen_staging_editor::{Command, Editor};
use serde_json::{Value, json};

/// The battery scene as a working document. Two pegbars,
/// a two-key camera, two layers. One camera key and one
/// layer key omit `interp` on purpose: the editor must
/// preserve the fragment as authored, not normalise it.
fn scene_doc() -> Value {
    json!({
        "format": "lumen-multiplane/1",
        "name": "battery-stage",
        "rate": {"num": 24, "den": 1},
        "range": {"start": 0, "end": 48},
        "pegbars": [
            {
                "name": "main",
                "origin": [0.0, 0.0],
                "anchors": [
                    {"name": "centre", "point": [0.0, 0.0]},
                    {"name": "top", "point": [0.0, 100.0]}
                ]
            },
            {"name": "alt", "origin": [10.0, 0.0], "anchors": []}
        ],
        "camera": {
            "field_width_mm": 960.0,
            "field_height_mm": 540.0,
            "dpi": 25.4,
            "keys": [
                {"frame": 0, "centre": [0.0, 0.0], "zoom": 1.0, "rotation_deg": 0.0},
                {"frame": 48, "centre": [96.0, 0.0], "zoom": 1.0,
                 "rotation_deg": 0.0, "interp": "step"}
            ]
        },
        "layers": [
            {
                "name": "back",
                "asset": "plates/back.png",
                "pegbar": "main",
                "peg_offset": [0.0, 0.0],
                "parallax": 0.5,
                "keys": [{
                    "frame": 0, "position": [0.0, 0.0], "rotation_deg": 0.0,
                    "scale": [1.0, 1.0], "shear": [0.0, 0.0]
                }]
            },
            {
                "name": "front",
                "asset": "plates/front.png",
                "pegbar": "main",
                "peg_offset": [5.0, 0.0],
                "parallax": 1.5,
                "keys": [
                    {"frame": 0, "position": [0.0, 0.0], "rotation_deg": 0.0,
                     "scale": [1.0, 1.0], "shear": [0.0, 0.0], "interp": "linear"},
                    {"frame": 48, "position": [20.0, 0.0], "rotation_deg": 0.0,
                     "scale": [1.0, 1.0], "shear": [0.0, 0.0], "interp": "step"}
                ]
            }
        ]
    })
}

fn working_bytes() -> Vec<u8> {
    lumen_engine::multiplane::canonical_bytes(&scene_doc()).into_bytes()
}

fn frozen_bytes() -> Vec<u8> {
    let frozen = lumen_engine::multiplane::freeze_scene(&scene_doc()).expect("the fixture freezes");
    lumen_engine::canonical::to_canonical_json(&frozen).into_bytes()
}

fn open() -> Editor {
    Editor::open(&working_bytes()).expect("the battery scene opens")
}

/// Runs one edit and proves the full round trip: the edit
/// lands, undo restores the exact prior canonical bytes,
/// redo restores the exact edited bytes.
fn round_trip(editor: &mut Editor, edit: impl FnOnce(&mut Editor)) {
    let before = editor.stage().to_bytes();
    edit(editor);
    let after = editor.stage().to_bytes();
    assert_ne!(before, after, "the edit changed the document");
    assert!(editor.undo().expect("undoes"), "there was a command");
    assert_eq!(editor.stage().to_bytes(), before, "undo restores exactly");
    assert!(editor.redo().expect("redoes"), "the command is redoable");
    assert_eq!(editor.stage().to_bytes(), after, "redo restores exactly");
}

fn camera_key(frame: i64, centre: [f64; 2]) -> CameraKey {
    CameraKey {
        frame,
        centre,
        zoom: 1.0,
        rotation_deg: 0.0,
        interp: "linear".to_string(),
    }
}

fn layer_key(frame: i64, position: [f64; 2]) -> LayerKey {
    LayerKey {
        frame,
        position,
        rotation_deg: 0.0,
        scale: [1.0, 1.0],
        shear: [0.0, 0.0],
        interp: "step".to_string(),
    }
}

#[test]
fn scene_commands_round_trip() {
    let mut editor = open();
    round_trip(&mut editor, |editor| {
        editor.set_name("renamed-stage").expect("renames");
    });
    round_trip(&mut editor, |editor| {
        editor.set_rate(12, 1).expect("sets the rate");
    });
    round_trip(&mut editor, |editor| {
        editor.set_range(0, 60).expect("sets the range");
    });
}

#[test]
fn pegbar_commands_round_trip() {
    let mut editor = open();
    round_trip(&mut editor, |editor| {
        editor
            .add_pegbar("spare", [1.0, 2.0], &[("hub", [3.0, 4.0])])
            .expect("adds a pegbar");
    });
    round_trip(&mut editor, |editor| {
        editor.remove_pegbar("spare").expect("removes it again");
    });
    round_trip(&mut editor, |editor| {
        editor
            .set_pegbar_origin("main", [7.0, 8.0])
            .expect("moves the origin");
    });
    round_trip(&mut editor, |editor| {
        editor
            .add_anchor("main", "low", [0.0, -50.0])
            .expect("adds");
    });
    round_trip(&mut editor, |editor| {
        editor.remove_anchor("main", "low").expect("removes");
    });
    round_trip(&mut editor, |editor| {
        editor
            .rename_anchor("main", "top", "peak")
            .expect("renames an anchor");
    });
    round_trip(&mut editor, |editor| {
        editor
            .set_anchor_point("main", "peak", [0.0, 120.0])
            .expect("moves an anchor");
    });
}

#[test]
fn rename_pegbar_moves_layer_references_with_it() {
    let mut editor = open();
    editor
        .rename_pegbar("main", "principal")
        .expect("renames the pegbar");
    let scene = editor.stage().scene();
    assert_eq!(scene.pegbars[0].name, "principal");
    assert!(
        scene.layers.iter().all(|layer| layer.pegbar != "main"),
        "no layer still references the old name"
    );
    assert_eq!(
        scene
            .layers
            .iter()
            .filter(|layer| layer.pegbar == "principal")
            .count(),
        2,
        "both layers followed the rename"
    );
    editor.undo().expect("undoes");
    assert_eq!(editor.stage().scene().pegbars[0].name, "main");
    assert!(
        editor
            .stage()
            .scene()
            .layers
            .iter()
            .all(|layer| layer.pegbar == "main" || layer.pegbar == "alt"),
        "undo restored every reference"
    );
}

#[test]
fn camera_commands_round_trip() {
    let mut editor = open();
    round_trip(&mut editor, |editor| {
        editor
            .set_camera_field(480.0, 270.0)
            .expect("sets the field");
    });
    round_trip(&mut editor, |editor| {
        editor.set_camera_dpi(50.8).expect("sets the dpi");
    });
    round_trip(&mut editor, |editor| {
        editor
            .add_camera_key(camera_key(24, [48.0, 0.0]))
            .expect("adds a key");
    });
    round_trip(&mut editor, |editor| {
        editor.remove_camera_key(24).expect("removes the key");
    });
    round_trip(&mut editor, |editor| {
        editor
            .set_camera_key(48, camera_key(48, [120.0, 10.0]))
            .expect("replaces a key");
    });
}

#[test]
fn layer_commands_round_trip() {
    let mut editor = open();
    round_trip(&mut editor, |editor| {
        editor
            .add_layer(
                "mid",
                "plates/mid.png",
                "alt",
                [1.0, 1.0],
                1.0,
                &[layer_key(0, [0.0, 0.0])],
            )
            .expect("adds a layer");
    });
    round_trip(&mut editor, |editor| {
        editor.remove_layer("mid").expect("removes it again");
    });
    round_trip(&mut editor, |editor| {
        editor.rename_layer("front", "hero").expect("renames");
    });
    round_trip(&mut editor, |editor| {
        editor
            .set_layer_asset("hero", "plates/hero-v2.png")
            .expect("sets the asset");
    });
    round_trip(&mut editor, |editor| {
        editor
            .set_layer_pegbar("hero", "alt")
            .expect("re-registers");
    });
    round_trip(&mut editor, |editor| {
        editor
            .set_layer_peg_offset("hero", [9.0, 9.0])
            .expect("sets the offset");
    });
    round_trip(&mut editor, |editor| {
        editor
            .set_layer_parallax("hero", 2.0)
            .expect("sets parallax");
    });
    round_trip(&mut editor, |editor| {
        editor.move_layer("hero", 0).expect("moves to the back");
    });
}

#[test]
fn layer_key_commands_round_trip() {
    let mut editor = open();
    round_trip(&mut editor, |editor| {
        editor
            .add_layer_key("back", layer_key(48, [30.0, 0.0]))
            .expect("adds a key");
    });
    round_trip(&mut editor, |editor| {
        editor.remove_layer_key("back", 48).expect("removes it");
    });
    round_trip(&mut editor, |editor| {
        editor
            .set_layer_key("front", 48, layer_key(48, [25.0, 5.0]))
            .expect("replaces a key");
    });
}

#[test]
fn composite_is_one_entry_and_one_undo_step() {
    let mut editor = open();
    let before = editor.stage().to_bytes();
    editor
        .execute_group(
            "front-to-alt",
            vec![
                Command::SetLayerPegbar {
                    layer: "front".to_string(),
                    before: "main".to_string(),
                    after: "alt".to_string(),
                },
                Command::SetLayerParallax {
                    layer: "front".to_string(),
                    before: 1.5,
                    after: 1.25,
                },
            ],
        )
        .expect("the group executes");
    let view = editor.stack_view();
    assert_eq!(view.len(), 1, "the group is a single stack entry");
    assert_eq!(view[0].name, "front-to-alt");
    assert!(editor.undo().expect("undoes"));
    assert_eq!(
        editor.stage().to_bytes(),
        before,
        "one undo step restored both edits"
    );
}

#[test]
fn stack_view_reports_names_and_the_applied_boundary() {
    let mut editor = open();
    editor.set_name("viewed").expect("renames");
    editor.set_camera_dpi(50.8).expect("sets dpi");
    editor.undo().expect("undoes the dpi edit");
    let view = editor.stack_view();
    assert_eq!(view.len(), 2);
    assert_eq!(view[0].name, "set-name");
    assert!(view[0].applied);
    assert_eq!(view[1].name, "set-camera-dpi");
    assert!(!view[1].applied, "the undone entry reads as redoable");
    assert!(editor.can_redo());
}

#[test]
fn commands_serialise_and_replay_identically() {
    let mut first = open();
    first
        .execute_group(
            "restyle",
            vec![
                Command::SetLayerParallax {
                    layer: "back".to_string(),
                    before: 0.5,
                    after: 0.75,
                },
                Command::SetName {
                    before: "battery-stage".to_string(),
                    after: "restyled".to_string(),
                },
            ],
        )
        .expect("executes");

    // The stack's vocabulary is data: serialise a command
    // and replay the decoded copy on a fresh editor.
    let command = Command::Composite {
        label: "restyle".to_string(),
        commands: vec![
            Command::SetLayerParallax {
                layer: "back".to_string(),
                before: 0.5,
                after: 0.75,
            },
            Command::SetName {
                before: "battery-stage".to_string(),
                after: "restyled".to_string(),
            },
        ],
    };
    let encoded = serde_json::to_string(&command).expect("serialises");
    let decoded: Command = serde_json::from_str(&encoded).expect("deserialises");
    assert_eq!(decoded, command, "the round trip is exact");

    let mut second = open();
    second
        .execute(decoded)
        .expect("the decoded command executes");
    assert_eq!(
        second.stage().to_bytes(),
        first.stage().to_bytes(),
        "scripted and built edits are indistinguishable"
    );
}

#[test]
fn validator_refusals_leave_document_and_stack_untouched() {
    let mut editor = open();
    let before = editor.stage().to_bytes();

    // Parallax outside the format's 0..=8 band.
    let error = editor
        .set_layer_parallax("back", 99.0)
        .expect_err("out-of-band parallax refuses");
    assert!(
        error.message().contains("LMN-MP-PARALLAX"),
        "got: {}",
        error.message()
    );

    // Removing a pegbar two layers still register to.
    let error = editor
        .remove_pegbar("main")
        .expect_err("an in-use pegbar refuses");
    assert!(
        error.message().contains("LMN-MP-PEGBAR-UNKNOWN"),
        "got: {}",
        error.message()
    );

    // A second camera key at an occupied frame.
    let error = editor
        .add_camera_key(camera_key(0, [1.0, 1.0]))
        .expect_err("a duplicate key frame refuses");
    assert!(
        error.message().contains("LMN-MP-KEY-ORDER"),
        "got: {}",
        error.message()
    );

    assert_eq!(editor.stage().to_bytes(), before, "nothing moved");
    assert!(editor.stack_view().is_empty(), "nothing was pushed");
    assert!(!editor.can_undo());
}

#[test]
fn editing_a_frozen_document_thaws_it() {
    let mut editor = Editor::open(&frozen_bytes()).expect("a frozen scene opens");
    assert!(editor.stage().is_frozen());
    editor.set_name("thawed").expect("edits");
    assert!(!editor.stage().is_frozen(), "the edit dropped the freeze");
}

#[test]
fn freeze_bytes_carry_a_verifying_freeze_block() {
    let mut editor = open();
    editor.set_layer_parallax("back", 0.6).expect("edits");
    let frozen = editor.stage().freeze_bytes().expect("freezes");
    let scene = parse_scene(frozen.as_bytes()).expect("the frozen bytes parse");
    assert_eq!(scene.freeze_sha256, Some(scene.computed_sha256.clone()));
    assert_eq!(scene.layers[0].parallax, 0.6);
}

#[test]
fn unedited_save_is_the_inputs_canonical_bytes() {
    // Working input: the save is byte-identical, including
    // the fragments whose `interp` the document omitted.
    let editor = open();
    assert_eq!(
        editor.stage().to_bytes(),
        lumen_engine::multiplane::canonical_bytes(&scene_doc()),
        "no edit, no loss, no normalisation"
    );
    // Frozen input: the working save drops only the freeze
    // block, exactly as canonical_bytes defines.
    let editor = Editor::open(&frozen_bytes()).expect("a frozen scene opens");
    assert_eq!(
        editor.stage().to_bytes(),
        lumen_engine::multiplane::canonical_bytes(&scene_doc())
    );
    // The typed models agree across the round trip.
    let original = parse_scene(&working_bytes()).expect("parses");
    let saved = parse_scene(editor.stage().to_bytes().as_bytes()).expect("parses");
    assert_eq!(saved, original, "the typed model round-trips whole");
}
