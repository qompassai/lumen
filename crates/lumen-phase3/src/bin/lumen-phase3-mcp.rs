//! MCP face over the Phase 3 Step 1 mesh stack. Line-delimited
//! JSON on stdio: {"method":"tools/list"} -> census;
//! {"method":"tools/call","name":"mesh.sculpt.draw",
//!  "arguments":{"stroke":{...}}} -> {"result": hash}.
//! With no document loaded, a deterministic 1,800-vert fixture
//! is created (the faces' shared starting document).
use lumen_phase3::mesh::{CAPABILITIES, MeshEditor, sphere_fixture};
use lumen_phase3::script::mcp_call;
use std::io::{BufRead, Write};
fn main() {
    let mut ed: Option<MeshEditor> = Some(MeshEditor::new(sphere_fixture(1800)));
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    for line in stdin.lock().lines() {
        let line = line.unwrap_or_default();
        if line.trim().is_empty() {
            continue;
        }
        let req: serde_json::Value = match serde_json::from_str(&line) {
            Ok(v) => v,
            Err(e) => {
                println!("{{\"error\":\"MeshBadJson: {e}\"}}");
                continue;
            }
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
            _ => serde_json::json!({"error": "MeshUnknownMethod"}),
        };
        writeln!(out, "{resp}").unwrap();
        out.flush().unwrap();
    }
}
