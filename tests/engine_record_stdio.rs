//! Engine session-record stdio gates (rewrite #11): a scripted
//! session driven through the `engine_*` tool surface freezes
//! to an `engine-session/1` record; replaying the record
//! against the deterministic evaluator reproduces the session's
//! final evaluated state exactly. Controls: a tampered argument
//! refuses by record hash (`LMN-RECORD-HASH`); a removed call
//! with the hash repaired the documented way diverges by name
//! (`LMN-REPLAY-DIVERGED`); a delivery is named as residue in
//! the record and skipped — never replayed — on replay.
//!
//! Harness and fixtures follow tests/engine_stdio.rs.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};

const META: &str = r#""_meta": {"io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientInfo": {"name": "engine-record-test", "version": "0"}, "io.modelcontextprotocol/clientCapabilities": {}}"#;

fn lumen_bin() -> &'static str {
    env!("CARGO_BIN_EXE_lumen")
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "lumen-record-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

struct RawServer {
    child: Child,
    stdin: ChildStdin,
    frames_rx: std::sync::mpsc::Receiver<String>,
}

/// The house reply bound (stdio_style.rs): a wedged server
/// fails the gate in seconds; it never hangs it.
const REPLY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

impl RawServer {
    fn spawn(project: &std::path::Path) -> RawServer {
        let mut child = Command::new(lumen_bin())
            // --profile full: this suite exercises the full registered
            // surface; a bare launch serves the core profile (0.5.0).
            .args(["--profile", "full"])
            .env_remove("LUMEN_POLICY")
            .env_remove("LUMEN_ALLOW_REMOTE_BRP")
            .env_remove("ATELIER_CONFIG")
            .env("HOME", project)
            .env("LUMEN_PROJECT_ROOT", project)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn lumen server");
        let stdin = child.stdin.take().expect("server stdin");
        let stdout = child.stdout.take().expect("server stdout");
        let (tx, frames_rx) = std::sync::mpsc::channel::<String>();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        RawServer {
            child,
            stdin,
            frames_rx,
        }
    }

    fn exchange(&mut self, lines: &[String], expect: usize) -> Vec<serde_json::Value> {
        for line in lines {
            self.stdin.write_all(line.as_bytes()).expect("write frame");
            self.stdin.write_all(b"\n").expect("write newline");
        }
        self.stdin.flush().expect("flush");
        let mut frames = Vec::new();
        for _ in 0..expect {
            let line = self
                .frames_rx
                .recv_timeout(REPLY_TIMEOUT)
                .expect("server frame within the reply bound");
            frames.push(serde_json::from_str(&line).expect("server frame is JSON"));
        }
        frames
    }

    fn shutdown(mut self) {
        drop(self.stdin);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) => {
                    assert!(
                        std::time::Instant::now() < deadline,
                        "server did not exit within 20 s of transport EOF"
                    );
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
                Err(error) => panic!("waiting on server: {error}"),
            }
        }
    }
}

fn by_id(frames: &[serde_json::Value], id: i64) -> &serde_json::Value {
    frames
        .iter()
        .find(|f| f.get("id").and_then(serde_json::Value::as_i64) == Some(id))
        .unwrap_or_else(|| panic!("no frame with id {id} in {frames:?}"))
}

fn call(id: i64, name: &str, arguments: serde_json::Value) -> String {
    format!(
        r#"{{"jsonrpc":"2.0","id":{id},"method":"tools/call","params":{{"name":"{name}","arguments":{arguments},{META}}}}}"#
    )
}

/// The tool result's text payload, parsed as JSON.
fn result_json(frame: &serde_json::Value) -> serde_json::Value {
    let text = frame["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_else(|| panic!("no text content in {frame:?}"));
    serde_json::from_str(text).unwrap_or_else(|e| panic!("result text is JSON ({e}): {text}"))
}

fn one_call(
    server: &mut RawServer,
    id: i64,
    name: &str,
    arguments: serde_json::Value,
) -> serde_json::Value {
    let frames = server.exchange(&[call(id, name, arguments)], 1);
    result_json(by_id(&frames, id))
}

// ---------------------------------------------------------------------
// Fixtures (copied from tests/engine_stdio.rs).
// ---------------------------------------------------------------------

const FACE_RIG: &str = r#"{
  "format": "lumen-rig/1",
  "name": "stdio-face-mannequin",
  "nodes": [
    {"id": "root", "parent": null, "translation": [0.0, 0.0, 0.0]},
    {"id": "head", "parent": "root", "translation": [0.0, 1.0, 0.0]}
  ],
  "parameters": [{"id": "bob", "default": [0.0, 0.0]}],
  "morphs": [
    {"id": "Fac_EyeBlink_L", "node": "head", "face": true},
    {"id": "Fac_MouthSmile", "node": "head", "face": true},
    {"id": "mat.flush", "node": "head", "face": true}
  ],
  "sprites": []
}"#;

