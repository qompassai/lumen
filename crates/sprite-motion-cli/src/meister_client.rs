//! A minimal stdio client for a meister server — the driving
//! half of the DESIGN §7 registry integration.
//!
//! The sprite-motion manifest type lives in
//! `sprite_motion_core::registration`; this module carries it
//! into a running meister over that server's own MCP surface
//! (modern era only: `server/discover`, protocol 2026-07-28,
//! `_meta` on every request) and reads it back, so a
//! registration is proven against the store's own read path
//! rather than trusted from the emitter. The client is
//! deliberately small: one child process, newline-delimited
//! JSON-RPC, responses correlated by id, every wait bounded.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use sprite_motion_core::json::{self, Value};
use sprite_motion_core::registration::Registration;

/// Bound on one response wait. A meister call that cannot
/// answer in this window is a failed call, never a hang.
const RESPONSE_WAIT: Duration = Duration::from_secs(60);

/// One live meister session over stdio.
pub struct MeisterClient {
    child: Child,
    stdin: ChildStdin,
    lines: mpsc::Receiver<String>,
    next_id: i64,
}

fn obj(fields: Vec<(&str, Value)>) -> Value {
    Value::Obj(
        fields
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect(),
    )
}

fn meta() -> Value {
    obj(vec![
        (
            "io.modelcontextprotocol/protocolVersion",
            Value::Str("2026-07-28".into()),
        ),
        (
            "io.modelcontextprotocol/clientInfo",
            obj(vec![
                ("name", Value::Str("sprite-motion-cli".into())),
                ("version", Value::Str("0".into())),
            ]),
        ),
        ("io.modelcontextprotocol/clientCapabilities", obj(vec![])),
    ])
}

impl MeisterClient {
    /// Spawn `bin` as a meister server on `profile`, rooted at
    /// `store_root` when given (the server's own
    /// `MEISTER_PROJECTS_ROOT` resolution otherwise), and open
    /// the session with `server/discover`.
    ///
    /// # Errors
    ///
    /// The spawn failed, the child's stdio was unavailable, or
    /// the discovery request went unanswered.
    pub fn spawn(bin: &str, store_root: Option<&str>, profile: &str) -> Result<Self, String> {
        let mut command = Command::new(bin);
        command
            .env("MEISTER_PROFILE", profile)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(root) = store_root {
            command.env("MEISTER_PROJECTS_ROOT", root);
        }
        let mut child = command
            .spawn()
            .map_err(|e| format!("spawn meister {bin}: {e}"))?;
        let stdin = child.stdin.take().ok_or("meister stdin unavailable")?;
        let stdout = child.stdout.take().ok_or("meister stdout unavailable")?;
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                match line {
                    Ok(line) => {
                        if tx.send(line).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        });
        let mut client = MeisterClient {
            child,
            stdin,
            lines: rx,
            next_id: 0,
        };
        client.request("server/discover", obj(vec![]))?;
        Ok(client)
    }

    /// One JSON-RPC request; returns the `result` value.
    // Request ids are small sequential integers, exactly
    // representable in f64; the casts below are lossless by
    // construction.
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
    fn request(&mut self, method: &str, mut params: Value) -> Result<Value, String> {
        self.next_id += 1;
        let id = self.next_id;
        if let Value::Obj(fields) = &mut params {
            fields.push(("_meta".to_string(), meta()));
        }
        let text = json::write_compact(&obj(vec![
            ("jsonrpc", Value::Str("2.0".into())),
            ("id", Value::Num(id as f64)),
            ("method", Value::Str(method.into())),
            ("params", params),
        ]));
        writeln!(self.stdin, "{text}").map_err(|e| format!("write to meister: {e}"))?;
        self.stdin
            .flush()
            .map_err(|e| format!("flush to meister: {e}"))?;
        loop {
            let line = self
                .lines
                .recv_timeout(RESPONSE_WAIT)
                .map_err(|_| format!("meister did not answer {method} within {RESPONSE_WAIT:?}"))?;
            let response = json::parse(&line).map_err(|e| format!("meister response: {e}"))?;
            if response.get("id").and_then(|v| match v {
                Value::Num(n) => Some(*n as i64),
                _ => None,
            }) != Some(id)
            {
                continue;
            }
            if let Some(error) = response.get("error") {
                return Err(format!(
                    "meister {method} failed: {}",
                    json::write_compact(error)
                ));
            }
            return Ok(response.get("result").cloned().unwrap_or(Value::Null));
        }
    }

    /// Call one tool; the tool's JSON body (its first text
    /// content, parsed). A tool-level refusal is an `Err`
    /// carrying the server's own error text, so callers can
    /// match its typed code (`lane_mismatch`, `conflict`, ...).
    ///
    /// # Errors
    ///
    /// The request failed, the response carried no text
    /// content, or the tool itself refused (the `Err` is the
    /// server's refusal text).
    pub fn call_tool(&mut self, name: &str, args: Value) -> Result<Value, String> {
        let result = self.request(
            "tools/call",
            obj(vec![("name", Value::Str(name.into())), ("arguments", args)]),
        )?;
        let text = result
            .get("content")
            .and_then(Value::as_arr)
            .and_then(|items| items.first())
            .and_then(|item| item.get("text"))
            .and_then(Value::as_str)
            .ok_or_else(|| format!("meister {name}: response carries no text content"))?
            .to_string();
        let body = json::parse(&text).map_err(|e| format!("meister {name} body: {e}"))?;
        if result.get("isError").and_then(Value::as_bool) == Some(true) {
            return Err(text);
        }
        Ok(body)
    }

    /// `meister_sprite_register`: persist `registration` on the
    /// spine of `project_id`, under envelope record id
    /// `record_id`. The envelope's lane stamp is this stack's
    /// own: origin `qompass`, the registration's content label,
    /// and its provenance as the gate evidence.
    ///
    /// # Errors
    ///
    /// The store refused the registration; the `Err` carries
    /// its typed code (`lane_mismatch`, `unknown_character`,
    /// `conflict`, `invalid_record`, ...).
    pub fn register(
        &mut self,
        project_id: &str,
        registration: &Registration,
        record_id: &str,
    ) -> Result<Value, String> {
        let envelope = obj(vec![
            ("record_id", Value::Str(record_id.into())),
            ("origin_lane", Value::Str("qompass".into())),
            (
                "content_label",
                Value::Str(registration.content_label.tag().into()),
            ),
            ("evidence", Value::Str(registration.provenance.clone())),
        ]);
        self.call_tool(
            "meister_sprite_register",
            obj(vec![
                ("project_id", Value::Str(project_id.into())),
                ("manifest", registration.to_value()),
                ("envelope", envelope),
            ]),
        )
    }

    /// `meister_sprite_get`: read one character's registration
    /// back from the spine and validate it into the manifest
    /// type — the store's own read path, not the emitter's copy.
    ///
    /// # Errors
    ///
    /// No registration is stored for the character, or the
    /// stored manifest fails the manifest type's validation.
    pub fn get(&mut self, project_id: &str, character_id: &str) -> Result<Registration, String> {
        let body = self.call_tool(
            "meister_sprite_get",
            obj(vec![
                ("project_id", Value::Str(project_id.into())),
                ("character_id", Value::Str(character_id.into())),
            ]),
        )?;
        let manifest = body
            .get("manifest")
            .ok_or("meister_sprite_get: body carries no manifest")?;
        Registration::from_value(manifest).map_err(|e| format!("stored manifest: {e}"))
    }
}

impl Drop for MeisterClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
