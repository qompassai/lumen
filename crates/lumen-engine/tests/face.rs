//! Facestate gates (M4, stage U3): the face-group solve,
//! its composition rule, its typed refusals, and the
//! declaration rule — face-ness is a rig declaration
//! (`"face": true` on a morph) plus the `Fac_*` / `mat.*`
//! name classes, never a name alone. Rigs and clips are
//! authored fresh here on the SFW side (a neutral mannequin
//! with a small face panel); no torogao fixture crosses.

use lumen_engine::eval::Evaluator;
use lumen_engine::face::solve_clip_face;
use lumen_engine::rig::Rig;
use serde_json::{Value, json};

const RIG_HASH: &str = "28bcc7fe9d1a0821b2da1b988f62a6cc675857db5c819bc5bd9f1ddbbf4ec2a7";

fn rig() -> Rig {
    let doc = json!({
        "format": "lumen-rig/1",
        "name": "face-mannequin",
        "nodes": [
            {"id": "root", "parent": null, "translation": [0.0, 0.0, 0.0]},
            {"id": "head", "parent": "root", "translation": [0.0, 1.0, 0.0]}
        ],
        "parameters": [{"id": "bob", "default": [0.0, 0.0]}],
        "morphs": [
            {"id": "Fac_EyeBlink_L", "node": "head", "face": true},
            {"id": "Fac_EyeBlink_R", "node": "head", "face": true},
            {"id": "Fac_MouthSmile", "node": "head", "face": true},
            {"id": "mat.flush", "node": "head", "face": true},
            {"id": "mat.iris_pattern_natural", "node": "head", "face": true},
            {"id": "mat.iris_pattern_heart", "node": "head", "face": true},
            {"id": "mat.iris_pattern_spiral", "node": "head", "face": true},
            {"id": "smile", "node": "head"}
        ],
        "sprites": []
    });
    Rig::from_value(&doc).expect("face rig parses")
}

fn clip_bytes(channels: Value) -> Vec<u8> {
    let doc = json!({
        "format": "torogao-motion-clip/2",
        "name": "face-test-clip",
        "rig": RIG_HASH,
        "rate": {"num": 60, "den": 1},
        "range": {"start": 0, "end": 60},
        "loop": null,
        "channels": channels,
        "op_log": [{"seq": 0, "actor": "agent", "session": "test", "op": "author"}]
    });
    let frozen = lumen_engine::clip::freeze_document(&doc, "test 0", "tier2-1e-6")
        .expect("face test clip freezes");
    lumen_engine::canonical::to_canonical_json(&frozen).into_bytes()
}

fn morph_channel(name: &str, keys: Value) -> Value {
    json!({"target": {"kind": "morph", "name": name, "property": "weight"}, "keys": keys})
}

fn key(frame: i64, value: f64, interp: &str) -> Value {
    json!({"frame": frame, "value": value, "interp": interp})
}

/// The face clip of record for this gate: a blink block
/// (both lids, linear close over frames 28..31, hold at the
/// peak key, linear open 31..34), a mouth block stepping at
/// frame 40, and a material flush ramp over the whole clip.
fn face_clip() -> Vec<u8> {
    let blink_keys = json!([
        key(0, 0.0, "linear"),
        key(28, 0.0, "linear"),
        key(31, 1.0, "linear"),
        key(34, 0.0, "step")
    ]);
    clip_bytes(json!([
        morph_channel("Fac_EyeBlink_L", blink_keys.clone()),
        morph_channel("Fac_EyeBlink_R", blink_keys),
        morph_channel(
            "Fac_MouthSmile",
            json!([key(0, 0.2, "step"), key(40, 0.6, "step")])
        ),
        morph_channel(
            "mat.flush",
            json!([key(0, 0.0, "linear"), key(60, 0.6, "step")])
        )
    ]))
}

