//! Shared test-harness surface derivation.
//!
//! The registered tool surface has one registry of record: the
//! tool router the `lumen` binary serves. Before this module,
//! each stdio suite kept a hand-copied list or count of that
//! surface, so adding one tool meant editing pins in policy,
//! profiles, generation, engine_stdio and stdio_style in the
//! same change (ponytail audit L-P1, 2026-12-25). The harness
//! now derives the surface from the live server — spawn the
//! real binary with `--profile full`, read `tools/list` once
//! per test process — and each suite asserts its own relation
//! against the derived set (policy coverage, profile partition,
//! fold completeness) instead of restating the list.
//!
//! The one hand-kept pin that remains is deliberate: the CORE
//! profile's names and size caps (tests/profiles.rs) are the
//! budget contract itself, not a copy of the registry.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::{OnceLock, mpsc};
use std::time::Duration;

use serde_json::{Value, json};

const STDIO_REPLY_TIMEOUT: Duration = Duration::from_secs(20);

fn modern_meta() -> Value {
    json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": {"name": "surface-derivation", "version": "0"},
        "io.modelcontextprotocol/clientCapabilities": {}
    })
}

/// The full registered tool surface, sorted, derived once per
/// test process from the live server's `tools/list`.
#[allow(dead_code)]
pub fn registered_tool_names() -> &'static [String] {
    static NAMES: OnceLock<Vec<String>> = OnceLock::new();
    NAMES.get_or_init(derive_registered_tool_names)
}

/// The same surface as `&str` refs, for the policy layer's
/// `check` (which takes `&[&str]`).
#[allow(dead_code)]
pub fn registered_tool_refs() -> Vec<&'static str> {
    registered_tool_names().iter().map(String::as_str).collect()
}

fn derive_registered_tool_names() -> Vec<String> {
    let project = tempfile::tempdir().expect("tempdir");
    let mut child = Command::new(env!("CARGO_BIN_EXE_lumen"))
        // --profile full: the registered surface; a bare launch
        // serves the core profile (0.5.0).
        .args(["--profile", "full"])
        .env_remove("LUMEN_POLICY")
        .env_remove("LUMEN_ALLOW_REMOTE_BRP")
        // The folded generation lane reads a default config from
        // $HOME; keep the spawn hermetic (atelier fold, D-143).
        .env_remove("ATELIER_CONFIG")
        .env("HOME", project.path())
        .env("LUMEN_PROJECT_ROOT", project.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn lumen server");
    let mut stdin = child.stdin.take().expect("stdin");
    let stdout = child.stdout.take().expect("stdout");
    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut send = |v: Value| {
        writeln!(stdin, "{v}").expect("write request");
        stdin.flush().expect("flush");
    };
    let recv_id = |id: u64| -> Value {
        loop {
            let line = rx
                .recv_timeout(STDIO_REPLY_TIMEOUT)
                .expect("server reply in time");
            let v: Value = serde_json::from_str(&line).expect("server speaks json");
            if v.get("id") == Some(&json!(id)) {
                return v;
            }
        }
    };
    send(
        json!({"jsonrpc":"2.0","id":0,"method":"server/discover","params":{"_meta":modern_meta()}}),
    );
    let discovery = recv_id(0);
    assert!(
        discovery.get("result").is_some(),
        "server/discover failed: {discovery}"
    );
    send(json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":{"_meta":modern_meta()}}));
    let reply = recv_id(1);
    drop(stdin);
    let _ = child.kill();
    let _ = child.wait();
    let tools = reply["result"]["tools"].as_array().expect("tools array");
    let mut names: Vec<String> = tools
        .iter()
        .map(|t| t["name"].as_str().expect("tool name").to_string())
        .collect();
    names.sort();
    names.dedup();
    assert!(!names.is_empty(), "the live surface must not be empty");
    names
}
