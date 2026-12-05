//! Blend-graph builder gates (Commission C-10): the C1
//! worked example authored through the builder API
//! (`lumen_engine::blend_build`) instead of hand-written
//! JSON. The gate of the commission: the builder-authored
//! graph is byte-identical in canonical form to the
//! hand-written document of `tests/blend_graph.rs`, and
//! reproduces the C1 trial's mechanical results — the
//! pinned sequence digest and the trial measures — exactly.
//!
//! The rig/clips helpers below are the C1 test's own,
//! carried over unchanged (the trial's rig and clips are
//! inputs of record; only the graph's authoring surface
//! changes). The hand-written `graph_doc()` is likewise
//! carried over as the comparison of record.

use lumen_engine::blend::{BlendEvaluator, canonical_bytes, parse_graph};
use lumen_engine::blend_build::{
    GraphBuilder, LayerArg, MaskArg, ParameterArg, SourceArg, TrackKeyArg, WeightArg,
};
use lumen_engine::canonical::{sha256_hex, to_canonical_json};
use lumen_engine::clip::{Clip, freeze_document, parse_clip};
use lumen_engine::eval::Pose;
use lumen_engine::rig::Rig;
use serde_json::{Value, json};

const RIG_HASH: &str = "c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1";

/// The pinned sequence digest of the worked example:
/// SHA-256 over the concatenated per-frame pose hashes
/// for frames 0..=120. Recorded in C1-TRIAL-RECORD.md.
const SEQUENCE_DIGEST: &str = "a1fc3459ab9c712a7877903c8116fb06dbd9b489f39e8b5e8b8759caff624453";

fn quat(axis: char, degrees: f64) -> [f64; 4] {
    let half = (degrees / 2.0).to_radians();
    let (s, c) = (half.sin(), half.cos());
    match axis {
        'x' => [s, 0.0, 0.0, c],
        'y' => [0.0, s, 0.0, c],
        _ => [0.0, 0.0, s, c],
    }
}

fn node(id: &str, parent: Option<&str>, translation: [f64; 3]) -> Value {
    json!({"id": id, "parent": parent, "translation": translation})
}

fn rig() -> Rig {
    let doc = json!({
        "format": "lumen-rig/1",
        "name": "two-body-mannequin",
        "nodes": [
            node("a_root", None, [-0.45, 0.0, 0.0]),
            node("a_spine", Some("a_root"), [0.0, 0.5, 0.0]),
            node("a_chest", Some("a_spine"), [0.0, 0.4, 0.0]),
            node("a_head", Some("a_chest"), [0.0, 0.35, 0.0]),
            node("a_arm", Some("a_chest"), [0.25, 0.25, 0.0]),
            node("a_hand", Some("a_arm"), [0.3, 0.0, 0.0]),
            node("a_leg_l", Some("a_root"), [-0.12, -0.05, 0.0]),
            node("a_foot_l", Some("a_leg_l"), [0.0, -0.5, 0.0]),
            node("a_leg_r", Some("a_root"), [0.12, -0.05, 0.0]),
            node("a_foot_r", Some("a_leg_r"), [0.0, -0.5, 0.0]),
            node("b_root", None, [0.45, 0.0, 0.0]),
            node("b_spine", Some("b_root"), [0.0, 0.5, 0.0]),
            node("b_chest", Some("b_spine"), [0.0, 0.4, 0.0]),
            node("b_head", Some("b_chest"), [0.0, 0.35, 0.0]),
            node("b_arm", Some("b_chest"), [-0.25, 0.25, 0.0]),
            node("b_hand", Some("b_arm"), [-0.3, 0.0, 0.0]),
            node("b_leg_l", Some("b_root"), [-0.12, -0.05, 0.0]),
            node("b_foot_l", Some("b_leg_l"), [0.0, -0.5, 0.0]),
            node("b_leg_r", Some("b_root"), [0.12, -0.05, 0.0]),
            node("b_foot_r", Some("b_leg_r"), [0.0, -0.5, 0.0])
        ],
        "parameters": [
            {"id": "sway", "default": [0.0, 0.0],
             "bind": {"field": "translation_xy", "node": "a_root"}}
        ],
        "morphs": [
            {"id": "a_smile", "node": "a_head"},
            {"id": "b_smile", "node": "b_head"}
        ],
        "sprites": []
    });
    Rig::from_value(&doc).expect("two-body rig parses")
}

