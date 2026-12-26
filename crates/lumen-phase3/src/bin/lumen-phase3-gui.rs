//! GUI face (Step 4): rasterised viewport over the current
//! document state + pointer stroke path, over the Phase 3
//! mesh stack. The viewport is a face over the same core —
//! it renders `MeshEditor`'s current document (see
//! `lumen_phase3::viewport`) and pointer lines in the shared
//! script language issue the ordinary sculpt commands.
//! Runs as its own isolated process (the lane's editor
//! instance); it never attaches to any live editor session.
//! Usage: lumen-phase3-gui --script <path> [--state <path>]
//!        [--render <bmp-path>] [--render-size <n>]
use lumen_phase3::mesh::MeshEditor;
use lumen_phase3::script::run_line;
use lumen_phase3::viewport::{frame_hash, render_frame};
use std::io::Read;
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut script_path: Option<String> = None;
    let mut state_path: Option<String> = None;
    let mut render_path: Option<String> = None;
    let mut render_size: usize = 320;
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
            "--render" => {
                i += 1;
                render_path = args.get(i).cloned();
            }
            "--render-size" => {
                i += 1;
                render_size = args.get(i).and_then(|s| s.parse().ok()).unwrap_or_else(|| {
                    eprintln!("bad --render-size");
                    std::process::exit(2)
                });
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
    if let Some(p) = &render_path {
        match &ed {
            Some(e) => {
                let frame = render_frame(&e.doc, render_size, render_size);
                std::fs::write(p, &frame).unwrap_or_else(|e2| {
                    eprintln!("write frame: {e2}");
                    std::process::exit(1)
                });
                println!("frame sha256={} bytes={}", frame_hash(&frame), frame.len());
            }
            None => {
                eprintln!("render requested with no document");
                std::process::exit(1);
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
