//! lumen-fbx — the production FBX adapter (format-ingest
//! plan, Decision 4: native FBX adopted as the standing
//! route, ruled 2026-11-30; trial determination in
//! `FBX-TRIAL-RECORD.md`, production record in
//! `FBX-PRODUCTION-RECORD.md`).
//!
//! Subcommands:
//!   census  <file.fbx>                     -> JSON census
//!   glb     <file.fbx> <out.glb> [flags]   -> GLB + report
//!   convert <file.fbx> <out.glb> [flags]   -> production
//!       entry: native conversion; on a named native
//!       refusal, the documented Blender-mediated fallback
//!       (official Blender build) runs instead, and the
//!       ingest record says so. Both routes emit the
//!       ingest-law record beside the GLB
//!       (`<out.glb>.ingest.json`): source hash, adapter
//!       version, named losses (Decision 7).
//!   motion  <file.fbx> <profile> <name>    -> motion-clip/2
//!                                             ingest JSON
//!
//! Flags for glb/convert:
//!   --skin-compat      opt-in JOINTS_0-only top-4 skinning
//!                      (named compatibility mode)
//!   --allow-oversize   deliver a GLB over the refuse bound
//!                      (the override is named in the record)
//!
//! The parser is fbx-rs 0.1.4 (pure Rust, MIT OR
//! Apache-2.0; conversion logic ported from ufbx under MIT,
//! verified bit-for-bit against ufbx 0.23.1 on its 340-file
//! corpus). No Autodesk SDK is used anywhere, per the
//! plan's standing bound.

mod census;
mod glb;
mod mat4;
mod motion;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::process::ExitCode;

pub const ADAPTER_NAME: &str = "lumen-fbx";
pub const ADAPTER_VERSION: &str = "1.0.0";
pub const PARSER_ID: &str = "fbx-rs 0.1.4";
/// The official Blender build on primo (TOOLS.md: the
/// official build, not the PATH/Arch build).
pub const BLENDER_OFFICIAL: &str =
    "/home/phaedrus/.cache/azoth/blender-official/blender-5.3.0-linux-x64/blender";
/// Env override for the fallback script's location; the
/// default is the primo lane path of record (the script
/// ships in this crate's `scripts/` directory).
pub const FALLBACK_SCRIPT_ENV: &str = "LUMEN_FBX_BLENDER_SCRIPT";

fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn load_scene(bytes: &[u8]) -> Result<fbx_rs::Scene, String> {
    fbx_rs::load(bytes, &fbx_rs::LoadOptions::default()).map_err(|e| format!("{e}"))
}

/// The ingest-law record (Decision 7) for one conversion.
fn ingest_record(
    source_path: &str,
    source_bytes: &[u8],
    route: &str,
    out_path: &str,
    out_bytes: &[u8],
    report: &Value,
    extra_losses: &[String],
) -> Value {
    let mut losses: Vec<Value> = report["losses"].as_array().cloned().unwrap_or_default();
    for l in extra_losses {
        losses.push(json!(l));
    }
    json!({
        "format": "lumen-fbx-ingest/1",
        "source": {
            "path": source_path,
            "bytes": source_bytes.len(),
            "sha256": sha256_hex(source_bytes),
        },
        "adapter": {
            "name": ADAPTER_NAME,
            "version": ADAPTER_VERSION,
            "parser": PARSER_ID,
            "route": route,
        },
        "output": {
            "path": out_path,
            "bytes": out_bytes.len(),
            "sha256": sha256_hex(out_bytes),
        },
        "conversion": report,
        "losses": losses,
    })
}

fn write_record(out_glb: &str, record: &Value) -> Result<String, String> {
    let path = format!("{out_glb}.ingest.json");
    let text = serde_json::to_string_pretty(record).map_err(|e| format!("record: {e}"))?;
    std::fs::write(&path, text).map_err(|e| format!("write {path}: {e}"))?;
    Ok(path)
}