fn rot_channel(name: &str, keys: &[(i64, [f64; 4])]) -> Value {
    let keys: Vec<Value> = keys
        .iter()
        .enumerate()
        .map(|(index, (frame, value))| {
            json!({"frame": frame, "value": value,
                   "interp": if index + 1 == keys.len() { "step" } else { "linear" }})
        })
        .collect();
    json!({"target": {"kind": "joint", "name": name, "property": "rotation"},
           "keys": keys})
}

fn translation_channel(name: &str, keys: &[(i64, [f64; 3])]) -> Value {
    let keys: Vec<Value> = keys
        .iter()
        .enumerate()
        .map(|(index, (frame, value))| {
            json!({"frame": frame, "value": value,
                   "interp": if index + 1 == keys.len() { "step" } else { "linear" }})
        })
        .collect();
    json!({"target": {"kind": "joint", "name": name, "property": "translation"},
           "keys": keys})
}

fn morph_channel(name: &str, keys: &[(i64, f64)]) -> Value {
    let keys: Vec<Value> = keys
        .iter()
        .enumerate()
        .map(|(index, (frame, value))| {
            json!({"frame": frame, "value": value,
                   "interp": if index + 1 == keys.len() { "step" } else { "linear" }})
        })
        .collect();
    json!({"target": {"kind": "morph", "name": name, "property": "weight"},
           "keys": keys})
}

fn clip(name: &str, channels: Vec<Value>) -> Clip {
    let doc = json!({
        "format": "torogao-motion-clip/2",
        "name": name,
        "rig": RIG_HASH,
        "rate": {"num": 60, "den": 1},
        "range": {"start": 0, "end": 120},
        "loop": null,
        "channels": channels,
        "op_log": [{"seq": 0, "actor": "agent", "session": "blend-c1", "op": "author"}]
    });
    let frozen = freeze_document(&doc, "blend-c1 test", "tier2-1e-6").expect("clip freezes");
    parse_clip(to_canonical_json(&frozen).as_bytes()).expect("clip parses")
}

fn clips() -> Vec<Clip> {
    let x = |d: f64| quat('x', d);
    let y = |d: f64| quat('y', d);
    let z = |d: f64| quat('z', d);
    let idle = clip(
        "loco_idle",
        vec![
            rot_channel("a_spine", &[(0, x(2.0)), (60, x(4.0)), (120, x(2.0))]),
            rot_channel("b_spine", &[(0, x(3.0)), (60, x(2.0)), (120, x(3.0))]),
            rot_channel("a_chest", &[(0, x(1.0)), (60, x(2.0)), (120, x(1.0))]),
            rot_channel("b_chest", &[(0, x(2.0)), (60, x(1.0)), (120, x(2.0))]),
        ],
    );
    let swing = |phase: f64| -> Vec<(i64, [f64; 4])> {
        (0..=8)
            .map(|i| {
                let frame = (i * 15) as i64;
                let angle = [18.0, 0.0, -18.0, 0.0][i % 4] * phase;
                (frame, x(angle))
            })
            .collect()
    };
    let step = clip(
        "loco_step",
        vec![
            rot_channel("a_leg_l", &swing(1.0)),
            rot_channel("a_leg_r", &swing(-1.0)),
            rot_channel("b_leg_l", &swing(1.0)),
            rot_channel("b_leg_r", &swing(-1.0)),
            translation_channel(
                "a_root",
                &[
                    (0, [-0.45, 0.02, 0.0]),
                    (15, [-0.45, 0.0, 0.0]),
                    (30, [-0.45, 0.02, 0.0]),
                    (45, [-0.45, 0.0, 0.0]),
                    (60, [-0.45, 0.02, 0.0]),
                    (75, [-0.45, 0.0, 0.0]),
                    (90, [-0.45, 0.02, 0.0]),
                    (105, [-0.45, 0.0, 0.0]),
                    (120, [-0.45, 0.02, 0.0]),
                ],
            ),
            translation_channel(
                "b_root",
                &[
                    (0, [0.45, 0.02, 0.0]),
                    (15, [0.45, 0.0, 0.0]),
                    (30, [0.45, 0.02, 0.0]),
                    (45, [0.45, 0.0, 0.0]),
                    (60, [0.45, 0.02, 0.0]),
                    (75, [0.45, 0.0, 0.0]),
                    (90, [0.45, 0.02, 0.0]),
                    (105, [0.45, 0.0, 0.0]),
                    (120, [0.45, 0.02, 0.0]),
                ],
            ),
            rot_channel("a_spine", &[(0, x(3.0)), (120, x(3.0))]),
            rot_channel("b_spine", &[(0, x(3.0)), (120, x(3.0))]),
        ],
    );
    let wave = clip(
        "gesture_wave",
        vec![
            rot_channel(
                "a_arm",
                &[
                    (0, z(0.0)),
                    (20, z(50.0)),
                    (30, z(58.0)),
                    (40, z(42.0)),
                    (50, z(58.0)),
                    (60, z(42.0)),
                    (70, z(58.0)),
                    (80, z(42.0)),
                    (90, z(58.0)),
                    (100, z(50.0)),
                    (120, z(0.0)),
                ],
            ),
            rot_channel(
                "a_hand",
                &[(0, z(0.0)), (20, z(10.0)), (100, z(10.0)), (120, z(0.0))],
            ),
            rot_channel(
                "a_head",
                &[(0, y(0.0)), (20, y(-25.0)), (100, y(-25.0)), (120, y(0.0))],
            ),
            morph_channel("a_smile", &[(0, 0.0), (20, 1.0), (100, 1.0), (120, 0.0)]),
        ],
    );
    let point = clip(
        "gesture_point",
        vec![
            rot_channel(
                "a_arm",
                &[(0, x(0.0)), (20, x(-35.0)), (100, x(-35.0)), (120, x(0.0))],
            ),
            rot_channel(
                "a_hand",
                &[(0, x(0.0)), (20, x(10.0)), (100, x(10.0)), (120, x(0.0))],
            ),
            rot_channel(
                "a_head",
                &[(0, y(0.0)), (20, y(-25.0)), (100, y(-25.0)), (120, y(0.0))],
            ),
            morph_channel("a_smile", &[(0, 0.3), (120, 0.3)]),
        ],
    );
    let upper_rest = clip(
        "upper_rest",
        vec![
            rot_channel("a_chest", &[(0, x(1.0)), (120, x(1.0))]),
            rot_channel("a_arm", &[(0, z(0.0)), (120, z(0.0))]),
        ],
    );
    vec![idle, step, wave, point, upper_rest]
}

