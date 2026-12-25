//! TUI face (DESIGN §3.1): a terminal face driving the same
//! named commands over the same command stack. Line-driven so
//! it is scriptable and agent-drivable non-interactively (the
//! parity battery drives it over stdin); on a terminal the same
//! loop is the interactive face. Panels: a header naming the
//! face and capability set, then one output line per command.
use std::io::{BufRead, Write};

use lumen_phase1::core::CommandStack;
use lumen_phase1::script::run_line;

fn main() {
    let mut stack = CommandStack::new();
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    let scripted = std::env::args().any(|a| a == "--scripted");
    if !scripted {
        let _ = writeln!(
            out,
            "lumen-phase1 TUI — capabilities: {}",
            stack.capabilities().join(", ")
        );
        let _ = writeln!(
            out,
            "commands: capabilities | validate-spec <p> | register-check <p> | compile-blend <p> | solve-ik <p> | op-log | quit"
        );
    }
    for line in stdin.lock().lines() {
        let line = line.unwrap_or_default();
        if line.trim() == "quit" {
            break;
        }
        if let Some(r) = run_line(&mut stack, &line) {
            match r {
                Ok(o) => {
                    let _ = writeln!(out, "{o}");
                }
                Err(e) => {
                    let _ = writeln!(out, "REFUSED {e}");
                }
            }
            let _ = out.flush();
        }
    }
}
