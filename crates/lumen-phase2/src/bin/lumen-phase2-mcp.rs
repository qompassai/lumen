//! MCP face over the Phase 2 editor stack (Tiger Style MCP:
//! bounded tool surface, complete census, refusals by name).
//! Line-delimited JSON protocol on stdio:
//!   {"method":"tools/list"}
//!     -> {"tools":[<command census>]}
//!   {"method":"tools/call","name":"editor.weight-paint",
//!    "arguments":{"vertex":7,"bone":"shoulder.L","weight_milli":750}}
//!     -> {"result":"<doc hash>"} | {"error":"<refusal by name>"}
//! The tool census is exactly the editor command census.
use std::io::{BufRead, Write};
use lumen_phase2::editor::{CAPABILITIES, Editor};
use lumen_phase2::script::mcp_call;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut state_path: Option<String> = None;
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--state" { i += 1; state_path = args.get(i).cloned(); }
        i += 1;
    }
    let mut ed = Editor::new();
    if let Some(p) = &state_path
        && let Ok(text) = std::fs::read_to_string(p)
    {
        ed = Editor::load_state(&text).unwrap_or_else(|e| { eprintln!("{e}"); std::process::exit(1) });
    }
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    for line in stdin.lock().lines() {
        let line = line.unwrap_or_default();
        if line.trim().is_empty() { continue; }
        let req: serde_json::Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => { println!("{{\"error\":\"EditorBadJson: {e}\"}}"); continue; }
        };
        let resp = match req.get("method").and_then(|m| m.as_str()) {
            Some("tools/list") => serde_json::json!({"tools": CAPABILITIES}),
            Some("tools/call") => {
                let name = req.get("name").and_then(|n| n.as_str()).unwrap_or("");
                let empty = serde_json::json!({});
                let a = req.get("arguments").unwrap_or(&empty);
                match mcp_call(&mut ed, name, a) {
                    Ok(hash) => serde_json::json!({"result": hash}),
                    Err(e) => serde_json::json!({"error": e}),
                }
            }
            _ => serde_json::json!({"error": "EditorUnknownMethod"}),
        };
        writeln!(out, "{resp}").unwrap();
        out.flush().unwrap();
    }
    if let Some(p) = &state_path {
        std::fs::write(p, ed.save_state()).unwrap();
    }
}
