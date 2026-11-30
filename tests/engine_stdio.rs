//! Engine stdio gates (U1): the modern-era server serves the
//! seven new `engine_*` tools (22 registered tools total),
//! drives a full session over stdio, and refuses a missing
//! rig with a typed refusal instead of a panic.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};

const META: &str = r#""_meta": {"io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientInfo": {"name": "engine-test", "version": "0"}, "io.modelcontextprotocol/clientCapabilities": {}}"#;

fn lumen_bin() -> &'static str {
    env!("CARGO_BIN_EXE_lumen-mcp-server")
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

const ENGINE_TOOLS: [&str; 7] = [
    "engine_clip_load",
    "engine_pose",
    "engine_seek",
    "engine_session_close",
    "engine_session_open",
    "engine_session_status",
    "engine_step",
];

#[test]
fn tools_list_serves_22_tools_with_the_7_engine_names() {
    let project = temp_dir("list");
    let mut server = RawServer::spawn(&project);
    let frames = server.exchange(&[tools_list(1)], 1);
    let tools = by_id(&frames, 1)["result"]["tools"]
        .as_array()
        .expect("tools array")
        .clone();
    assert_eq!(tools.len(), 22, "tools/list serves 22 tools: {tools:?}");
    let names: Vec<&str> = tools
        .iter()
        .map(|t| t["name"].as_str().expect("tool name"))
        .collect();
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