fn face_clip_json(blink_peak: f64) -> String {
    serde_json::json!({
        "format": "torogao-motion-clip/2",
        "name": "stdio-face-clip",
        "rig": "28bcc7fe9d1a0821b2da1b988f62a6cc675857db5c819bc5bd9f1ddbbf4ec2a7",
        "rate": {"num": 60, "den": 1},
        "range": {"start": 0, "end": 60},
        "loop": null,
        "channels": [
            {"target": {"kind": "joint", "name": "root", "property": "translation"},
             "keys": [
                {"frame": 0, "value": [0.0, 0.0, 0.0], "interp": "linear"},
                {"frame": 60, "value": [0.0, 1.0, 0.0], "interp": "step"}
             ]},
            {"target": {"kind": "morph", "name": "Fac_EyeBlink_L", "property": "weight"},
             "keys": [
                {"frame": 0, "value": 0.0, "interp": "linear"},
                {"frame": 28, "value": 0.0, "interp": "linear"},
                {"frame": 31, "value": blink_peak, "interp": "linear"},
                {"frame": 34, "value": 0.0, "interp": "step"}
             ]},
            {"target": {"kind": "morph", "name": "Fac_MouthSmile", "property": "weight"},
             "keys": [
                {"frame": 0, "value": 0.2, "interp": "step"},
                {"frame": 40, "value": 0.6, "interp": "step"}
             ]},
            {"target": {"kind": "morph", "name": "mat.flush", "property": "weight"},
             "keys": [
                {"frame": 0, "value": 0.0, "interp": "linear"},
                {"frame": 60, "value": 0.6, "interp": "step"}
             ]}
        ],
        "op_log": [{"seq": 0, "actor": "agent", "session": "u3-test", "op": "author"}]
    })
    .to_string()
}

fn face_channel(state: &serde_json::Value, id: &str) -> f64 {
    state["channels"]
        .as_array()
        .expect("face channels array")
        .iter()
        .find(|c| c["id"] == id)
        .unwrap_or_else(|| panic!("face channel {id} in {state}"))["value"]
        .as_f64()
        .expect("face channel value")
}

const DELIVERY_ANCHOR_SHA: &str =
    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const DELIVERY_AUTHORITY_SHA: &str =
    "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const DELIVERY_KEEPER_SHA: &str =
    "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";
const DELIVERY_HANDLE: &str = "canon://qompass/testchar@1";
const ASSET_BYTES: &[u8] = b"\x89PNG\r\n\x1a\n-u2-fixture-atlas-bytes-";

const DELIVERY_RIG: &str = r#"{
  "format": "lumen-rig/1",
  "name": "stdio-delivery",
  "nodes": [
    {"id": "root", "parent": null, "translation": [0.0, 0.0, 0.0]},
    {"id": "companion", "parent": "root", "translation": [0.0, 1.0, 0.0]}
  ],
  "parameters": [{"id": "cell", "default": [0.0, 0.0]}],
  "morphs": [],
  "sprites": [{"node": "companion", "atlas": "assets/atlas.png", "cell_parameter": "cell", "cells": 4}]
}"#;

