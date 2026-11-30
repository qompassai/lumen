//! Evaluator gates (M2/M3): determinism, seek ≡ step,
//! constraint behaviour, and the lifecycle's no-rest-skip
//! rule. Rigs and clips are authored fresh here on the SFW
//! side (a neutral mannequin hierarchy).

use lumen_engine::eval::{EngineSession, Evaluator};
use lumen_engine::rig::Rig;
use serde_json::{Value, json};

const RIG_HASH: &str = "28bcc7fe9d1a0821b2da1b988f62a6cc675857db5c819bc5bd9f1ddbbf4ec2a7";

fn rig_json(extra_nodes: Value, extra: Value) -> Value {
    let mut nodes = vec![
        json!({"id": "root", "parent": null, "translation": [0.0, 0.0, 0.0]}),
        json!({"id": "spine", "parent": "root", "translation": [0.0, 1.0, 0.0]}),
        json!({"id": "head", "parent": "spine", "translation": [0.0, 1.0, 0.0]}),
    ];
    if let Value::Array(mut more) = extra_nodes {
        nodes.append(&mut more);
    }
    let mut doc = json!({
        "format": "lumen-rig/1",
        "name": "mannequin",
        "nodes": nodes,
        "parameters": [
            {"id": "bob", "default": [0.0, 0.0]},
            {"id": "slide", "default": [4.0, 4.0],
             "bind": {"field": "translation_xy", "node": "spine"}}
        ],
        "morphs": [{"id": "smile", "node": "head"}],
        "sprites": [{"node": "head", "atlas": "sprites/mannequin.png",
                     "cell_parameter": "bob", "cells": 24}]
    });
    if let Value::Object(map) = extra {
        for (k, v) in map {
            doc.as_object_mut().expect("object").insert(k, v);
        }
    }
    doc
}

fn parse_rig(doc: &Value) -> Rig {
    Rig::from_value(doc).unwrap_or_else(|e| panic!("rig parses: {e}"))
}

fn clip_json(channels: Value) -> Vec<u8> {
    let doc = json!({
        "format": "torogao-motion-clip/2",
        "name": "test-clip",
        "rig": RIG_HASH,
        "rate": {"num": 60, "den": 1},
        "range": {"start": 0, "end": 120},
        "loop": null,
        "channels": channels,
        "op_log": [{"seq": 0, "actor": "agent", "session": "test", "op": "author"}]
    });
    let frozen = lumen_engine::clip::freeze_document(&doc, "test 0", "tier2-1e-6")
        .expect("test clip freezes");
    lumen_engine::canonical::to_canonical_json(&frozen).into_bytes()
}

fn channel(kind: &str, name: &str, property: &str, keys: Value) -> Value {
    json!({"target": {"kind": kind, "name": name, "property": property}, "keys": keys})
}

fn bounce_clip() -> Vec<u8> {
    clip_json(json!([
        channel(
            "joint",
            "root",
            "translation",
            json!([
                {"frame": 0, "value": [0.0, 0.0, 0.0], "interp": "cubic",
                 "out_tangent": [0.0, 0.0, 0.0]},
                {"frame": 60, "value": [0.0, 1.0, 0.0], "interp": "cubic",
                 "in_tangent": [0.0, 0.0, 0.0], "out_tangent": [0.0, 0.0, 0.0]},
                {"frame": 120, "value": [0.0, 0.0, 0.0], "interp": "step",
                 "in_tangent": [0.0, 0.0, 0.0]}
            ])
        ),
        channel(
            "parameter",
            "bob",
            "value",
            json!([
                {"frame": 0, "value": 0.0, "interp": "linear"},
                {"frame": 120, "value": 3.0, "interp": "step"}
            ])
        )
    ]))
}

#[test]
fn determinism_same_frame_twice_in_fresh_evaluators() {
    let rig = parse_rig(&rig_json(Value::Null, Value::Null));
    let mut a = Evaluator::new(rig.clone());
    a.load_clip(&bounce_clip()).expect("clip loads");
    let mut b = Evaluator::new(rig);
    b.load_clip(&bounce_clip()).expect("clip loads");
    for frame in [0, 1, 30, 60, 119, 120] {
        assert_eq!(
            a.evaluate(frame).hash(),
            b.evaluate(frame).hash(),
            "frame {frame}: fresh evaluators agree bit for bit"
        );
        assert_eq!(
            a.evaluate(frame).hash(),
            a.evaluate(frame).hash(),
            "frame {frame}: repeat evaluation is identical"
        );
    }
}