fn face_value(pose: &lumen_engine::eval::Pose, id: &str) -> f32 {
    pose.face
        .iter()
        .find(|(name, _)| name == id)
        .map(|(_, value)| *value)
        .unwrap_or_else(|| panic!("pose carries face channel {id}: {:?}", pose.face))
}

fn assert_close(actual: f32, expected: f32, what: &str) {
    assert!(
        (actual - expected).abs() < 1e-6,
        "{what}: expected {expected}, got {actual}"
    );
}

#[test]
fn face_solve_yields_the_expected_channel_values_at_sampled_frames() {
    let mut evaluator = Evaluator::new(rig());
    evaluator.load_clip(&face_clip()).expect("face clip loads");

    // Frame 0: everything at its first key.
    let pose = evaluator.evaluate(0);
    assert_close(face_value(&pose, "Fac_EyeBlink_L"), 0.0, "blink at 0");
    assert_close(face_value(&pose, "Fac_MouthSmile"), 0.2, "smile at 0");
    assert_close(face_value(&pose, "mat.flush"), 0.0, "flush at 0");

    // Frame 29: one third into the blink's closing segment.
    let pose = evaluator.evaluate(29);
    assert_close(
        face_value(&pose, "Fac_EyeBlink_L"),
        1.0 / 3.0,
        "blink closing at 29",
    );
    assert_close(
        face_value(&pose, "Fac_EyeBlink_R"),
        1.0 / 3.0,
        "right blink closing at 29",
    );

    // Frame 31: the blink peak; the flush ramp is at 31/60
    // of its 0.6 span.
    let pose = evaluator.evaluate(31);
    assert_close(face_value(&pose, "Fac_EyeBlink_L"), 1.0, "blink peak at 31");
    assert_close(face_value(&pose, "mat.flush"), 0.31, "flush at 31");
    // The composed face values are also the morph weights.
    let morph = pose
        .morphs
        .iter()
        .find(|(id, _)| id == "Fac_EyeBlink_L")
        .map(|(_, weight)| *weight)
        .expect("blink morph present");
    assert_close(morph, 1.0, "blink morph weight at 31");

    // Frame 32: one third into the opening segment.
    let pose = evaluator.evaluate(32);
    assert_close(
        face_value(&pose, "Fac_EyeBlink_L"),
        2.0 / 3.0,
        "blink opening at 32",
    );

    // Frame 40: the mouth block has stepped; the blink is done.
    let pose = evaluator.evaluate(40);
    assert_close(face_value(&pose, "Fac_MouthSmile"), 0.6, "smile at 40");
    assert_close(face_value(&pose, "Fac_EyeBlink_L"), 0.0, "blink at 40");
}

#[test]
fn face_blocks_compose_across_clips_by_summation_and_clamp() {
    let mut evaluator = Evaluator::new(rig());
    evaluator.load_clip(&face_clip()).expect("face clip loads");
    // A second clip whose mouth block overlaps the first
    // clip's at every frame: a constant 0.5.
    let overlap = clip_bytes(json!([morph_channel(
        "Fac_MouthSmile",
        json!([key(0, 0.5, "step")])
    )]));
    evaluator.load_clip(&overlap).expect("overlap clip loads");

    // Overlap frame 0: 0.2 + 0.5 = 0.7, under the clamp.
    let pose = evaluator.evaluate(0);
    assert_close(
        face_value(&pose, "Fac_MouthSmile"),
        0.7,
        "composed smile at 0",
    );
    // Overlap frame 40: 0.6 + 0.5 = 1.1, clamped to 1.0.
    let pose = evaluator.evaluate(40);
    assert_close(
        face_value(&pose, "Fac_MouthSmile"),
        1.0,
        "clamped smile at 40",
    );
    // The non-overlapped channels are untouched by composition.
    assert_close(face_value(&pose, "Fac_EyeBlink_L"), 0.0, "blink at 40");
}