fn graph_doc() -> Value {
    json!({
        "format": "lumen-blend-graph/1",
        "name": "two-body-worked-example",
        "rig": RIG_HASH,
        "rate": {"num": 60, "den": 1},
        "range": {"start": 0, "end": 120},
        "parameters": [
            {"name": "speed", "type": "weight", "default": 0.0,
             "track": [
                 {"frame": 0, "value": 0.0, "interp": "linear"},
                 {"frame": 40, "value": 1.0, "interp": "step"}
             ]},
            {"name": "upper_mix", "type": "weight", "default": 1.0},
            {"name": "wave_on", "type": "rule", "default": false,
             "track": [
                 {"frame": 0, "value": false, "interp": "step"},
                 {"frame": 50, "value": true, "interp": "step"},
                 {"frame": 95, "value": false, "interp": "step"}
             ]},
            {"name": "gesture_sel", "type": "index", "default": 0,
             "track": [
                 {"frame": 0, "value": 0, "interp": "step"},
                 {"frame": 72, "value": 1, "interp": "step"}
             ]}
        ],
        "layers": [
            {"name": "base", "weight": 1.0, "initial": "locomotion",
             "states": [
                 {"name": "locomotion",
                  "source": {"node": "blend_space", "parameter": "speed",
                             "points": [
                                 {"at": 0.0, "source": {"node": "clip", "clip": "loco_idle"}},
                                 {"at": 1.0, "source": {"node": "clip", "clip": "loco_step"}}
                             ]}}
             ]},
            {"name": "upper", "weight": {"parameter": "upper_mix"},
             "mask": [
                 {"kind": "joint", "name": "a_spine", "subtree": true},
                 {"kind": "morph", "name": "a_smile"}
             ],
             "initial": "rest",
             "states": [
                 {"name": "rest", "source": {"node": "clip", "clip": "upper_rest"}},
                 {"name": "gesture",
                  "source": {"node": "blend_by_index", "index": "gesture_sel",
                             "switch_frames": 10,
                             "inputs": [
                                 {"node": "clip", "clip": "gesture_wave"},
                                 {"node": "clip", "clip": "gesture_point"}
                             ]}}
             ],
             "transitions": [
                 {"from": "rest", "to": "gesture", "rule": "wave_on", "duration": 12},
                 {"from": "gesture", "to": "rest", "rule": "wave_on",
                  "invert": true, "duration": 12}
             ]}
        ]
    })
}

