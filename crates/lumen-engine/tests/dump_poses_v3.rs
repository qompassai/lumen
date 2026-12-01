//! HAND-SEGMENT PROOF (v3, 2026-11-30): extends the v2
//! believability harness with a wrist node distal to
//! `a_hand`/`b_hand` (finding F2 of VERDICT-PACK-V2).
//! Baseline controls assert the v2 sequence digest and
//! per-node bit-identity; the wrist variant of
//! `gesture_point` is the proof clip. Original header:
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
use lumen_engine::eval::PoseNode;
use lumen_engine::rig::Rig;
use serde_json::{Value, json};

const RIG_HASH: &str = "c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1";

/// The v2 gate's main-variant sequence digest
/// (VERDICT-PACK-V2.md pin): the baseline this lane
/// must reproduce on the unextended rig.
const V2_MAIN_DIGEST: &str = "26cb2426c667173bb81305f71d9d1936db9e24c0d333fe37a465042e68f88fd7";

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
    rig_with(false)
}

#[allow(dead_code)]
fn rig_body(extended: bool) -> Rig {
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
    let mut doc = doc;
    if extended {
        let nodes = doc["nodes"].as_array_mut().expect("nodes array");
        let pos_a = nodes
            .iter()
            .position(|n| n["id"] == "a_hand")
            .expect("a_hand present");
        nodes.insert(pos_a + 1, node("a_wrist", Some("a_hand"), [0.3, 0.0, 0.0]));
        let pos_b = nodes
            .iter()
            .position(|n| n["id"] == "b_hand")
            .expect("b_hand present");
        nodes.insert(pos_b + 1, node("b_wrist", Some("b_hand"), [-0.3, 0.0, 0.0]));
    }
    Rig::from_value(&doc).expect("two-body rig parses")
}

fn rig_extended() -> Rig {
    rig_with(true)
}

fn rig_with(extended: bool) -> Rig {
    rig_body(extended)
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
        "op_log": [{"seq": 0, "actor": "agent", "session": "blend-believability-v2", "op": "author-v2-rest-pose"}]
    });
    let frozen =
        freeze_document(&doc, "blend-believability v2", "tier2-1e-6").expect("clip freezes");
    println!(
        "clip {} frozen sha256 {}",
        name,
        sha256_hex(to_canonical_json(&frozen).as_bytes())
    );
    parse_clip(to_canonical_json(&frozen).as_bytes()).expect("clip parses")
}

fn clips_wrist(wrist: bool) -> Vec<Clip> {
    clips_mode(if wrist { 2 } else { 0 })
}

fn clips_flat() -> Vec<Clip> {
    clips_mode(1)
}

