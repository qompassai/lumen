//! Rigdrive consumer gates (lumen-rigdrive/1 hookup): a rest
//! stream consumes to identity poses through the evaluator, a
//! planted rotation lands on the hand-computed quaternion,
//! twin runs are byte-identical, refusals are named, the
//! undriven censuses name what the stream does not drive, and
//! — with LUMEN_RIGDRIVE_TAKES_DIR set to a directory holding
//! the takes of record — both real takes drive the engine
//! with every driven value reconciled at delta 0.0.

use std::collections::BTreeMap;
use std::path::PathBuf;

use lumen_engine::eval::Evaluator;
use lumen_engine::rig::Rig;
use lumen_engine::rigdrive::{
    LMN_RD_EMPTY, LMN_RD_FORMAT, LMN_RD_FRAME_ORDER, LMN_RD_HEADER, LMN_RD_QUATERNION,
    LMN_RD_UNKNOWN_TARGET, consume_stream,
};
use lumen_facestate::rigdrive::{RigMap, default_rigmap, drive_take, group_channels};
use serde_json::{Value, json};

fn map() -> RigMap {
    default_rigmap().expect("canonical rigmap loads")
}

/// A take header declaring all three groups (the facestate
/// gate's construction).
fn header() -> String {
    let groups: Vec<Value> = ["pose", "hand_left", "hand_right"]
        .iter()
        .map(|gid| {
            let channels: Vec<Value> = group_channels(gid)
                .iter()
                .map(|(cid, lo, hi)| json!({"id": cid, "min": lo, "max": hi, "default": 0.0}))
                .collect();
            json!({"id": gid, "channels": channels})
        })
        .collect();
    json!({
        "format": "estate-faceparams/1",
        "driver": {"name": "planted", "version": "0"},
        "params": [],
        "groups": groups,
    })
    .to_string()
}

/// One frame whose group blocks equal the map's rest pose.
fn rest_frame(map: &RigMap, i: i64, groups: &[&str]) -> String {
    let mut g = serde_json::Map::new();
    for gid in groups {
        let mut block = serde_json::Map::new();
        for (cid, _, _) in group_channels(gid) {
            let (name, axis) = cid.rsplit_once('_').unwrap();
            let value = if axis == "V" {
                1.0
            } else {
                let pos = map.rest_landmark(gid, name).expect("rest landmark");
                pos[["X", "Y", "Z"].iter().position(|a| *a == axis).unwrap()]
            };
            block.insert(cid.clone(), json!(value));
        }
        g.insert(gid.to_string(), Value::Object(block));
    }
    json!({"i": i, "t": (i as f64) / 30.0, "g": g}).to_string()
}

fn take(frames: Vec<String>) -> String {
    let mut s = header();
    for f in frames {
        s.push('\n');
        s.push_str(&f);
    }
    s.push('\n');
    s
}

/// The lumen-rig/1 document the consumer binds to: the
/// stream's root as the root node, every declared target a
/// child of it, all at rest identity. `drop` removes one node
/// (the unknown-target plant); `extra` appends one node the
/// stream never targets (the undriven-census plant).
fn rig_document(map: &RigMap, drop: Option<&str>, extra: Option<&str>) -> Value {
    let mut nodes = vec![json!({
        "id": map.root_id,
        "parent": null,
        "translation": [0.0, 0.0, 0.0],
    })];
    for id in map.target_ids() {
        if drop == Some(id.as_str()) {
            continue;
        }
        nodes.push(json!({
            "id": id,
            "parent": map.root_id,
            "translation": [0.0, 0.0, 0.0],
        }));
    }
    if let Some(extra) = extra {
        nodes.push(json!({
            "id": extra,
            "parent": map.root_id,
            "translation": [0.0, 0.0, 0.0],
        }));
    }
    json!({
        "format": "lumen-rig/1",
        "name": "rigdrive-consumer-gate",
        "nodes": nodes,
    })
}

fn gate_rig(map: &RigMap, drop: Option<&str>, extra: Option<&str>) -> (Rig, Value) {
    let doc = rig_document(map, drop, extra);
    let rig = Rig::from_value(&doc).expect("gate rig parses");
    (rig, doc)
}

fn rest_stream(map: &RigMap, frames: i64) -> String {
    let frames: Vec<String> = (0..frames)
        .map(|i| rest_frame(map, i, &["pose", "hand_left", "hand_right"]))
        .collect();
    drive_take(&take(frames), map)
        .expect("rest take drives")
        .output
}