fn node_pose<'a>(pose: &'a Pose, id: &str) -> &'a lumen_engine::eval::PoseNode {
    pose.nodes
        .iter()
        .find(|n| n.id == id)
        .unwrap_or_else(|| panic!("node {id} in pose"))
}

fn quat_angle_degrees(q: [f32; 4]) -> f32 {
    let w = q[3].abs().clamp(0.0, 1.0);
    2.0 * w.acos() * 180.0 / std::f32::consts::PI
}

fn quat_step_degrees(a: [f32; 4], b: [f32; 4]) -> f32 {
    let dot = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3])
        .abs()
        .clamp(0.0, 1.0);
    2.0 * dot.acos() * 180.0 / std::f32::consts::PI
}

/// The worked example, authored through the builder API —
/// the same graph as `graph_doc()`, no hand-written JSON.
fn builder_graph() -> GraphBuilder {
    GraphBuilder::new("two-body-worked-example", RIG_HASH)
        .rate(60, 1)
        .range(0, 120)
        .parameter(ParameterArg::weight("speed", 0.0).track(vec![
            TrackKeyArg::linear_weight(0, 0.0),
            TrackKeyArg::step_weight(40, 1.0),
        ]))
        .parameter(ParameterArg::weight("upper_mix", 1.0))
        .parameter(ParameterArg::rule("wave_on", false).track(vec![
            TrackKeyArg::step_rule(0, false),
            TrackKeyArg::step_rule(50, true),
            TrackKeyArg::step_rule(95, false),
        ]))
        .parameter(ParameterArg::index("gesture_sel", 0).track(vec![
            TrackKeyArg::step_index(0, 0),
            TrackKeyArg::step_index(72, 1),
        ]))
        .layer(LayerArg::new("base", "locomotion").state(
            "locomotion",
            SourceArg::blend_space(
                "speed",
                vec![
                    (0.0, SourceArg::clip("loco_idle")),
                    (1.0, SourceArg::clip("loco_step")),
                ],
            ),
        ))
        .layer(
            LayerArg::new("upper", "rest")
                .weight(WeightArg::parameter("upper_mix"))
                .mask(vec![
                    MaskArg::joint("a_spine").subtree(),
                    MaskArg::morph("a_smile"),
                ])
                .state("rest", SourceArg::clip("upper_rest"))
                .state(
                    "gesture",
                    SourceArg::blend_by_index(
                        "gesture_sel",
                        vec![
                            SourceArg::clip("gesture_wave"),
                            SourceArg::clip("gesture_point"),
                        ],
                    )
                    .switch_frames(10),
                )
                .transition("rest", "gesture", "wave_on", 12)
                .transition_inverted("gesture", "rest", "wave_on", 12),
        )
}

/// The worked example with the gesture rule never on,
/// authored through the builder API (the mask-isolation
/// comparison of record).
fn builder_quiet_graph() -> GraphBuilder {
    GraphBuilder::new("two-body-worked-example", RIG_HASH)
        .rate(60, 1)
        .range(0, 120)
        .parameter(ParameterArg::weight("speed", 0.0).track(vec![
            TrackKeyArg::linear_weight(0, 0.0),
            TrackKeyArg::step_weight(40, 1.0),
        ]))
        .parameter(ParameterArg::weight("upper_mix", 1.0))
        .parameter(
            ParameterArg::rule("wave_on", false).track(vec![TrackKeyArg::step_rule(0, false)]),
        )
        .parameter(ParameterArg::index("gesture_sel", 0).track(vec![
            TrackKeyArg::step_index(0, 0),
            TrackKeyArg::step_index(72, 1),
        ]))
        .layer(LayerArg::new("base", "locomotion").state(
            "locomotion",
            SourceArg::blend_space(
                "speed",
                vec![
                    (0.0, SourceArg::clip("loco_idle")),
                    (1.0, SourceArg::clip("loco_step")),
                ],
            ),
        ))
        .layer(
            LayerArg::new("upper", "rest")
                .weight(WeightArg::parameter("upper_mix"))
                .mask(vec![
                    MaskArg::joint("a_spine").subtree(),
                    MaskArg::morph("a_smile"),
                ])
                .state("rest", SourceArg::clip("upper_rest"))
                .state(
                    "gesture",
                    SourceArg::blend_by_index(
                        "gesture_sel",
                        vec![
                            SourceArg::clip("gesture_wave"),
                            SourceArg::clip("gesture_point"),
                        ],
                    )
                    .switch_frames(10),
                )
                .transition("rest", "gesture", "wave_on", 12)
                .transition_inverted("gesture", "rest", "wave_on", 12),
        )
}

