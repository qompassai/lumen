//! The editor gate battery (command-stack standard §5):
//! execute/undo/redo round-trips on every command class,
//! composite-group undo as a single step, the stack viewer
//! read-back, and the census refusal — a command that would
//! break the exposure tiling is refused with the document
//! left exactly as it was.

use lumen_exposure::{ExposureCell, ExposureTrack};
use lumen_exposure_editor::{Command, Editor};
use serde_json::{Value, json};

const RIG_HASH: &str = "28bcc7fe9d1a0821b2da1b988f62a6cc675857db5c819bc5bd9f1ddbbf4ec2a7";

fn clip_bytes() -> Vec<u8> {
    let doc = json!({
        "format": "torogao-motion-clip/2",
        "name": "sheet-test",
        "rig": RIG_HASH,
        "rate": {"num": 60, "den": 1},
        "range": {"start": 0, "end": 24},
        "loop": null,
        "channels": [{
            "target": {"kind": "joint", "name": "root", "property": "translation"},
            "keys": [
                {"frame": 0, "value": [0.0, 0.0, 0.0], "interp": "step"},
                {"frame": 24, "value": [0.0, 0.0, 0.0], "interp": "step"}
            ]
        }],
        "exposure": [{
            "column": "body",
            "cells": [
                {"asset": "cel-a", "start": 0, "end": 9},
                {"asset": "cel-b", "start": 10, "end": 24}
            ]
        }],
        "op_log": [{"seq": 0, "actor": "agent", "session": "test", "op": "author"}]
    });
    let frozen = lumen_engine::clip::freeze_document(&doc, "test 0", "tier2-1e-6")
        .expect("the fixture freezes");
    lumen_engine::canonical::to_canonical_json(&frozen).into_bytes()
}

fn tracks(editor: &Editor) -> &[ExposureTrack] {
    editor.sheet().tracks()
}

#[test]
fn assign_cell_round_trips_through_undo_and_redo() {
    let mut editor = Editor::open(&clip_bytes()).expect("opens");
    let original = tracks(&editor).to_vec();
    editor.assign_cell("body", 0, "cel-a2").expect("assigns");
    assert_eq!(tracks(&editor)[0].cells[0].asset, "cel-a2");
    assert!(!editor.sheet().is_frozen(), "an edit thaws the sheet");
    editor.undo().expect("undoes");
    assert_eq!(
        tracks(&editor),
        original.as_slice(),
        "undo restores exactly"
    );
    editor.redo().expect("redoes");
    assert_eq!(tracks(&editor)[0].cells[0].asset, "cel-a2");
}

#[test]
fn extend_hold_moves_the_boundary_and_round_trips() {
    let mut editor = Editor::open(&clip_bytes()).expect("opens");
    let original = tracks(&editor).to_vec();
    editor.extend_hold("body", 0, 12).expect("extends");
    assert_eq!(tracks(&editor)[0].cells[0].end, 12);
    assert_eq!(tracks(&editor)[0].cells[1].start, 13);
    editor.undo().expect("undoes");
    assert_eq!(tracks(&editor), original.as_slice());
    editor.redo().expect("redoes");
    assert_eq!(tracks(&editor)[0].cells[0].end, 12);
}

#[test]
fn set_mark_round_trips() {
    let mut editor = Editor::open(&clip_bytes()).expect("opens");
    editor
        .set_mark("body", 1, Some("hold".to_string()))
        .expect("marks");
    assert_eq!(tracks(&editor)[0].cells[1].mark.as_deref(), Some("hold"));
    editor.undo().expect("undoes");
    assert_eq!(tracks(&editor)[0].cells[1].mark, None);
    editor.redo().expect("redoes");
    assert_eq!(tracks(&editor)[0].cells[1].mark.as_deref(), Some("hold"));
}

#[test]
fn composite_undoes_as_a_single_step() {
    let mut editor = Editor::open(&clip_bytes()).expect("opens");
    let original = tracks(&editor).to_vec();
    let cell = |asset: &str, start: i64, end: i64| ExposureCell {
        asset: asset.to_string(),
        start,
        end,
        mark: None,
    };
    editor
        .execute(Command::Composite {
            label: "swap-both-cells".to_string(),
            commands: vec![
                Command::AssignCell {
                    column: "body".to_string(),
                    index: 0,
                    before: cell("cel-a", 0, 9),
                    after: cell("cel-b", 0, 9),
                },
                Command::AssignCell {
                    column: "body".to_string(),
                    index: 1,
                    before: cell("cel-b", 10, 24),
                    after: cell("cel-a", 10, 24),
                },
            ],
        })
        .expect("composite executes");
    assert_eq!(editor.stack().len(), 1, "one stack entry for the group");
    assert_eq!(tracks(&editor)[0].cells[0].asset, "cel-b");
    assert_eq!(tracks(&editor)[0].cells[1].asset, "cel-a");
    editor.undo().expect("one undo");
    assert_eq!(
        tracks(&editor),
        original.as_slice(),
        "the whole group reverts in one step"
    );
}

#[test]
fn a_census_breaking_command_is_refused_and_changes_nothing() {
    let mut editor = Editor::open(&clip_bytes()).expect("opens");
    let original = tracks(&editor).to_vec();
    // Extending cell 0's hold past cell 1's end would leave
    // the tiling broken (cell 1 inverted): the census refuses.
    let refused = editor.extend_hold("body", 0, 24);
    assert!(refused.is_err(), "the census refuses the edit");
    assert_eq!(
        tracks(&editor),
        original.as_slice(),
        "the document is untouched"
    );
    assert!(editor.stack().is_empty(), "nothing reaches the stack");
}

#[test]
fn stack_view_names_entries_and_the_cursor() {
    let mut editor = Editor::open(&clip_bytes()).expect("opens");
    editor.assign_cell("body", 0, "cel-a2").expect("assigns");
    editor.extend_hold("body", 0, 11).expect("extends");
    editor.undo().expect("undoes");
    let view = editor.stack().view();
    assert_eq!(
        view,
        vec![
            ("assign-cell".to_string(), true),
            ("extend-hold".to_string(), false)
        ]
    );
}

#[test]
fn edited_sheet_freezes_and_validates_with_the_new_tracks() {
    let mut editor = Editor::open(&clip_bytes()).expect("opens");
    editor.assign_cell("body", 1, "cel-b2").expect("assigns");
    editor.extend_hold("body", 0, 14).expect("extends");
    let frozen = editor
        .sheet()
        .freeze_bytes("editor-test 0", "tier2-1e-6")
        .expect("the edited sheet freezes");
    let clip = lumen_engine::clip::parse_clip(frozen.as_bytes()).expect("the frozen sheet parses");
    assert_eq!(clip.exposure.len(), 1);
    assert_eq!(clip.exposure[0].cells[1].asset, "cel-b2");
    assert_eq!(clip.exposure[0].cells[0].end, 14);
    // And the working bytes carry the same tracks as data.
    let working: Value =
        serde_json::from_str(&editor.sheet().to_bytes()).expect("working bytes parse");
    assert_eq!(working["exposure"][0]["cells"][1]["asset"], "cel-b2");
}

#[test]
fn commands_are_data_and_serialise() {
    // The stack's serialisable-in-principle guarantee: a
    // command is plain data and round-trips through JSON.
    let command = Command::SetMark {
        column: "body".to_string(),
        index: 0,
        before: None,
        after: Some("hold".to_string()),
    };
    let text = serde_json::to_string(&command).expect("serialises");
    let back: Command = serde_json::from_str(&text).expect("deserialises");
    assert_eq!(back, command);
}
