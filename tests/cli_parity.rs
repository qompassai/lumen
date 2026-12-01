//! CLI/MCP parity gates (dual-usability rewrite #5, 2026-12-01):
//! the canon, ingest, and generation MCP tools and their CLI
//! faces (`canon`, `ingest`, `gen`) run through one shared face
//! function per operation, so both surfaces must return the same
//! rendered result for the same operation — and refuse the same
//! planted invalid input with the same refusal.
//!
//! Count: 8 tests — 4 validation, 4 adversarial. Each test drives
//! the real binary twice: once as an MCP stdio server (modern
//! era, the engine_stdio.rs harness pattern) and once as a CLI.
//! Semantic equality is parsed-JSON equality; the generation
//! refusal is compared as an exact string. Generation parity is
//! proven on the unconfigured-lane refusal path — the only path
//! exercisable without a live backend; the configured path runs
//! the identical face code by construction.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};

const META: &str = r#""_meta": {"io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientInfo": {"name": "parity-test", "version": "0"}, "io.modelcontextprotocol/clientCapabilities": {}}"#;

const ANCHOR_SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const AUTHORITY_SHA: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn lumen_bin() -> &'static str {
    env!("CARGO_BIN_EXE_lumen")
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "lumen-parity-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

// ---------------------------------------------------------------------------
// MCP stdio harness (pattern from tests/engine_stdio.rs)
// ---------------------------------------------------------------------------

struct RawServer {
    child: Child,
    stdin: ChildStdin,
    frames_rx: std::sync::mpsc::Receiver<String>,
}

const REPLY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

impl RawServer {
    fn spawn(project: &Path) -> RawServer {
        let mut child = Command::new(lumen_bin())
            .env_remove("LUMEN_POLICY")
            .env_remove("LUMEN_ALLOW_REMOTE_BRP")
            .env_remove("LUMEN_CONFIG")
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

    /// Sends one tools/call and returns the result's text content
    /// (identical handling for success and error results: both
    /// carry the tool's rendered string as the text content).
    fn call_tool(&mut self, id: i64, name: &str, arguments: serde_json::Value) -> String {
        let frame = format!(
            r#"{{"jsonrpc":"2.0","id":{id},"method":"tools/call","params":{{"name":"{name}","arguments":{arguments},{META}}}}}"#
        );
        self.stdin.write_all(frame.as_bytes()).expect("write frame");
        self.stdin.write_all(b"\n").expect("write newline");
        self.stdin.flush().expect("flush");
        let line = self
            .frames_rx
            .recv_timeout(REPLY_TIMEOUT)
            .expect("server frame within the reply bound");
        let value: serde_json::Value = serde_json::from_str(&line).expect("server frame is JSON");
        assert_eq!(
            value.get("id").and_then(serde_json::Value::as_i64),
            Some(id),
            "frame id mismatch: {value}"
        );
        value
            .pointer("/result/content/0/text")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_else(|| panic!("no text content in result: {value}"))
            .to_string()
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

// ---------------------------------------------------------------------------
// CLI harness
// ---------------------------------------------------------------------------

struct CliOutcome {
    code: i32,
    stdout: String,
}

fn run_cli(project: &Path, args: &[&str]) -> CliOutcome {
    let output = Command::new(lumen_bin())
        .args(args)
        .env_remove("LUMEN_POLICY")
        .env_remove("LUMEN_ALLOW_REMOTE_BRP")
        .env_remove("LUMEN_CONFIG")
        .env_remove("ATELIER_CONFIG")
        .env("HOME", project)
        .env("LUMEN_PROJECT_ROOT", project)
        .output()
        .expect("run lumen CLI");
    CliOutcome {
        code: output.status.code().expect("CLI exit code"),
        stdout: String::from_utf8(output.stdout).expect("CLI stdout is UTF-8"),
    }
}

fn parse(text: &str) -> serde_json::Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("not JSON: {e}\n{text}"))
}

// ---------------------------------------------------------------------------
// Canon fixture (the tests/canon.rs SFW store pattern)
// ---------------------------------------------------------------------------

fn sfw_store(root: &Path) -> String {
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
            "sha256": ANCHOR_SHA, "adopted_by": "Owner",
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
            "handle": "artifact://test/authority.png", "sha256": AUTHORITY_SHA
        }],
        "keeper_chain": []
    });
    let dir = root.join("canon").join("qompass");
    std::fs::create_dir_all(&dir).expect("store dir");
    let bytes = serde_json::to_vec(&record).expect("serialize");
    std::fs::write(dir.join("testchar.json"), &bytes).expect("write record");
    canon_record::sha256_hex(&bytes)
}

