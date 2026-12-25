//! CLI/MCP parity gates (dual-usability rewrite #5, 2026-12-01):
//! the canon, ingest, and generation MCP tools and their CLI
//! faces (`canon`, `ingest`, `gen`) run through one shared face
//! function per operation, so both surfaces must return the same
//! rendered result for the same operation — and refuse the same
//! planted invalid input with the same refusal.
//!
//! Count: 24 tests — 14 validation, 10 adversarial (8 from rewrite
//! #5; 14 added by build-out F7, 2026-12-01: engine replay,
//! sprite_info, validate_atlas, hf_dataset_upload (dry/refusal
//! paths only — no real Hugging Face contact), and the five
//! previously uncovered dual-faced verbs convert, models,
//! txt2img, img2img, discover). Each test drives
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
            // --profile full: this suite exercises the full registered
            // surface; a bare launch serves the core profile (0.5.0).
            .args(["--profile", "full"])
            .env_remove("LUMEN_POLICY")
            .env_remove("XDG_CONFIG_HOME")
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
        // XDG_CONFIG_HOME outranks HOME in the generation lane's
        // config search; a session env would leak the user's real
        // config into the unconfigured-parity tests (2026-12-23).
        .env_remove("XDG_CONFIG_HOME")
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
    lumen::canon_record::sha256_hex(&bytes)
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
        "{manifest}/vendor/lumen-ingest/profiles/valve-biped.json"
    ))
    .expect("read profile fixture");
    let mapping = std::fs::read_to_string(format!(
        "{manifest}/vendor/lumen-ingest/mappings/valve-biped.json"
    ))
    .expect("read mapping fixture");
    let rig = serde_json::to_string(&lumen::ingest_core::mapping::reference_rig_value())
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

// ---------------------------------------------------------------------------
// Build-out F7 (2026-12-01, D2 items T2 + T3): parity for the new
// CLI faces — `engine replay` (the stateless exception to the
// engine single-face ruling), `sprite info`, `atlas validate`,
// `hf upload` — plus the five dual-faced verbs rewrite #5 left
// uncovered (convert, models, txt2img, img2img, discover).
// hf_dataset_upload is exercised ONLY on its dry-run and refusal
// paths: no call in this suite touches the real Hugging Face
// service (the dry run reads no token and makes no network call;
// the wrong-sha refusal aborts before token and network).
// ---------------------------------------------------------------------------

const FACE_RIG: &str = r#"{
  "format": "lumen-rig/1",
  "name": "parity-face-mannequin",
  "nodes": [
    {"id": "root", "parent": null, "translation": [0.0, 0.0, 0.0]},
    {"id": "head", "parent": "root", "translation": [0.0, 1.0, 0.0]}
  ],
  "parameters": [{"id": "bob", "default": [0.0, 0.0]}],
  "morphs": [],
  "sprites": []
}"#;

/// Drives one MCP session: open the face rig, step 5 frames,
/// freeze to `record.json` in the project. Returns the freeze
/// report text.
fn freeze_a_record(project: &Path) -> String {
    std::fs::write(project.join("face-rig.json"), FACE_RIG).expect("write face rig");
    let mut server = RawServer::spawn(project);
    let opened = server.call_tool(
        1,
        "engine_session_open",
        serde_json::json!({"rig_path": "face-rig.json"}),
    );
    let session_id = parse(&opened)["session_id"]
        .as_u64()
        .expect("session id in open report");
    let stepped = server.call_tool(
        2,
        "engine_step",
        serde_json::json!({"session_id": session_id, "frames": 5}),
    );
    assert_eq!(parse(&stepped)["frame"], 5, "step lands: {stepped}");
    let frozen = server.call_tool(
        3,
        "engine_session_freeze",
        serde_json::json!({"session_id": session_id, "path": "record.json"}),
    );
    server.shutdown();
    assert_eq!(parse(&frozen)["format"], "engine-session/1");
    frozen
}

fn write_rgba_png(path: &Path, w: u32, h: u32, fill: [u8; 4]) {
    let img: image::ImageBuffer<image::Rgba<u8>, Vec<u8>> =
        image::ImageBuffer::from_pixel(w, h, image::Rgba(fill));
    img.save(path).expect("save png fixture");
}

