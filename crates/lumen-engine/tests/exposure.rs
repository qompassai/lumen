//! Exposure-track gates (OpenToonz adaptation Item 1): the
//! freeze census and its planted controls, twin-run freeze
//! identity, per-frame resolution (including loop wrap), and
//! the named trial — an existing held-composition scene
//! restaged through the exposure track, frame-diffed against
//! the current route.
//!
//! The "current route" for held sprite compositions in this
//! core is a step-interpolated parameter channel driving a
//! sprite binding's cell selection. The trial authors the
//! same holds both ways — step keys on the cell parameter vs
//! exposure cells naming the same cels — and diffs the
//! selection at every frame of the range.

use lumen_engine::clip::{freeze_document, parse_clip, validate_clip};
use lumen_engine::eval::Evaluator;
use lumen_engine::rig::Rig;
use serde_json::{Value, json};

const RIG_HASH: &str = "28bcc7fe9d1a0821b2da1b988f62a6cc675857db5c819bc5bd9f1ddbbf4ec2a7";

fn rig() -> Rig {
    let doc = json!({
        "format": "lumen-rig/1",
        "name": "mannequin",
        "nodes": [
            {"id": "root", "parent": null, "translation": [0.0, 0.0, 0.0]},
            {"id": "spine", "parent": "root", "translation": [0.0, 1.0, 0.0]},
            {"id": "head", "parent": "spine", "translation": [0.0, 1.0, 0.0]}
        ],
        "parameters": [
            {"id": "bob", "default": [0.0, 0.0]},
            {"id": "slide", "default": [4.0, 4.0],
             "bind": {"field": "translation_xy", "node": "spine"}}
        ],
        "morphs": [{"id": "smile", "node": "head"}],
        "sprites": [{"node": "head", "atlas": "sprites/mannequin.png",
                     "cell_parameter": "bob", "cells": 24}]
    });
    Rig::from_value(&doc).unwrap_or_else(|e| panic!("rig parses: {e}"))
}

fn base_doc(channels: Value, extra: Value) -> Value {
    let mut doc = json!({
        "format": "torogao-motion-clip/2",
        "name": "exposure-test",
        "rig": RIG_HASH,
        "rate": {"num": 60, "den": 1},
        "range": {"start": 0, "end": 120},
        "loop": null,
        "channels": channels,
        "op_log": [{"seq": 0, "actor": "agent", "session": "test", "op": "author"}]
    });
    if let Value::Object(map) = extra {
        for (k, v) in map {
            doc.as_object_mut().expect("object").insert(k, v);
        }
    }
    doc
}

fn filler_channel() -> Value {
    json!({
        "target": {"kind": "joint", "name": "root", "property": "translation"},
        "keys": [
            {"frame": 0, "value": [0.0, 0.0, 0.0], "interp": "step"},
            {"frame": 120, "value": [0.0, 0.0, 0.0], "interp": "step"}
        ]
    })
}

fn freeze(doc: &Value) -> Vec<u8> {
    let frozen = freeze_document(doc, "test 0", "tier2-1e-6").expect("document freezes");
    lumen_engine::canonical::to_canonical_json(&frozen).into_bytes()
}

/// The current route: the sprite's cell parameter held by
/// step keys — cel 1 from frame 0, cel 5 from frame 40,
/// cel 9 from frame 80.
fn current_route_clip() -> Vec<u8> {
    let doc = base_doc(
        json!([
            filler_channel(),
            {
                "target": {"kind": "parameter", "name": "bob", "property": "value"},
                "keys": [
                    {"frame": 0, "value": 1.0, "interp": "step"},
                    {"frame": 40, "value": 5.0, "interp": "step"},
                    {"frame": 80, "value": 9.0, "interp": "step"}
                ]
            }
        ]),
        Value::Null,
    );
    freeze(&doc)
}

/// The exposure route: the same holds as exposure cells on
/// the "head-cel" column, each cell naming the cel it exposes.
fn exposure_route_clip() -> Vec<u8> {
    let doc = base_doc(
        json!([filler_channel()]),
        json!({
            "exposure": [{
                "column": "head-cel",
                "cells": [
                    {"asset": "cel-01", "start": 0, "end": 39},
                    {"asset": "cel-05", "start": 40, "end": 79},
                    {"asset": "cel-09", "start": 80, "end": 120}
                ]
            }]
        }),
    );
    freeze(&doc)
}

#[test]
fn trial_restaged_held_composition_frame_diffs_clean() {
    let mut current = Evaluator::new(rig());
    current
        .load_clip(&current_route_clip())
        .expect("current route loads");
    let mut restaged = Evaluator::new(rig());
    restaged
        .load_clip(&exposure_route_clip())
        .expect("exposure route loads");

    // The frame-diff: at every frame, the cel the current
    // route selects (via the step-held parameter) against the
    // asset the exposure track exposes (cel-NN names cel NN).
    let mut diffs: Vec<String> = Vec::new();
    for frame in 0..=120 {
        let held_cell = current.evaluate(frame).sprites[0].cell;
        let pose = restaged.evaluate(frame);
        assert_eq!(pose.exposure.len(), 1, "frame {frame}: one column resolves");
        assert_eq!(pose.exposure[0].column, "head-cel");
        let exposed: u32 = pose.exposure[0]
            .asset
            .strip_prefix("cel-")
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| panic!("frame {frame}: asset names a cel"));
        if exposed != held_cell {
            diffs.push(format!(
                "frame {frame}: current route cel {held_cell}, exposure route cel {exposed}"
            ));
        }
    }
    assert!(
        diffs.is_empty(),
        "the restaged scene differs from the current route:\n{}",
        diffs.join("\n")
    );
}