#[test]
fn solve_clip_face_samples_the_group_in_file_order() {
    let clip = lumen_engine::clip::parse_clip(&face_clip()).expect("clip parses");
    let solved = solve_clip_face(&clip, &rig(), 31);
    let ids: Vec<&str> = solved.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "Fac_EyeBlink_L",
            "Fac_EyeBlink_R",
            "Fac_MouthSmile",
            "mat.flush"
        ]
    );
    assert_close(solved[0].1, 1.0, "solve blink at 31");
    assert_close(solved[3].1, 0.31, "solve flush at 31");
}

#[test]
fn malformed_face_blocks_refuse_with_typed_codes() {
    // A Fac_ key past the [0, 1] morph range.
    let mut evaluator = Evaluator::new(rig());
    let bad = clip_bytes(json!([morph_channel(
        "Fac_EyeBlink_L",
        json!([key(0, 1.5, "step")])
    )]));
    let error = evaluator
        .load_clip(&bad)
        .expect_err("an out-of-range face value refuses");
    assert_eq!(error.code(), "TG-FACE-VALUE-RANGE", "{error}");

    // A material channel outside the closed table.
    let mut evaluator = Evaluator::new(rig());
    let bad = clip_bytes(json!([morph_channel(
        "mat.unknown",
        json!([key(0, 0.5, "step")])
    )]));
    // The rig declares no mat.unknown morph, so the unknown
    // target refusal fires first unless the rig grows one;
    // either way the load refuses typed, never silently.
    let error = evaluator
        .load_clip(&bad)
        .expect_err("an unknown material channel refuses");
    assert!(
        error.code() == "TG-FACE-UNKNOWN-CHANNEL" || error.code() == "LMN-EVAL-UNKNOWN-TARGET",
        "{error}"
    );

    // The iris pattern weights summing past 1 at a key frame.
    let mut evaluator = Evaluator::new(rig());
    let pattern = |name: &str| morph_channel(name, json!([key(0, 0.5, "step")]));
    let bad = clip_bytes(json!([
        pattern("mat.iris_pattern_natural"),
        pattern("mat.iris_pattern_heart"),
        pattern("mat.iris_pattern_spiral")
    ]));
    let error = evaluator
        .load_clip(&bad)
        .expect_err("a pattern sum past 1 refuses");
    assert_eq!(error.code(), "TG-FACE-PATTERN-SUM", "{error}");
}

#[test]
fn unknown_material_channel_refuses_when_the_rig_declares_it() {
    // A rig that (wrongly) declares a mat.unknown morph: the
    // target check passes, so the face layer's own refusal is
    // the one that fires.
    let doc = json!({
        "format": "lumen-rig/1",
        "name": "face-mannequin-bad",
        "nodes": [{"id": "head", "parent": null, "translation": [0.0, 0.0, 0.0]}],
        "parameters": [],
        "morphs": [{"id": "mat.unknown", "node": "head"}],
        "sprites": []
    });
    let rig = Rig::from_value(&doc).expect("rig parses");
    let mut evaluator = Evaluator::new(rig);
    let bad = clip_bytes(json!([morph_channel(
        "mat.unknown",
        json!([key(0, 0.5, "step")])
    )]));
    let error = evaluator
        .load_clip(&bad)
        .expect_err("an unknown material channel refuses");
    assert_eq!(error.code(), "TG-FACE-UNKNOWN-CHANNEL", "{error}");
}

