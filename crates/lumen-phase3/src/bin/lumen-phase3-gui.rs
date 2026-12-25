//! GUI (viewport-MODEL level; rasterised viewport is Step 4, not claimed) face over the Phase 3 Step 1 mesh stack.
//! Usage: lumen-phase3-gui --script <path> [--state <path>]
use lumen_phase3::mesh::MeshEditor;
use lumen_phase3::script::run_line;
use std::io::Read;
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut script_path: Option<String> = None;
    let mut state_path: Option<String> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--script" => {
                i += 1;
                script_path = args.get(i).cloned();
            }
            "--state" => {
                i += 1;
                state_path = args.get(i).cloned();
            }
            other => {
                eprintln!("unknown arg {other}");
                std::process::exit(2);
            }
        }
        i += 1;
    }
    let mut ed: Option<MeshEditor> = None;
    if let Some(p) = &state_path
        && let Ok(text) = std::fs::read_to_string(p)
    {
        ed = Some(MeshEditor::load_state(&text).unwrap_or_else(|e| {
            eprintln!("{e}");
            std::process::exit(1)
        }));
    }
    let script = match &script_path {
        Some(p) => std::fs::read_to_string(p).unwrap_or_else(|e| {
            eprintln!("read {p}: {e}");
            std::process::exit(1)
        }),
        None => {
            let mut s = String::new();
            std::io::stdin().read_to_string(&mut s).unwrap();
            s
        }
    };
    let mut failed = false;
    for line in script.lines() {
        if let Some(r) = run_line(&mut ed, line) {
            match r {
                Ok(out) => println!("{out}"),
                Err(e) => {
                    println!("REFUSED {e}");
                    failed = true;
                }
            }
        }
    }
    if let Some(p) = &state_path {
        if let Some(e) = &ed {
            std::fs::write(p, e.save_state()).unwrap_or_else(|e| {
                eprintln!("write state: {e}");
                std::process::exit(1)
            });
        }
    }
    if failed {
        std::process::exit(1);
    }
}
