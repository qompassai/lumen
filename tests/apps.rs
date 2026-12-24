//! The MCP Apps protocol proof (SEP-1865) for lumen's engine
//! session + canon gate view.
//!
//! A scripted client drives the real binary over stdio through
//! two sessions against a fixture project (one rig + one canon
//! record):
//! - Session A declares `io.modelcontextprotocol/ui`: discover
//!   must advertise the extension back, the view must be listable
//!   and readable as the one `ui://` resource with the Apps MIME
//!   type and empty CSP, `engine_session_status` must carry the
//!   `_meta.ui.resourceUri` link on its tools/list definition,
//!   and the rendered page must contain the live session and the
//!   canon gate verdict served in that session.
//! - Session B withholds the extension and replays the same
//!   calls: `engine_session_status` must return text
//!   byte-identical to session A's — the App is an enhancement,
//!   never the only path to the data.
//!
//! Plus adversarial reads: an unknown `ui://` URI is a typed
//! refusal, and a URI-less `resources/read` is refused at the
//! era guard. (The markup-payload escape is unit-tested in
//! src/app.rs.)

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};

const META_A: &str = r#""_meta": {"io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientInfo": {"name": "apps-test", "version": "0"}, "io.modelcontextprotocol/clientCapabilities": {"extensions": {"io.modelcontextprotocol/ui": {"mimeTypes": ["text/html;profile=mcp-app"]}}}}"#;
const META_B: &str = r#""_meta": {"io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientInfo": {"name": "apps-test", "version": "0"}, "io.modelcontextprotocol/clientCapabilities": {}}"#;

fn lumen_bin() -> &'static str {
    env!("CARGO_BIN_EXE_lumen")
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "lumen-apps-{tag}-{}-{}",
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

fn rpc(id: i64, method: &str, params: serde_json::Value, meta: &str) -> String {
    // Inject _meta textually: serialize the params object, then
    // splice the meta fragment before the closing brace.
    let mut text = serde_json::to_string(&params).expect("params json");
    assert!(text.ends_with('}'));
    text.pop();
    if text.len() > 1 {
        text.push(',');
    }
    text.push_str(meta);
    text.push('}');
    format!(r#"{{"jsonrpc":"2.0","id":{id},"method":"{method}","params":{text}}}"#)
}

fn call(id: i64, name: &str, arguments: serde_json::Value, meta: &str) -> String {
    rpc(
        id,
        "tools/call",
        serde_json::json!({"name": name, "arguments": arguments}),
        meta,
    )
}

fn result_text(frame: &serde_json::Value) -> String {
    frame["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_else(|| panic!("no text content in {frame:?}"))
        .to_string()
}

fn result_json(frame: &serde_json::Value) -> serde_json::Value {
    let text = result_text(frame);
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("result text is JSON ({e}): {text}"))
}

const TEST_RIG: &str = r#"{
  "format": "lumen-rig/1",
  "name": "apps-mannequin",
  "nodes": [
    {"id": "root", "parent": null, "translation": [0.0, 0.0, 0.0]},
    {"id": "spine", "parent": "root", "translation": [0.0, 1.0, 0.0]}
  ],
  "parameters": [{"id": "bob", "default": [0.0, 0.0]}],
  "morphs": [],
  "sprites": []
}"#;

const ANCHOR_SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const AUTHORITY_SHA: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const HANDLE: &str = "canon://qompass/testchar@1";

/// Writes the rig + canon record into a temp project root;
/// returns the record's SHA-256 pin.
fn fixture_project(project: &std::path::Path) -> String {
    std::fs::write(project.join("rig.json"), TEST_RIG).expect("write rig");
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
    let dir = project.join("canon").join("qompass");
    std::fs::create_dir_all(&dir).expect("store dir");
    let bytes = serde_json::to_vec(&record).expect("serialize record");
    std::fs::write(dir.join("testchar.json"), &bytes).expect("write record");
    lumen::canon_record::sha256_hex(&bytes)
}