#[test]
fn planted_gap_is_refused_at_freeze_and_parse() {
    // Cell 2 opens at 41, leaving frame 40 uncovered.
    let doc = base_doc(
        json!([filler_channel()]),
        json!({
            "exposure": [{
                "column": "head-cel",
                "cells": [
                    {"asset": "cel-01", "start": 0, "end": 39},
                    {"asset": "cel-05", "start": 41, "end": 120}
                ]
            }]
        }),
    );
    let frozen = freeze_document(&doc, "test 0", "tier2-1e-6");
    assert_eq!(
        frozen.expect_err("the gap refuses the freeze").code(),
        "TG-CLIP-EXPOSURE-GAP"
    );
    let bytes = lumen_engine::canonical::to_canonical_json(&doc);
    let parsed = parse_clip(bytes.as_bytes());
    assert_eq!(
        parsed.expect_err("the gap refuses the parse").code(),
        "TG-CLIP-EXPOSURE-GAP"
    );
}

#[test]
fn planted_overlap_is_refused_at_freeze_and_parse() {
    // Cell 2 opens at 40 while cell 1 still covers it.
    let doc = base_doc(
        json!([filler_channel()]),
        json!({
            "exposure": [{
                "column": "head-cel",
                "cells": [
                    {"asset": "cel-01", "start": 0, "end": 40},
                    {"asset": "cel-05", "start": 40, "end": 120}
                ]
            }]
        }),
    );
    let frozen = freeze_document(&doc, "test 0", "tier2-1e-6");
    assert_eq!(
        frozen.expect_err("the overlap refuses the freeze").code(),
        "TG-CLIP-EXPOSURE-OVERLAP"
    );
    let bytes = lumen_engine::canonical::to_canonical_json(&doc);
    let parsed = parse_clip(bytes.as_bytes());
    assert_eq!(
        parsed.expect_err("the overlap refuses the parse").code(),
        "TG-CLIP-EXPOSURE-OVERLAP"
    );
}

#[test]
fn freeze_is_twin_run_byte_identical() {
    let doc = base_doc(
        json!([filler_channel()]),
        json!({
            "exposure": [{
                "column": "head-cel",
                "cells": [
                    {"asset": "cel-01", "start": 0, "end": 39},
                    {"asset": "cel-05", "start": 40, "end": 120}
                ]
            }]
        }),
    );
    let first = freeze_document(&doc, "test 0", "tier2-1e-6").expect("first freeze");
    let second = freeze_document(&doc, "test 0", "tier2-1e-6").expect("second freeze");
    assert_eq!(
        lumen_engine::canonical::to_canonical_json(&first),
        lumen_engine::canonical::to_canonical_json(&second),
        "two freezes of one document are byte-identical"
    );
    let report = validate_clip(lumen_engine::canonical::to_canonical_json(&first).as_bytes())
        .expect("the frozen document validates");
    assert_eq!(report.exposure_tracks, 1);
    assert_eq!(report.exposure_cells, 2);
    assert_eq!(report.freeze_sha256, Some(report.computed_sha256.clone()));
}

#[test]
fn resolution_wraps_with_the_loop_range() {
    // Loop 0..=40 over a 0..=120 clip: session frame 100
    // evaluates at clip frame 20, inside the second cell.
    let mut doc = base_doc(
        json!([filler_channel()]),
        json!({
            "exposure": [{
                "column": "head-cel",
                "cells": [
                    {"asset": "cel-a", "start": 0, "end": 19},
                    {"asset": "cel-b", "start": 20, "end": 40},
                    {"asset": "cel-c", "start": 41, "end": 120}
                ]
            }]
        }),
    );
    doc["loop"] = json!({"start": 0, "end": 40});
    let mut ev = Evaluator::new(rig());
    ev.load_clip(&freeze(&doc)).expect("clip loads");
    assert_eq!(ev.evaluate(10).exposure[0].asset, "cel-a");
    assert_eq!(ev.evaluate(30).exposure[0].asset, "cel-b");
    assert_eq!(
        ev.evaluate(100).exposure[0].asset,
        "cel-b",
        "wrapped to frame 20"
    );
}

#[test]
fn poses_without_exposure_clips_carry_no_exposure() {
    // The no-regression seat: a clip without the section
    // evaluates with an empty exposure selection, so its
    // poses keep the canonical form they have always had.
    let mut ev = Evaluator::new(rig());
    ev.load_clip(&current_route_clip()).expect("clip loads");
    let pose = ev.evaluate(60);
    assert!(pose.exposure.is_empty());
    assert!(!pose.canonical().contains("exposure"));
}
