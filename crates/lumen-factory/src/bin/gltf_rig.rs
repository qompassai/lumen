//! gltf-rig command-line entry point (G-1 bridge, Owner ruling
//! 2026-12-01 adopting the F20 proposal).
//!
//! Usage:
//!   `gltf_rig <file.glb> [out.json]` — lower a Stage 1 GLB to
//!   a deterministic `lumen-rig/1` JSON document (stdout when
//!   no output path is given). The rig's name is the GLB's
//!   file stem (ruling 6).
//!
//! Exit codes: 0 = ok, 1 = failure (reason on stderr), 2 = usage.

#![forbid(unsafe_code)]

use std::io::Read;
use std::path::Path;
use std::process::ExitCode;

use lumen_factory::FactoryError;
use lumen_factory::convert::gltf::{glb_to_rig, rig_name_for_path};

fn read_capped(path: &Path) -> Result<Vec<u8>, String> {
    let mut file =
        std::fs::File::open(path).map_err(|err| format!("cannot open {path:?}: {err}"))?;
    let cap = lumen_factory::MAX_GLB_BYTES as u64;
    let mut bytes = Vec::new();
    file.by_ref()
        .take(cap + 1)
        .read_to_end(&mut bytes)
        .map_err(|err| format!("cannot read {path:?}: {err}"))?;
    if bytes.len() as u64 > cap {
        return Err(format!(
            "glb exceeds {} byte bound",
            lumen_factory::MAX_GLB_BYTES
        ));
    }
    Ok(bytes)
}

fn write_out(path: Option<&String>, text: &str) -> Result<(), String> {
    match path {
        Some(path) => {
            std::fs::write(path, text).map_err(|err| format!("cannot write {path:?}: {err}"))
        }
        None => {
            print!("{text}");
            Ok(())
        }
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 2 && args.len() != 3 {
        return Err("usage: gltf_rig <file.glb> [out.json]".to_string());
    }
    let path = Path::new(&args[1]);
    let name = rig_name_for_path(path).map_err(|err: FactoryError| err.to_string())?;
    let bytes = read_capped(path)?;
    let record = glb_to_rig(&bytes, &name).map_err(|err: FactoryError| err.to_string())?;
    write_out(args.get(2), &format!("{}\n", record.to_json()))
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) if err.starts_with("usage:") => {
            eprintln!("{err}");
            ExitCode::from(2)
        }
        Err(err) => {
            eprintln!("gltf_rig: {err}");
            ExitCode::FAILURE
        }
    }
}