/// Writes the rig, the atlas asset, and the canon record into a
/// temp project root. Returns the record's SHA-256 pin.
fn delivery_project(project: &std::path::Path) -> String {
    std::fs::write(project.join("rig.json"), DELIVERY_RIG).expect("write rig");
    std::fs::create_dir_all(project.join("assets")).expect("assets dir");
    std::fs::write(project.join("assets/atlas.png"), ASSET_BYTES).expect("write asset");
    let record = serde_json::json!({
        "format": "canon-record/1",
        "id": "qompass/testchar",
        "version": 1,
        "origin_lane": "qompass",
        "content_label": "sfw",
        "identity_invariants": [
            {"name": "hair", "fact": "black bob", "check": {"kind": "eye-only"}}
        ],
        "anchors": [{
            "role": "primary", "handle": "artifact://test/anchor.png",
            "sha256": DELIVERY_ANCHOR_SHA, "adopted_by": "Owner",
            "adopted_at": "2026-10-28", "decision_ref": "D-TEST"
        }],
        "style_fingerprint": {
            "proportion_bands": [
                {"metric": "face_width_height_ratio", "target": 0.86, "tolerance": 0.12, "method": "landmarks"}
            ],
            "register_bands": [
                {"metric": "ink_colour_distance", "target": 0.02, "tolerance": 0.03, "method": "ink cluster"},
                {"metric": "shadow_edge_hardness", "target": 0.9, "tolerance": 0.1, "method": "gradient"},
                {"metric": "blush_coverage", "target": 0.12, "tolerance": 0.05, "method": "blush share"}
            ],
            "rendering_markers": ["flat cel"],
            "palette": [{"role": "ink", "hex": "#160804", "tolerance": 0.05}]
        },
        "authority_refs": [{
            "handle": "artifact://test/authority.png", "sha256": DELIVERY_AUTHORITY_SHA
        }],
        "keeper_chain": [{
            "artifact": "artifact://test/keeper.png", "sha256": DELIVERY_KEEPER_SHA,
            "backend": "fixture-backend", "params": {}, "record_version": 1,
            "adopted": true
        }]
    });
    let dir = project.join("canon").join("qompass");
    std::fs::create_dir_all(&dir).expect("store dir");
    let bytes = serde_json::to_vec(&record).expect("serialize record");
    std::fs::write(dir.join("testchar.json"), &bytes).expect("write record");
    lumen::engine::canonical::sha256_hex(&bytes)
}

fn good_measurements_json() -> serde_json::Value {
    serde_json::json!({"measurements": {
        "face_width_height_ratio": 0.86,
        "ink_colour_distance": 0.03,
        "shadow_edge_hardness": 0.88,
        "blush_coverage": 0.13
    }})
}

fn deliver_args(
    session_id: u64,
    record_sha256: &str,
    measurements: serde_json::Value,
) -> serde_json::Value {
    serde_json::json!({
        "session_id": session_id,
        "source_path": "assets/atlas.png",
        "handle": DELIVERY_HANDLE,
        "record_sha256": record_sha256,
        "caller_lane": "qompass",
        "anchor_sha256": DELIVERY_ANCHOR_SHA,
        "measurements": measurements,
    })
}

fn read_record(project: &std::path::Path, name: &str) -> serde_json::Value {
    let text = std::fs::read_to_string(project.join(name)).expect("record file exists");
    serde_json::from_str(&text).expect("record file is JSON")
}

// ---------------------------------------------------------------------
// The gate: scripted session -> freeze -> replay reproduces the
// final evaluated state exactly, with a mechanical call census.
// ---------------------------------------------------------------------