// ---------------------------------------------------------------------------
// Validation (F7)
// ---------------------------------------------------------------------------

#[test]
fn engine_replay_cli_round_trip() {
    // Freeze through MCP, then replay the same record through
    // both faces: the CLI face must render the identical report.
    let project = temp_dir("engine-replay");
    freeze_a_record(&project);
    let mut server = RawServer::spawn(&project);
    let mcp = server.call_tool(
        1,
        "engine_session_replay",
        serde_json::json!({"path": "record.json"}),
    );
    server.shutdown();
    let cli = run_cli(&project, &["engine", "replay", "record.json"]);
    assert_eq!(cli.code, 0, "CLI replay must succeed: {}", cli.stdout);
    assert_eq!(parse(&mcp), parse(cli.stdout.trim_end()));
    assert_eq!(parse(&mcp)["matches_record"], true);
    assert_eq!(parse(&mcp)["final_frame"], 5);
}

#[test]
fn sprite_info_parity() {
    let project = temp_dir("sprite-info");
    write_rgba_png(&project.join("sprite.png"), 8, 8, [10, 20, 30, 255]);
    let mut server = RawServer::spawn(&project);
    let mcp = server.call_tool(1, "sprite_info", serde_json::json!({"path": "sprite.png"}));
    server.shutdown();
    let cli = run_cli(&project, &["sprite", "info", "--path", "sprite.png"]);
    assert_eq!(cli.code, 0, "CLI sprite info must succeed: {}", cli.stdout);
    assert_eq!(parse(&mcp), parse(cli.stdout.trim_end()));
    assert_eq!(parse(&mcp)["width"], 8);
    assert_eq!(parse(&mcp)["height"], 8);
}

#[test]
fn validate_atlas_parity() {
    let project = temp_dir("atlas");
    // A contract-shaped atlas: 384x1152 RGBA, one opaque pixel in
    // cell 0 so exactly one cell carries content.
    let mut img: image::ImageBuffer<image::Rgba<u8>, Vec<u8>> =
        image::ImageBuffer::from_pixel(384, 1152, image::Rgba([0, 0, 0, 0]));
    img.put_pixel(0, 0, image::Rgba([255, 0, 0, 255]));
    img.save(project.join("atlas.png")).expect("save atlas");
    let mut server = RawServer::spawn(&project);
    let mcp = server.call_tool(
        1,
        "validate_atlas",
        serde_json::json!({"path": "atlas.png"}),
    );
    server.shutdown();
    let cli = run_cli(&project, &["atlas", "validate", "--path", "atlas.png"]);
    assert_eq!(
        cli.code, 0,
        "CLI atlas validate must succeed: {}",
        cli.stdout
    );
    assert_eq!(parse(&mcp), parse(cli.stdout.trim_end()));
    assert_eq!(parse(&mcp)["valid"], true);
    assert_eq!(parse(&mcp)["cells_with_content"], 1);
}

#[test]
fn hf_upload_dry_run_parity() {
    // Dry run only: no token read, no network, no real Hugging
    // Face contact on either face.
    let project = temp_dir("hf-dry");
    let bytes = b"parity clip bytes";
    std::fs::write(project.join("clip.mp4"), bytes).expect("write source");
    let manifest = serde_json::json!({
        "files": [{
            "source": "clip.mp4",
            "dest": "parity/clip.mp4",
            "sha256": lumen::canon_record::sha256_hex(bytes),
            "bytes": bytes.len(),
        }]
    });
    std::fs::write(
        project.join("manifest.json"),
        serde_json::to_string(&manifest).expect("serialize manifest"),
    )
    .expect("write manifest");
    let mut server = RawServer::spawn(&project);
    let mcp = server.call_tool(
        1,
        "hf_dataset_upload",
        serde_json::json!({
            "dataset": "test/parity-dataset",
            "manifest_path": "manifest.json",
            "pass_entry": "hf/test",
            "dry_run": true
        }),
    );
    server.shutdown();
    let cli = run_cli(
        &project,
        &[
            "hf",
            "upload",
            "--dataset",
            "test/parity-dataset",
            "--manifest-path",
            "manifest.json",
            "--pass-entry",
            "hf/test",
            "--dry-run",
        ],
    );
    assert_eq!(cli.code, 0, "CLI hf dry run must succeed: {}", cli.stdout);
    assert_eq!(parse(&mcp), parse(cli.stdout.trim_end()));
    assert_eq!(parse(&mcp)["dry_run"], true);
    assert_eq!(parse(&mcp)["files"][0]["status"], "planned");
}