fn quat_close(a: [f32; 4], b: [f64; 4], eps: f64) -> bool {
    // Sign-insensitive unit-quaternion closeness.
    let dot: f64 = (0..4).map(|i| f64::from(a[i]) * b[i]).sum();
    dot.abs() > 1.0 - eps
}

#[test]
fn rest_stream_consumes_to_identity_poses() {
    let m = map();
    let (rig, doc) = gate_rig(&m, None, None);
    let stream = rest_stream(&m, 3);
    let consumed = consume_stream(&stream, &rig, &doc, "rest", 30, 1).expect("rest consumes");
    assert_eq!(consumed.report["frames"], json!(3));
    assert_eq!(consumed.report["rotation_channels"], json!(54));
    assert_eq!(consumed.report["undriven_targets"], json!([]));
    assert_eq!(consumed.report["undriven_rig_nodes"], json!([]));
    let mut ev = Evaluator::new(rig);
    ev.load_clip(&consumed.bytes).expect("clip loads");
    let stream_frames: Vec<Value> = stream
        .lines()
        .skip(1)
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    for (i, frame) in stream_frames.iter().enumerate() {
        let pose = ev.evaluate(i as i64);
        for node in &pose.nodes {
            assert!(
                quat_close(node.rotation, [0.0, 0.0, 0.0, 1.0], 1e-5),
                "frame {i} node {} rotation {:?} is not identity",
                node.id,
                node.rotation
            );
        }
        let root = &pose.nodes[0];
        let want = frame["root"].as_array().unwrap();
        for a in 0..3 {
            assert!(
                (f64::from(root.translation[a]) - want[a].as_f64().unwrap()).abs() < 1e-5,
                "frame {i} root translation mismatch"
            );
        }
    }
}

#[test]
fn planted_rotation_lands_through_the_evaluator() {
    let m = map();
    // The facestate gate's plant: LeftElbow moves so the
    // upper-arm direction rotates -90 degrees about rig z:
    // stream q = [w=cos45, 0, 0, z=-sin45] on pose.LeftElbow,
    // i.e. engine order [x, y, z, w] = [0, 0, -sin45, cos45].
    let mut frame: Value =
        serde_json::from_str(&rest_frame(&m, 0, &["pose", "hand_left", "hand_right"])).unwrap();
    frame["g"]["pose"]["LeftElbow_X"] = json!(0.60);
    frame["g"]["pose"]["LeftElbow_Y"] = json!(0.46);
    let drive = drive_take(&take(vec![frame.to_string()]), &m).expect("planted take drives");
    let (rig, doc) = gate_rig(&m, None, None);
    let consumed =
        consume_stream(&drive.output, &rig, &doc, "planted", 30, 1).expect("planted consumes");
    // The clip key is the stream's value, exactly.
    let stream_frame: Value = serde_json::from_str(drive.output.lines().nth(1).unwrap()).unwrap();
    let want_q = stream_frame["bones"]["pose.LeftElbow"].as_array().unwrap();
    // The stream carries [w, x, y, z]; the engine's clip
    // carries [x, y, z, w] — the key is the stream value
    // permuted, component-exact (delta 0.0).
    let want_key = json!([want_q[1], want_q[2], want_q[3], want_q[0]]);
    let channel = consumed.document["channels"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["target"]["name"] == json!("pose.LeftElbow"))
        .expect("elbow channel exists");
    assert_eq!(
        &channel["keys"][0]["value"], &want_key,
        "clip key != stream value permuted to engine order"
    );
    // And the evaluated pose lands on the hand-computed
    // quaternion.
    let mut ev = Evaluator::new(rig);
    ev.load_clip(&consumed.bytes).expect("clip loads");
    let pose = ev.evaluate(0);
    let elbow = pose
        .nodes
        .iter()
        .find(|n| n.id == "pose.LeftElbow")
        .expect("elbow node posed");
    let s = std::f64::consts::FRAC_1_SQRT_2;
    assert!(
        quat_close(elbow.rotation, [0.0, 0.0, -s, s], 1e-5),
        "elbow world rotation {:?} is not the planted quaternion",
        elbow.rotation
    );
}

#[test]
fn twin_runs_are_byte_identical() {
    let m = map();
    let (rig, doc) = gate_rig(&m, None, None);
    let stream = rest_stream(&m, 4);
    let a = consume_stream(&stream, &rig, &doc, "twin", 30, 1).expect("first consumes");
    let b = consume_stream(&stream, &rig, &doc, "twin", 30, 1).expect("second consumes");
    assert_eq!(a.bytes, b.bytes);
    assert_eq!(a.report.to_string(), b.report.to_string());
}