#[test]
fn frozen_record_replays_to_the_live_final_state() {
    let project = temp_dir("roundtrip");
    std::fs::write(project.join("face-rig.json"), FACE_RIG).expect("write face rig");
    std::fs::write(project.join("face-clip.json"), face_clip_json(1.0)).expect("write face clip");
    let mut server = RawServer::spawn(&project);

    // The scripted session: eight logged calls. The mutations
    // among them are exactly clip_load, step, seek.
    let opened = one_call(
        &mut server,
        1,
        "engine_session_open",
        serde_json::json!({"rig_path": "face-rig.json"}),
    );
    let session_id = opened["session_id"].as_u64().expect("session id");
    let loaded = one_call(
        &mut server,
        2,
        "engine_clip_load",
        serde_json::json!({"session_id": session_id, "path": "face-clip.json"}),
    );
    assert!(loaded.get("error").is_none(), "clip loads: {loaded}");
    let stepped = one_call(
        &mut server,
        3,
        "engine_step",
        serde_json::json!({"session_id": session_id, "frames": 31}),
    );
    assert_eq!(stepped["frame"], 31);
    let sought = one_call(
        &mut server,
        4,
        "engine_seek",
        serde_json::json!({"session_id": session_id, "frame": 60}),
    );
    assert_eq!(sought["frame"], 60);
    let pose = one_call(
        &mut server,
        5,
        "engine_pose",
        serde_json::json!({"session_id": session_id}),
    );
    let live_pose_hash = pose["pose_hash"].clone();
    let face = one_call(
        &mut server,
        6,
        "engine_face_state",
        serde_json::json!({"session_id": session_id}),
    );
    // Face-state equality is named, not implied: at frame 60 the
    // smile step key (frame 40) holds 0.6 and the blink is over.
    // Channel values are f32 widened to f64 (0.6 reads back as
    // 0.6000000238418579), so the comparison carries an epsilon.
    let smile = face_channel(&face, "Fac_MouthSmile");
    assert!((smile - 0.6).abs() < 1e-6, "smile at frame 60: {smile}");
    let blink = face_channel(&face, "Fac_EyeBlink_L");
    assert!(blink.abs() < 1e-6, "blink at frame 60: {blink}");
    let captured = one_call(
        &mut server,
        7,
        "engine_capture",
        serde_json::json!({"session_id": session_id}),
    );
    assert_eq!(
        captured["sha256"], live_pose_hash,
        "capture hash is the pose hash"
    );
    let status = one_call(
        &mut server,
        8,
        "engine_session_status",
        serde_json::json!({"session_id": session_id}),
    );
    assert_eq!(status["frame"], 60);
    let live_clip_freeze = status["clips"][0]["freeze_sha256"].clone();

    // Freeze: eight calls logged, no residue, session untouched.
    let frozen = one_call(
        &mut server,
        9,
        "engine_session_freeze",
        serde_json::json!({"session_id": session_id, "path": "record.json"}),
    );
    assert_eq!(frozen["format"], "engine-session/1");
    assert_eq!(frozen["calls"], 8, "every call logged: {frozen}");
    assert_eq!(frozen["frame"], 60);
    assert_eq!(frozen["pose_hash"], live_pose_hash);
    assert_eq!(
        frozen["residue"].as_array().expect("residue array").len(),
        0,
        "no residue without a delivery: {frozen}"
    );
    let still_live = one_call(
        &mut server,
        10,
        "engine_session_status",
        serde_json::json!({"session_id": session_id}),
    );
    assert_eq!(
        still_live["frame"], 60,
        "freeze neither closes nor alters the session"
    );

    // The record is an inspectable artefact: census by hand.
    let record = read_record(&project, "record.json");
    assert_eq!(record["format"], "engine-session/1");
    assert_eq!(record["session"]["session_id"], session_id);
    assert_eq!(record["session"]["rig_name"], "stdio-face-mannequin");
    assert_eq!(record["session"]["rig_path"], "face-rig.json");
    let calls = record["calls"].as_array().expect("calls array");
    assert_eq!(calls.len(), 8, "record census equals calls made");
    let expected_tools = [
        "engine_session_open",
        "engine_clip_load",
        "engine_step",
        "engine_seek",
        "engine_pose",
        "engine_face_state",
        "engine_capture",
        "engine_session_status",
    ];
    for (index, entry) in calls.iter().enumerate() {
        assert_eq!(entry["seq"], index + 1, "seq is gapless from 1");
        assert_eq!(entry["tool"], expected_tools[index], "call order preserved");
    }
    // Completeness census: the state-mutating calls made (one
    // clip load, one step, one seek) are exactly the mutating
    // calls logged — no mutation path outside the log.
    let mutations: Vec<&str> = calls
        .iter()
        .filter_map(|c| c["tool"].as_str())
        .filter(|t| ["engine_clip_load", "engine_seek", "engine_step"].contains(t))
        .collect();
    assert_eq!(
        mutations.len(),
        3,
        "mutations made = mutations logged: {mutations:?}"
    );
    assert_eq!(
        record["documents"]["clips"]
            .as_array()
            .expect("clips")
            .len(),
        1
    );
    assert_eq!(
        record["documents"]["clips"][0]["computed_sha256"], live_clip_freeze,
        "the embedded clip is the clip the live session loaded"
    );
    assert_eq!(record["final_state"]["frame"], 60);
    assert_eq!(record["final_state"]["pose_hash"], live_pose_hash);
    let record_sha = record["record_sha256"].as_str().expect("record hash");
    assert_eq!(
        record_sha.len(),
        64,
        "record carries its SHA-256: {record_sha}"
    );
    assert_eq!(frozen["record_sha256"], record_sha);

    // Replay reproduces the final evaluated state exactly.
    let report = one_call(
        &mut server,
        11,
        "engine_session_replay",
        serde_json::json!({"path": "record.json"}),
    );
    assert_eq!(report["matches_record"], true, "replay matches: {report}");
    assert_eq!(report["calls_total"], 8);
    assert_eq!(
        report["calls_replayed"], 3,
        "clip load + step + seek re-applied"
    );
    assert_eq!(report["calls_skipped"], 0);
    assert_eq!(
        report["calls_replayed"].as_u64().expect("n")
            + report["calls_verified"].as_u64().expect("n")
            + report["calls_skipped"].as_u64().expect("n"),
        report["calls_total"].as_u64().expect("n"),
        "replay census closes over the record census"
    );
    assert_eq!(report["final_frame"], 60);
    assert_eq!(
        report["final_pose_hash"], live_pose_hash,
        "replayed pose hash equals the live capture hash"
    );
    server.shutdown();
}

