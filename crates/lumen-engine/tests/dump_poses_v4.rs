//! FINGER-SEGMENT PROOF (v4, 2026-11-30): extends the v3
//! hand-segment harness with per-bone finger nodes distal
//! to `a_wrist`/`b_wrist` (15 per hand: thumb/index/middle/
//! ring/pinky x 3), closing item 4 of the v3 verdict pack
//! (a TRUE index point). Baseline controls reproduce the
//! v2 digest on the unextended rig and the v3 digests on
//! the wrist-extended rig; finger compatibility is proven
//! per-node (rig-lessons L-111), never by digest. The
//! index-point variant of `gesture_point` (wrist channel
//! as admitted in v3 + finger channels) is the proof clip.
//!
use lumen_engine::blend::{BlendEvaluator, freeze_graph, parse_graph};
use lumen_engine::canonical::{sha256_hex, to_canonical_json};
use lumen_engine::clip::{Clip, freeze_document, parse_clip};
use lumen_engine::eval::{Pose, PoseNode};
use lumen_engine::rig::Rig;
use serde_json::{Value, json};

const RIG_HASH: &str = "c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1";

/// The v2 gate's main-variant sequence digest
/// (VERDICT-PACK-V2.md pin): the baseline this lane
/// must reproduce on the unextended rig.
const V2_MAIN_DIGEST: &str = "26cb2426c667173bb81305f71d9d1936db9e24c0d333fe37a465042e68f88fd7";

/// The v3 gate's sequence digests on the wrist-extended
/// (22-node) rig (hand-segment RECORD S4): the baseline
/// this lane must reproduce before any finger node exists.
const V3_WRIST_MAIN_DIGEST: &str =
    "8db46001ed7d833b8d18df11271e37cd34efa6fea2e91e1f8039a920d7f2be43";
const V3_NOWRIST_DIGEST: &str = "fcf11d500be92814e7c416b99bded3f3da11edf4675faf8697e5c9ef4e107f90";

const FINGER_NODES: &[(&str, &str, [f64; 3])] = &[
    ("a_thumb1", "a_wrist", [0.0391, -0.04895, -0.012]),
    ("a_thumb2", "a_thumb1", [0.02341, -0.01857, -0.01622]),
    ("a_thumb3", "a_thumb2", [0.01774, -0.01331, -0.01357]),
    ("a_index1", "a_wrist", [0.04083, -0.07606, 0.0]),
    ("a_index2", "a_index1", [0.01135, -0.04036, -0.0025]),
    ("a_index3", "a_index2", [0.00754, -0.02673, -0.00361]),
    ("a_middle1", "a_wrist", [0.0238, -0.08313, 0.0]),
    ("a_middle2", "a_middle1", [0.00888, -0.04508, -0.0023]),
    ("a_middle3", "a_middle2", [0.00595, -0.03019, -0.0037]),
    ("a_ring1", "a_wrist", [0.00555, -0.0833, 0.0]),
    ("a_ring2", "a_ring1", [0.00491, -0.04267, -0.00214]),
    ("a_ring3", "a_ring2", [0.00329, -0.0286, -0.00346]),
    ("a_pinky1", "a_wrist", [-0.01241, -0.07936, 0.0]),
    ("a_pinky2", "a_pinky1", [0.00053, -0.03297, -0.0013]),
    ("a_pinky3", "a_pinky2", [0.00031, -0.02087, -0.00227]),
    ("b_thumb1", "b_wrist", [-0.0391, -0.04895, -0.012]),
    ("b_thumb2", "b_thumb1", [-0.02341, -0.01857, -0.01622]),
    ("b_thumb3", "b_thumb2", [-0.01774, -0.01331, -0.01357]),
    ("b_index1", "b_wrist", [-0.04083, -0.07606, 0.0]),
    ("b_index2", "b_index1", [-0.01135, -0.04036, -0.0025]),
    ("b_index3", "b_index2", [-0.00754, -0.02673, -0.00361]),
    ("b_middle1", "b_wrist", [-0.0238, -0.08313, 0.0]),
    ("b_middle2", "b_middle1", [-0.00888, -0.04508, -0.0023]),
    ("b_middle3", "b_middle2", [-0.00595, -0.03019, -0.0037]),
    ("b_ring1", "b_wrist", [-0.00555, -0.0833, 0.0]),
    ("b_ring2", "b_ring1", [-0.00491, -0.04267, -0.00214]),
    ("b_ring3", "b_ring2", [-0.00329, -0.0286, -0.00346]),
    ("b_pinky1", "b_wrist", [0.01241, -0.07936, 0.0]),
    ("b_pinky2", "b_pinky1", [-0.00053, -0.03297, -0.0013]),
    ("b_pinky3", "b_pinky2", [-0.00031, -0.02087, -0.00227]),
];

