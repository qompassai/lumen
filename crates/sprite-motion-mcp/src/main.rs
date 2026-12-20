//! sprite-motion-mcp: MCP server surface over sprite-motion-core.
//! Newline-delimited JSON-RPC 2.0 over stdio, wired to
//! `sprite_motion_mcp::Server::handle`.
#![forbid(unsafe_code)]

use std::io::{BufRead as _, Write as _};

use sprite_motion_core::json::{self, Value};
use sprite_motion_mcp::Server;

fn main() {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout().lock();
    let mut server = Server::default();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let response = match json::parse(line) {
            Ok(message) => server.handle(&message),
            Err(e) => Some(Value::Obj(vec![
                ("jsonrpc".to_string(), Value::Str("2.0".to_string())),
                ("id".to_string(), Value::Null),
                (
                    "error".to_string(),
                    Value::Obj(vec![
                        ("code".to_string(), Value::Num(-32700.0)),
                        (
                            "message".to_string(),
                            Value::Str(format!("parse error: {e}")),
                        ),
                    ]),
                ),
            ])),
        };
        if let Some(response) = response {
            let _ = writeln!(stdout, "{}", json::write_compact(&response));
            let _ = stdout.flush();
        }
    }
}