fn clips_mode(mode: u8) -> Vec<Clip> {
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
                    (0, [-0.02617694789317765, 0.0, 0.0, 0.9996573249864164]),
                    (
                        20,
                        [
                            0.1805563077168877,
                            0.030917139603360146,
                            0.9093366121147908,
                            0.3735645541134567,
                        ],
                    ),
                    (
                        30,
                        [
                            0.18108039132415502,
                            0.0401104476799744,
                            0.9224538548537676,
                            0.3386442521736152,
                        ],
                    ),
                    (
                        40,
                        [
                            0.17867979169177395,
                            0.024321456355823116,
                            0.8947870627038627,
                            0.40845821232962093,
                        ],
                    ),
                    (
                        50,
                        [
                            0.18108039132415502,
                            0.0401104476799744,
                            0.9224538548537676,
                            0.3386442521736152,
                        ],
                    ),
                    (
                        60,
                        [
                            0.18197436128962477,
                            0.017090650973402365,
                            0.8949543734016724,
                            0.4070011191775258,
                        ],
                    ),
                    (
                        70,
                        [
                            0.1840286882704725,
                            0.03205909177404838,
                            0.9227687559634249,
                            0.3370511527139248,
                        ],
                    ),
                    (
                        80,
                        [
                            0.182237414222193,
                            0.016512136959820484,
                            0.894965234047946,
                            0.40688340349064905,
                        ],
                    ),
                    (
                        90,
                        [
                            0.1840286882704725,
                            0.03205909177404838,
                            0.9227687559634249,
                            0.3370511527139248,
                        ],
                    ),
                    (
                        100,
                        [
                            0.18204523347472842,
                            0.02728902964939473,
                            0.9094527214289116,
                            0.37284123875380626,
                        ],
                    ),
                    (120, [-0.03489949879296546, 0.0, 0.0, 0.9993908269460952]),
                ],
            ),
            rot_channel(
                "a_hand",
                &[
                    (0, [0.0, 0.0, 0.0, 1.0]),
                    (
                        20,
                        [
                            0.532275242387493,
                            -0.5685657245463333,
                            0.08031986199601358,
                            0.6220649507739365,
                        ],
                    ),
                    (
                        30,
                        [
                            0.5749041734081054,
                            -0.5357787545283297,
                            0.09747880148099708,
                            0.6106752007866729,
                        ],
                    ),
                    (
                        40,
                        [
                            0.48788109143949854,
                            -0.5994671220877854,
                            0.06289455238957915,
                            0.631391705228463,
                        ],
                    ),
                    (
                        50,
                        [
                            0.5749041734081054,
                            -0.5357787545283297,
                            0.09747880148099708,
                            0.6106752007866729,
                        ],
                    ),
                    (
                        60,
                        [
                            0.48788109143949854,
                            -0.5994671220877854,
                            0.06289455238957915,
                            0.631391705228463,
                        ],
                    ),
                    (
                        70,
                        [
                            0.5749041734081054,
                            -0.5357787545283297,
                            0.09747880148099708,
                            0.6106752007866729,
                        ],
                    ),
                    (
                        80,
                        [
                            0.48788109143949854,
                            -0.5994671220877854,
                            0.06289455238957915,
                            0.631391705228463,
                        ],
                    ),
                    (
                        90,
                        [
                            0.5749041734081054,
                            -0.5357787545283297,
                            0.09747880148099708,
                            0.6106752007866729,
                        ],
                    ),
                    (
                        100,
                        [
                            0.532275242387493,
                            -0.5685657245463333,
                            0.08031986199601358,
                            0.6220649507739365,
                        ],
                    ),
                    (120, [0.0, 0.0, 0.0, 1.0]),
                ],
            ),
            rot_channel(
                "a_head",
                &[(0, y(0.0)), (20, y(-25.0)), (100, y(-25.0)), (120, y(0.0))],
            ),
            morph_channel("a_smile", &[(0, 0.0), (20, 1.0), (100, 1.0), (120, 0.0)]),
        ],
    );
    let mut point_channels = vec![
        rot_channel(
            "a_arm",
            &[
                (0, [-0.02617694789317765, 0.0, 0.0, 0.9996573249864164]),
                (
                    20,
                    [
                        0.094110751351254,
                        0.0241828332392604,
                        0.659565607986078,
                        0.7453398995214062,
                    ],
                ),
                (
                    100,
                    [
                        0.09708358959067144,
                        0.02155125628872432,
                        0.6596568380710537,
                        0.7449585062073374,
                    ],
                ),
                (120, [-0.03489949879296546, 0.0, 0.0, 0.9993908269460952]),
            ],
        ),
        rot_channel(
            "a_hand",
            &[
                (0, [0.0, 0.0, 0.0, 1.0]),
                (
                    20,
                    [
                        -0.013917614058654347,
                        0.012628640670290722,
                        -0.2719631942240906,
                        0.9621241283956893,
                    ],
                ),
                (
                    100,
                    [
                        -0.013917614058654347,
                        0.012628640670290722,
                        -0.2719631942240906,
                        0.9621241283956893,
                    ],
                ),
                (120, [0.0, 0.0, 0.0, 1.0]),
            ],
        ),
        rot_channel(
            "a_head",
            &[(0, y(0.0)), (20, y(-25.0)), (100, y(-25.0)), (120, y(0.0))],
        ),
        morph_channel("a_smile", &[(0, 0.3), (120, 0.3)]),
    ];
    if mode > 0 {
        let w = if mode == 1 {
            [0.0, 0.0, 0.0, 1.0]
        } else {
            [
                -0.22677355768579693,
                0.7293327288891087,
                -0.0346473874851867,
                0.6445518463600456,
            ]
        };
        point_channels.push(rot_channel(
            "a_wrist",
            &[
                (0, [0.0, 0.0, 0.0, 1.0]),
                (20, w),
                (100, w),
                (120, [0.0, 0.0, 0.0, 1.0]),
            ],
        ));
    }
    let point = clip("gesture_point", point_channels);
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

