//! Terminal (TUI) face: line-drivable panels over the same stack; --scripted runs a script, otherwise lines are read from the terminal stdin. over the Phase 2 editor stack.
//! Usage: lumen-phase2-tui --script <path> [--state <path>]
//! With --state, the editor state is loaded from that file
//! (if present) and saved back after the script — this is the
//! cross-process continuity route.
use std::io::Read;
use lumen_phase2::editor::Editor;
use lumen_phase2::script::run_line;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut script_path: Option<String> = None;
    let mut state_path: Option<String> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--script" => { i += 1; script_path = args.get(i).cloned(); }
            "--state" => { i += 1; state_path = args.get(i).cloned(); }
            other => { eprintln!("unknown arg {other}"); std::process::exit(2); }
        }
        i += 1;
    }
    let mut ed = Editor::new();
    if let Some(p) = &state_path
        && let Ok(text) = std::fs::read_to_string(p)
    {
        ed = Editor::load_state(&text).unwrap_or_else(|e| { eprintln!("{e}"); std::process::exit(1) });
    }
    let script = match &script_path {
        Some(p) => std::fs::read_to_string(p).unwrap_or_else(|e| { eprintln!("read {p}: {e}"); std::process::exit(1) }),
        None => { let mut s = String::new(); std::io::stdin().read_to_string(&mut s).unwrap(); s }
    };
    let mut failed = false;
    for line in script.lines() {
        if let Some(r) = run_line(&mut ed, line) {
            match r {
                Ok(out) => println!("{out}"),
                Err(e) => { println!("REFUSED {e}"); failed = true; }
            }
        }
    }
    if let Some(p) = &state_path {
        std::fs::write(p, ed.save_state()).unwrap_or_else(|e| { eprintln!("write state: {e}"); std::process::exit(1) });
    }
    if failed { std::process::exit(1); }
}