#[test]
fn canon_convert_parity() {
    let project = temp_dir("canon-convert");
    let sha = sfw_store(&project);
    // 4x2 input in the canon_convert fixture's shape.
    let mut img: image::ImageBuffer<image::Rgba<u8>, Vec<u8>> = image::ImageBuffer::new(4, 2);
    img.put_pixel(0, 0, image::Rgba([24, 10, 6, 255]));
    img.put_pixel(1, 0, image::Rgba([240, 232, 220, 255]));
    img.save(project.join("in.png")).expect("write input");
    let measurements = good_measurements_json();
    let mut server = RawServer::spawn(&project);
    let mcp = server.call_tool(
        1,
        "canon_convert",
        serde_json::json!({
            "handle": HANDLE, "record_sha256": sha, "caller_lane": "qompass",
            "anchor_sha256": ANCHOR_SHA, "input_path": "in.png",
            "output_path": "out.png", "measurements": measurements
        }),
    );
    server.shutdown();
    let cli = run_cli(
        &project,
        &[
            "canon",
            "convert",
            "--handle",
            HANDLE,
            "--record-sha256",
            &sha,
            "--caller-lane",
            "qompass",
            "--anchor-sha256",
            ANCHOR_SHA,
            "--input-path",
            "in.png",
            "--output-path",
            "out.png",
            "--measurements",
            &measurements.to_string(),
        ],
    );
    assert_eq!(cli.code, 0, "CLI convert must succeed: {}", cli.stdout);
    assert_eq!(parse(&mcp), parse(cli.stdout.trim_end()));
    assert!(
        project.join("out.png").exists(),
        "convert writes its output"
    );
}

#[test]
fn generation_models_parity_unconfigured() {
    let project = temp_dir("gen-models");
    let mut server = RawServer::spawn(&project);
    let mcp = server.call_tool(1, "lumen_models", serde_json::json!({}));
    server.shutdown();
    let cli = run_cli(&project, &["gen", "models"]);
    assert_eq!(cli.code, 1, "unconfigured CLI models must refuse");
    assert_eq!(mcp, cli.stdout.trim_end());
    assert!(
        mcp.contains("config_missing"),
        "refusal names config_missing: {mcp}"
    );
}

#[test]
fn generation_txt2img_parity_unconfigured() {
    let project = temp_dir("gen-txt2img");
    let mut server = RawServer::spawn(&project);
    let mcp = server.call_tool(1, "lumen_txt2img", serde_json::json!({"prompt": "a cat"}));
    server.shutdown();
    let cli = run_cli(&project, &["gen", "txt2-img", "--prompt", "a cat"]);
    assert_eq!(cli.code, 1, "unconfigured CLI txt2img must refuse");
    assert_eq!(mcp, cli.stdout.trim_end());
    assert!(
        mcp.contains("config_missing"),
        "refusal names config_missing: {mcp}"
    );
}

#[test]
fn generation_img2img_parity_unconfigured() {
    let project = temp_dir("gen-img2img");
    let mut server = RawServer::spawn(&project);
    let mcp = server.call_tool(
        1,
        "lumen_img2img",
        serde_json::json!({"prompt": "a cat", "source_path": "/tmp/source.png"}),
    );
    server.shutdown();
    let cli = run_cli(
        &project,
        &[
            "gen",
            "img2-img",
            "--prompt",
            "a cat",
            "--source-path",
            "/tmp/source.png",
        ],
    );
    assert_eq!(cli.code, 1, "unconfigured CLI img2img must refuse");
    assert_eq!(mcp, cli.stdout.trim_end());
    assert!(
        mcp.contains("config_missing"),
        "refusal names config_missing: {mcp}"
    );
}

