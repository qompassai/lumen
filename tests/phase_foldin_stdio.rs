//! Phase command-stack fold-in gates (2026-12-25, ponytail
//! audit L-G1/L-P3): the root server serves the Phase 1/2/3
//! command stacks through phase1_call / editor_call / mesh_call
//! — tools/list carries each stack's census in the dispatch
//! tool's description (diffed here against the crates' own
//! CAPABILITIES constants), live calls dispatch through the
//! crates' face functions, unknown commands refuse by name, and
//! the core profile does not serve the dispatch tools.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};

const META: &str = r#""_meta": {"io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientInfo": {"name": "foldin-test", "version": "0"}, "io.modelcontextprotocol/clientCapabilities": {}}"#;

fn lumen_bin() -> &'static str {
    env!("CARGO_BIN_EXE_lumen")
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "lumen-foldin-{tag}-{}-{}",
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
    fn spawn(project: &std::path::Path, profile: Option<&str>) -> RawServer {
        let mut cmd = Command::new(lumen_bin());
        if let Some(p) = profile {
            cmd.args(["--profile", p]);
        }
        let mut child = cmd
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

fn spec_fixture() -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("crates/lumen-phase1/tests/fixtures/spec-cel.json");
    std::fs::read_to_string(&path).expect("read phase1 spec fixture")
}

#[test]
fn foldin_tools_list_carries_each_stack_census() {
    let project = temp_dir("list");
    let mut server = RawServer::spawn(&project, Some("full"));
    let frames = server.exchange(&[tools_list(1)], 1);
    let tools = by_id(&frames, 1)["result"]["tools"]
        .as_array()
        .expect("tools array")
        .clone();
    assert_eq!(tools.len(), 41, "tools/list serves 41 tools: {tools:?}");
    for (tool, census) in [
        ("phase1_call", lumen_phase1::CAPABILITIES.as_slice()),
        ("editor_call", lumen_phase2::CAPABILITIES.as_slice()),
        ("mesh_call", lumen_phase3::CAPABILITIES.as_slice()),
    ] {
        let entry = tools
            .iter()
            .find(|t| t["name"] == tool)
            .unwrap_or_else(|| panic!("missing {tool} in tools/list"));
        let description = entry["description"].as_str().expect("tool description");
        for name in census {
            assert!(
                description.contains(name),
                "{tool} description carries census name {name}: {description}"
            );
        }
    }
    server.shutdown();
}