const HANDLE: &str = "canon://qompass/testchar@1";

fn good_measurements_json() -> serde_json::Value {
    serde_json::json!({
        "measurements": {
            "face_width_height_ratio": 0.86,
            "ink_colour_distance": 0.03,
            "shadow_edge_hardness": 0.88,
            "blush_coverage": 0.13
        },
        "source": "cli-parity fixture"
    })
}

// ---------------------------------------------------------------------------
// Ingest fixtures: the registered valve-biped profile + mapping,
// the crate's reference rig, and a hand-authored elbow motion in
// the surface's SourceMotion document shape.
// ---------------------------------------------------------------------------

struct IngestDocs {
    dir: PathBuf,
    profile: String,
    mapping: String,
    rig: String,
    motion: String,
}

fn quat_z(deg: f64) -> [f64; 4] {
    let half = deg.to_radians() / 2.0;
    [0.0, 0.0, -half.sin(), half.cos()]
}

fn motion_json(rotation_frame30: serde_json::Value) -> String {
    let doc = serde_json::json!({
        "profile": "valve-biped",
        "frame_time": 1.0 / 30.0,
        "joints": [
            {"joint": "ValveBiped.Bip01_L_Forearm", "keys": [
                {"frame": 0, "translation": null, "rotation": null},
                {"frame": 30, "translation": null, "rotation": rotation_frame30}
            ]},
            {"joint": "ValveBiped.Bip01_L_Finger0", "keys": [
                {"frame": 0, "translation": null,
                 "rotation": {"quat": quat_z(10.0)}},
                {"frame": 30, "translation": null,
                 "rotation": {"quat": quat_z(40.0)}}
            ]}
        ],
        "morphs": []
    });
    serde_json::to_string(&doc).expect("serialize motion")
}

fn ingest_docs(tag: &str, motion: String) -> IngestDocs {
    let dir = temp_dir(tag);
    let manifest = env!("CARGO_MANIFEST_DIR");
    let profile = std::fs::read_to_string(format!(
        "{manifest}/crates/lumen-ingest/profiles/valve-biped.json"
    ))
    .expect("read profile fixture");
    let mapping = std::fs::read_to_string(format!(
        "{manifest}/crates/lumen-ingest/mappings/valve-biped.json"
    ))
    .expect("read mapping fixture");
    let rig = serde_json::to_string(&lumen_ingest::mapping::reference_rig_value())
        .expect("serialize reference rig");
    std::fs::write(dir.join("profile.json"), &profile).expect("write profile");
    std::fs::write(dir.join("mapping.json"), &mapping).expect("write mapping");
    std::fs::write(dir.join("rig.json"), &rig).expect("write rig");
    std::fs::write(dir.join("motion.json"), &motion).expect("write motion");
    IngestDocs {
        dir,
        profile,
        mapping,
        rig,
        motion,
    }
}

fn ingest_cli_args(docs: &IngestDocs) -> Vec<String> {
    vec![
        "ingest".into(),
        "clip".into(),
        "--profile".into(),
        docs.dir.join("profile.json").display().to_string(),
        "--mapping".into(),
        docs.dir.join("mapping.json").display().to_string(),
        "--rig".into(),
        docs.dir.join("rig.json").display().to_string(),
        "--motion".into(),
        docs.dir.join("motion.json").display().to_string(),
        "--clip-name".into(),
        "parity-clip".into(),
        "--rate-num".into(),
        "30".into(),
        "--rate-den".into(),
        "1".into(),
    ]
}

// ---------------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------------