#[test]
fn discover_parity_unreachable() {
    // A closed loopback port: both faces classify it unreachable,
    // deterministically, with no external contact.
    let project = temp_dir("discover");
    let endpoint = "http://127.0.0.1:59998";
    let mut server = RawServer::spawn(&project);
    let mcp = server.call_tool(
        1,
        "bevy_discover",
        serde_json::json!({"endpoint": endpoint}),
    );
    server.shutdown();
    let cli = run_cli(&project, &["discover", "--endpoint", endpoint]);
    assert_eq!(
        cli.code, 0,
        "discovery is a report, not a refusal: {}",
        cli.stdout
    );
    assert_eq!(parse(&mcp), parse(cli.stdout.trim_end()));
    assert_eq!(parse(&mcp)["reachable"], false);
}

// ---------------------------------------------------------------------------
// Adversarial (F7): planted invalid inputs, refused identically
// ---------------------------------------------------------------------------

#[test]
fn engine_replay_tampered_record_refused_via_cli() {
    let project = temp_dir("engine-replay-tamper");
    freeze_a_record(&project);
    // One altered argument: the step's frame count 5 -> 6. The
    // record hash no longer matches, on either face.
    let text = std::fs::read_to_string(project.join("record.json")).expect("record exists");
    let mut record: serde_json::Value = serde_json::from_str(&text).expect("record is JSON");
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
    let mut server = RawServer::spawn(&project);
    let mcp = server.call_tool(
        1,
        "engine_session_replay",
        serde_json::json!({"path": "record.json"}),
    );
    server.shutdown();
    let cli = run_cli(&project, &["engine", "replay", "record.json"]);
    assert_eq!(
        cli.code, 1,
        "tampered record must refuse via CLI: {}",
        cli.stdout
    );
    assert_eq!(parse(&mcp), parse(cli.stdout.trim_end()));
    assert!(
        mcp.contains("LMN-RECORD-HASH"),
        "refusal names the record hash: {mcp}"
    );
}

#[test]
fn sprite_info_missing_file_refused_identically() {
    let project = temp_dir("sprite-missing");
    let mut server = RawServer::spawn(&project);
    let mcp = server.call_tool(1, "sprite_info", serde_json::json!({"path": "nope.png"}));
    server.shutdown();
    let cli = run_cli(&project, &["sprite", "info", "--path", "nope.png"]);
    assert_eq!(cli.code, 1, "missing sprite must refuse: {}", cli.stdout);
    assert_eq!(parse(&mcp), parse(cli.stdout.trim_end()));
}

#[test]
fn validate_atlas_missing_file_refused_identically() {
    let project = temp_dir("atlas-missing");
    let mut server = RawServer::spawn(&project);
    let mcp = server.call_tool(1, "validate_atlas", serde_json::json!({"path": "nope.png"}));
    server.shutdown();
    let cli = run_cli(&project, &["atlas", "validate", "--path", "nope.png"]);
    assert_eq!(cli.code, 1, "missing atlas must refuse: {}", cli.stdout);
    assert_eq!(parse(&mcp), parse(cli.stdout.trim_end()));
}

#[test]
fn hf_upload_wrong_sha_refused_identically() {
    // The wrong hash aborts locally before any token read or
    // network call (hf_upload.rs contract), so this adversarial
    // case never touches the real Hugging Face service either.
    let project = temp_dir("hf-badsha");
    std::fs::write(project.join("clip.mp4"), b"real bytes").expect("write source");
    let manifest = serde_json::json!({
        "files": [{
            "source": "clip.mp4",
            "dest": "parity/clip.mp4",
            "sha256": "0".repeat(64),
        }]
    });
    std::fs::write(
        project.join("manifest.json"),
        serde_json::to_string(&manifest).expect("serialize manifest"),
    )
    .expect("write manifest");
    let mut server = RawServer::spawn(&project);
    let mcp = server.call_tool(
        1,
        "hf_dataset_upload",
        serde_json::json!({
            "dataset": "test/parity-dataset",
            "manifest_path": "manifest.json",
            "pass_entry": "hf/test",
            "dry_run": false
        }),
    );
    server.shutdown();
    let cli = run_cli(
        &project,
        &[
            "hf",
            "upload",
            "--dataset",
            "test/parity-dataset",
            "--manifest-path",
            "manifest.json",
            "--pass-entry",
            "hf/test",
        ],
    );
    assert_eq!(cli.code, 1, "wrong sha must refuse via CLI: {}", cli.stdout);
    assert_eq!(parse(&mcp), parse(cli.stdout.trim_end()));
    assert_eq!(parse(&mcp)["kind"], "hash_mismatch");
}