#[test]
fn seek_equals_step() {
    let rig = parse_rig(&rig_json(Value::Null, Value::Null));
    let mut stepped = EngineSession::new(rig.clone());
    stepped.load_clip(&bounce_clip()).expect("clip loads");
    for _ in 0..120 {
        stepped.step(1).expect("step");
    }
    let mut sought = EngineSession::new(rig);
    sought.load_clip(&bounce_clip()).expect("clip loads");
    sought.seek(120).expect("seek");
    assert_eq!(stepped.frame(), 120);
    assert_eq!(stepped.pose().hash(), sought.pose().hash());
    // Also in bulk steps.
    let rig2 = parse_rig(&rig_json(Value::Null, Value::Null));
    let mut bulk = EngineSession::new(rig2);
    bulk.load_clip(&bounce_clip()).expect("clip loads");
    bulk.step(120).expect("bulk step");
    assert_eq!(bulk.pose().hash(), sought.pose().hash());
}

#[test]
fn hermite_midpoint_of_symmetric_bounce() {
    // Zero tangents at both ends of 0 -> 1 over 60 frames: the
    // Hermite midpoint is exactly 0.5.
    let rig = parse_rig(&rig_json(Value::Null, Value::Null));
    let mut ev = Evaluator::new(rig);
    ev.load_clip(&bounce_clip()).expect("clip loads");
    let pose = ev.evaluate(30);
    let root = &pose.nodes[0];
    assert_eq!(root.id, "root");
    assert!(
        (root.translation[1] - 0.5).abs() < 1e-6,
        "y={}",
        root.translation[1]
    );
}

#[test]
fn parameter_at_exactly_zero_applies_no_rest_skip() {
    // `slide` defaults to (4, 4) and binds spine translation.
    // A clip key setting it to exactly 0 must apply (0, 0):
    // the spine keeps its rest offset, not rest + (4, 4).
    let rig = parse_rig(&rig_json(Value::Null, Value::Null));
    let mut ev = Evaluator::new(rig);
    let clip = clip_json(json!([channel(
        "parameter",
        "slide",
        "value",
        json!([
            {"frame": 0, "value": 0.0, "interp": "step"},
            {"frame": 120, "value": 0.0, "interp": "step"}
        ])
    )]));
    ev.load_clip(&clip).expect("clip loads");
    let pose = ev.evaluate(10);
    let slide = pose
        .parameters
        .iter()
        .find(|(id, _)| id == "slide")
        .expect("slide reported");
    assert_eq!(slide.1, [0.0, 0.0]);
    let spine = pose.nodes.iter().find(|n| n.id == "spine").expect("spine");
    assert_eq!(spine.translation, [0.0, 1.0, 0.0]);
    // Every parameter applied, in file order.
    assert_eq!(pose.applied_parameters, vec!["bob", "slide"]);
    // And without the clip, the default (4, 4) applies too.
    let rig2 = parse_rig(&rig_json(Value::Null, Value::Null));
    let ev2 = Evaluator::new(rig2);
    let pose2 = ev2.evaluate(0);
    let spine2 = pose2.nodes.iter().find(|n| n.id == "spine").expect("spine");
    assert_eq!(spine2.translation, [4.0, 5.0, 0.0]);
}

#[test]
fn driver_override_at_zero_zero_applies() {
    let rig = parse_rig(&rig_json(Value::Null, Value::Null));
    let mut ev = Evaluator::new(rig);
    ev.set_parameter("slide", [0.0, 0.0]).expect("override");
    let pose = ev.evaluate(0);
    let spine = pose.nodes.iter().find(|n| n.id == "spine").expect("spine");
    assert_eq!(spine.translation, [0.0, 1.0, 0.0]);
}

fn ride_rig() -> Rig {
    let doc = rig_json(
        json!([{"id": "prop", "parent": null, "translation": [2.0, 3.0, 0.0]}]),
        json!({"ai.qompass.lumen.constraints": {"version": 1, "constraints": [
            {"kind": "ride", "name": "head-rides-prop", "node": "head", "source": "prop"}
        ]}}),
    );
    parse_rig(&doc)
}

#[test]
fn ride_constraint_holds_its_offset() {
    // Full ride: the rider's world transform becomes the
    // source's — the offset between them holds at zero.
    let ev = Evaluator::new(ride_rig());
    let pose = ev.evaluate(0);
    let head = pose.nodes.iter().find(|n| n.id == "head").expect("head");
    let prop = pose.nodes.iter().find(|n| n.id == "prop").expect("prop");
    assert_eq!(head.translation, prop.translation);
    assert_eq!(head.matrix, prop.matrix);
}