fn good_measurements() -> serde_json::Value {
    serde_json::json!({"measurements": {
        "face_width_height_ratio": 0.86,
        "ink_colour_distance": 0.03,
        "shadow_edge_hardness": 0.88,
        "blush_coverage": 0.13
    }})
}

/// One full session's work, identical for A and B: discover,
/// open a session, gate against the canon record, read status.
/// Returns the status text.
fn run_session(project: &std::path::Path, record_sha: &str, meta: &str) -> String {
    let mut server = RawServer::spawn(project);
    let frames = server.exchange(&[rpc(1, "server/discover", serde_json::json!({}), meta)], 1);
    let _ = by_id(&frames, 1);
    let frames = server.exchange(
        &[call(
            2,
            "engine_session_open",
            serde_json::json!({"rig_path": "rig.json"}),
            meta,
        )],
        1,
    );
    let session_id = result_json(by_id(&frames, 2))["session_id"]
        .as_u64()
        .expect("session id");
    let frames = server.exchange(
        &[call(
            3,
            "canon_gate",
            serde_json::json!({
                "handle": HANDLE,
                "record_sha256": record_sha,
                "caller_lane": "qompass",
                "anchor_sha256": ANCHOR_SHA,
                "measurements": good_measurements(),
            }),
            meta,
        )],
        1,
    );
    let verdict = result_text(by_id(&frames, 3));
    assert_eq!(
        result_json(by_id(&frames, 3))["verdict"],
        "pass",
        "canon gate passes: {verdict}"
    );
    let frames = server.exchange(
        &[call(
            4,
            "engine_session_status",
            serde_json::json!({"session_id": session_id}),
            meta,
        )],
        1,
    );
    let status_text = result_text(by_id(&frames, 4));
    server.shutdown();
    status_text
}