#[test]
fn canon_resolve_parity() {
    let project = temp_dir("canon-resolve");
    let sha = sfw_store(&project);
    let mut server = RawServer::spawn(&project);
    let mcp = server.call_tool(
        1,
        "canon_resolve",
        serde_json::json!({
            "handle": HANDLE, "record_sha256": sha, "caller_lane": "qompass"
        }),
    );
    server.shutdown();
    let cli = run_cli(
        &project,
        &[
            "canon",
            "resolve",
            "--handle",
            HANDLE,
            "--record-sha256",
            &sha,
            "--caller-lane",
            "qompass",
        ],
    );
    assert_eq!(cli.code, 0, "CLI resolve must succeed: {}", cli.stdout);
    assert_eq!(parse(&mcp), parse(cli.stdout.trim_end()));
    assert_eq!(parse(&mcp)["id"], "qompass/testchar");
}

#[test]
fn canon_gate_parity() {
    let project = temp_dir("canon-gate");
    let sha = sfw_store(&project);
    let measurements = good_measurements_json();
    let mut server = RawServer::spawn(&project);
    let mcp = server.call_tool(
        1,
        "canon_gate",
        serde_json::json!({
            "handle": HANDLE, "record_sha256": sha, "caller_lane": "qompass",
            "anchor_sha256": ANCHOR_SHA, "measurements": measurements
        }),
    );
    server.shutdown();
    let cli = run_cli(
        &project,
        &[
            "canon",
            "gate",
            "--handle",
            HANDLE,
            "--record-sha256",
            &sha,
            "--caller-lane",
            "qompass",
            "--anchor-sha256",
            ANCHOR_SHA,
            "--measurements",
            &measurements.to_string(),
        ],
    );
    assert_eq!(cli.code, 0, "CLI gate must succeed: {}", cli.stdout);
    assert_eq!(parse(&mcp), parse(cli.stdout.trim_end()));
    assert_eq!(parse(&mcp), serde_json::json!({"verdict": "pass"}));
}

#[test]
fn ingest_clip_parity() {
    let docs = ingest_docs(
        "ingest-clip",
        motion_json(serde_json::json!({"quat": quat_z(90.0)})),
    );
    let project = temp_dir("ingest-project");
    let mut server = RawServer::spawn(&project);
    let mcp = server.call_tool(
        1,
        "lumen_ingest_clip",
        serde_json::json!({
            "profile": docs.profile, "mapping": docs.mapping,
            "rig": docs.rig, "motion": docs.motion,
            "clip_name": "parity-clip", "rate_num": 30, "rate_den": 1
        }),
    );
    server.shutdown();
    let args = ingest_cli_args(&docs);
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let cli = run_cli(&project, &arg_refs);
    assert_eq!(cli.code, 0, "CLI ingest must succeed: {}", cli.stdout);
    let mcp_value = parse(&mcp);
    let cli_value = parse(cli.stdout.trim_end());
    assert_eq!(mcp_value, cli_value);
    assert!(
        mcp_value["clip_sha256"]
            .as_str()
            .is_some_and(|s| s.len() == 64),
        "frozen clip carries its SHA-256: {mcp_value}"
    );
}

#[test]
fn generation_status_parity_unconfigured() {
    // No atelier config under the temp HOME: both faces serve the
    // identical config_missing refusal (exact-string comparison).
    let project = temp_dir("gen-status");
    let mut server = RawServer::spawn(&project);
    let mcp = server.call_tool(1, "lumen_status", serde_json::json!({}));
    server.shutdown();
    let cli = run_cli(&project, &["gen", "status"]);
    assert_eq!(cli.code, 1, "unconfigured CLI status must refuse");
    assert_eq!(mcp, cli.stdout.trim_end());
    assert!(
        mcp.contains("config_missing"),
        "refusal names config_missing: {mcp}"
    );
}

// ---------------------------------------------------------------------------
// Adversarial: planted invalid inputs, refused identically
// ---------------------------------------------------------------------------

