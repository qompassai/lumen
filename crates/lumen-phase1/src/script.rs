//! The shared scripted-task language every face speaks, one
//! command per line:
//!   capabilities
//!   validate-spec <path>        (also: register-check <path>)
//!   compile-blend <path>
//!   solve-ik <path>             (JSON: {"kind":"two-bone",...} or {"kind":"chain",...})
//!   op-log
//! Blank lines and `#` comments are ignored. This is what makes
//! the TUI and GUI faces scriptable/drivable non-interactively
//! for the parity battery, and the CLI face runs the same lines
//! via its `run-script` verb.

use std::path::Path;

use crate::blend::BlendSpec;
use crate::core::{Command, CommandStack};
use crate::ik::{ChainConstraint, TwoBoneConstraint};
use crate::register::ProductionSpec;
use serde::Deserialize;

#[derive(Deserialize)]
struct IkDoc {
    kind: String,
    #[serde(default)]
    two_bone: Option<TwoBoneConstraint>,
    #[serde(default)]
    chain: Option<ChainConstraint>,
}

fn read(path: &str) -> Result<String, String> {
    std::fs::read_to_string(Path::new(path)).map_err(|e| format!("read {path}: {e}"))
}

/// Execute one script line against the stack; returns the line
/// the face should print.
pub fn run_line(stack: &mut CommandStack, line: &str) -> Option<Result<String, String>> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let mut parts = line.splitn(2, ' ');
    let verb = parts.next().unwrap_or("");
    let arg = parts.next().unwrap_or("").trim();
    let result = (|| -> Result<String, String> {
        match verb {
            "capabilities" => Ok(stack.capabilities().join(",")),
            "op-log" => Ok(stack.op_log.join(";")),
            "validate-spec" | "register-check" => {
                let text = read(arg)?;
                let spec = ProductionSpec::parse(&text).map_err(|r| r.to_string())?;
                let cmd = if verb == "validate-spec" {
                    Command::ValidateSpec(spec)
                } else {
                    Command::CheckRegister(spec)
                };
                let o = stack.execute(&cmd)?;
                Ok(format!("{} {}", o.command, o.hash))
            }
            "compile-blend" => {
                let text = read(arg)?;
                let spec = BlendSpec::parse(&text).map_err(|r| r.to_string())?;
                let o = stack.execute(&Command::CompileBlend(spec))?;
                Ok(format!("{} {}", o.command, o.hash))
            }
            "solve-ik" => {
                let text = read(arg)?;
                let doc: IkDoc = serde_json::from_str(&text)
                    .map_err(|e| format!("ik doc does not parse: {e}"))?;
                let cmd = match doc.kind.as_str() {
                    "two-bone" => {
                        Command::SolveTwoBone(doc.two_bone.ok_or("ik doc missing \"two_bone\"")?)
                    }
                    "chain" => Command::SolveChain(doc.chain.ok_or("ik doc missing \"chain\"")?),
                    other => return Err(format!("unknown ik kind {other:?}")),
                };
                let o = stack.execute(&cmd)?;
                Ok(format!("{} {}", o.command, o.hash))
            }
            other => Err(format!("unknown command {other:?}")),
        }
    })();
    Some(result)
}

/// Execute a whole script; returns every printed line.
pub fn run_script(stack: &mut CommandStack, script: &str) -> Vec<Result<String, String>> {
    script.lines().filter_map(|l| run_line(stack, l)).collect()
}