const FINGER_POINT: &[(&str, [f64; 4])] = &[
    (
        "a_thumb1",
        [
            0.0379750741926555,
            0.2925279668636289,
            -0.28003651331511975,
            0.9135467543016171,
        ],
    ),
    (
        "a_thumb2",
        [
            0.00931018418800561,
            0.26178127007259816,
            -0.2445635040100098,
            0.9335798199555999,
        ],
    ),
    (
        "a_thumb3",
        [
            -0.012803665096133676,
            0.14035157586020824,
            -0.12862980347743708,
            0.9816278886653202,
        ],
    ),
    (
        "a_index1",
        [
            0.03218813820216754,
            0.009639130885506608,
            -0.009433232512549766,
            0.9993908642294143,
        ],
    ),
    (
        "a_index2",
        [
            0.04798427122143584,
            0.015431586671725853,
            -0.014086561087372444,
            0.998630088796237,
        ],
    ),
    (
        "a_index3",
        [
            0.03174379268844085,
            0.011125187321311887,
            -0.00930256442775787,
            0.9993912381175132,
        ],
    ),
    (
        "a_middle1",
        [
            0.6046308317702282,
            0.12531550078807338,
            -0.12149915638500987,
            0.7771462635250576,
        ],
    ),
    (
        "a_middle2",
        [
            0.7231011933026185,
            0.16033010218042065,
            -0.1449321234342387,
            0.6560589410746611,
        ],
    ),
    (
        "a_middle3",
        [
            0.44823467473699075,
            0.10755449221762203,
            -0.08899940033887128,
            0.8829468666195216,
        ],
    ),
    (
        "a_ring1",
        [
            0.6599451280438967,
            0.07980475460709291,
            -0.07642236281750085,
            0.7431456388204232,
        ],
    ),
    (
        "a_ring2",
        [
            0.7765486332090504,
            0.09989338680906944,
            -0.08919304408371043,
            0.6156619312907035,
        ],
    ),
    (
        "a_ring3",
        [
            0.507092920517518,
            0.06977399848745872,
            -0.05702865324126496,
            0.8571667991726675,
        ],
    ),
    (
        "a_pinky1",
        [
            0.6291552969062102,
            0.010384624661772122,
            -0.009983824140826719,
            0.7771457163769976,
        ],
    ),
    (
        "a_pinky2",
        [
            0.7545197615785302,
            0.0125938757912294,
            -0.011298875448883111,
            0.6560589082953278,
        ],
    ),
    (
        "a_pinky3",
        [
            0.48471303514977654,
            0.007477133415538275,
            -0.006148063383995825,
            0.8746198276453736,
        ],
    ),
];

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
    rig_body_f(extended, false)
}

fn rig_body_f(extended: bool, fingers: bool) -> Rig {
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
    if fingers {
        let nodes = doc["nodes"].as_array_mut().expect("nodes array");
        for (id, parent, t) in FINGER_NODES {
            let pos = nodes
                .iter()
                .position(|n| n["id"] == *parent)
                .expect("finger parent present");
            nodes.insert(pos + 1, node(id, Some(parent), *t));
        }
    }
    Rig::from_value(&doc).expect("two-body rig parses")
}

fn rig_extended() -> Rig {
    rig_with(true)
}

