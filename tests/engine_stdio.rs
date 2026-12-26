//! Engine stdio gates (U1-U3): the modern-era server serves
//! the twelve `engine_*` tools on the full registered
//! surface, drives a full session over stdio, and refuses a
//! missing rig with a typed refusal instead of a panic.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};

mod common;

const META: &str = r#""_meta": {"io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientInfo": {"name": "engine-test", "version": "0"}, "io.modelcontextprotocol/clientCapabilities": {}}"#;

fn lumen_bin() -> &'static str {
    env!("CARGO_BIN_EXE_lumen")
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "lumen-engine-{tag}-{}-{}",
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

fn tools_list(id: i64) -> String {
    format!(r#"{{"jsonrpc":"2.0","id":{id},"method":"tools/list","params":{{{META}}}}}"#)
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

const ENGINE_TOOLS: [&str; 12] = [
    "engine_capture",
    "engine_clip_load",
    "engine_deliver_asset",
    "engine_face_state",
    "engine_pose",
    "engine_seek",
    "engine_session_close",
    "engine_session_freeze",
    "engine_session_open",
    "engine_session_replay",
    "engine_session_status",
    "engine_step",
];

#[test]
fn tools_list_serves_the_registered_surface_with_the_12_engine_names() {
    let project = temp_dir("list");
    let mut server = RawServer::spawn(&project);
    let frames = server.exchange(&[tools_list(1)], 1);
    let tools = by_id(&frames, 1)["result"]["tools"]
        .as_array()
        .expect("tools array")
        .clone();
    let names: Vec<&str> = tools
        .iter()
        .map(|t| t["name"].as_str().expect("tool name"))
        .collect();
    // The served surface is the registered surface, derived
    // from the live server by the harness (tests/common) — no
    // hand-kept count here (ponytail audit L-P1, 2026-12-25).
    let mut sorted: Vec<String> = names.iter().map(|s| s.to_string()).collect();
    sorted.sort();
    assert_eq!(
        sorted,
        common::registered_tool_names(),
        "tools/list serves exactly the registered surface: {tools:?}"
    );
    for engine_tool in ENGINE_TOOLS {
        assert!(
            names.contains(&engine_tool),
            "missing {engine_tool} in {names:?}"
        );
    }
    server.shutdown();
}

#[test]
fn engine_session_open_with_missing_rig_is_a_typed_refusal() {
    let project = temp_dir("missing");
    let mut server = RawServer::spawn(&project);
    let frames = server.exchange(
        &[call(
            1,
            "engine_session_open",
            serde_json::json!({"rig_path": "rigs/nope.json"}),
        )],
        1,
    );
    let body = result_json(by_id(&frames, 1));
    let error = body["error"].as_str().expect("typed error string");
    assert!(
        error.starts_with("LMN-PATH-NOT-FOUND"),
        "typed refusal, got: {error}"
    );
    server.shutdown();
}

const TEST_RIG: &str = r#"{
  "format": "lumen-rig/1",
  "name": "stdio-mannequin",
  "nodes": [
    {"id": "root", "parent": null, "translation": [0.0, 0.0, 0.0]},
    {"id": "spine", "parent": "root", "translation": [0.0, 1.0, 0.0]}
  ],
  "parameters": [{"id": "bob", "default": [0.0, 0.0]}],
  "morphs": [],
  "sprites": []
}"#;

#[test]
fn engine_session_full_lifecycle_over_stdio() {
    let project = temp_dir("lifecycle");
    std::fs::write(project.join("rig.json"), TEST_RIG).expect("write rig");
    let mut server = RawServer::spawn(&project);
    let frames = server.exchange(
        &[call(
            1,
            "engine_session_open",
            serde_json::json!({"rig_path": "rig.json"}),
        )],
        1,
    );
    let opened = result_json(by_id(&frames, 1));
    let session_id = opened["session_id"].as_u64().expect("session id");
    assert_eq!(opened["rig"]["nodes"], 2);
    // The server dispatches concurrent requests concurrently,
    // so state-dependent calls are issued one exchange at a
    // time: each assertion is ordered after the mutation it
    // reads by construction, never by arrival luck.
    let frames = server.exchange(
        &[call(
            2,
            "engine_step",
            serde_json::json!({"session_id": session_id, "frames": 120}),
        )],
        1,
    );
    let stepped = result_json(by_id(&frames, 2));
    assert_eq!(stepped["frame"], 120);
    let frames = server.exchange(
        &[call(
            3,
            "engine_seek",
            serde_json::json!({"session_id": session_id, "frame": 120}),
        )],
        1,
    );
    let sought = result_json(by_id(&frames, 3));
    // seek/step equivalence over the wire, hash for hash.
    assert_eq!(stepped["pose_hash"], sought["pose_hash"]);
    let frames = server.exchange(
        &[call(
            4,
            "engine_pose",
            serde_json::json!({"session_id": session_id}),
        )],
        1,
    );
    let pose = result_json(by_id(&frames, 4));
    assert_eq!(pose["pose_hash"], stepped["pose_hash"]);
    assert_eq!(pose["nodes"].as_array().expect("nodes").len(), 2);
    let frames = server.exchange(
        &[call(
            5,
            "engine_session_status",
            serde_json::json!({"session_id": session_id}),
        )],
        1,
    );
    let status = result_json(by_id(&frames, 5));
    assert_eq!(status["frame"], 120);
    assert_eq!(status["rig_name"], "stdio-mannequin");
    let frames = server.exchange(
        &[call(
            6,
            "engine_session_close",
            serde_json::json!({"session_id": session_id}),
        )],
        1,
    );
    let closed = result_json(by_id(&frames, 6));
    assert_eq!(closed["closed"], true);
    let frames = server.exchange(
        &[call(
            7,
            "engine_pose",
            serde_json::json!({"session_id": session_id}),
        )],
        1,
    );
    let after = result_json(by_id(&frames, 7));
    assert!(
        after["error"]
            .as_str()
            .expect("typed error")
            .starts_with("LMN-SESSION-UNKNOWN"),
        "closed session refuses typed: {after}"
    );
    server.shutdown();
}

// ---------------------------------------------------------------------
// U2: engine_deliver_asset — canon-gated delivery + ledger.
// Fixture pattern follows tests/canon.rs (sfw_store): a small
// SFW record with proportion + register bands in a temp store.
// ---------------------------------------------------------------------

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

/// Writes the rig, the atlas asset (unless `with_asset` is
/// false), and the canon record into a temp project root.
/// Returns the record's SHA-256 pin.
fn delivery_project(project: &std::path::Path, with_asset: bool) -> String {
    std::fs::write(project.join("rig.json"), DELIVERY_RIG).expect("write rig");
    if with_asset {
        std::fs::create_dir_all(project.join("assets")).expect("assets dir");
        std::fs::write(project.join("assets/atlas.png"), ASSET_BYTES).expect("write asset");
    }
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
    lumen::canon_record::sha256_hex(&bytes)
}

fn good_measurements_json() -> serde_json::Value {
    serde_json::json!({"measurements": {
        "face_width_height_ratio": 0.86,
        "ink_colour_distance": 0.03,
        "shadow_edge_hardness": 0.88,
        "blush_coverage": 0.13
    }})
}

fn drifted_measurements_json() -> serde_json::Value {
    // face_width_height_ratio 0.30 vs target 0.86 +/- 0.12: drift.
    serde_json::json!({"measurements": {
        "face_width_height_ratio": 0.30,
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

fn open_delivery_session(server: &mut RawServer) -> u64 {
    let frames = server.exchange(
        &[call(
            1,
            "engine_session_open",
            serde_json::json!({"rig_path": "rig.json"}),
        )],
        1,
    );
    result_json(by_id(&frames, 1))["session_id"]
        .as_u64()
        .expect("session id")
}

fn status_deliveries(server: &mut RawServer, id: i64, session_id: u64) -> serde_json::Value {
    let frames = server.exchange(
        &[call(
            id,
            "engine_session_status",
            serde_json::json!({"session_id": session_id}),
        )],
        1,
    );
    result_json(by_id(&frames, id))["deliveries"].clone()
}

fn ledger_path(project: &std::path::Path) -> PathBuf {
    project.join("engine").join("deliveries.jsonl")
}

#[test]
fn engine_deliver_asset_binds_and_ledgers_on_gate_pass() {
    let project = temp_dir("deliver");
    let record_sha = delivery_project(&project, true);
    let asset_sha = lumen::canon_record::sha256_hex(ASSET_BYTES);
    let mut server = RawServer::spawn(&project);
    let session_id = open_delivery_session(&mut server);
    let frames = server.exchange(
        &[call(
            2,
            "engine_deliver_asset",
            deliver_args(session_id, &record_sha, good_measurements_json()),
        )],
        1,
    );
    let receipt = result_json(by_id(&frames, 2));
    assert_eq!(receipt["gate"], "pass", "delivery receipt: {receipt}");
    assert_eq!(receipt["asset_sha256"], asset_sha);
    assert_eq!(receipt["record_sha256"], record_sha);
    assert_eq!(receipt["keeper_chain_sha256"], DELIVERY_KEEPER_SHA);
    assert_eq!(receipt["node"], "companion");
    assert_eq!(receipt["ledger_path"], "engine/deliveries.jsonl");
    assert_eq!(receipt["ledger_seq"], 1);
    // The binding is visible in session status.
    let deliveries = status_deliveries(&mut server, 3, session_id);
    let deliveries = deliveries.as_array().expect("deliveries array");
    assert_eq!(deliveries.len(), 1, "one binding: {deliveries:?}");
    assert_eq!(deliveries[0]["handle"], DELIVERY_HANDLE);
    assert_eq!(deliveries[0]["node"], "companion");
    assert_eq!(deliveries[0]["source_path"], "assets/atlas.png");
    assert_eq!(deliveries[0]["asset_sha256"], asset_sha);
    assert_eq!(deliveries[0]["record_sha256"], record_sha);
    assert_eq!(deliveries[0]["keeper_chain_sha256"], DELIVERY_KEEPER_SHA);
    assert_eq!(deliveries[0]["caller_lane"], "qompass");
    // The ledger holds exactly one entry whose fields match.
    let text = std::fs::read_to_string(ledger_path(&project)).expect("ledger exists");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 1, "one ledger entry: {text}");
    let entry: serde_json::Value = serde_json::from_str(lines[0]).expect("ledger entry is JSON");
    assert_eq!(entry["seq"], 1);
    assert_eq!(entry["session_id"], session_id);
    assert_eq!(entry["rig_name"], "stdio-delivery");
    assert_eq!(entry["handle"], DELIVERY_HANDLE);
    assert_eq!(entry["node"], "companion");
    assert_eq!(entry["source_path"], "assets/atlas.png");
    assert_eq!(entry["asset_sha256"], asset_sha);
    assert_eq!(entry["record_sha256"], record_sha);
    assert_eq!(entry["keeper_chain_sha256"], DELIVERY_KEEPER_SHA);
    assert_eq!(entry["caller_lane"], "qompass");
    server.shutdown();
}

/// Positive control: the gate has teeth in this harness. The
/// same delivery passes with honest measurements and refuses
/// with one measurement altered — both directions in one run —
/// and the refusal binds nothing and writes nothing.
#[test]
fn engine_deliver_asset_gate_teeth_positive_control() {
    let project = temp_dir("teeth");
    let record_sha = delivery_project(&project, true);
    let mut server = RawServer::spawn(&project);
    let session_id = open_delivery_session(&mut server);
    let frames = server.exchange(
        &[call(
            2,
            "engine_deliver_asset",
            deliver_args(session_id, &record_sha, good_measurements_json()),
        )],
        1,
    );
    let receipt = result_json(by_id(&frames, 2));
    assert_eq!(receipt["gate"], "pass", "honest delivery passes: {receipt}");
    let ledger_before = std::fs::read(ledger_path(&project)).expect("ledger after pass");
    let frames = server.exchange(
        &[call(
            3,
            "engine_deliver_asset",
            deliver_args(session_id, &record_sha, drifted_measurements_json()),
        )],
        1,
    );
    let refused = result_json(by_id(&frames, 3));
    assert_eq!(
        refused["refusal"], "drift_detected",
        "altered measurement refuses: {refused}"
    );
    let deliveries = status_deliveries(&mut server, 4, session_id);
    assert_eq!(
        deliveries.as_array().expect("deliveries").len(),
        1,
        "refusal bound nothing new: {deliveries}"
    );
    let ledger_after = std::fs::read(ledger_path(&project)).expect("ledger after refusal");
    assert_eq!(ledger_before, ledger_after, "refusal wrote no ledger entry");
    server.shutdown();
}

#[test]
fn engine_deliver_asset_drifted_measurements_refuse_clean() {
    let project = temp_dir("drift");
    let record_sha = delivery_project(&project, true);
    let mut server = RawServer::spawn(&project);
    let session_id = open_delivery_session(&mut server);
    let frames = server.exchange(
        &[call(
            2,
            "engine_deliver_asset",
            deliver_args(session_id, &record_sha, drifted_measurements_json()),
        )],
        1,
    );
    let refused = result_json(by_id(&frames, 2));
    assert_eq!(
        refused["refusal"], "drift_detected",
        "drift refusal: {refused}"
    );
    let deliveries = status_deliveries(&mut server, 3, session_id);
    assert_eq!(
        deliveries.as_array().expect("deliveries").len(),
        0,
        "no binding on gate FAIL: {deliveries}"
    );
    assert!(
        !ledger_path(&project).exists(),
        "no ledger write on gate FAIL"
    );
    server.shutdown();
}

#[test]
fn engine_deliver_asset_unknown_record_pin_refuses_clean() {
    let project = temp_dir("stale");
    let _record_sha = delivery_project(&project, true);
    let mut server = RawServer::spawn(&project);
    let session_id = open_delivery_session(&mut server);
    let frames = server.exchange(
        &[call(
            2,
            "engine_deliver_asset",
            deliver_args(
                session_id,
                "0000000000000000000000000000000000000000000000000000000000000000",
                good_measurements_json(),
            ),
        )],
        1,
    );
    let refused = result_json(by_id(&frames, 2));
    assert_eq!(
        refused["refusal"], "record_stale",
        "stale pin refusal: {refused}"
    );
    let deliveries = status_deliveries(&mut server, 3, session_id);
    assert_eq!(deliveries.as_array().expect("deliveries").len(), 0);
    assert!(!ledger_path(&project).exists(), "no ledger write");
    server.shutdown();
}

#[test]
fn engine_deliver_asset_unanchored_refuses_clean() {
    let project = temp_dir("unanchored");
    let record_sha = delivery_project(&project, true);
    let mut server = RawServer::spawn(&project);
    let session_id = open_delivery_session(&mut server);
    let mut args = deliver_args(session_id, &record_sha, good_measurements_json());
    args.as_object_mut()
        .expect("args object")
        .remove("anchor_sha256");
    let frames = server.exchange(&[call(2, "engine_deliver_asset", args)], 1);
    let refused = result_json(by_id(&frames, 2));
    assert_eq!(
        refused["refusal"], "unanchored_lineage",
        "unanchored refusal: {refused}"
    );
    let deliveries = status_deliveries(&mut server, 3, session_id);
    assert_eq!(deliveries.as_array().expect("deliveries").len(), 0);
    assert!(!ledger_path(&project).exists(), "no ledger write");
    server.shutdown();
}

#[test]
fn engine_deliver_asset_missing_asset_is_typed_refusal() {
    let project = temp_dir("noasset");
    let record_sha = delivery_project(&project, false);
    let mut server = RawServer::spawn(&project);
    let session_id = open_delivery_session(&mut server);
    let frames = server.exchange(
        &[call(
            2,
            "engine_deliver_asset",
            deliver_args(session_id, &record_sha, good_measurements_json()),
        )],
        1,
    );
    let refused = result_json(by_id(&frames, 2));
    let error = refused["error"].as_str().expect("typed error string");
    assert!(
        error.starts_with("LMN-PATH-NOT-FOUND"),
        "typed refusal, got: {error}"
    );
    let deliveries = status_deliveries(&mut server, 3, session_id);
    assert_eq!(deliveries.as_array().expect("deliveries").len(), 0);
    assert!(!ledger_path(&project).exists(), "no ledger write");
    server.shutdown();
}

#[test]
fn engine_deliver_asset_unknown_session_is_typed_refusal() {
    let project = temp_dir("nosession");
    let record_sha = delivery_project(&project, true);
    let mut server = RawServer::spawn(&project);
    let frames = server.exchange(
        &[call(
            1,
            "engine_deliver_asset",
            deliver_args(999, &record_sha, good_measurements_json()),
        )],
        1,
    );
    let refused = result_json(by_id(&frames, 1));
    let error = refused["error"].as_str().expect("typed error string");
    assert!(
        error.starts_with("LMN-SESSION-UNKNOWN"),
        "typed refusal, got: {error}"
    );
    assert!(!ledger_path(&project).exists(), "no ledger write");
    server.shutdown();
}

// ---------------------------------------------------------------------
// U3: facestate + capture — the determinism suite over stdio.
// Twin-run (two independent sessions stepped identically),
// seek ≡ step (capture hash AND body), a positive control
// with teeth (one altered key changes the capture hash and
// the face state), and the face solve at sampled frames.
// All state-dependent calls go one exchange at a time (the
// house harness law from U1).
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

fn one_call(
    server: &mut RawServer,
    id: i64,
    name: &str,
    arguments: serde_json::Value,
) -> serde_json::Value {
    let frames = server.exchange(&[call(id, name, arguments)], 1);
    result_json(by_id(&frames, id))
}

fn open_face_session(server: &mut RawServer, id: i64, clip_path: &str) -> u64 {
    let opened = one_call(
        server,
        id,
        "engine_session_open",
        serde_json::json!({"rig_path": "face-rig.json"}),
    );
    let session_id = opened["session_id"].as_u64().expect("session id");
    let loaded = one_call(
        server,
        id + 1000,
        "engine_clip_load",
        serde_json::json!({"session_id": session_id, "path": clip_path}),
    );
    assert!(loaded.get("error").is_none(), "face clip loads: {loaded}");
    session_id
}

fn capture(server: &mut RawServer, id: i64, session_id: u64) -> serde_json::Value {
    one_call(
        server,
        id,
        "engine_capture",
        serde_json::json!({"session_id": session_id}),
    )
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

#[test]
fn engine_u3_determinism_suite_over_stdio() {
    let project = temp_dir("u3");
    std::fs::write(project.join("face-rig.json"), FACE_RIG).expect("write face rig");
    std::fs::write(project.join("face-clip.json"), face_clip_json(1.0)).expect("write face clip");
    // The positive control's clip: exactly one key altered
    // (the blink peak 1.0 -> 0.5).
    std::fs::write(project.join("face-clip-altered.json"), face_clip_json(0.5))
        .expect("write altered face clip");
    let mut server = RawServer::spawn(&project);

    // Unknown sessions refuse typed for both new tools.
    let refused = capture(&mut server, 1, 999);
    assert!(
        refused["error"]
            .as_str()
            .expect("typed error")
            .starts_with("LMN-SESSION-UNKNOWN"),
        "capture on an unknown session refuses typed: {refused}"
    );
    let refused = one_call(
        &mut server,
        2,
        "engine_face_state",
        serde_json::json!({"session_id": 999}),
    );
    assert!(
        refused["error"]
            .as_str()
            .expect("typed error")
            .starts_with("LMN-SESSION-UNKNOWN"),
        "face_state on an unknown session refuses typed: {refused}"
    );

    // Twin-run: sessions A and B, stepped identically through
    // the checkpoint frames 15, 31, 60.
    let a = open_face_session(&mut server, 10, "face-clip.json");
    let b = open_face_session(&mut server, 20, "face-clip.json");
    // Session C reaches the same frames by seeking.
    let c = open_face_session(&mut server, 30, "face-clip.json");
    let checkpoints: [(i64, i64); 3] = [(15, 15), (16, 31), (29, 60)];
    let mut id = 100;
    for (advance, frame) in checkpoints {
        for session in [a, b] {
            let stepped = one_call(
                &mut server,
                id,
                "engine_step",
                serde_json::json!({"session_id": session, "frames": advance}),
            );
            id += 1;
            assert_eq!(stepped["frame"], frame, "step lands on the checkpoint");
        }
        let sought = one_call(
            &mut server,
            id,
            "engine_seek",
            serde_json::json!({"session_id": c, "frame": frame}),
        );
        id += 1;
        assert_eq!(sought["frame"], frame);
        let cap_a = capture(&mut server, id, a);
        id += 1;
        let cap_b = capture(&mut server, id, b);
        id += 1;
        let cap_c = capture(&mut server, id, c);
        id += 1;
        // Twin-run: identical capture hash AND body.
        assert_eq!(cap_a["sha256"], cap_b["sha256"], "twin-run hash at {frame}");
        assert_eq!(
            cap_a["canonical"], cap_b["canonical"],
            "twin-run body at {frame}"
        );
        // Seek ≡ step: identical capture hash AND body.
        assert_eq!(
            cap_a["sha256"], cap_c["sha256"],
            "seek = step hash at {frame}"
        );
        assert_eq!(
            cap_a["canonical"], cap_c["canonical"],
            "seek = step body at {frame}"
        );
        // The capture hash is the pose hash the U1 tools report.
        assert_eq!(cap_a["sha256"], sought["pose_hash"], "capture = pose hash");
        assert_eq!(cap_a["frame"], frame);
    }

    // Face solve at frame 31 (session A sits there after the
    // last checkpoint is 60 — seek it back; seek is a pure
    // recompute, so the state is the frame-31 state).
    let sought = one_call(
        &mut server,
        id,
        "engine_seek",
        serde_json::json!({"session_id": a, "frame": 31}),
    );
    id += 1;
    assert_eq!(sought["frame"], 31);
    let state = one_call(
        &mut server,
        id,
        "engine_face_state",
        serde_json::json!({"session_id": a}),
    );
    id += 1;
    assert_eq!(state["frame"], 31);
    assert!(
        (face_channel(&state, "Fac_EyeBlink_L") - 1.0).abs() < 1e-6,
        "blink peak at 31: {state}"
    );
    assert!(
        (face_channel(&state, "Fac_MouthSmile") - 0.2).abs() < 1e-6,
        "smile at 31: {state}"
    );
    assert!(
        (face_channel(&state, "mat.flush") - 0.31).abs() < 1e-4,
        "flush ramp at 31: {state}"
    );
    let cap_a31 = capture(&mut server, id, a);
    id += 1;

    // Positive control with teeth: session D loads the clip
    // with the one altered key. At frame 31 its capture hash
    // must DIFFER (the hash is not vacuous) and its face
    // state must show the altered peak.
    let d = open_face_session(&mut server, 40, "face-clip-altered.json");
    let sought = one_call(
        &mut server,
        id,
        "engine_seek",
        serde_json::json!({"session_id": d, "frame": 31}),
    );
    id += 1;
    assert_eq!(sought["frame"], 31);
    let cap_d31 = capture(&mut server, id, d);
    id += 1;
    assert_ne!(
        cap_d31["sha256"], cap_a31["sha256"],
        "one altered key changes the capture hash"
    );
    assert_ne!(
        cap_d31["canonical"], cap_a31["canonical"],
        "one altered key changes the capture body"
    );
    let state_d = one_call(
        &mut server,
        id,
        "engine_face_state",
        serde_json::json!({"session_id": d}),
    );
    assert!(
        (face_channel(&state_d, "Fac_EyeBlink_L") - 0.5).abs() < 1e-6,
        "altered blink peak in face state: {state_d}"
    );
    server.shutdown();
}
