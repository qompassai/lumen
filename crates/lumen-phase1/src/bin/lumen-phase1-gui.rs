//! GUI face — the Phase 2 editor FOUNDATION, seeded in Phase 1
//! as a MINIMAL command-stack shell (DESIGN §6 Phase 1b). This
//! is a shell, not the full editor: it has no viewport, gizmos,
//! or inspectors. What it has is the editor's defining property
//! — every action is a named command on the same command stack
//! the headless and TUI faces drive, with one shared op-log —
//! in a front-end process of its own, scriptable for the parity
//! battery (`--scripted`, or `run-script <path>`). Recorded as a
//! shell in the parity ledger; Phase 2 builds the editor on it.
use std::io::{BufRead, Write};

use lumen_phase1::core::CommandStack;
use lumen_phase1::script::{run_line, run_script};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut stack = CommandStack::new();
    if args.first().map(|s| s.as_str()) == Some("run-script") {
        let path = args.get(1).map(|s| s.as_str()).unwrap_or("");
        let text = std::fs::read_to_string(path).unwrap_or_else(|e| {
            eprintln!("read {path}: {e}");
            std::process::exit(2);
        });
        let mut bad = 0;
        for r in run_script(&mut stack, &text) {
            match r {
                Ok(o) => println!("{o}"),
                Err(e) => {
                    eprintln!("REFUSED {e}");
                    bad = 1;
                }
            }
        }
        std::process::exit(bad);
    }
    let scripted = args.iter().any(|a| a == "--scripted");
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    if !scripted {
        let _ = writeln!(
            out,
            "lumen-phase1 GUI shell (Phase 2 editor foundation — a shell, not the full editor)"
        );
        let _ = writeln!(
            out,
            "every action is a named command on the shared stack; capabilities: {}",
            stack.capabilities().join(", ")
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