#[test]
fn refusals_are_named() {
    let m = map();
    let (rig, doc) = gate_rig(&m, None, None);
    let stream = rest_stream(&m, 2);

    // Wrong stream format token.
    let wrong = stream.replacen("lumen-rigdrive/1", "torogao-rigdrive/1", 1);
    let err = consume_stream(&wrong, &rig, &doc, "x", 30, 1).expect_err("format refuses");
    assert_eq!(err.code(), LMN_RD_FORMAT, "{err}");

    // A rig missing one of the stream's targets.
    let (rig_missing, doc_missing) = gate_rig(&m, Some("pose.Head"), None);
    let err = consume_stream(&stream, &rig_missing, &doc_missing, "x", 30, 1)
        .expect_err("unknown target refuses");
    assert_eq!(err.code(), LMN_RD_UNKNOWN_TARGET, "{err}");

    // A frame driving a bone the header never declared.
    let mut lines: Vec<String> = stream.lines().map(str::to_string).collect();
    let mut frame: Value = serde_json::from_str(&lines[1]).unwrap();
    frame["bones"]["pose.Bogus"] = json!([0.0, 0.0, 0.0, 1.0]);
    lines[1] = frame.to_string();
    let err = consume_stream(&lines.join("\n"), &rig, &doc, "x", 30, 1)
        .expect_err("undeclared bone refuses");
    assert_eq!(err.code(), LMN_RD_HEADER, "{err}");

    // A non-unit quaternion.
    let mut lines: Vec<String> = stream.lines().map(str::to_string).collect();
    let mut frame: Value = serde_json::from_str(&lines[1]).unwrap();
    frame["bones"]["pose.Spine"] = json!([0.0, 0.0, 0.0, 2.0]);
    lines[1] = frame.to_string();
    let err = consume_stream(&lines.join("\n"), &rig, &doc, "x", 30, 1)
        .expect_err("non-unit quaternion refuses");
    assert_eq!(err.code(), LMN_RD_QUATERNION, "{err}");

    // Frames out of order.
    let mut lines: Vec<String> = stream.lines().map(str::to_string).collect();
    lines.swap(1, 2);
    let err =
        consume_stream(&lines.join("\n"), &rig, &doc, "x", 30, 1).expect_err("frame order refuses");
    assert_eq!(err.code(), LMN_RD_FRAME_ORDER, "{err}");

    // Header only: no frames.
    let header_only = stream.lines().next().unwrap().to_string();
    let err = consume_stream(&header_only, &rig, &doc, "x", 30, 1).expect_err("empty refuses");
    assert_eq!(err.code(), LMN_RD_EMPTY, "{err}");
}

#[test]
fn undriven_censuses_name_what_the_stream_does_not_drive() {
    let m = map();
    // Pose-only take: the hand bones are refused by the driver
    // (named in its report) and absent from the stream; the
    // consumer's census must name them, and the extra rig node.
    let frames: Vec<String> = (0..2).map(|i| rest_frame(&m, i, &["pose"])).collect();
    let drive = drive_take(&take(frames), &m).expect("pose-only take drives");
    let (rig, doc) = gate_rig(&m, None, Some("pose.Extra"));
    let consumed = consume_stream(&drive.output, &rig, &doc, "pose-only", 30, 1).expect("consumes");
    assert_eq!(consumed.report["rotation_channels"], json!(14));
    let undriven = consumed.report["undriven_targets"].as_array().unwrap();
    assert_eq!(undriven.len(), 40, "all hand targets undriven");
    assert!(undriven.contains(&json!("hand_left.ThumbCmc")));
    assert!(undriven.contains(&json!("hand_right.PinkyTip")));
    assert_eq!(
        consumed.report["undriven_rig_nodes"],
        json!(["pose.Extra"]),
        "the extra rig node is named, and only it"
    );
}

/// The channel census of a consumed document: (name, property)
/// -> frame -> value components.
fn channel_keys(document: &Value) -> BTreeMap<(String, String), BTreeMap<i64, Vec<f64>>> {
    let mut out = BTreeMap::new();
    for channel in document["channels"].as_array().unwrap() {
        let name = channel["target"]["name"].as_str().unwrap().to_string();
        let property = channel["target"]["property"].as_str().unwrap().to_string();
        let keys = channel["keys"]
            .as_array()
            .unwrap()
            .iter()
            .map(|k| {
                (
                    k["frame"].as_i64().unwrap(),
                    k["value"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|v| v.as_f64().unwrap())
                        .collect(),
                )
            })
            .collect();
        out.insert((name, property), keys);
    }
    out
}