fn builder_evaluator(builder: &GraphBuilder) -> BlendEvaluator {
    let frozen = builder.freeze().expect("builder graph freezes");
    let graph = parse_graph(to_canonical_json(&frozen).as_bytes()).expect("graph parses");
    BlendEvaluator::new(rig(), clips(), graph).expect("evaluator builds")
}

#[test]
fn builder_document_is_byte_identical_to_the_handwritten_document() {
    let built = builder_graph().build().expect("builder graph builds");
    assert_eq!(
        canonical_bytes(&built),
        canonical_bytes(&graph_doc()),
        "the builder surface and the hand-written surface emit the same document"
    );
}

#[test]
fn builder_graph_reproduces_the_pinned_sequence_digest() {
    let a = builder_evaluator(&builder_graph());
    let b = builder_evaluator(&builder_graph());
    let mut hashes = Vec::new();
    for frame in 0..=120 {
        let hash_a = a.evaluate(frame).hash();
        let hash_b = b.evaluate(frame).hash();
        assert_eq!(hash_a, hash_b, "frame {frame}: twin evaluators agree");
        hashes.push(hash_a);
    }
    let digest = sha256_hex(hashes.join("").as_bytes());
    println!("builder sequence digest: {digest}");
    assert_eq!(
        digest, SEQUENCE_DIGEST,
        "the builder-authored graph reproduces the C1 trial's mechanical results"
    );
}

#[test]
fn builder_graph_reproduces_the_trial_measures() {
    let main = builder_evaluator(&builder_graph());
    let quiet = builder_evaluator(&builder_quiet_graph());
    let poses: Vec<Pose> = (0..=120).map(|frame| main.evaluate(frame)).collect();

    // Mask isolation (bit-identical legs / body B, arm
    // moves — positive control), as in the C1 trial.
    for frame in [55, 70, 90] {
        let quiet_pose = quiet.evaluate(frame);
        for id in [
            "a_leg_l", "a_foot_l", "a_leg_r", "a_foot_r", "b_root", "b_spine", "b_leg_l", "b_hand",
        ] {
            assert_eq!(
                node_pose(&poses[frame as usize], id).matrix,
                node_pose(&quiet_pose, id).matrix,
                "frame {frame}: mask keeps {id} untouched"
            );
        }
    }
    assert_ne!(
        node_pose(&poses[70], "a_arm").matrix,
        node_pose(&quiet.evaluate(70), "a_arm").matrix,
        "positive control: the gesture moves the arm"
    );

    // Transition continuity: the crossfade bounds the
    // arm's per-frame angular step (C1 measured 9.58 deg).
    let smooth_max = (1..=120)
        .map(|frame| {
            quat_step_degrees(
                node_pose(&poses[(frame - 1) as usize], "a_arm").rotation,
                node_pose(&poses[frame as usize], "a_arm").rotation,
            )
        })
        .fold(0.0f32, f32::max);
    println!("builder arm max per-frame step: {smooth_max:.2} deg");
    assert!(
        smooth_max <= 11.0,
        "crossfade bounds the step: {smooth_max}"
    );

    // Blend-space ramp: legs quiet at low speed, full
    // swing at speed 1 (C1 measured 1.68 -> 18.00 deg).
    let leg_angle =
        |frame: i64| quat_angle_degrees(node_pose(&poses[frame as usize], "a_leg_l").rotation);
    let early = (0..=10).map(leg_angle).fold(0.0f32, f32::max);
    let late = (100..=120).map(leg_angle).fold(0.0f32, f32::max);
    println!("builder leg swing: early max {early:.2} deg, late max {late:.2} deg");
    assert!(early <= 3.0, "legs quiet at low speed: {early}");
    assert!(late >= 15.0, "legs at full swing at speed 1: {late}");
}

#[test]
fn builder_frozen_graph_corrupted_after_freeze_is_refused() {
    // Planted control, builder surface: a frozen
    // builder-authored graph whose body is edited after
    // freezing must refuse with the format's own code.
    let mut frozen = builder_graph().freeze().expect("builder graph freezes");
    frozen["name"] = json!("tampered-after-freeze");
    let error =
        parse_graph(to_canonical_json(&frozen).as_bytes()).expect_err("corrupted freeze refuses");
    assert_eq!(error.code(), "LMN-BLD-FREEZE-MISMATCH");
}