fn evaluator_rc(doc: &Value, rig: Rig, clip_set: Vec<Clip>) -> BlendEvaluator {
    let frozen = freeze_graph(doc).expect("graph freezes");
    let graph = parse_graph(to_canonical_json(&frozen).as_bytes()).expect("graph parses");
    BlendEvaluator::new(rig, clip_set, graph).expect("evaluator builds")
}

fn variant_docs() -> Vec<(&'static str, Value)> {
    let mut variants: Vec<(&str, Value)> = vec![("main", graph_doc())];
    let mut instant = graph_doc();
    instant["layers"][1]["transitions"][0]["duration"] = json!(0);
    instant["layers"][1]["transitions"][1]["duration"] = json!(0);
    instant["layers"][1]["states"][1]["source"]["switch_frames"] = json!(0);
    variants.push(("instant", instant));
    let mut quiet = graph_doc();
    quiet["parameters"][2]["track"] = json!([{"frame": 0, "value": false, "interp": "step"}]);
    variants.push(("quiet", quiet));
    variants
}

fn digest_of(ev: &BlendEvaluator) -> String {
    let hashes: Vec<String> = (0..=120).map(|f| ev.evaluate(f).hash()).collect();
    sha256_hex(hashes.join("").as_bytes())
}

fn tbits(n: &PoseNode) -> Vec<u32> {
    (0..3).map(|i| n.translation[i].to_bits()).collect()
}

fn rbits(n: &PoseNode) -> Vec<u32> {
    (0..4).map(|i| n.rotation[i].to_bits()).collect()
}

/// CONTROL 1 (baseline): the unextended rig + v2 clips
/// reproduce the v2 gate's pinned main digest exactly.
#[test]
fn baseline_v2_digest_reproduces() {
    let doc = graph_doc();
    let ev = evaluator_rc(&doc, rig(), clips_wrist(false));
    assert_eq!(digest_of(&ev), V2_MAIN_DIGEST, "v2 main digest reproduces");
}

/// CONTROL 2 (backwards compatibility): on the extended
/// rig, with no wrist channel anywhere, every pre-existing
/// node's world transform is bit-identical to the
/// unextended baseline at every frame, and the wrist
/// nodes ride their parents rigidly (world rotation equal
/// to the parent hand node's, world position offset by
/// the parent's rotated rest offset).
#[test]
fn extended_rig_no_wrist_channel_bit_identical() {
    let doc = graph_doc();
    let base = evaluator_rc(&doc, rig(), clips_wrist(false));
    let ext = evaluator_rc(&doc, rig_extended(), clips_wrist(false));
    for frame in 0..=120i64 {
        let pb = base.evaluate(frame);
        let pe = ext.evaluate(frame);
        for nb in &pb.nodes {
            let ne = pe
                .nodes
                .iter()
                .find(|n| n.id == nb.id)
                .expect("node survives extension");
            assert_eq!(
                tbits(nb),
                tbits(ne),
                "frame {frame} node {} translation bit-identical",
                nb.id
            );
            assert_eq!(
                rbits(nb),
                rbits(ne),
                "frame {frame} node {} rotation bit-identical",
                nb.id
            );
        }
        for (wrist_id, hand_id, off) in [
            ("a_wrist", "a_hand", [0.3f32, 0.0, 0.0]),
            ("b_wrist", "b_hand", [-0.3f32, 0.0, 0.0]),
        ] {
            let w = pe.nodes.iter().find(|n| n.id == wrist_id).unwrap();
            let h = pe.nodes.iter().find(|n| n.id == hand_id).unwrap();
            assert_eq!(
                rbits(w),
                rbits(h),
                "frame {frame}: {wrist_id} rides {hand_id} rigidly (rotation)"
            );
            // expected wrist origin: hand origin + hand world rotation * offset
            let q = [h.rotation[0], h.rotation[1], h.rotation[2], h.rotation[3]];
            let rot = |v: [f32; 3]| -> [f32; 3] {
                let [x, y, z, w] = q;
                let uv = [
                    y * v[2] - z * v[1],
                    z * v[0] - x * v[2],
                    x * v[1] - y * v[0],
                ];
                let uuv = [
                    y * uv[2] - z * uv[1],
                    z * uv[0] - x * uv[2],
                    x * uv[1] - y * uv[0],
                ];
                [
                    v[0] + 2.0 * (w * uv[0] + uuv[0]),
                    v[1] + 2.0 * (w * uv[1] + uuv[1]),
                    v[2] + 2.0 * (w * uv[2] + uuv[2]),
                ]
            };
            let o = rot(off);
            for i in 0..3 {
                let want = h.translation[i] + o[i];
                assert!(
                    (w.translation[i] - want).abs() < 1e-6,
                    "frame {frame}: {wrist_id} origin offset by rotated rest offset"
                );
            }
        }
    }
}