#[test]
fn real_takes_drive_the_engine() {
    let Ok(dir) = std::env::var("LUMEN_RIGDRIVE_TAKES_DIR") else {
        eprintln!("LUMEN_RIGDRIVE_TAKES_DIR unset: real-take proof skipped");
        return;
    };
    let m = map();
    let (rig, doc) = gate_rig(&m, None, None);
    let root_index = rig.node_index(&m.root_id).expect("root node");
    for slug in ["holistic_real", "holistic_warp"] {
        let path = PathBuf::from(&dir).join(format!("{slug}.jsonl"));
        let text = std::fs::read_to_string(&path).expect("read take");
        let drive = drive_take(&text, &m).expect("take drives");
        let consumed =
            consume_stream(&drive.output, &rig, &doc, slug, 30, 1).expect("take stream consumes");
        let keys = channel_keys(&consumed.document);
        let mut ev = Evaluator::new(rig.clone());
        ev.load_clip(&consumed.bytes).expect("clip loads");
        let mut rotations = 0usize;
        let mut roots = 0usize;
        for line in drive.output.lines().skip(1) {
            let frame: Value = serde_json::from_str(line).unwrap();
            let i = frame["i"].as_i64().unwrap();
            // Every driven value reconciles at delta 0.0: the
            // clip key IS the stream value.
            let root_key = &keys[&(m.root_id.clone(), "translation".to_string())][&i];
            let want_root: Vec<f64> = frame["root"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_f64().unwrap())
                .collect();
            assert_eq!(root_key, &want_root, "{slug} frame {i} root key");
            roots += 1;
            let pose = ev.evaluate(i);
            for a in 0..3 {
                assert!(
                    (f64::from(pose.nodes[root_index].translation[a]) - want_root[a]).abs() < 1e-5,
                    "{slug} frame {i} root pose translation mismatch"
                );
            }
            for (bone, q) in frame["bones"].as_object().unwrap() {
                let key = &keys[&(bone.clone(), "rotation".to_string())][&i];
                let want: Vec<f64> = q
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_f64().unwrap())
                    .collect();
                let want = vec![want[1], want[2], want[3], want[0]];
                assert_eq!(key, &want, "{slug} frame {i} bone {bone} key");
                rotations += 1;
                let node = pose
                    .nodes
                    .iter()
                    .find(|n| &n.id == bone)
                    .expect("bone posed");
                assert!(
                    quat_close(node.rotation, [want[0], want[1], want[2], want[3]], 1e-4),
                    "{slug} frame {i} bone {bone} pose rotation mismatch"
                );
            }
        }
        eprintln!(
            "{slug}: {} frames driven, {rotations} bone rotations + {roots} roots reconciled",
            consumed.report["frames"]
        );
        assert!(rotations > 0 && roots > 0);

        // Cross-engine reconciliation: the torogao side's
        // driven stream on the same take (the proof artefacts
        // of record) must agree with the consumer's keys at
        // delta 0.0 on every comparable value — same driven
        // frame set, same roots, same bone rotations.
        let proof_name = match slug {
            "holistic_real" => "torogao-proof-real-a.jsonl",
            _ => "torogao-proof-warp-a.jsonl",
        };
        let proof_text =
            std::fs::read_to_string(PathBuf::from(&dir).join(proof_name)).expect("read proof");
        let mut proof_frames = 0usize;
        let mut proof_rotations = 0usize;
        for line in proof_text.lines().skip(1) {
            let frame: Value = serde_json::from_str(line).unwrap();
            let i = frame["i"].as_i64().unwrap();
            let root_key = &keys[&(m.root_id.clone(), "translation".to_string())][&i];
            let want_root: Vec<f64> = frame["root"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_f64().unwrap())
                .collect();
            assert_eq!(root_key, &want_root, "{slug} frame {i} torogao root");
            proof_frames += 1;
            for (bone, q) in frame["bones"].as_object().unwrap() {
                let key = &keys[&(bone.clone(), "rotation".to_string())][&i];
                let want: Vec<f64> = q
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_f64().unwrap())
                    .collect();
                let want = vec![want[1], want[2], want[3], want[0]];
                assert_eq!(key, &want, "{slug} frame {i} bone {bone} torogao key");
                proof_rotations += 1;
            }
        }
        assert_eq!(proof_frames, roots, "{slug} driven frame sets differ");
        assert_eq!(
            proof_rotations, rotations,
            "{slug} driven rotation counts differ"
        );
        eprintln!(
            "{slug}: cross-engine reconciliation vs the torogao stream: \
             {proof_rotations} rotations + {proof_frames} roots at delta 0.0"
        );
    }
}
