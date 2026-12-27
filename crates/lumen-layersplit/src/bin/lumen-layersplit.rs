//! `lumen-layersplit` — validate or exposure-audit a layersplit/1
//! artefact set on disk.
//!
//! Usage:
//!   lumen-layersplit validate <dir>
//!   lumen-layersplit audit <dir> [--write]
//!
//! Both subcommands reload the artefact set from disk. `audit --write`
//! additionally stores the report in the manifest's `audit` block
//! (rewriting layersplit.json; layer files are never touched).
//! Exit codes: 0 = pass, 1 = validation error / audit fail, 2 = usage.

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("usage: lumen-layersplit <validate|audit> <dir> [--write]");
        return ExitCode::from(2);
    }
    let dir = PathBuf::from(&args[1]);
    let write = args.iter().any(|a| a == "--write");
    match args[0].as_str() {
        "validate" => match lumen_layersplit::validate(&dir) {
            Ok(manifest) => {
                let total_visible: u64 = manifest.layers.iter().map(|l| l.visible_px).sum();
                println!(
                    "VALIDATE PASS {} canvas {}x{} silhouette_px={} visible_total={}",
                    manifest.format,
                    manifest.canvas.width,
                    manifest.canvas.height,
                    manifest.silhouette_px,
                    total_visible
                );
                for layer in &manifest.layers {
                    println!(
                        "  z={:2} {:10} visible_px={:7} completed_px={:7} bbox={:?}",
                        layer.z, layer.name, layer.visible_px, layer.completed_px, layer.bbox
                    );
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("VALIDATE FAIL: {e}");
                ExitCode::FAILURE
            }
        },
        "audit" => {
            if let Err(e) = lumen_layersplit::validate(&dir) {
                eprintln!("AUDIT REFUSED (validate failed): {e}");
                return ExitCode::FAILURE;
            }
            match lumen_layersplit::audit(&dir) {
                Ok(report) => {
                    for s in &report.subjects {
                        for d in &s.displacements {
                            println!(
                                "  {:10} dx={:+3} dy={:+3} exposed_px={}",
                                s.subject, d.dx, d.dy, d.exposed_px
                            );
                        }
                        println!(
                            "  {:10} rated={} worst_exposed_px={} {}",
                            s.subject,
                            s.rated_px,
                            s.worst_exposed_px,
                            if s.pass { "PASS" } else { "FAIL" }
                        );
                    }
                    println!(
                        "AUDIT {}",
                        if report.pass { "PASS" } else { "FAIL" }
                    );
                    if write {
                        let manifest_path = dir.join("layersplit.json");
                        let raw = match std::fs::read(&manifest_path) {
                            Ok(r) => r,
                            Err(e) => {
                                eprintln!("AUDIT WRITE FAIL: read manifest: {e}");
                                return ExitCode::FAILURE;
                            }
                        };
                        let mut value: serde_json::Value =
                            match serde_json::from_slice(&raw) {
                                Ok(v) => v,
                                Err(e) => {
                                    eprintln!("AUDIT WRITE FAIL: parse manifest: {e}");
                                    return ExitCode::FAILURE;
                                }
                            };
                        value["audit"] = lumen_layersplit::audit_block(&report);
                        let out = match serde_json::to_string_pretty(&value) {
                            Ok(o) => o,
                            Err(e) => {
                                eprintln!("AUDIT WRITE FAIL: serialize: {e}");
                                return ExitCode::FAILURE;
                            }
                        };
                        if let Err(e) = std::fs::write(&manifest_path, out + "\n") {
                            eprintln!("AUDIT WRITE FAIL: write manifest: {e}");
                            return ExitCode::FAILURE;
                        }
                        println!("AUDIT WROTE layersplit.json audit block");
                    }
                    if report.pass {
                        ExitCode::SUCCESS
                    } else {
                        ExitCode::FAILURE
                    }
                }
                Err(e) => {
                    eprintln!("AUDIT ERROR: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        other => {
            eprintln!("unknown subcommand {other:?}: expected validate or audit");
            ExitCode::from(2)
        }
    }
}