#[test]
fn canon_convert_wrong_pin_refused_identically() {
    let project = temp_dir("canon-convert-badpin");
    let _sha = sfw_store(&project);
    write_rgba_png(&project.join("in.png"), 4, 2, [24, 10, 6, 255]);
    let wrong = "0".repeat(64);
    let measurements = good_measurements_json();
    let mut server = RawServer::spawn(&project);
    let mcp = server.call_tool(
        1,
        "canon_convert",
        serde_json::json!({
            "handle": HANDLE, "record_sha256": wrong, "caller_lane": "qompass",
            "anchor_sha256": ANCHOR_SHA, "input_path": "in.png",
            "output_path": "out.png", "measurements": measurements
        }),
    );
    server.shutdown();
    let cli = run_cli(
        &project,
        &[
            "canon",
            "convert",
            "--handle",
            HANDLE,
            "--record-sha256",
            &wrong,
            "--caller-lane",
            "qompass",
            "--anchor-sha256",
            ANCHOR_SHA,
            "--input-path",
            "in.png",
            "--output-path",
            "out.png",
            "--measurements",
            &measurements.to_string(),
        ],
    );
    assert_eq!(cli.code, 1, "wrong pin must refuse via CLI: {}", cli.stdout);
    assert_eq!(parse(&mcp), parse(cli.stdout.trim_end()));
    assert!(
        !project.join("out.png").exists(),
        "a refused convert writes nothing"
    );
}

// ---------------------------------------------------------------------------
// M-41 lumen mirror (2026-12-07): parity for the run/wave economy
// declaration faces (`run-wave declare-config`,
// `run-wave declare-card-offer`). Fixture values are synthetic.
// ---------------------------------------------------------------------------

const RUN_WAVE_CONFIG_DOC: &str = r#"{
  "format": "run-wave-config/1", "name": "parity_run", "seed": 3,
  "base_budget": 500, "budget_growth_bp": 1000, "enemy_cap": 4,
  "base_enemy_hp": 50, "base_enemy_attack": 10,
  "defeat_loot_retain_bp": 5000, "placement_base_cost": 25,
  "placement_step_bp": 2000, "placement_refund_bp": 5000,
  "defection_probability_bp": 2500, "defection_cap_per_wave": 1,
  "defection_stat_multiplier_milli": 1200, "card_interval_waves": 2,
  "card_choose_n": 1, "card_skip_pay": 15, "kill_chain_window_ms": 500,
  "multi_kill_window_ms": 600, "multi_kill_threshold": 2,
  "hit_stop_ms": 50, "slow_mo_speed_milli": 500, "slow_mo_duration_ms": 800
}"#;

#[test]
fn run_wave_declare_config_parity() {
    let project = temp_dir("run-wave-config");
    std::fs::write(project.join("config.json"), RUN_WAVE_CONFIG_DOC).expect("write config doc");
    let mut server = RawServer::spawn(&project);
    let mcp = server.call_tool(
        1,
        "run_wave_declare_config",
        serde_json::json!({"document": RUN_WAVE_CONFIG_DOC}),
    );
    server.shutdown();
    let doc_path = project.join("config.json").to_string_lossy().into_owned();
    let cli = run_cli(
        &project,
        &["run-wave", "declare-config", "--document", &doc_path],
    );
    assert_eq!(cli.code, 0, "CLI declare must succeed: {}", cli.stdout);
    assert_eq!(parse(&mcp), parse(cli.stdout.trim_end()));
    assert_eq!(parse(&mcp)["summary"]["name"], "parity_run");
}