#[test]
fn partial_ride_mixes_translation() {
    let doc = rig_json(
        json!([{"id": "prop", "parent": null, "translation": [2.0, 3.0, 0.0]}]),
        json!({"ai.qompass.lumen.constraints": {"version": 1, "constraints": [
            {"kind": "ride", "name": "half", "node": "head", "source": "prop",
             "translate": 0.5, "rotate": 0.0, "scale": 0.0}
        ]}}),
    );
    let ev = Evaluator::new(parse_rig(&doc));
    let pose = ev.evaluate(0);
    let head = pose.nodes.iter().find(|n| n.id == "head").expect("head");
    // Evaluated head world is (4, 6, 0) (the slide parameter's
    // default binds spine translation); halfway to (2, 3, 0).
    assert!(
        (head.translation[0] - 3.0).abs() < 1e-6,
        "{:?}",
        head.translation
    );
    assert!(
        (head.translation[1] - 4.5).abs() < 1e-6,
        "{:?}",
        head.translation
    );
}

fn ik_rig(target: Value) -> Rig {
    let mut constraint = json!({
        "kind": "ik", "name": "arm", "root": "shoulder", "mid": "elbow",
        "end": "hand", "pole": [0.0, -1.0, 0.0]
    });
    if let Value::Object(map) = target {
        for (k, v) in map {
            constraint.as_object_mut().expect("object").insert(k, v);
        }
    }
    let doc = rig_json(
        json!([
            {"id": "shoulder", "parent": null, "translation": [0.0, 0.0, 0.0]},
            {"id": "elbow", "parent": "shoulder", "translation": [1.0, 0.0, 0.0]},
            {"id": "hand", "parent": "elbow", "translation": [1.0, 0.0, 0.0]},
            {"id": "target", "parent": null, "translation": [1.0, 1.0, 0.0]}
        ]),
        json!({"ai.qompass.lumen.constraints": {"version": 1, "constraints": [constraint]}}),
    );
    parse_rig(&doc)
}

#[test]
fn ik_reaches_a_reachable_target() {
    let ev = Evaluator::new(ik_rig(json!({"target_node": "target"})));
    let pose = ev.evaluate(0);
    let hand = pose.nodes.iter().find(|n| n.id == "hand").expect("hand");
    let dist = ((hand.translation[0] - 1.0).powi(2) + (hand.translation[1] - 1.0).powi(2)).sqrt();
    assert!(
        dist < 1e-4,
        "hand at {:?}, distance {dist}",
        hand.translation
    );
    // Bone lengths preserved.
    let elbow = pose.nodes.iter().find(|n| n.id == "elbow").expect("elbow");
    let l1 = ((elbow.translation[0]).powi(2) + (elbow.translation[1]).powi(2)).sqrt();
    assert!((l1 - 1.0).abs() < 1e-4, "upper bone {l1}");
}

#[test]
fn ik_unreachable_target_clamps_to_full_extension() {
    // Move the target out of reach via a clip: at (10, 0, 0)
    // the chain extends fully toward it (reach L1 + L2 = 2).
    let mut ev = Evaluator::new(ik_rig(json!({"target_node": "target"})));
    let clip = clip_json(json!([channel(
        "joint",
        "target",
        "translation",
        json!([
            {"frame": 0, "value": [10.0, 0.0, 0.0], "interp": "step"},
            {"frame": 120, "value": [10.0, 0.0, 0.0], "interp": "step"}
        ])
    )]));
    ev.load_clip(&clip).expect("clip loads");
    let pose = ev.evaluate(0);
    let hand = pose.nodes.iter().find(|n| n.id == "hand").expect("hand");
    assert!(
        (hand.translation[0] - 2.0).abs() < 1e-4,
        "{:?}",
        hand.translation
    );
    assert!(hand.translation[1].abs() < 1e-4, "{:?}", hand.translation);
}