/// CONTROL 3 (flat channel): a wrist channel whose keys
/// are all identity changes nothing either — every
/// pre-existing node stays bit-identical to baseline and
/// the wrist rides its parent rigidly.
#[test]
fn flat_wrist_channel_bit_identical() {
    let doc = graph_doc();
    let base = evaluator_rc(&doc, rig(), clips_wrist(false));
    let ext = evaluator_rc(&doc, rig_extended(), clips_flat());
    for frame in 0..=120i64 {
        let pb = base.evaluate(frame);
        let pe = ext.evaluate(frame);
        for nb in &pb.nodes {
            let ne = pe.nodes.iter().find(|n| n.id == nb.id).unwrap();
            assert_eq!(
                tbits(nb),
                tbits(ne),
                "frame {frame} node {} translation bit-identical (flat)",
                nb.id
            );
            assert_eq!(
                rbits(nb),
                rbits(ne),
                "frame {frame} node {} rotation bit-identical (flat)",
                nb.id
            );
        }
        let w = pe.nodes.iter().find(|n| n.id == "a_wrist").unwrap();
        let h = pe.nodes.iter().find(|n| n.id == "a_hand").unwrap();
        assert_eq!(
            rbits(w),
            rbits(h),
            "frame {frame}: flat wrist rides rigidly"
        );
    }
}

/// CONTROL 5 (named refusal): the wrist channel loaded
/// against the UNEXTENDED rig is refused at evaluator
/// construction with LMN-BLD-UNKNOWN-TARGET — the channel
/// is never silently dropped (D9/D23 discipline).
#[test]
fn wrist_channel_refused_on_unextended_rig() {
    let doc = graph_doc();
    let frozen = freeze_graph(&doc).expect("graph freezes");
    let graph = parse_graph(to_canonical_json(&frozen).as_bytes()).expect("graph parses");
    let err = BlendEvaluator::new(rig(), clips_wrist(true), graph)
        .expect_err("wrist channel on unextended rig must refuse");
    assert_eq!(err.code(), "LMN-BLD-UNKNOWN-TARGET");
    assert!(
        err.message().contains("a_wrist"),
        "refusal names the target: {}",
        err.message()
    );
}

/// CONTROL 4 (named refusal, both directions): a channel
/// naming a node the rig does not have is refused with
/// LMN-BLD-UNKNOWN-TARGET on the extended rig too.
#[test]
fn bogus_wrist_name_refused_on_extended_rig() {
    let doc = graph_doc();
    let frozen = freeze_graph(&doc).expect("graph freezes");
    let graph = parse_graph(to_canonical_json(&frozen).as_bytes()).expect("graph parses");
    let mut clip_set = clips_wrist(false);
    let bogus = clip(
        "bogus_wrist",
        vec![rot_channel(
            "a_wristx",
            &[(0, [0.0, 0.0, 0.0, 1.0]), (120, [0.0, 0.0, 0.0, 1.0])],
        )],
    );
    clip_set.push(bogus);
    let err = BlendEvaluator::new(rig_extended(), clip_set, graph)
        .expect_err("bogus node name must refuse");
    assert_eq!(err.code(), "LMN-BLD-UNKNOWN-TARGET");
}

