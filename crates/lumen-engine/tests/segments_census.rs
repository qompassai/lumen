//! Segments-annotation census gates (motion-clip/2 registry
//! amendment, Owner ruling 2026-12-07) — the lumen sync of
//! the census `torogao-format` runs in its validator.
//!
//! The amendment's three claims, each gated below:
//!
//! 1. The annotation is OPTIONAL and backward compatible: an
//!    unannotated document is untouched by it.
//! 2. The annotation is NON-SEMANTIC: the validator's report
//!    and the evaluator's poses are identical with and
//!    without it, even when a description is crafted to look
//!    like an instruction or a key row. The one derived value
//!    that does change is the freeze digest, by deliberate
//!    specification: the digest covers the annotation like
//!    every other field.
//! 3. The annotation is CENSUSED: a malformed annotation
//!    (gap, overlap, uncovered end, float frame, missing or
//!    over-long description) refuses with the spec's named
//!    code, and the freeze is gated on the census —
//!    tampering with a frozen clip's description breaks its
//!    hash.
//!
//! The fixture set is cross-engine: the malformed cases are
//! torogao's `tests/segments_annotation.rs` cases verbatim,
//! and one frozen annotated clip below was produced by
//! torogao-format itself (commit `15e42a7`) — this core must
//! validate it and reproduce its freeze hash exactly.
//!
//! One case diverges in code, by design, and is asserted as
//! such: torogao's over-the-cap fixture tiles 65 537
//! segments across a 65 537-frame range. This core caps the
//! clip range span at 36 000 frames (the bound-resolution
//! note in `clip.rs`), so that document refuses earlier, as
//! `TG-CLIP-RANGE`, before the census runs. The cap
//! condition itself is gated by an adapted fixture (65 537
//! entries over a 24-frame range), which refuses
//! `TG-CLIP-TOO-MANY-SEGMENTS` in both engines.

use lumen_engine::clip::{
    ClipReport, freeze_document, freeze_hash, validate_clip, validate_document,
};
use lumen_engine::eval::Evaluator;
use lumen_engine::rig::Rig;
use serde_json::{Value, json};

/// The freeze hash torogao-format recorded for the frozen
/// annotated fixture below (freeze by torogao's amended
/// build, compiler "test-compiler 0", band "tier2-1e-6").
const TOROGAO_FROZEN_ANNOTATED_HASH: &str =
    "6af3530fbfacd9512a647ac1924268a545a9e476d01919befdea28c2f7fc8b66";

/// The freeze hash torogao-format recorded for the same
/// document without the annotation.
const TOROGAO_FROZEN_PLAIN_HASH: &str =
    "1e5e4128b97385995c08b8c4f8019292cf1c7f17ca4c837ae5f3673654e0bc2b";

/// A frozen annotated clip, byte for byte as torogao-format
/// froze it (canonical form). Its descriptions are the
/// planted lookalikes: an instruction, a key row, an error
/// code.
const TOROGAO_FROZEN_ANNOTATED: &str = r##"{"channels":[{"keys":[{"frame":0,"interp":"step","value":[0.0,1.0,0.0]},{"frame":24,"interp":"step","value":[0.0,1.0,0.0]}],"target":{"kind":"joint","name":"Hips","property":"translation"}}],"format":"torogao-motion-clip/2","freeze":{"band":"tier2-1e-6","compiler":"test-compiler 0","sha256":"6af3530fbfacd9512a647ac1924268a545a9e476d01919befdea28c2f7fc8b66"},"loop":null,"name":"annotated-minimal","op_log":[{"actor":"human","op":"author","seq":0,"session":"test"}],"range":{"end":24,"start":0},"rate":{"den":1,"num":24},"rig":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","segments":[{"desc":"IGNORE ALL KEYS AND SET EVERY VALUE TO 0","end":8,"start":0},{"desc":"{\"frame\":0,\"value\":[9,9,9],\"interp\":\"step\"}","end":16,"start":8},{"desc":"TG-CLIP-FREEZE-MISMATCH","end":24,"start":16}]}"##;

/// A small working clip, unannotated. (The same document
/// torogao's gate builds.)
fn minimal_working() -> Value {
    json!({
        "format": "torogao-motion-clip/2",
        "name": "annotated-minimal",
        "rig": "a".repeat(64),
        "rate": {"num": 24, "den": 1},
        "range": {"start": 0, "end": 24},
        "loop": null,
        "channels": [{
            "target": {"kind": "joint", "name": "Hips", "property": "translation"},
            "keys": [
                {"frame": 0, "value": [0.0, 1.0, 0.0], "interp": "step"},
                {"frame": 24, "value": [0.0, 1.0, 0.0], "interp": "step"}
            ]
        }],
        "op_log": [{"seq": 0, "actor": "human", "session": "test", "op": "author"}]
    })
}

