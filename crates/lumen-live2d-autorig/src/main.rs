//! lumen-live2d-autorig CLI — the by-hand surface.
//!
//! Verbs:
//!   slots                                  print the 29-slot table as JSON
//!   rig <layer-dir> <model> <spec-out> <report-out>
//!                                          rig a PNG layer stack, write the
//!                                          lumen-live2d spec + rig report

#![forbid(unsafe_code)]

use std::process::ExitCode;

use lumen_live2d_autorig::{build_rig, load_png_stack, slot_table};

fn run_app() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("slots") => {
            let table: Vec<serde_json::Value> = slot_table()
                .iter()
                .map(|s| {
                    serde_json::json!({
                        "slot": s.name, "aliases": s.aliases, "depth": s.depth,
                        "group": s.group, "physics": s.physics, "fade": s.fade,
                        "split": s.split, "cell_px": s.cell_px,
                    })
                })
                .collect();
            println!(
                "{}",
                serde_json::to_string_pretty(&table).unwrap_or_default()
            );
            Ok(())
        }
        Some("rig") if args.len() == 5 => {
            let layers =
                load_png_stack(std::path::Path::new(&args[1])).map_err(|e| e.to_string())?;
            let out = build_rig(&layers, &args[2]).map_err(|e| e.to_string())?;
            std::fs::write(
                &args[3],
                serde_json::to_string_pretty(&out.spec_document).map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
            std::fs::write(
                &args[4],
                serde_json::to_string_pretty(&out.report).map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
            println!(
                "OK {} parts={} vertices={} strands={} spec_sha256={}",
                out.report.model,
                out.report.parts.len(),
                out.report.total_vertices,
                out.report.strands.len(),
                out.report.spec_sha256
            );
            Ok(())
        }
        _ => Err(
            "usage: lumen-live2d-autorig slots | rig <layer-dir> <model> <spec-out> <report-out>"
                .to_string(),
        ),
    }
}

fn main() -> ExitCode {
    match run_app() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