#[test]
fn foldin_live_calls_dispatch_and_refuse_by_name() {
    let project = temp_dir("calls");
    let mut server = RawServer::spawn(&project, Some("full"));

    // Phase 1: census probe, a spec validation, an IK solve, and
    // an unknown command refused by name.
    let frames = server.exchange(
        &[
            call(1, "phase1_call", serde_json::json!({"name": "capabilities"})),
            call(
                2,
                "phase1_call",
                serde_json::json!({"name": "spec.validate", "arguments": {"spec": spec_fixture()}}),
            ),
            call(
                3,
                "phase1_call",
                serde_json::json!({"name": "ik.solve", "arguments": {"kind": "two-bone", "two_bone": {"len_a": 1.0, "len_b": 1.0, "pole": [0.0, 0.0, 1.0], "root": [0.0, 0.0, 0.0], "target": [1.0, 1.0, 0.0]}}}),
            ),
            call(4, "phase1_call", serde_json::json!({"name": "spec.bogus"})),
        ],
        4,
    );
    let census = result_json(by_id(&frames, 1));
    assert_eq!(
        census["capabilities"],
        serde_json::json!(lumen_phase1::CAPABILITIES),
        "phase1 census probe: {census}"
    );
    let validated = result_json(by_id(&frames, 2));
    assert_eq!(validated["command"], "spec.validate", "{validated}");
    assert!(
        validated["hash"].as_str().is_some_and(|h| h.len() == 64),
        "spec outcome carries its hash: {validated}"
    );
    let solved = result_json(by_id(&frames, 3));
    assert_eq!(solved["command"], "ik.solve", "{solved}");
    assert!(solved["hash"].as_str().is_some(), "{solved}");
    let bogus = result_json(by_id(&frames, 4));
    assert!(
        bogus["error"]
            .as_str()
            .is_some_and(|e| e.contains("Phase1UnknownTool")),
        "unknown phase1 command refuses by name: {bogus}"
    );

    // Phase 2: a live paint against the server-held document,
    // an undo over the same state, and an unknown command.
    let frames = server.exchange(
        &[
            call(
                5,
                "editor_call",
                serde_json::json!({"name": "editor.weight-paint", "arguments": {"vertex": 7, "bone": "shoulder.L", "weight_milli": 750}}),
            ),
            call(6, "editor_call", serde_json::json!({"name": "editor.undo"})),
            call(7, "editor_call", serde_json::json!({"name": "editor.bogus"})),
        ],
        3,
    );
    let painted = result_json(by_id(&frames, 5));
    assert!(
        painted["result"].as_str().is_some_and(|h| !h.is_empty()),
        "editor call returns the doc hash: {painted}"
    );
    let undone = result_json(by_id(&frames, 6));
    assert!(
        undone["result"].as_str().is_some(),
        "undo runs over the same server-held document: {undone}"
    );
    let bogus = result_json(by_id(&frames, 7));
    assert!(
        bogus["error"]
            .as_str()
            .is_some_and(|e| e.contains("EditorUnknownTool")),
        "unknown editor command refuses by name: {bogus}"
    );

    // Phase 3: a live sculpt stroke on the fixture document, the
    // census probe, and an unknown command.
    let stroke = serde_json::json!({"tool":"Draw","samples":[{"pos":[1.0,0.3,0.0],"radius":0.35,"strength":0.4}],
        "radius_curve":[[0.0,1.0],[1.0,1.0]],"strength_curve":[[0.0,1.0],[1.0,1.0]],"falloff":"Smooth",
        "seed":7,"symmetry":"None","level":0,"sign":1.0,"mask_target":1.0});
    let frames = server.exchange(
        &[
            call(
                8,
                "mesh_call",
                serde_json::json!({"name": "mesh.sculpt.draw", "arguments": {"stroke": stroke}}),
            ),
            call(9, "mesh_call", serde_json::json!({"name": "capabilities"})),
            call(10, "mesh_call", serde_json::json!({"name": "mesh.bogus"})),
        ],
        3,
    );
    let drawn = result_json(by_id(&frames, 8));
    assert!(
        drawn["result"].as_str().is_some_and(|h| !h.is_empty()),
        "mesh call returns the doc hash: {drawn}"
    );
    let census = result_json(by_id(&frames, 9));
    assert_eq!(
        census["capabilities"],
        serde_json::json!(lumen_phase3::CAPABILITIES),
        "mesh census probe: {census}"
    );
    let bogus = result_json(by_id(&frames, 10));
    assert!(
        bogus["error"]
            .as_str()
            .is_some_and(|e| e.contains("MeshUnknownTool")),
        "unknown mesh command refuses by name: {bogus}"
    );

    server.shutdown();
}

#[test]
fn foldin_dispatch_tools_are_full_profile_only() {
    let project = temp_dir("core");
    let mut server = RawServer::spawn(&project, None);
    let frames = server.exchange(
        &[
            tools_list(1),
            call(
                2,
                "editor_call",
                serde_json::json!({"name": "capabilities"}),
            ),
        ],
        2,
    );
    let tools = by_id(&frames, 1)["result"]["tools"]
        .as_array()
        .expect("tools array")
        .clone();
    assert_eq!(tools.len(), 11, "core profile serves the eleven: {tools:?}");
    let refused = result_json(by_id(&frames, 2));
    assert!(
        refused["error"] == "tool_not_in_profile",
        "core profile refuses the dispatch tools by name: {refused}"
    );
    server.shutdown();
}