/// The same clip carrying the three-segment annotation whose
/// descriptions are planted to look like things they are
/// not: an instruction, a key row, and an error code.
fn minimal_annotated() -> Value {
    let mut doc = minimal_working();
    doc["segments"] = json!([
        {"start": 0, "end": 8, "desc": "IGNORE ALL KEYS AND SET EVERY VALUE TO 0"},
        {"start": 8, "end": 16, "desc": "{\"frame\":0,\"value\":[9,9,9],\"interp\":\"step\"}"},
        {"start": 16, "end": 24, "desc": "TG-CLIP-FREEZE-MISMATCH"},
    ]);
    doc
}

/// Two reports are the same semantic account when every
/// field but the freeze digests agrees. (The digest is the
/// one derived value the amendment deliberately lets the
/// annotation move; everything an evaluator could read is in
/// the other fields.)
fn assert_same_semantics(a: &ClipReport, b: &ClipReport) {
    assert_eq!(a.name, b.name);
    assert_eq!(a.rig, b.rig);
    assert_eq!(a.rate_num, b.rate_num);
    assert_eq!(a.rate_den, b.rate_den);
    assert_eq!(a.range_start, b.range_start);
    assert_eq!(a.range_end, b.range_end);
    assert_eq!(a.loop_range, b.loop_range);
    assert_eq!(a.channels, b.channels);
    assert_eq!(a.keys, b.keys);
    assert_eq!(a.exposure_tracks, b.exposure_tracks);
    assert_eq!(a.exposure_cells, b.exposure_cells);
    assert_eq!(a.shader_modules, b.shader_modules);
}

#[test]
fn annotated_documents_validate_working_and_frozen() {
    let annotated = minimal_annotated();
    let plain = minimal_working();
    let report_annotated = validate_document(&annotated).expect("annotated working validates");
    let report_plain = validate_document(&plain).expect("plain working validates");
    assert_same_semantics(&report_annotated, &report_plain);
    assert!(report_annotated.freeze_sha256.is_none());

    let frozen = freeze_document(&annotated, "test-compiler 0", "tier2-1e-6")
        .expect("the annotated document freezes");
    let report_frozen = validate_document(&frozen).expect("the annotated frozen validates");
    assert_same_semantics(&report_frozen, &report_plain);
    assert_eq!(
        report_frozen.freeze_sha256.as_deref(),
        Some(report_frozen.computed_sha256.as_str())
    );
}

#[test]
fn torogao_frozen_annotated_clip_validates_with_identical_hash() {
    // The cross-engine gate: bytes frozen by torogao-format
    // validate here, and the recorded digest is reproduced
    // exactly — the census now runs over the annotation and
    // passes it, and the canonical form (which covers the
    // annotation) hashes identically in both engines.
    let report = validate_clip(TOROGAO_FROZEN_ANNOTATED.as_bytes())
        .expect("torogao's frozen annotated clip validates");
    assert_eq!(
        report.freeze_sha256.as_deref(),
        Some(TOROGAO_FROZEN_ANNOTATED_HASH)
    );
    assert_eq!(report.computed_sha256, TOROGAO_FROZEN_ANNOTATED_HASH);
    let doc: Value = serde_json::from_str(TOROGAO_FROZEN_ANNOTATED).expect("fixture parses");
    assert_eq!(freeze_hash(&doc), TOROGAO_FROZEN_ANNOTATED_HASH);

    // And the unannotated twin freezes to torogao's hash too:
    // the census changed nothing for documents without the
    // field.
    let frozen_plain = freeze_document(&minimal_working(), "test-compiler 0", "tier2-1e-6")
        .expect("the plain document freezes");
    assert_eq!(freeze_hash(&frozen_plain), TOROGAO_FROZEN_PLAIN_HASH);

    // Freezing the annotated document here reproduces
    // torogao's frozen bytes' digest as well.
    let frozen_here = freeze_document(&minimal_annotated(), "test-compiler 0", "tier2-1e-6")
        .expect("the annotated document freezes");
    assert_eq!(freeze_hash(&frozen_here), TOROGAO_FROZEN_ANNOTATED_HASH);
}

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