// ---------------------------------------------------------------------
// Residue: a delivery is provenance-logged and named in the
// record's residue; replay skips it and still reproduces the
// evaluated state (a delivery never alters the pose).
// ---------------------------------------------------------------------

#[test]
fn delivery_is_residue_named_not_replayed() {
    let project = temp_dir("residue");
    let record_sha = delivery_project(&project);
    let mut server = RawServer::spawn(&project);
    let opened = one_call(
        &mut server,
        1,
        "engine_session_open",
        serde_json::json!({"rig_path": "rig.json"}),
    );
    let session_id = opened["session_id"].as_u64().expect("session id");
    let receipt = one_call(
        &mut server,
        2,
        "engine_deliver_asset",
        deliver_args(session_id, &record_sha, good_measurements_json()),
    );
    assert_eq!(receipt["gate"], "pass", "delivery passes: {receipt}");
    let stepped = one_call(
        &mut server,
        3,
        "engine_step",
        serde_json::json!({"session_id": session_id, "frames": 10}),
    );
    assert_eq!(stepped["frame"], 10);
    let frozen = one_call(
        &mut server,
        4,
        "engine_session_freeze",
        serde_json::json!({"session_id": session_id, "path": "record.json"}),
    );
    assert_eq!(frozen["calls"], 3, "open + delivery + step logged");
    let residue = frozen["residue"].as_array().expect("residue array").clone();
    assert_eq!(
        residue.len(),
        1,
        "exactly the delivery is residue: {residue:?}"
    );
    let wording = residue[0].as_str().expect("residue wording");
    assert!(
        wording.contains("call seq 2") && wording.contains("engine_deliver_asset"),
        "residue names the delivery call: {wording}"
    );
    let record = read_record(&project, "record.json");
    assert_eq!(record["residue"], serde_json::json!(residue));
    let report = one_call(
        &mut server,
        5,
        "engine_session_replay",
        serde_json::json!({"path": "record.json"}),
    );
    assert_eq!(report["matches_record"], true, "replay matches: {report}");
    assert_eq!(report["calls_total"], 3);
    assert_eq!(report["calls_replayed"], 1, "only the step re-applies");
    assert_eq!(
        report["calls_skipped"], 1,
        "the delivery is skipped, by census"
    );
    assert_eq!(report["residue"], serde_json::json!(residue));
    assert_eq!(report["final_pose_hash"], frozen["pose_hash"]);
    server.shutdown();
}

// ---------------------------------------------------------------------
// Tamper control: one altered argument in the record file is
// refused on replay by the record hash, by name.
// ---------------------------------------------------------------------