#[test]
fn ik_target_param_form_works() {
    let mut doc = rig_json(
        json!([
            {"id": "shoulder", "parent": null, "translation": [0.0, 0.0, 0.0]},
            {"id": "elbow", "parent": "shoulder", "translation": [1.0, 0.0, 0.0]},
            {"id": "hand", "parent": "elbow", "translation": [1.0, 0.0, 0.0]}
        ]),
        json!({"ai.qompass.lumen.constraints": {"version": 1, "constraints": [
            {"kind": "ik", "name": "arm", "root": "shoulder", "mid": "elbow",
             "end": "hand", "target_param": "reach", "pole": [0.0, -1.0, 0.0]}
        ]}}),
    );
    doc.as_object_mut()
        .expect("object")
        .get_mut("parameters")
        .expect("params")
        .as_array_mut()
        .expect("array")
        .push(json!({"id": "reach", "default": [1.0, 1.0]}));
    let ev = Evaluator::new(parse_rig(&doc));
    let pose = ev.evaluate(0);
    let hand = pose.nodes.iter().find(|n| n.id == "hand").expect("hand");
    let dist = ((hand.translation[0] - 1.0).powi(2) + (hand.translation[1] - 1.0).powi(2)).sqrt();
    assert!(
        dist < 1e-4,
        "hand at {:?}, distance {dist}",
        hand.translation
    );
}

#[test]
fn constraint_validation_refusals_are_typed() {
    // Unknown version.
    let doc = rig_json(
        Value::Null,
        json!({"ai.qompass.lumen.constraints": {"version": 2, "constraints": []}}),
    );
    assert_eq!(
        Rig::from_value(&doc).expect_err("v2 refuses").code(),
        "LMN-EXT-001"
    );
    // Unknown kind.
    let doc = rig_json(
        Value::Null,
        json!({"ai.qompass.lumen.constraints": {"version": 1, "constraints": [
            {"kind": "spring", "name": "x"}
        ]}}),
    );
    assert_eq!(
        Rig::from_value(&doc).expect_err("kind refuses").code(),
        "LMN-EXT-001"
    );
    // Unresolved reference.
    let doc = rig_json(
        Value::Null,
        json!({"ai.qompass.lumen.constraints": {"version": 1, "constraints": [
            {"kind": "ride", "name": "x", "node": "head", "source": "ghost"}
        ]}}),
    );
    assert_eq!(
        Rig::from_value(&doc).expect_err("ghost refuses").code(),
        "LMN-EXT-002"
    );
    // Semantic: ride onto itself.
    let doc = rig_json(
        Value::Null,
        json!({"ai.qompass.lumen.constraints": {"version": 1, "constraints": [
            {"kind": "ride", "name": "x", "node": "head", "source": "head"}
        ]}}),
    );
    assert_eq!(
        Rig::from_value(&doc).expect_err("self ride refuses").code(),
        "LMN-EXT-003"
    );
    // Semantic: dependency cycle (head rides spine while
    // spine rides head's descendant chain back).
    let doc = rig_json(
        Value::Null,
        json!({"ai.qompass.lumen.constraints": {"version": 1, "constraints": [
            {"kind": "ride", "name": "a", "node": "spine", "source": "head"},
            {"kind": "ride", "name": "b", "node": "root", "source": "spine"}
        ]}}),
    );
    assert_eq!(
        Rig::from_value(&doc).expect_err("cycle refuses").code(),
        "LMN-EXT-003"
    );
}

#[test]
fn clip_with_unknown_target_refuses() {
    let rig = parse_rig(&rig_json(Value::Null, Value::Null));
    let mut ev = Evaluator::new(rig);
    let clip = clip_json(json!([channel(
        "joint",
        "ghost",
        "translation",
        json!([
            {"frame": 0, "value": [0.0, 0.0, 0.0], "interp": "step"}
        ])
    )]));
    assert_eq!(
        ev.load_clip(&clip)
            .expect_err("ghost target refuses")
            .code(),
        "LMN-EVAL-UNKNOWN-TARGET"
    );
}

#[test]
fn session_step_and_seek_bounds_refuse() {
    let rig = parse_rig(&rig_json(Value::Null, Value::Null));
    let mut session = EngineSession::new(rig);
    assert_eq!(
        session.step(0).expect_err("step 0").code(),
        "LMN-EVAL-STEP-RANGE"
    );
    assert_eq!(
        session.step(3601).expect_err("step 3601").code(),
        "LMN-EVAL-STEP-RANGE"
    );
    assert_eq!(
        session.seek(-1).expect_err("seek -1").code(),
        "LMN-EVAL-SEEK-RANGE"
    );
    assert_eq!(
        session.seek(36001).expect_err("seek 36001").code(),
        "LMN-EVAL-SEEK-RANGE"
    );
}