/// The Blender-mediated fallback: official Blender imports
/// the FBX and exports GLB; the fallback script's census
/// JSON becomes the conversion report. Returns (glb bytes,
/// report) or an error string.
fn blender_fallback(path: &str, native_refusal: &str) -> Result<(Vec<u8>, Value), String> {
    let script = std::env::var(FALLBACK_SCRIPT_ENV).unwrap_or_else(|_| {
        "/home/phaedrus/.local/share/pax/fbx-trial-20261130/wt/crates/lumen-fbx-trial/scripts/blender_fbx_fallback.py"
            .to_string()
    });
    let tmp = std::env::temp_dir().join(format!("lumen-fbx-fallback-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).map_err(|e| format!("fallback tmp: {e}"))?;
    let out_glb = tmp.join("fallback.glb");
    let out_json = tmp.join("fallback.json");
    let status = std::process::Command::new(BLENDER_OFFICIAL)
        .args(["-b", "--factory-startup", "--python", &script, "--"])
        .arg(path)
        .arg(&out_glb)
        .arg(&out_json)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map_err(|e| format!("fallback spawn: {e}"))?;
    if !status.success() {
        return Err(format!("fallback blender exited {status}"));
    }
    let report_text =
        std::fs::read_to_string(&out_json).map_err(|e| format!("fallback census: {e}"))?;
    let mut report: Value =
        serde_json::from_str(&report_text).map_err(|e| format!("fallback census parse: {e}"))?;
    let glb = std::fs::read(&out_glb).map_err(|e| format!("fallback glb: {e}"))?;
    report["route"] = json!("blender-fallback");
    report["native_refusal"] = json!(native_refusal);
    report["losses"] = json!([
        format!("native route refused this file: {native_refusal}"),
        "converted via the Blender-mediated fallback (official Blender 5.3.0); route-dependent losses are Blender-exporter-shaped and named in the fallback census",
    ]);
    Ok((glb, report))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("usage: lumen-fbx <census|glb|convert|motion> <file.fbx> [...]");
        return ExitCode::from(2);
    }
    let cmd = args[1].as_str();
    let path = &args[2];
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            println!(
                "{}",
                serde_json::json!({"file": path, "error": format!("read: {e}")})
            );
            return ExitCode::from(1);
        }
    };
    let (kind, header_version) = census::sniff_header(&bytes);

    if cmd == "census" {
        return match load_scene(&bytes) {
            Ok(scene) => {
                let mut c = census::census(&scene, bytes.len(), &kind, header_version);
                c["file"] = json!(path);
                println!("{}", serde_json::to_string(&c).unwrap());
                ExitCode::SUCCESS
            }
            Err(e) => {
                println!(
                    "{}",
                    json!({"file": path, "bytes": bytes.len(), "header_kind": kind,
                           "header_version": header_version, "load_error": e})
                );
                ExitCode::from(1)
            }
        };
    }

    if cmd == "glb" || cmd == "convert" {
        if args.len() < 4 {
            eprintln!(
                "usage: lumen-fbx {cmd} <file.fbx> <out.glb> [--skin-compat] [--allow-oversize]"
            );
            return ExitCode::from(2);
        }
        let out_path = &args[3];
        let flags: Vec<&str> = args[4..].iter().map(|s| s.as_str()).collect();
        let opts = glb::ConvertOptions {
            skin_mode: if flags.contains(&"--skin-compat") {
                glb::SkinMode::CompatTop4
            } else {
                glb::SkinMode::Full
            },
        };
        let allow_oversize = flags.contains(&"--allow-oversize");
        let scene = match load_scene(&bytes) {
            Ok(s) => s,
            Err(e) => {
                if cmd == "glb" {
                    println!(
                        "{}",
                        json!({"file": path, "bytes": bytes.len(), "header_kind": kind,
                               "header_version": header_version, "load_error": e})
                    );
                    return ExitCode::from(1);
                }
                // Production route: named refusal -> the
                // documented Blender fallback.
                match blender_fallback(path, &e) {
                    Ok((glb_bytes, report)) => {
                        if let Err(w) = std::fs::write(out_path, &glb_bytes) {
                            eprintln!("write {out_path}: {w}");
                            return ExitCode::from(1);
                        }
                        let record = ingest_record(
                            path,
                            &bytes,
                            "blender-fallback",
                            out_path,
                            &glb_bytes,
                            &report,
                            &[],
                        );
                        match write_record(out_path, &record) {
                            Ok(rp) => {
                                println!(
                                    "{}",
                                    json!({"file": path, "route": "blender-fallback",
                                           "glb_bytes": glb_bytes.len(), "record": rp,
                                           "native_refusal": e})
                                );
                                return ExitCode::SUCCESS;
                            }
                            Err(w) => {
                                eprintln!("{w}");
                                return ExitCode::from(1);
                            }
                        }
                    }
                    Err(fe) => {
                        println!(
                            "{}",
                            json!({"file": path, "load_error": e, "fallback_error": fe})
                        );
                        return ExitCode::from(1);
                    }
                }
            }
        };
        let out = glb::convert(&scene, &opts);
        // Size policy: refuse over the bound unless the
        // override was named on the command line.
        let over_refuse = (out.glb.len() as u64) > glb::GLB_REFUSE_BYTES;
        if over_refuse && !allow_oversize {
            println!(
                "{}",
                json!({"file": path, "error": "size_policy_refusal",
                       "glb_bytes": out.glb.len(),
                       "refuse_over_bytes": glb::GLB_REFUSE_BYTES,
                       "note": "re-run with --allow-oversize to deliver; the override is named in the ingest record"})
            );
            return ExitCode::from(1);
        }
        if let Err(e) = std::fs::write(out_path, &out.glb) {
            eprintln!("write {out_path}: {e}");
            return ExitCode::from(1);
        }
        let mut report = out.report;
        report["file"] = json!(path);
        report["glb_bytes"] = json!(out.glb.len());
        let mut extra: Vec<String> = Vec::new();
        if over_refuse && allow_oversize {
            extra.push(format!(
                "size policy override: GLB of {} bytes delivered over the {}-byte refuse bound under --allow-oversize",
                out.glb.len(),
                glb::GLB_REFUSE_BYTES
            ));
        }
        let record = ingest_record(path, &bytes, "native", out_path, &out.glb, &report, &extra);
        return match write_record(out_path, &record) {
            Ok(rp) => {
                report["record"] = json!(rp);
                println!("{}", serde_json::to_string(&report).unwrap());
                ExitCode::SUCCESS
            }
            Err(w) => {
                eprintln!("{w}");
                ExitCode::from(1)
            }
        };
    }

    if cmd == "motion" {
        let scene = match load_scene(&bytes) {
            Ok(s) => s,
            Err(e) => {
                println!("{}", json!({"file": path, "load_error": e}));
                return ExitCode::from(1);
            }
        };
        let profile = args.get(3).map(|s| s.as_str()).unwrap_or("mixamo");
        let name = args.get(4).map(|s| s.as_str()).unwrap_or("lumen-fbx-clip");
        let mut out = motion::to_motion_clip(&scene, profile, name);
        out["file"] = json!(path);
        println!("{}", serde_json::to_string(&out).unwrap());
        return ExitCode::SUCCESS;
    }

    eprintln!("unknown subcommand {cmd}");
    ExitCode::from(2)
}
