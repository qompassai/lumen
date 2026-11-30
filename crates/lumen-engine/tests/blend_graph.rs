//! Blend-graph gates (M6): the C1 worked example — a
//! two-layer graph over a two-body mannequin rig — under
//! the refcheck discipline (twin-run byte-identity plus a
//! pinned sequence digest), and the two-body trial's
//! mechanical measures (mask isolation, transition
//! continuity, gesture distinctness, blend-space ramp).
//!
//! Rigs, clips, and graphs are authored fresh here on the
//! SFW side. The trial's verdict record lives in
//! `fyrox-adaptation-review-20261130/C1-TRIAL-RECORD.md`;
//! numbers printed by the trial test are its evidence.

use lumen_engine::blend::{BlendEvaluator, freeze_graph, parse_graph};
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

fn evaluator(doc: &Value) -> BlendEvaluator {
    let frozen = freeze_graph(doc).expect("graph freezes");
    let graph = parse_graph(to_canonical_json(&frozen).as_bytes()).expect("graph parses");
    BlendEvaluator::new(rig(), clips(), graph).expect("evaluator builds")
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

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

#[test]
fn refcheck_twin_run_byte_identical_and_digest_pinned() {
    let doc = graph_doc();
    let a = evaluator(&doc);
    let b = evaluator(&doc);
    let mut hashes = Vec::new();
    for frame in 0..=120 {
        let hash_a = a.evaluate(frame).hash();
        let hash_b = b.evaluate(frame).hash();
        assert_eq!(hash_a, hash_b, "frame {frame}: twin evaluators agree");
        hashes.push(hash_a);
    }
    // Seek order cannot matter: replay defines the state.
    let mut reversed: Vec<String> = (0..=120)
        .rev()
        .map(|frame| a.evaluate(frame).hash())
        .collect();
    reversed.reverse();
    assert_eq!(hashes, reversed, "evaluation order cannot change a frame");
    let digest = sha256_hex(hashes.join("").as_bytes());
    println!("sequence digest: {digest}");
    assert_eq!(digest, SEQUENCE_DIGEST, "sequence digest is pinned");
}

#[test]
fn trial_two_body_measures() {
    let doc = graph_doc();
    let main = evaluator(&doc);
    let poses: Vec<Pose> = (0..=120).map(|frame| main.evaluate(frame)).collect();

    // --- Mask isolation: with the gesture rule never on,
    // the legs and body B must be bit-identical, while
    // the arm must actually move in the main run
    // (positive control).
    let mut quiet_doc = graph_doc();
    quiet_doc["parameters"][2]["track"] = json!([
        {"frame": 0, "value": false, "interp": "step"}
    ]);
    let quiet = evaluator(&quiet_doc);
    for frame in [55, 70, 90] {
        let main_pose = &poses[frame as usize];
        let quiet_pose = quiet.evaluate(frame);
        for id in [
            "a_leg_l", "a_foot_l", "a_leg_r", "a_foot_r", "b_root", "b_spine", "b_leg_l", "b_hand",
        ] {
            assert_eq!(
                node_pose(main_pose, id).matrix,
                node_pose(&quiet_pose, id).matrix,
                "frame {frame}: mask keeps {id} untouched by the upper layer"
            );
        }
    }
    assert_ne!(
        node_pose(&poses[70], "a_arm").matrix,
        node_pose(&quiet.evaluate(70), "a_arm").matrix,
        "positive control: the gesture moves the arm"
    );
    // The morph rides the same mask: smile is full at the
    // wave plateau, zero in the quiet run.
    let smile = |pose: &Pose| {
        pose.morphs
            .iter()
            .find(|(id, _)| id == "a_smile")
            .map(|(_, v)| *v)
            .unwrap()
    };
    assert!(
        smile(&poses[70]) > 0.9,
        "smile at wave plateau: {}",
        smile(&poses[70])
    );
    assert_eq!(smile(&quiet.evaluate(70)), 0.0);

    // --- Transition continuity: the 12-frame crossfade
    // bounds the arm's per-frame angular step; an
    // instant-switch variant pops.
    let max_step = |ev: &BlendEvaluator| -> f32 {
        (1..=120)
            .map(|frame| {
                quat_step_degrees(
                    node_pose(&ev.evaluate(frame - 1), "a_arm").rotation,
                    node_pose(&ev.evaluate(frame), "a_arm").rotation,
                )
            })
            .fold(0.0f32, f32::max)
    };
    let smooth_max = max_step(&main);
    let mut instant_doc = graph_doc();
    instant_doc["layers"][1]["transitions"][0]["duration"] = json!(0);
    instant_doc["layers"][1]["transitions"][1]["duration"] = json!(0);
    instant_doc["layers"][1]["states"][1]["source"]["switch_frames"] = json!(0);
    let instant = evaluator(&instant_doc);
    let instant_max = max_step(&instant);
    println!("arm max per-frame step: smooth {smooth_max:.2} deg, instant {instant_max:.2} deg");
    assert!(
        smooth_max <= 11.0,
        "crossfade bounds the step: {smooth_max}"
    );
    assert!(instant_max > 12.0, "instant variant pops: {instant_max}");

    // --- Gesture distinctness + directedness: the wave
    // raises the hand (oscillating); the point holds it
    // low and toward body B.
    let hand = |frame: i64| node_pose(&poses[frame as usize], "a_hand").translation;
    let chest_b = |frame: i64| node_pose(&poses[frame as usize], "b_chest").translation;
    let mean = |range: std::ops::RangeInclusive<i64>, f: &dyn Fn(i64) -> f32| -> f32 {
        let values: Vec<f32> = range.clone().map(f).collect();
        values.iter().sum::<f32>() / values.len() as f32
    };
    let wave_y = mean(63..=71, &|f| hand(f)[1]);
    let point_y = mean(85..=94, &|f| hand(f)[1]);
    let wave_dist = mean(63..=71, &|f| distance(hand(f), chest_b(f)));
    let point_dist = mean(85..=94, &|f| distance(hand(f), chest_b(f)));
    let oscillation = |range: std::ops::RangeInclusive<i64>| -> f32 {
        range.clone().map(|f| hand(f)[1]).fold(f32::MIN, f32::max)
            - range.map(|f| hand(f)[1]).fold(f32::MAX, f32::min)
    };
    let wave_oscillation = oscillation(63..=71);
    let point_oscillation = oscillation(85..=94);
    println!(
        "hand: wave y {wave_y:.3} vs point y {point_y:.3}; \
         wave dist {wave_dist:.3} vs point dist {point_dist:.3}; \
         oscillation wave {wave_oscillation:.3} vs point {point_oscillation:.3}"
    );
    assert!(wave_y > point_y + 0.1, "wave reads higher than point");
    assert!(point_dist < wave_dist - 0.1, "point reaches toward B");
    assert!(
        wave_oscillation > 0.02 && wave_oscillation > 3.0 * point_oscillation,
        "the wave oscillates, the point holds: {wave_oscillation} vs {point_oscillation}"
    );

    // --- Blend-space ramp: the legs are at rest while
    // speed is low and at full swing once it saturates.
    let leg_angle =
        |frame: i64| quat_angle_degrees(node_pose(&poses[frame as usize], "a_leg_l").rotation);
    let early = (0..=10).map(leg_angle).fold(0.0f32, f32::max);
    let late = (100..=120).map(leg_angle).fold(0.0f32, f32::max);
    println!("leg swing: early max {early:.2} deg, late max {late:.2} deg");
    assert!(early <= 3.0, "legs quiet at low speed: {early}");
    assert!(late >= 15.0, "legs at full swing at speed 1: {late}");
}
