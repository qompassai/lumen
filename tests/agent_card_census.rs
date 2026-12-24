//! Agent-card ↔ server-registry census (F6, 2026-12-01).
//!
//! Every tool name the agent card (`.well-known/agent-card.json`)
//! names in a skill description must exist in the MCP server's
//! live `tools/list` registry. A card that names a tool the
//! server does not register is a false capability claim — this
//! census exists because `lumen_img2img_regional` survived on
//! the card after its deliberate excision from the server
//! (reconcile commit 86f9225, 2026-11-30; see CHANGELOG 2.0.2
//! retirement note). The census is mechanical: card-named names
//! are extracted from the parenthesised tool lists in each
//! skill description, never hand-copied into this test.
//!
//! Positive controls against a vacuous pass: the extraction
//! must find a floor of names and must include known-live
//! tools from three different skills.
//!
//! Reconciliation completed (host-gap L1, 2026-12-01): the
//! census is bidirectional. Every served tool must also be
//! declared — the original one-directional check would pass a
//! card that silently omitted a whole served family (exactly
//! how the 11-tool engine session/ingest family stayed
//! undeclared while the phantom survived in the other
//! direction). Both directions are asserted against the same
//! live `tools/list` reply, with the session/ingest family
//! named as the reverse direction's positive control.

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use serde_json::{Value, json};

const STDIO_REPLY_TIMEOUT: Duration = Duration::from_secs(20);

/// The modern era's per-request metadata (protocol 2026-07-28),
/// mirroring tests/stdio_style.rs.
fn modern_meta() -> Value {
    json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": {"name": "agent-card-census-test", "version": "0"},
        "io.modelcontextprotocol/clientCapabilities": {}
    })
}

/// Minimal MCP stdio client: `server/discover`, then `tools/list`,
/// returning the registered tool names.
fn registered_tool_names(project: &std::path::Path) -> BTreeSet<String> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_lumen"))
        // The census subject is the full registered surface the
        // card declares; since 0.5.0 a bare launch serves the
        // core profile, so the census spawns --profile full.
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
    send(json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":{"_meta":modern_meta()}}));
    let reply = recv_id(1);
    drop(stdin);
    let _ = child.kill();
    let _ = child.wait();
    let tools = reply["result"]["tools"].as_array().expect("tools array");
    tools
        .iter()
        .filter_map(|t| t["name"].as_str().map(str::to_string))
        .collect()
}

/// Tool names the card names: tokens inside the parenthesised
/// lists of each skill description that have tool-name shape
/// (snake_case with at least one underscore, lowercase/digits).
fn card_named_tools(card: &Value) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let skills = card["skills"].as_array().expect("card skills array");
    for skill in skills {
        let description = skill["description"].as_str().unwrap_or_default();
        let mut depth = 0usize;
        let mut group = String::new();
        let mut groups = Vec::new();
        for ch in description.chars() {
            match ch {
                '(' => {
                    depth += 1;
                    if depth == 1 {
                        group.clear();
                    } else {
                        group.push(ch);
                    }
                }
                ')' => {
                    if depth == 1 {
                        groups.push(std::mem::take(&mut group));
                    } else if depth > 1 {
                        group.push(ch);
                    }
                    depth = depth.saturating_sub(1);
                }
                _ => {
                    if depth >= 1 {
                        group.push(ch);
                    }
                }
            }
        }
        for group in groups {
            for token in group.split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')) {
                if token.contains('_')
                    && token.len() > 2
                    && token.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
                {
                    names.insert(token.to_string());
                }
            }
        }
    }
    names
}

#[test]
fn agent_card_names_only_registered_tools() {
    let card_path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/.well-known/agent-card.json"
    );
    let card_text = std::fs::read_to_string(card_path).expect("read agent card");
    let card: Value = serde_json::from_str(&card_text).expect("card is JSON");

    let named = card_named_tools(&card);
    // Positive controls: the extraction itself must be shown to
    // work before its verdict means anything (verifier clause).
    assert!(
        named.len() >= 15,
        "extraction floor: only {} card-named tools found: {named:?}",
        named.len()
    );
    for known in ["lumen_status", "sprite_info", "canon_resolve", "bevy_discover"] {
        assert!(
            named.contains(known),
            "extraction control: card should name live tool {known}: {named:?}"
        );
    }

    let project = tempfile::tempdir().expect("tempdir");
    let registered = registered_tool_names(project.path());
    assert!(
        registered.len() >= 20,
        "registry floor: only {} tools registered",
        registered.len()
    );

    let phantoms: Vec<&String> = named.difference(&registered).collect();
    assert!(
        phantoms.is_empty(),
        "agent card names tools the server does not register: {phantoms:?}"
    );

    // Reverse direction (host-gap L1): every tool the server
    // serves must be declared on the card. Positive control:
    // the session/ingest family whose omission motivated this
    // direction must be present in the registered set before
    // its declaration verdict means anything.
    for served_control in [
        "engine_session_open",
        "engine_session_close",
        "engine_clip_load",
        "lumen_ingest_clip",
    ] {
        assert!(
            registered.contains(served_control),
            "served-set control: server should register {served_control}: {registered:?}"
        );
    }
    let undeclared: Vec<&String> = registered.difference(&named).collect();
    assert!(
        undeclared.is_empty(),
        "server registers tools the agent card does not declare: {undeclared:?}"
    );
}