#[test]
fn canon_resolve_wrong_pin_refused_identically() {
    let project = temp_dir("canon-badpin");
    let _sha = sfw_store(&project);
    let wrong = "0".repeat(64);
    let mut server = RawServer::spawn(&project);
    let mcp = server.call_tool(
        1,
        "canon_resolve",
        serde_json::json!({
            "handle": HANDLE, "record_sha256": wrong, "caller_lane": "qompass"
        }),
    );
    server.shutdown();
    let cli = run_cli(
        &project,
        &[
            "canon",
            "resolve",
            "--handle",
            HANDLE,
            "--record-sha256",
            &wrong,
            "--caller-lane",
            "qompass",
        ],
    );
    assert_eq!(cli.code, 1, "wrong pin must refuse: {}", cli.stdout);
    assert_eq!(parse(&mcp), parse(cli.stdout.trim_end()));
}

#[test]
fn canon_gate_bad_measurements_refused_identically() {
    let project = temp_dir("canon-badmeasurements");
    let sha = sfw_store(&project);
    let bad = serde_json::json!({"measurements": "not-a-map"});
    let mut server = RawServer::spawn(&project);
    let mcp = server.call_tool(
        1,
        "canon_gate",
        serde_json::json!({
            "handle": HANDLE, "record_sha256": sha, "caller_lane": "qompass",
            "anchor_sha256": ANCHOR_SHA, "measurements": bad
        }),
    );
    server.shutdown();
    let cli = run_cli(
        &project,
        &[
            "canon",
            "gate",
            "--handle",
            HANDLE,
            "--record-sha256",
            &sha,
            "--caller-lane",
            "qompass",
            "--anchor-sha256",
            ANCHOR_SHA,
            "--measurements",
            &bad.to_string(),
        ],
    );
    assert_eq!(cli.code, 1, "bad measurements must refuse: {}", cli.stdout);
    assert_eq!(parse(&mcp), parse(cli.stdout.trim_end()));
    assert!(
        mcp.contains("bad measurements"),
        "refusal names the cause: {mcp}"
    );
}

#[test]
fn canon_generate_bad_input_kind_refused_identically() {
    let project = temp_dir("canon-badkind");
    let sha = sfw_store(&project);
    let inputs = serde_json::json!([{"kind": "bogus", "handle": "x", "sha256": "y"}]);
    let mut server = RawServer::spawn(&project);
    let mcp = server.call_tool(
        1,
        "canon_generate",
        serde_json::json!({
            "handle": HANDLE, "record_sha256": sha, "caller_lane": "qompass",
            "anchor_role": "primary", "backend": "fixture-backend",
            "params": {}, "inputs": inputs, "outputs": null
        }),
    );
    server.shutdown();
    let cli = run_cli(
        &project,
        &[
            "canon",
            "generate",
            "--handle",
            HANDLE,
            "--record-sha256",
            &sha,
            "--caller-lane",
            "qompass",
            "--anchor-role",
            "primary",
            "--backend",
            "fixture-backend",
            "--inputs",
            &inputs.to_string(),
        ],
    );
    assert_eq!(cli.code, 1, "bad input kind must refuse: {}", cli.stdout);
    assert_eq!(parse(&mcp), parse(cli.stdout.trim_end()));
    assert!(
        mcp.contains("bad input kind: bogus"),
        "refusal names the kind: {mcp}"
    );
}

#[test]
fn ingest_euler_motion_refused_identically() {
    let docs = ingest_docs(
        "ingest-euler",
        motion_json(serde_json::json!({"euler": [0.0, 0.0, 1.0]})),
    );
    let project = temp_dir("ingest-euler-project");
    let mut server = RawServer::spawn(&project);
    let mcp = server.call_tool(
        1,
        "lumen_ingest_clip",
        serde_json::json!({
            "profile": docs.profile, "mapping": docs.mapping,
            "rig": docs.rig, "motion": docs.motion,
            "clip_name": "parity-clip", "rate_num": 30, "rate_den": 1
        }),
    );
    server.shutdown();
    let args = ingest_cli_args(&docs);
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let cli = run_cli(&project, &arg_refs);
    assert_eq!(cli.code, 1, "euler motion must refuse: {}", cli.stdout);
    assert_eq!(parse(&mcp), parse(cli.stdout.trim_end()));
    assert!(
        mcp.contains("euler rotation keys not supported"),
        "refusal names the cause: {mcp}"
    );
}