#[test]
fn no_face_blocks_means_an_empty_face_array_in_the_canonical_pose() {
    // A clip with no face blocks (a plain morph the rig does
    // not declare as a face channel, plus a joint channel)
    // produces a pose whose face state is empty — and whose
    // canonical serialization carries the face field as an
    // empty array, present by construction.
    let plain = clip_bytes(json!([
        morph_channel("smile", json!([key(0, 0.75, "step")])),
        json!({
            "target": {"kind": "joint", "name": "head", "property": "translation"},
            "keys": [
                {"frame": 0, "value": [0.0, 0.0, 0.0], "interp": "linear"},
                {"frame": 60, "value": [0.0, 1.0, 0.0], "interp": "step"}
            ]
        })
    ]));
    let mut evaluator = Evaluator::new(rig());
    evaluator.load_clip(&plain).expect("plain clip loads");
    let pose = evaluator.evaluate(30);
    assert!(pose.face.is_empty(), "no face state: {:?}", pose.face);
    assert!(
        pose.canonical().contains("\"face\":[]"),
        "canonical form carries the empty face array: {}",
        pose.canonical()
    );
    // The plain morph still solves as a morph — it is simply
    // not a face channel, because the rig never declared it
    // one and its name is in no face class.
    let morph = pose
        .morphs
        .iter()
        .find(|(id, _)| id == "smile")
        .map(|(_, weight)| *weight)
        .expect("smile morph present");
    assert_close(morph, 0.75, "plain smile morph weight");
    // And a face pose carries its values in the same field
    // (the empty-array assertion above is not vacuous).
    let mut evaluator = Evaluator::new(rig());
    evaluator.load_clip(&face_clip()).expect("face clip loads");
    let pose = evaluator.evaluate(31);
    assert!(
        pose.canonical()
            .contains("\"face\":[{\"id\":\"Fac_EyeBlink_L\""),
        "face canonical form: {}",
        pose.canonical()
    );
}

#[test]
fn a_rig_declared_face_morph_is_solved_by_declaration_not_name() {
    // The declaration rule, positive side: a morph named
    // "smile" — no Fac_ prefix, no mat. prefix — that the
    // rig declares with "face": true is a face channel, and
    // the face solve produces its values.
    let doc = json!({
        "format": "lumen-rig/1",
        "name": "declared-face-mannequin",
        "nodes": [
            {"id": "root", "parent": null, "translation": [0.0, 0.0, 0.0]},
            {"id": "head", "parent": "root", "translation": [0.0, 1.0, 0.0]}
        ],
        "parameters": [{"id": "bob", "default": [0.0, 0.0]}],
        "morphs": [{"id": "smile", "node": "head", "face": true}],
        "sprites": []
    });
    let rig = Rig::from_value(&doc).expect("declared rig parses");
    assert!(rig.morphs[0].face, "the declaration is parsed");
    let clip = clip_bytes(json!([morph_channel(
        "smile",
        json!([key(0, 0.25, "linear"), key(60, 0.75, "step")])
    )]));
    let mut evaluator = Evaluator::new(rig);
    evaluator.load_clip(&clip).expect("declared clip loads");
    let pose = evaluator.evaluate(30);
    assert_eq!(
        pose.face.len(),
        1,
        "one declared face channel: {:?}",
        pose.face
    );
    assert_close(
        face_value(&pose, "smile"),
        0.5,
        "declared smile at midpoint",
    );
    // Its range is the panel range: an out-of-range key
    // refuses like any Fac_ block.
    let bad = clip_bytes(json!([morph_channel(
        "smile",
        json!([key(0, 1.5, "step")])
    )]));
    let mut evaluator = Evaluator::new(Rig::from_value(&doc).expect("declared rig parses"));
    let error = evaluator
        .load_clip(&bad)
        .expect_err("a declared face morph's range is enforced");
    assert_eq!(error.code(), "TG-FACE-VALUE-RANGE", "{error}");
}

#[test]
fn a_non_boolean_face_declaration_is_a_typed_rig_refusal() {
    let doc = json!({
        "format": "lumen-rig/1",
        "name": "bad-face-declaration",
        "nodes": [{"id": "head", "parent": null, "translation": [0.0, 0.0, 0.0]}],
        "parameters": [],
        "morphs": [{"id": "smile", "node": "head", "face": "yes"}],
        "sprites": []
    });
    let error = Rig::from_value(&doc).expect_err("a string face flag refuses");
    assert_eq!(error.code(), "LMN-RIG-001", "{error}");
}