#[test]
fn apps_session_negotiates_fetches_and_falls_back() {
    // Session A (negotiated).
    let project_a = temp_dir("a");
    let record_sha = fixture_project(&project_a);
    let mut server = RawServer::spawn(&project_a);
    let frames = server.exchange(
        &[rpc(1, "server/discover", serde_json::json!({}), META_A)],
        1,
    );
    let discover = by_id(&frames, 1)["result"].clone();
    let caps = &discover["capabilities"];
    assert!(caps["tools"].is_object(), "tools capability: {caps}");
    assert!(
        caps["resources"].is_object(),
        "resources capability: {caps}"
    );
    assert_eq!(
        caps["extensions"]["io.modelcontextprotocol/ui"]["mimeTypes"],
        serde_json::json!(["text/html;profile=mcp-app"]),
        "extension advertisement: {caps}"
    );
    // Open a session and serve a canon gate verdict.
    let frames = server.exchange(
        &[call(
            2,
            "engine_session_open",
            serde_json::json!({"rig_path": "rig.json"}),
            META_A,
        )],
        1,
    );
    let session_id = result_json(by_id(&frames, 2))["session_id"]
        .as_u64()
        .expect("session id");
    let frames = server.exchange(
        &[call(
            3,
            "canon_gate",
            serde_json::json!({
                "handle": HANDLE,
                "record_sha256": record_sha,
                "caller_lane": "qompass",
                "anchor_sha256": ANCHOR_SHA,
                "measurements": good_measurements(),
            }),
            META_A,
        )],
        1,
    );
    assert_eq!(result_json(by_id(&frames, 3))["verdict"], "pass");
    // tools/list: the backing tool's DEFINITION carries the link.
    let frames = server.exchange(&[rpc(4, "tools/list", serde_json::json!({}), META_A)], 1);
    let tools = by_id(&frames, 4)["result"]["tools"]
        .as_array()
        .expect("tools")
        .clone();
    let status_tool = tools
        .iter()
        .find(|t| t["name"] == "engine_session_status")
        .expect("engine_session_status listed");
    assert_eq!(
        status_tool["_meta"]["ui"]["resourceUri"], "ui://lumen/engine-session",
        "tool definition link: {status_tool}"
    );
    // resources/list: exactly the one surface.
    let frames = server.exchange(
        &[rpc(5, "resources/list", serde_json::json!({}), META_A)],
        1,
    );
    let resources = by_id(&frames, 5)["result"]["resources"]
        .as_array()
        .expect("resources")
        .clone();
    assert_eq!(resources.len(), 1, "one surface: {resources:?}");
    assert_eq!(resources[0]["uri"], "ui://lumen/engine-session");
    assert_eq!(resources[0]["mimeType"], "text/html;profile=mcp-app");
    let csp = &resources[0]["_meta"]["ui"]["csp"];
    for key in [
        "connectDomains",
        "resourceDomains",
        "frameDomains",
        "baseUriDomains",
    ] {
        assert_eq!(csp[key], serde_json::json!([]), "csp {key}");
    }
    assert_eq!(
        resources[0]["_meta"]["ui"]["permissions"],
        serde_json::json!({})
    );
    // resources/read: the rendered page carries live data.
    let frames = server.exchange(
        &[rpc(
            6,
            "resources/read",
            serde_json::json!({"uri": "ui://lumen/engine-session"}),
            META_A,
        )],
        1,
    );
    let contents = by_id(&frames, 6)["result"]["contents"]
        .as_array()
        .expect("contents")
        .clone();
    assert_eq!(contents.len(), 1);
    assert_eq!(contents[0]["mimeType"], "text/html;profile=mcp-app");
    let html = contents[0]["text"].as_str().expect("html text");
    assert!(html.contains("apps-mannequin"), "live rig in page");
    assert!(html.contains("canon_gate"), "canon roll in page: {html}");
    assert!(
        html.contains("\"outcome\":\"pass\""),
        "canon roll classifies the gate PASS as pass: {html}"
    );
    assert!(html.contains("id=\"lumen-data\""), "payload block present");
    // Session A status text (the degradation substrate).
    let frames = server.exchange(
        &[call(
            7,
            "engine_session_status",
            serde_json::json!({"session_id": session_id}),
            META_A,
        )],
        1,
    );
    let status_a = result_text(by_id(&frames, 7));
    server.shutdown();

    // Session B (withholds the extension): same work, and the
    // backing tool's text must be byte-identical.
    let project_b = temp_dir("b");
    let record_sha_b = fixture_project(&project_b);
    assert_eq!(record_sha, record_sha_b, "fixture record is deterministic");
    let status_b = run_session(&project_b, &record_sha_b, META_B);
    assert_eq!(
        status_a, status_b,
        "byte-identical status text with/without negotiation"
    );
}

#[test]
fn unknown_resource_read_is_a_typed_refusal() {
    let project = temp_dir("unknown");
    fixture_project(&project);
    let mut server = RawServer::spawn(&project);
    let frames = server.exchange(
        &[rpc(
            1,
            "resources/read",
            serde_json::json!({"uri": "ui://lumen/nope"}),
            META_A,
        )],
        1,
    );
    let frame = by_id(&frames, 1);
    assert_eq!(frame["error"]["code"], -32602, "typed refusal: {frame}");
    let message = frame["error"]["message"].as_str().expect("message");
    assert!(
        message.contains("ui://lumen/nope"),
        "message names the URI: {message}"
    );
    server.shutdown();
}

#[test]
fn read_without_uri_is_refused_at_the_guard() {
    let project = temp_dir("nouri");
    fixture_project(&project);
    let mut server = RawServer::spawn(&project);
    let frames = server.exchange(
        &[rpc(1, "resources/read", serde_json::json!({}), META_A)],
        1,
    );
    let frame = by_id(&frames, 1);
    assert_eq!(frame["error"]["code"], -32602, "guard refusal: {frame}");
    assert_eq!(frame["error"]["message"], "resources/read requires a uri");
    server.shutdown();
}
