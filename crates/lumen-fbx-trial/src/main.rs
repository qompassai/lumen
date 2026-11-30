//! fbx-trial — the FBX native trial prototype (format-ingest
//! plan, Decision 4 trial, commissioned 2026-11-30).
//!
//! Subcommands:
//!   census <file.fbx>                    -> JSON census
//!   glb    <file.fbx> <out.glb>          -> GLB + JSON report
//!   motion <file.fbx> <profile> <name>   -> motion-clip/2
//!                                           ingest JSON
//!
//! The parser is fbx-rs 0.1.4 (pure Rust, MIT OR Apache-2.0;
//! conversion logic ported from ufbx under MIT, verified
//! bit-for-bit against ufbx 0.23.1 on its 340-file corpus).
//! No Autodesk SDK is used anywhere, per the plan's bound.

mod census;
mod glb;
mod mat4;
mod motion;

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("usage: fbx-trial <census|glb|motion> <file.fbx> [...]");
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
    let scene = match fbx_rs::load(&bytes, &fbx_rs::LoadOptions::default()) {
        Ok(s) => s,
        Err(e) => {
            println!(
                "{}",
                serde_json::json!({
                    "file": path,
                    "bytes": bytes.len(),
                    "header_kind": kind,
                    "header_version": header_version,
                    "load_error": format!("{e}"),
                })
            );
            return ExitCode::from(1);
        }
    };
    match cmd {
        "census" => {
            let mut c = census::census(&scene, bytes.len(), &kind, header_version);
            c["file"] = serde_json::json!(path);
            println!("{}", serde_json::to_string(&c).unwrap());
            ExitCode::SUCCESS
        }
        "glb" => {
            if args.len() < 4 {
                eprintln!("usage: fbx-trial glb <file.fbx> <out.glb>");
                return ExitCode::from(2);
            }
            let out = glb::convert(&scene);
            if let Err(e) = std::fs::write(&args[3], &out.glb) {
                eprintln!("write {}: {e}", args[3]);
                return ExitCode::from(1);
            }
            let mut r = out.report;
            r["file"] = serde_json::json!(path);
            r["glb_bytes"] = serde_json::json!(out.glb.len());
            println!("{}", serde_json::to_string(&r).unwrap());
            ExitCode::SUCCESS
        }
        "motion" => {
            let profile = args.get(3).map(|s| s.as_str()).unwrap_or("mixamo");
            let name = args.get(4).map(|s| s.as_str()).unwrap_or("fbx-trial-clip");
            let out = motion::to_motion_clip(&scene, profile, name);
            let mut out = out;
            out["file"] = serde_json::json!(path);
            println!("{}", serde_json::to_string(&out).unwrap());
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("unknown subcommand {cmd}");
            ExitCode::from(2)
        }
    }
}
