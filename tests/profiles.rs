//! Tool-profile surface tests (0.5.0, the core diet of 2026-12-23).
//!
//! The profile machinery's contract, proven against the real
//! `lumen` executable over stdio:
//! - A bare launch serves the CORE profile: exactly the eleven
//!   D-143 fold tools, inside the 2,500-token tools/list budget.
//!   The budget gate pins the achieved size (fathom pattern): the
//!   compact serialized core payload and its total description
//!   chars are capped at the measured diet values, so the surface
//!   cannot silently regrow. Instrument of record: cl100k_base
//!   over `json.dumps(tools)` — budget 2,500; full surface before
//!   the split 8,171 tokens (33 tools, origin/main d242fdd); core
//!   after 2,217 tokens (11 tools), definitions untouched.
//! - `--profile full` serves every registered tool — the
//!   harness derives that surface from the live server
//!   (tests/common), so this file pins no count or list of
//!   it — and every core tool's definition under full is
//!   identical to its definition under core (the split
//!   selects, it does not edit).
//! - A tools/call for a full-only tool under core is refused with
//!   the typed `tool_not_in_profile` error, before routing.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use serde_json::{Value, json};

mod common;

const STDIO_REPLY_TIMEOUT: Duration = Duration::from_secs(20);

/// The core profile's eleven tools, sorted (the D-143 fold set).
const CORE_NAMES: [&str; 11] = [
    "bevy_discover",
    "lumen_img2img",
    "lumen_models",
    "lumen_status",
    "lumen_txt2img",
    "sprite_info",
    "style_apply",
    "style_list",
    "validate_atlas",
    "vrm_grade",
    "vrm_inspect",
];

/// Caps pinning the achieved core size (measured 2026-12-23 on
/// the 0.5.0 build: 7,738 compact bytes, 2,312 description chars,
/// 2,217 cl100k tokens against the 2,500 budget).
const CORE_PAYLOAD_BYTES_MAX: usize = 8_100;
const CORE_DESCRIPTION_CHARS_MAX: usize = 2_450;

fn modern_meta() -> Value {
    json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": {"name": "profiles-test", "version": "0"},
        "io.modelcontextprotocol/clientCapabilities": {}
    })
}

/// Spawn the server with the given extra argv and a minimal
/// environment, run `server/discover`, then each request in order.
fn stdio_session(args: &[&str], requests: &[(&str, Value)]) -> Vec<Value> {
    let project = tempfile::tempdir().expect("tempdir");
    let mut command = Command::new(env!("CARGO_BIN_EXE_lumen"));
    command
        .args(args)
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("LUMEN_PROJECT_ROOT", project.path().as_os_str())
        .env("HOME", project.path().as_os_str())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = command.spawn().expect("spawn lumen server");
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
    send(json!({"jsonrpc":"2.0","id":0,"method":"server/discover","params":{"_meta":modern_meta()}}));
    let discovery = recv_id(0);
    assert!(
        discovery.get("result").is_some(),
        "server/discover failed: {discovery}"
    );
    let mut replies = Vec::new();
    for (index, (method, params)) in requests.iter().enumerate() {
        let id = u64::try_from(index).expect("small") + 1;
        let mut params = params.clone();
        if let Some(object) = params.as_object_mut() {
            object.insert("_meta".to_string(), modern_meta());
        }
        send(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}));
        replies.push(recv_id(id));
    }
    drop(send);
    drop(stdin);
    let _ = child.kill();
    let _ = child.wait();
    replies
}

fn tools_of(reply: &Value) -> Vec<Value> {
    reply["result"]["tools"]
        .as_array()
        .expect("tools array")
        .clone()
}

fn sorted_names(tools: &[Value]) -> Vec<String> {
    let mut names: Vec<String> = tools
        .iter()
        .map(|t| t["name"].as_str().expect("tool name").to_string())
        .collect();
    names.sort();
    names
}

#[test]
fn core_is_the_default_and_stays_on_the_diet() {
    let replies = stdio_session(&[], &[("tools/list", json!({}))]);
    let tools = tools_of(&replies[0]);
    assert_eq!(
        sorted_names(&tools),
        CORE_NAMES.map(String::from),
        "bare launch must serve exactly the core fold set"
    );
    let payload = serde_json::to_string(&tools).expect("serialize tools");
    assert!(
        payload.len() <= CORE_PAYLOAD_BYTES_MAX,
        "core payload {} bytes exceeds the pinned cap {CORE_PAYLOAD_BYTES_MAX}",
        payload.len()
    );
    let description_chars: usize = tools
        .iter()
        .map(|t| t["description"].as_str().map_or(0, str::len))
        .sum();
    assert!(
        description_chars <= CORE_DESCRIPTION_CHARS_MAX,
        "core description prose {description_chars} chars exceeds the pinned cap {CORE_DESCRIPTION_CHARS_MAX}"
    );
}

#[test]
fn full_profile_serves_everything_and_core_definitions_are_identical() {
    let core = tools_of(&stdio_session(&[], &[("tools/list", json!({}))])[0]);
    let full = tools_of(&stdio_session(&["--profile", "full"], &[("tools/list", json!({}))])[0]);
    assert_eq!(
        sorted_names(&full),
        common::registered_tool_names(),
        "full profile serves exactly the registered surface"
    );
    for core_tool in &core {
        let name = core_tool["name"].as_str().expect("tool name");
        let full_tool = full
            .iter()
            .find(|t| t["name"].as_str() == Some(name))
            .unwrap_or_else(|| panic!("{name} missing from the full surface"));
        assert_eq!(
            core_tool, full_tool,
            "{name} definition must be identical under both profiles"
        );
    }
}

#[test]
fn core_refuses_a_full_only_tool_call() {
    let replies = stdio_session(
        &[],
        &[(
            "tools/call",
            json!({"name": "canon_resolve", "arguments": {}}),
        )],
    );
    let reply = &replies[0];
    assert_eq!(
        reply["result"]["isError"],
        json!(true),
        "core must refuse a full-only call: {reply}"
    );
    let text = reply["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_default();
    assert!(
        text.contains("tool_not_in_profile"),
        "refusal must carry the typed error: {text}"
    );
    // And the same call is admitted under full (it then fails or
    // succeeds on its own terms, but not with the profile error).
    let replies = stdio_session(
        &["--profile", "full"],
        &[(
            "tools/call",
            json!({"name": "canon_resolve", "arguments": {}}),
        )],
    );
    let text = replies[0]["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    assert!(
        !text.contains("tool_not_in_profile"),
        "full must not profile-refuse: {text}"
    );
}

#[test]
fn profile_flag_is_accepted_after_a_subcommand_free_launch_only() {
    // The flag is global so `lumen --profile full` and
    // `lumen --profile=full` both parse; an unknown value is a
    // clap error, never a silent full serve. Parse-level proof
    // lives in the sessions above; here the invalid value must
    // exit non-zero without serving.
    let output = Command::new(env!("CARGO_BIN_EXE_lumen"))
        .args(["--profile", "everything"])
        .stdin(Stdio::null())
        .output()
        .expect("run lumen with a bad profile");
    assert!(
        !output.status.success(),
        "an unknown profile value must fail closed"
    );
}