/// PROOF: with the wrist channel authored, the wrist node
/// actually rotates relative to the forearm at the point
/// plateau, every pre-existing node is still bit-identical
/// to baseline (the wrist is a leaf), and evaluation is
/// twin-run deterministic.
#[test]
fn wrist_point_moves_wrist_only() {
    let doc = graph_doc();
    let base = evaluator_rc(&doc, rig(), clips_wrist(false));
    let ev = evaluator_rc(&doc, rig_extended(), clips_wrist(true));
    let ev2 = evaluator_rc(&doc, rig_extended(), clips_wrist(true));
    let angle = |a: &PoseNode, b: &PoseNode| -> f32 {
        let d = (0..4)
            .map(|i| a.rotation[i] * b.rotation[i])
            .sum::<f32>()
            .abs()
            .clamp(0.0, 1.0);
        2.0 * d.acos() * 180.0 / std::f32::consts::PI
    };
    let mut plateau_rel = Vec::new();
    for frame in 0..=120i64 {
        let pb = base.evaluate(frame);
        let pe = ev.evaluate(frame);
        assert_eq!(
            pe.hash(),
            ev2.evaluate(frame).hash(),
            "twin-run frame {frame}"
        );
        for nb in &pb.nodes {
            let ne = pe.nodes.iter().find(|n| n.id == nb.id).unwrap();
            assert_eq!(
                tbits(nb),
                tbits(ne),
                "frame {frame} node {} unmoved by wrist channel",
                nb.id
            );
            assert_eq!(
                rbits(nb),
                rbits(ne),
                "frame {frame} node {} unrotated by wrist channel",
                nb.id
            );
        }
        if (82..=94).contains(&frame) {
            let w = pe.nodes.iter().find(|n| n.id == "a_wrist").unwrap();
            let h = pe.nodes.iter().find(|n| n.id == "a_hand").unwrap();
            plateau_rel.push(angle(w, h));
        }
    }
    let mean_rel = plateau_rel.iter().sum::<f32>() / plateau_rel.len() as f32;
    println!("wrist-vs-forearm world angle at point plateau: {mean_rel:.2} deg");
    assert!(
        mean_rel > 45.0,
        "the wrist channel rotates the hand segment at the plateau: {mean_rel}"
    );
}

#[test]
fn dump_poses_v3() {
    use std::io::Write;
    let Ok(out_path) = std::env::var("POSE_DUMP_V3_PATH") else {
        eprintln!("POSE_DUMP_V3_PATH not set; skipping dump driver");
        return;
    };
    let mut file = std::fs::File::create(&out_path).expect("create dump file");
    for (name, doc) in variant_docs() {
        let ev = evaluator_rc(&doc, rig_extended(), clips_wrist(true));
        let mut hashes = Vec::new();
        for frame in 0..=120i64 {
            let pose = ev.evaluate(frame);
            hashes.push(pose.hash());
            let nodes: Vec<Value> = pose
                .nodes
                .iter()
                .map(|n| {
                    json!({
                        "id": n.id,
                        "translation": [n.translation[0], n.translation[1], n.translation[2]],
                        "rotation": [n.rotation[0], n.rotation[1], n.rotation[2], n.rotation[3]]
                    })
                })
                .collect();
            let morphs: Vec<Value> = pose.morphs.iter().map(|(id, v)| json!([id, v])).collect();
            let rec = json!({
                "variant": name, "frame": frame, "hash": pose.hash(),
                "nodes": nodes, "morphs": morphs
            });
            writeln!(file, "{}", rec).expect("write record");
        }
        let digest = sha256_hex(hashes.join("").as_bytes());
        writeln!(file, "{}", json!({"variant": name, "digest": digest})).expect("write digest");
        println!("variant {name} digest {digest}");
    }
    // the no-wrist control variant on the extended rig
    let doc = graph_doc();
    let ev = evaluator_rc(&doc, rig_extended(), clips_wrist(false));
    let mut hashes = Vec::new();
    for frame in 0..=120i64 {
        let pose = ev.evaluate(frame);
        hashes.push(pose.hash());
        let nodes: Vec<Value> = pose
            .nodes
            .iter()
            .map(|n| {
                json!({
                    "id": n.id,
                    "translation": [n.translation[0], n.translation[1], n.translation[2]],
                    "rotation": [n.rotation[0], n.rotation[1], n.rotation[2], n.rotation[3]]
                })
            })
            .collect();
        let morphs: Vec<Value> = pose.morphs.iter().map(|(id, v)| json!([id, v])).collect();
        let rec = json!({
            "variant": "nowrist", "frame": frame, "hash": pose.hash(),
            "nodes": nodes, "morphs": morphs
        });
        writeln!(file, "{}", rec).expect("write record");
    }
    let digest = sha256_hex(hashes.join("").as_bytes());
    writeln!(file, "{}", json!({"variant": "nowrist", "digest": digest})).expect("write digest");
    println!("variant nowrist digest {digest}");
}