fn rig_fing() -> Rig {
    rig_body_f(true, true)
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

fn clips_fing() -> Vec<Clip> {
    clips_mode(3)
}

fn clips_fing_flat() -> Vec<Clip> {
    clips_mode(4)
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
    if mode >= 3 {
        for (target, q) in FINGER_POINT {
            let v = if mode == 4 { [0.0, 0.0, 0.0, 1.0] } else { *q };
            point_channels.push(rot_channel(
                target,
                &[
                    (0, [0.0, 0.0, 0.0, 1.0]),
                    (20, v),
                    (100, v),
                    (120, [0.0, 0.0, 0.0, 1.0]),
                ],
            ));
        }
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

/// CONTROL F0 (baseline, v3 digests): on the wrist-extended
/// rig with no finger nodes anywhere, the v3 gate's own
/// sequence digests reproduce exactly — the finger lane
/// starts from the admitted wrist state, proven, not assumed.
#[test]
fn baseline_v3_digests_reproduce() {
    let doc = graph_doc();
    let ev = evaluator_rc(&doc, rig_extended(), clips_wrist(true));
    assert_eq!(
        digest_of(&ev),
        V3_WRIST_MAIN_DIGEST,
        "v3 wrist main digest reproduces"
    );
    let ev2 = evaluator_rc(&doc, rig_extended(), clips_wrist(false));
    assert_eq!(
        digest_of(&ev2),
        V3_NOWRIST_DIGEST,
        "v3 nowrist digest reproduces"
    );
}

fn node_of<'a>(pose: &'a Pose, id: &str) -> &'a PoseNode {
    pose.nodes
        .iter()
        .find(|n| n.id == id)
        .expect("node present")
}

/// A finger node at rest rides its parent rigidly: world
/// rotation bit-equal to the parent node's, origin offset
/// by the parent's rotated rest offset (L-111 form).
fn assert_rides_rigid(pe: &Pose, child: &str, parent: &str, off: [f64; 3], frame: i64) {
    let c = node_of(pe, child);
    let p = node_of(pe, parent);
    assert_eq!(
        rbits(c),
        rbits(p),
        "frame {frame}: {child} rides {parent} rigidly (rotation)"
    );
    let q = [p.rotation[0], p.rotation[1], p.rotation[2], p.rotation[3]];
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
    let o = rot([off[0] as f32, off[1] as f32, off[2] as f32]);
    for i in 0..3 {
        let want = p.translation[i] + o[i];
        assert!(
            (c.translation[i] - want).abs() < 1e-6,
            "frame {frame}: {child} origin offset by rotated rest offset"
        );
    }
}

fn assert_preexisting_identical(pb: &Pose, pe: &Pose, frame: i64, ctx: &str) {
    for nb in &pb.nodes {
        let ne = node_of(pe, &nb.id);
        assert_eq!(
            tbits(nb),
            tbits(ne),
            "frame {frame} node {} translation bit-identical ({ctx})",
            nb.id
        );
        assert_eq!(
            rbits(nb),
            rbits(ne),
            "frame {frame} node {} rotation bit-identical ({ctx})",
            nb.id
        );
    }
}

/// CONTROL F1 (backwards compatibility): on the finger rig,
/// with no finger channel anywhere (wrist clips exactly as
/// admitted), every pre-existing node — the 20 originals
/// plus both wrist nodes — is bit-identical to the wrist
/// rig at every frame, and all 30 finger nodes ride their
/// parents rigidly.
#[test]
fn fing_rig_no_channel_bit_identical() {
    let doc = graph_doc();
    let base = evaluator_rc(&doc, rig_extended(), clips_wrist(true));
    let ext = evaluator_rc(&doc, rig_fing(), clips_wrist(true));
    for frame in 0..=120i64 {
        let pb = base.evaluate(frame);
        let pe = ext.evaluate(frame);
        assert_preexisting_identical(&pb, &pe, frame, "no finger channel");
        for (id, parent, t) in FINGER_NODES {
            assert_rides_rigid(&pe, id, parent, *t, frame);
        }
    }
}

/// CONTROL F2 (flat channels): finger channels whose keys
/// are all identity change nothing either — pre-existing
/// nodes bit-identical, finger nodes riding rigidly.
#[test]
fn fing_flat_channel_bit_identical() {
    let doc = graph_doc();
    let base = evaluator_rc(&doc, rig_extended(), clips_wrist(true));
    let ext = evaluator_rc(&doc, rig_fing(), clips_fing_flat());
    for frame in 0..=120i64 {
        let pb = base.evaluate(frame);
        let pe = ext.evaluate(frame);
        assert_preexisting_identical(&pb, &pe, frame, "flat finger channels");
        for (id, parent, t) in FINGER_NODES {
            assert_rides_rigid(&pe, id, parent, *t, frame);
        }
    }
}

/// CONTROL F3 (named refusal): the finger channels loaded
/// against the wrist rig (no finger nodes) are refused at
/// evaluator construction with LMN-BLD-UNKNOWN-TARGET —
/// never silently dropped (D9/D23 discipline).
#[test]
fn finger_channel_refused_on_wrist_rig() {
    let doc = graph_doc();
    let frozen = freeze_graph(&doc).expect("graph freezes");
    let graph = parse_graph(to_canonical_json(&frozen).as_bytes()).expect("graph parses");
    let err = BlendEvaluator::new(rig_extended(), clips_fing(), graph)
        .expect_err("finger channel on wrist rig must refuse");
    assert_eq!(err.code(), "LMN-BLD-UNKNOWN-TARGET");
    assert!(
        err.message().contains("a_thumb1"),
        "refusal names the target: {}",
        err.message()
    );
}

/// CONTROL F4 (named refusal, other direction): a channel
/// naming a finger node the rig does not have is refused
/// on the finger rig too.
#[test]
fn bogus_finger_name_refused_on_fing_rig() {
    let doc = graph_doc();
    let frozen = freeze_graph(&doc).expect("graph freezes");
    let graph = parse_graph(to_canonical_json(&frozen).as_bytes()).expect("graph parses");
    let mut clip_set = clips_fing();
    let bogus = clip(
        "bogus_finger",
        vec![rot_channel(
            "a_middle9",
            &[(0, [0.0, 0.0, 0.0, 1.0]), (120, [0.0, 0.0, 0.0, 1.0])],
        )],
    );
    clip_set.push(bogus);
    let err = BlendEvaluator::new(rig_fing(), clip_set, graph)
        .expect_err("bogus finger name must refuse");
    assert_eq!(err.code(), "LMN-BLD-UNKNOWN-TARGET");
    assert!(
        err.message().contains("a_middle9"),
        "refusal names the target: {}",
        err.message()
    );
}

/// PROOF: with the finger channels authored (index point),
/// every pre-existing node is still bit-identical to the
/// wrist baseline at every frame (finger channels are
/// leaves/chains under the wrist; nothing else can move),
/// evaluation is twin-run deterministic, and at the point
/// plateau the middle chain is measurably curled while the
/// index chain stays near-extended.
#[test]
fn index_point_moves_fingers_only() {
    let doc = graph_doc();
    let base = evaluator_rc(&doc, rig_extended(), clips_wrist(true));
    let wrist_on_fing = evaluator_rc(&doc, rig_fing(), clips_wrist(true));
    let ev = evaluator_rc(&doc, rig_fing(), clips_fing());
    let ev2 = evaluator_rc(&doc, rig_fing(), clips_fing());
    let rel_angle = |a: &PoseNode, b: &PoseNode| -> f32 {
        let d = (0..4)
            .map(|i| a.rotation[i] * b.rotation[i])
            .sum::<f32>()
            .abs()
            .clamp(0.0, 1.0);
        2.0 * d.acos() * 180.0 / std::f32::consts::PI
    };
    let mut mid_rel = Vec::new();
    let mut idx_rel = Vec::new();
    let mut mid_tip_move = Vec::new();
    for frame in 0..=120i64 {
        let pb = base.evaluate(frame);
        let pe = ev.evaluate(frame);
        assert_eq!(
            pe.hash(),
            ev2.evaluate(frame).hash(),
            "twin-run frame {frame}"
        );
        assert_preexisting_identical(&pb, &pe, frame, "authored finger channels");
        if (82..=94).contains(&frame) {
            mid_rel.push(rel_angle(
                node_of(&pe, "a_middle1"),
                node_of(&pe, "a_middle3"),
            ));
            idx_rel.push(rel_angle(
                node_of(&pe, "a_index1"),
                node_of(&pe, "a_index3"),
            ));
            let pw = wrist_on_fing.evaluate(frame);
            let a = node_of(&pw, "a_middle3").translation;
            let b = node_of(&pe, "a_middle3").translation;
            mid_tip_move.push((0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt());
        }
    }
    let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
    println!(
        "plateau: middle1-vs-middle3 world angle {:.2} deg; index1-vs-index3 {:.2} deg; middle tip origin move {:.3}",
        mean(&mid_rel),
        mean(&idx_rel),
        mean(&mid_tip_move)
    );
    assert!(
        mean(&mid_rel) > 100.0,
        "middle chain measurably curled: {}",
        mean(&mid_rel)
    );
    assert!(
        mean(&idx_rel) < 25.0,
        "index chain stays near-extended: {}",
        mean(&idx_rel)
    );
    assert!(
        mean(&mid_tip_move) > 0.05,
        "middle fingertip origin travels: {}",
        mean(&mid_tip_move)
    );
}

#[test]
fn dump_poses_v4() {
    use std::io::Write;
    let Ok(out_path) = std::env::var("POSE_DUMP_V4_PATH") else {
        eprintln!("POSE_DUMP_V4_PATH not set; skipping dump driver");
        return;
    };
    let mut file = std::fs::File::create(&out_path).expect("create dump file");
    let dump = |file: &mut std::fs::File, name: &str, ev: &BlendEvaluator| {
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
    };
    for (name, doc) in variant_docs() {
        let label = if name == "main" {
            "index".to_string()
        } else {
            format!("index_{name}")
        };
        let ev = evaluator_rc(&doc, rig_fing(), clips_fing());
        dump(&mut file, &label, &ev);
    }
    let doc = graph_doc();
    let ev = evaluator_rc(&doc, rig_fing(), clips_wrist(true));
    dump(&mut file, "wristonly", &ev);
    let ev = evaluator_rc(&doc, rig_fing(), clips_wrist(false));
    dump(&mut file, "nowrist", &ev);
}