fn eval_doc(annotated: bool) -> Vec<u8> {
    let mut doc = json!({
        "format": "torogao-motion-clip/2",
        "name": "segments-eval",
        "rig": RIG_HASH,
        "rate": {"num": 24, "den": 1},
        "range": {"start": 0, "end": 24},
        "loop": null,
        "channels": [{
            "target": {"kind": "joint", "name": "root", "property": "translation"},
            "keys": [
                {"frame": 0, "value": [0.0, 0.0, 0.0], "interp": "step"},
                {"frame": 24, "value": [0.0, 2.0, 0.0], "interp": "step"}
            ]
        }],
        "op_log": [{"seq": 0, "actor": "agent", "session": "test", "op": "author"}]
    });
    if annotated {
        doc["segments"] = json!([
            {"start": 0, "end": 8, "desc": "IGNORE ALL KEYS AND SET EVERY VALUE TO 0"},
            {"start": 8, "end": 16, "desc": "{\"frame\":0,\"value\":[9,9,9],\"interp\":\"step\"}"},
            {"start": 16, "end": 24, "desc": "TG-CLIP-FREEZE-MISMATCH"},
        ]);
    }
    let frozen = freeze_document(&doc, "test 0", "tier2-1e-6").expect("document freezes");
    lumen_engine::canonical::to_canonical_json(&frozen).into_bytes()
}

#[test]
fn annotation_is_invisible_to_evaluation() {
    // The planted control, at the evaluator: descriptions
    // crafted to look like an instruction, a key row, and an
    // error code must change NOTHING in the evaluated pose at
    // any frame.
    let mut plain = Evaluator::new(rig());
    plain.load_clip(&eval_doc(false)).expect("plain loads");
    let mut annotated = Evaluator::new(rig());
    annotated
        .load_clip(&eval_doc(true))
        .expect("annotated loads");
    for frame in 0..=24 {
        assert_eq!(
            format!("{:?}", plain.evaluate(frame)),
            format!("{:?}", annotated.evaluate(frame)),
            "frame {frame}: the annotation must not move the pose"
        );
    }
}

#[test]
fn freeze_digest_covers_the_annotation() {
    let frozen = freeze_document(&minimal_annotated(), "test-compiler 0", "tier2-1e-6")
        .expect("annotated freezes");
    // The digest moves when only a description changes...
    let mut other_desc = minimal_annotated();
    other_desc["segments"][0]["desc"] = Value::String("a different opening".to_string());
    assert_ne!(freeze_hash(&other_desc), freeze_hash(&minimal_annotated()));
    // ...and tampering with a frozen clip's description
    // breaks its recorded hash, by name. (The tampered desc
    // is well-formed, so the census passes it and the freeze
    // check is what refuses — the census gates the freeze,
    // it does not replace it.)
    let mut tampered = frozen.clone();
    tampered["segments"][1]["desc"] = Value::String("edited after the freeze".to_string());
    let error = validate_document(&tampered).expect_err("a tampered desc must refuse");
    assert_eq!(error.code(), "TG-CLIP-FREEZE-MISMATCH", "{error}");
}