#[test]
fn run_wave_card_offer_planted_refusal_parity() {
    // Planted control: choose_n 2 from an offer of 1 card must be
    // refused identically (E_CARD_CHOOSE_EXCEEDS_OFFER) on both faces.
    let project = temp_dir("run-wave-offer");
    let offer = format!(
        r#"{{"format": "run-wave-offer/1", "name": "parity_offer", "config": {RUN_WAVE_CONFIG_DOC}, "wave": 2, "offered": ["card_a"], "choose_n": 2, "skip_pay": 15}}"#
    );
    std::fs::write(project.join("offer.json"), &offer).expect("write offer doc");
    let mut server = RawServer::spawn(&project);
    let mcp = server.call_tool(
        1,
        "run_wave_declare_card_offer",
        serde_json::json!({"document": offer}),
    );
    server.shutdown();
    let doc_path = project.join("offer.json").to_string_lossy().into_owned();
    let cli = run_cli(
        &project,
        &["run-wave", "declare-card-offer", "--document", &doc_path],
    );
    assert_eq!(cli.code, 1, "CLI declare must refuse: {}", cli.stdout);
    assert_eq!(parse(&mcp), parse(cli.stdout.trim_end()));
    assert!(
        mcp.contains("E_CARD_CHOOSE_EXCEEDS_OFFER"),
        "refusal names the code: {mcp}"
    );
}

// ---------------------------------------------------------------------------
// Anime-studio intake Phase 3 (2026-12-25): parity for the shot
// timing faces (`shot-timing check`, `shot-timing preset`). The
// check request is a JSON object (the same object the MCP tool
// receives as arguments); the preset takes its name as a flag.
// ---------------------------------------------------------------------------

const SHOT_TIMING_CHECK_DOC: &str = r#"{
  "fps": 24, "shot_frames": 34,
  "spans": [
    {"drawing": 1, "from_frame": 0, "frames": 8, "role": "wind-up"},
    {"drawing": 2, "from_frame": 8, "frames": 1, "role": "smear"},
    {"drawing": 3, "from_frame": 9, "frames": 2, "role": "impact"},
    {"drawing": 4, "from_frame": 11, "frames": 6, "role": "freeze"},
    {"drawing": 5, "from_frame": 17, "frames": 17}
  ]
}"#;

#[test]
fn shot_timing_check_parity() {
    let project = temp_dir("shot-timing-check");
    std::fs::write(project.join("check.json"), SHOT_TIMING_CHECK_DOC).expect("write check doc");
    let mut server = RawServer::spawn(&project);
    let mcp = server.call_tool(
        1,
        "shot_timing_check",
        serde_json::json!({
            "fps": 24, "shot_frames": 34,
            "spans": [
                {"drawing": 1, "from_frame": 0, "frames": 8, "role": "wind-up"},
                {"drawing": 2, "from_frame": 8, "frames": 1, "role": "smear"},
                {"drawing": 3, "from_frame": 9, "frames": 2, "role": "impact"},
                {"drawing": 4, "from_frame": 11, "frames": 6, "role": "freeze"},
                {"drawing": 5, "from_frame": 17, "frames": 17}
            ]
        }),
    );
    server.shutdown();
    let doc_path = project.join("check.json").to_string_lossy().into_owned();
    let cli = run_cli(&project, &["shot-timing", "check", "--request", &doc_path]);
    assert_eq!(cli.code, 0, "CLI check must succeed: {}", cli.stdout);
    assert_eq!(parse(&mcp), parse(cli.stdout.trim_end()));
    assert_eq!(parse(&mcp)["verdict"], "PASS");
    assert_eq!(parse(&mcp)["span_sum"], 34);
}

#[test]
fn shot_timing_preset_parity() {
    let project = temp_dir("shot-timing-preset");
    let mut server = RawServer::spawn(&project);
    let mcp = server.call_tool(
        1,
        "shot_timing_preset",
        serde_json::json!({"name": "HIT_34"}),
    );
    server.shutdown();
    let cli = run_cli(&project, &["shot-timing", "preset", "--name", "HIT_34"]);
    assert_eq!(cli.code, 0, "CLI preset must succeed: {}", cli.stdout);
    assert_eq!(parse(&mcp), parse(cli.stdout.trim_end()));
    assert_eq!(parse(&mcp)["total_frames"], 34);
}