#[test]
fn tampered_record_argument_refuses_by_hash() {
    let project = temp_dir("tamper");
    std::fs::write(project.join("face-rig.json"), FACE_RIG).expect("write face rig");
    let mut server = RawServer::spawn(&project);
    let opened = one_call(
        &mut server,
        1,
        "engine_session_open",
        serde_json::json!({"rig_path": "face-rig.json"}),
    );
    let session_id = opened["session_id"].as_u64().expect("session id");
    let stepped = one_call(
        &mut server,
        2,
        "engine_step",
        serde_json::json!({"session_id": session_id, "frames": 5}),
    );
    assert_eq!(stepped["frame"], 5);
    let frozen = one_call(
        &mut server,
        3,
        "engine_session_freeze",
        serde_json::json!({"session_id": session_id, "path": "record.json"}),
    );
    assert_eq!(frozen["calls"], 2);
    // Positive direction first: the untampered record replays.
    let report = one_call(
        &mut server,
        4,
        "engine_session_replay",
        serde_json::json!({"path": "record.json"}),
    );
    assert_eq!(
        report["matches_record"], true,
        "honest record replays: {report}"
    );
    // One altered argument: the step's frame count 5 -> 6.
    let mut record = read_record(&project, "record.json");
    assert_eq!(
        record["calls"][1]["args"]["frames"], 5,
        "pre-tamper shape: {record}"
    );
    record["calls"][1]["args"]["frames"] = serde_json::json!(6);
    std::fs::write(
        project.join("record.json"),
        serde_json::to_string_pretty(&record).expect("serialize tampered"),
    )
    .expect("write tampered record");
    let refused = one_call(
        &mut server,
        5,
        "engine_session_replay",
        serde_json::json!({"path": "record.json"}),
    );
    let error = refused["error"].as_str().expect("typed error string");
    assert!(
        error.starts_with("LMN-RECORD-HASH"),
        "tamper refuses by record hash, got: {error}"
    );
    server.shutdown();
}

// ---------------------------------------------------------------------
// Census-mismatch control: a call removed from the record,
// with the record hash repaired exactly the documented way
// (blank the field, canonicalize, hash), is caught on replay
// as a state divergence — the log cannot be silently edited
// even by someone who knows the hash rule.
// ---------------------------------------------------------------------

#[test]
fn removed_call_with_repaired_hash_diverges_by_name() {
    let project = temp_dir("census");
    std::fs::write(project.join("face-rig.json"), FACE_RIG).expect("write face rig");
    let mut server = RawServer::spawn(&project);
    let opened = one_call(
        &mut server,
        1,
        "engine_session_open",
        serde_json::json!({"rig_path": "face-rig.json"}),
    );
    let session_id = opened["session_id"].as_u64().expect("session id");
    let stepped = one_call(
        &mut server,
        2,
        "engine_step",
        serde_json::json!({"session_id": session_id, "frames": 31}),
    );
    assert_eq!(stepped["frame"], 31);
    let sought = one_call(
        &mut server,
        3,
        "engine_seek",
        serde_json::json!({"session_id": session_id, "frame": 60}),
    );
    assert_eq!(sought["frame"], 60);
    let frozen = one_call(
        &mut server,
        4,
        "engine_session_freeze",
        serde_json::json!({"session_id": session_id, "path": "record.json"}),
    );
    assert_eq!(frozen["calls"], 3);
    // Remove the seek entry and renumber, so the record stays
    // well-formed; then repair the hash by the documented rule.
    let mut record = read_record(&project, "record.json");
    let calls = record["calls"].as_array_mut().expect("calls array");
    calls.retain(|c| c["tool"] != "engine_seek");
    assert_eq!(calls.len(), 2, "seek removed: {calls:?}");
    for (index, entry) in calls.iter_mut().enumerate() {
        entry["seq"] = serde_json::json!(index + 1);
    }
    record["record_sha256"] = serde_json::json!("");
    let canonical = lumen::engine::canonical::to_canonical_json(&record);
    record["record_sha256"] =
        serde_json::json!(lumen::engine::canonical::sha256_hex(canonical.as_bytes()));
    std::fs::write(
        project.join("record.json"),
        serde_json::to_string_pretty(&record).expect("serialize edited"),
    )
    .expect("write edited record");
    let refused = one_call(
        &mut server,
        5,
        "engine_session_replay",
        serde_json::json!({"path": "record.json"}),
    );
    let error = refused["error"].as_str().expect("typed error string");
    assert!(
        error.starts_with("LMN-REPLAY-DIVERGED"),
        "removed call diverges by name, got: {error}"
    );
    server.shutdown();
}