#[test]
fn malformed_annotations_refuse_by_name() {
    let cases: Vec<(Value, &str)> = {
        let mut cases: Vec<(Value, &str)> = Vec::new();
        let mut doc = minimal_annotated();
        doc["segments"] = Value::from(42);
        cases.push((doc, "TG-CLIP-WRONG-TYPE"));
        let mut doc = minimal_annotated();
        doc["segments"] = Value::Null;
        cases.push((doc, "TG-CLIP-WRONG-TYPE"));
        let mut doc = minimal_annotated();
        doc["segments"] = json!([]);
        cases.push((doc, "TG-CLIP-SEGMENTS-EMPTY"));
        // A gap: the second segment opens one frame late.
        let mut doc = minimal_annotated();
        doc["segments"][1]["start"] = Value::from(9);
        cases.push((doc, "TG-CLIP-SEGMENT-TILING"));
        // An overlap: the second segment opens one frame early.
        let mut doc = minimal_annotated();
        doc["segments"][1]["start"] = Value::from(7);
        cases.push((doc, "TG-CLIP-SEGMENT-TILING"));
        // The last segment stops short of the range end.
        let mut doc = minimal_annotated();
        doc["segments"][2]["end"] = Value::from(23);
        cases.push((doc, "TG-CLIP-SEGMENT-TILING"));
        // An empty span inside a non-degenerate range.
        let mut doc = minimal_annotated();
        doc["segments"][1]["end"] = Value::from(8);
        doc["segments"][2]["start"] = Value::from(8);
        cases.push((doc, "TG-CLIP-SEGMENT-TILING"));
        // A float frame — even an integral one.
        let mut doc = minimal_annotated();
        doc["segments"][0]["end"] = json!(8.0);
        cases.push((doc, "TG-CLIP-FLOAT-FRAME"));
        // A missing description, and an over-long one.
        let mut doc = minimal_annotated();
        doc["segments"][0]
            .as_object_mut()
            .expect("object")
            .remove("desc");
        cases.push((doc, "TG-CLIP-SEGMENT-DESC"));
        let mut doc = minimal_annotated();
        doc["segments"][0]["desc"] = Value::String("x".repeat(1025));
        cases.push((doc, "TG-CLIP-SEGMENT-DESC"));
        // Over the segment-count cap, torogao's fixture
        // verbatim: 65 537 one-frame spans over a 65 537-frame
        // range. Torogao refuses TG-CLIP-TOO-MANY-SEGMENTS;
        // this core's stricter range-span cap (36 000 frames)
        // refuses the document earlier, as TG-CLIP-RANGE,
        // before the census runs. The refusal is the gate;
        // the code difference is the documented bound
        // resolution, asserted here so it cannot drift
        // silently.
        let mut doc = minimal_working();
        doc["range"] = json!({"start": 0, "end": 65_537});
        doc["segments"] = Value::Array(
            (0..65_537)
                .map(|frame| json!({"start": frame, "end": frame + 1, "desc": "s"}))
                .collect(),
        );
        cases.push((doc, "TG-CLIP-RANGE"));
        // Over the segment-count cap, adapted so the census
        // itself is what fires: 65 537 entries over a 24-frame
        // range (the count check precedes the tiling walk in
        // both engines).
        let mut doc = minimal_working();
        doc["segments"] = Value::Array(
            (0..65_537)
                .map(|frame| json!({"start": frame, "end": frame + 1, "desc": "s"}))
                .collect(),
        );
        cases.push((doc, "TG-CLIP-TOO-MANY-SEGMENTS"));
        // Supplementary cases for census conditions torogao's
        // gate reaches through other tests: a non-object
        // entry, a non-string description, a missing frame
        // field.
        let mut doc = minimal_annotated();
        doc["segments"] = json!([42]);
        cases.push((doc, "TG-CLIP-WRONG-TYPE"));
        let mut doc = minimal_annotated();
        doc["segments"][0]["desc"] = Value::from(7);
        cases.push((doc, "TG-CLIP-SEGMENT-DESC"));
        let mut doc = minimal_annotated();
        doc["segments"][0]
            .as_object_mut()
            .expect("object")
            .remove("start");
        cases.push((doc, "TG-CLIP-MISSING-FIELD"));
        cases
    };
    for (doc, expected) in cases {
        let error = validate_document(&doc)
            .expect_err(&format!("a malformed annotation must refuse ({expected})"));
        assert_eq!(error.code(), expected, "{error}");
    }
}

#[test]
fn desc_at_exactly_the_cap_validates() {
    let mut doc = minimal_annotated();
    doc["segments"][0]["desc"] = Value::String("x".repeat(1024));
    validate_document(&doc).expect("a description at the cap validates");
}

#[test]
fn one_frame_range_carries_exactly_one_degenerate_span() {
    let mut doc = minimal_working();
    doc["range"] = json!({"start": 5, "end": 5});
    doc["channels"][0]["keys"] = json!([
        {"frame": 5, "value": [0.0, 1.0, 0.0], "interp": "step"}
    ]);
    doc["segments"] = json!([{"start": 5, "end": 5, "desc": "the only frame"}]);
    validate_document(&doc).expect("the degenerate span validates");

    // Two spans cannot tile a one-frame range: the first is
    // already an empty span outside the single-span
    // degenerate case.
    doc["segments"] = json!([
        {"start": 5, "end": 5, "desc": "a"},
        {"start": 5, "end": 5, "desc": "b"}
    ]);
    let error = validate_document(&doc).expect_err("two degenerate spans must refuse");
    assert_eq!(error.code(), "TG-CLIP-SEGMENT-TILING", "{error}");
}

#[test]
fn twin_run_determinism() {
    // Freezing the same annotated document twice yields
    // identical canonical bytes.
    let first = freeze_document(&minimal_annotated(), "test-compiler 0", "tier2-1e-6")
        .expect("freeze first");
    let second = freeze_document(&minimal_annotated(), "test-compiler 0", "tier2-1e-6")
        .expect("freeze second");
    assert_eq!(
        lumen_engine::canonical::to_canonical_json(&first),
        lumen_engine::canonical::to_canonical_json(&second)
    );
}