#[test]
fn shot_timing_preset_planted_refusal_parity() {
    // Planted control: an unknown preset name must be refused
    // identically (E_TIMING_PRESET) on both faces.
    let project = temp_dir("shot-timing-preset-refusal");
    let mut server = RawServer::spawn(&project);
    let mcp = server.call_tool(
        1,
        "shot_timing_preset",
        serde_json::json!({"name": "HIT_35"}),
    );
    server.shutdown();
    let cli = run_cli(&project, &["shot-timing", "preset", "--name", "HIT_35"]);
    assert_eq!(cli.code, 1, "CLI preset must refuse: {}", cli.stdout);
    assert_eq!(parse(&mcp), parse(cli.stdout.trim_end()));
    assert!(
        mcp.contains("E_TIMING_PRESET"),
        "refusal names the code: {mcp}"
    );
}

// Q1 shot execution binding (2026-12-25): parity for the
// shot_execute face (`shot-execute run`). Fixture values are
// synthetic.
// ---------------------------------------------------------------------------

const SHOT_EXECUTE_REQ: &str = r#"{
  "shots": [{
    "id": "talk", "route": "spec_timeline",
    "identity_ref": "keeper/hero", "frames": 12, "drawings": 3,
    "keys": [
      {"kind": "first", "drawing": 1},
      {"kind": "extreme", "drawing": 3},
      {"kind": "last", "drawing": 2}
    ],
    "holds": [
      {"drawing": 1, "from_frame": 0, "frames": 3},
      {"drawing": 2, "from_frame": 3, "frames": 3},
      {"drawing": 3, "from_frame": 6, "frames": 3},
      {"drawing": 2, "from_frame": 9, "frames": 3}
    ]
  }]
}"#;

#[test]
fn shot_execute_parity() {
    let project = temp_dir("shot-execute");
    std::fs::write(project.join("scene.json"), SHOT_EXECUTE_REQ).expect("write scene request");
    let mut server = RawServer::spawn(&project);
    let mcp = server.call_tool(
        1,
        "shot_execute",
        serde_json::from_str::<serde_json::Value>(SHOT_EXECUTE_REQ).expect("request JSON"),
    );
    server.shutdown();
    let req_path = project.join("scene.json").to_string_lossy().into_owned();
    let cli = run_cli(&project, &["shot-execute", "run", "--request", &req_path]);
    assert_eq!(cli.code, 0, "CLI compile must succeed: {}", cli.stdout);
    assert_eq!(parse(&mcp), parse(cli.stdout.trim_end()));
    assert_eq!(parse(&mcp)["summary"]["frames"], 12);
    assert_eq!(parse(&mcp)["summary"]["drawings_measured"], 3);
}

#[test]
fn shot_execute_planted_refusal_parity() {
    // Planted control: an unknown route must be refused
    // identically (E_SHOTBIND_NO_ROUTE) on both faces.
    let project = temp_dir("shot-execute-refusal");
    let req = SHOT_EXECUTE_REQ.replace("spec_timeline", "claymation");
    std::fs::write(project.join("scene.json"), &req).expect("write scene request");
    let mut server = RawServer::spawn(&project);
    let mcp = server.call_tool(
        1,
        "shot_execute",
        serde_json::from_str::<serde_json::Value>(&req).expect("request JSON"),
    );
    server.shutdown();
    let req_path = project.join("scene.json").to_string_lossy().into_owned();
    let cli = run_cli(&project, &["shot-execute", "run", "--request", &req_path]);
    assert_eq!(cli.code, 1, "CLI compile must refuse: {}", cli.stdout);
    assert_eq!(parse(&mcp), parse(cli.stdout.trim_end()));
    assert!(
        mcp.contains("E_SHOTBIND_NO_ROUTE"),
        "refusal names the code: {mcp}"
    );
}
