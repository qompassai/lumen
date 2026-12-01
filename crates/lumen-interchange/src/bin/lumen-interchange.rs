//! lumen-interchange — the interchange exporter's
//! command surface: the same exports the library drives,
//! at the same precision, from data files.
//!
//! - `lumen-interchange xdts <clip.json> <out.xdts>
//!   [--cut N] [--scene N]` — exports a motion-clip
//!   document's exposure timing as XDTS. Writes the
//!   `.xdts` file and a `<out>.loss.json` beside it, and
//!   prints the loss report as text.
//! - `lumen-interchange oca <manifest.json> <out-root>`
//!   — exports the scene a `lumen-interchange-oca/1`
//!   manifest names (media paths resolve relative to
//!   the manifest's directory) into `<out-root>/<name>.oca`,
//!   writes `<name>.oca.loss.json` beside the folder, and
//!   prints the loss report as text.
//!
//! Both commands are deterministic: a fixed input writes
//! byte-identical files.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use lumen_interchange::oca::{export_oca, scene_from_manifest};
use lumen_interchange::report::LossReport;
use lumen_interchange::timesheet::timesheet_from_clip_document;
use lumen_interchange::xdts::{XdtsOptions, export_xdts};
use lumen_interchange::{InterchangeError, InterchangeResult};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("lumen-interchange: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> InterchangeResult<()> {
    match args.first().map(String::as_str) {
        Some("xdts") => run_xdts(&args[1..]),
        Some("oca") => run_oca(&args[1..]),
        _ => Err(InterchangeError::new(
            "INT-CLI-USAGE",
            "usage: lumen-interchange xdts <clip.json> <out.xdts> [--cut N] [--scene N]\n\
             usage: lumen-interchange oca <manifest.json> <out-root>",
        )),
    }
}

fn run_xdts(args: &[String]) -> InterchangeResult<()> {
    let mut positional: Vec<&String> = Vec::new();
    let mut options = XdtsOptions::default();
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--cut" | "--scene" => {
                let value = args.get(index + 1).ok_or_else(|| {
                    InterchangeError::new("INT-CLI-USAGE", format!("{} needs a value", args[index]))
                })?;
                if args[index] == "--cut" {
                    options.cut = Some(value.clone());
                } else {
                    options.scene = Some(value.clone());
                }
                index += 2;
            }
            other if other.starts_with("--") => {
                return Err(InterchangeError::new(
                    "INT-CLI-USAGE",
                    format!("unknown flag {other}"),
                ));
            }
            _ => {
                positional.push(&args[index]);
                index += 1;
            }
        }
    }
    let (clip_path, out_path) = match positional.as_slice() {
        [clip, out] => (PathBuf::from(clip), PathBuf::from(out)),
        _ => {
            return Err(InterchangeError::new(
                "INT-CLI-USAGE",
                "xdts needs exactly <clip.json> <out.xdts>",
            ));
        }
    };
    let text = read_text(&clip_path)?;
    let document: serde_json::Value = serde_json::from_str(&text).map_err(|e| {
        InterchangeError::new(
            "INT-CLI-INPUT",
            format!("{} is not JSON: {e}", clip_path.display()),
        )
    })?;
    let sheet = timesheet_from_clip_document(&document)?;
    let (xdts_text, report) = export_xdts(&sheet, &options)?;
    write_bytes(&out_path, xdts_text.as_bytes())?;
    let loss_path = loss_path_for(&out_path);
    write_report(&loss_path, &report)?;
    print!("{report}", report = report.to_text());
    println!("wrote {}", out_path.display());
    println!("wrote {}", loss_path.display());
    Ok(())
}

fn run_oca(args: &[String]) -> InterchangeResult<()> {
    let (manifest_path, out_root) = match args {
        [manifest, root] => (PathBuf::from(manifest), PathBuf::from(root)),
        _ => {
            return Err(InterchangeError::new(
                "INT-CLI-USAGE",
                "oca needs exactly <manifest.json> <out-root>",
            ));
        }
    };
    let text = read_text(&manifest_path)?;
    let document: serde_json::Value = serde_json::from_str(&text).map_err(|e| {
        InterchangeError::new(
            "INT-CLI-INPUT",
            format!("{} is not JSON: {e}", manifest_path.display()),
        )
    })?;
    let base = manifest_path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let mut read_media = |path: &str| -> InterchangeResult<Vec<u8>> {
        let full = base.join(path);
        std::fs::read(&full).map_err(|e| {
            InterchangeError::new("INT-CLI-INPUT", format!("reading {}: {e}", full.display()))
        })
    };
    let scene = scene_from_manifest(&document, &mut read_media)?;
    let export = export_oca(&scene)?;
    export.write_to(&out_root)?;
    let loss_path = out_root.join(format!("{}.loss.json", export.folder_name));
    write_report(&loss_path, &export.report)?;
    print!("{report}", report = export.report.to_text());
    println!("wrote {}", out_root.join(&export.folder_name).display());
    println!("wrote {}", loss_path.display());
    Ok(())
}

fn loss_path_for(out: &Path) -> PathBuf {
    let mut name = out.as_os_str().to_os_string();
    name.push(".loss.json");
    PathBuf::from(name)
}

fn read_text(path: &Path) -> InterchangeResult<String> {
    std::fs::read_to_string(path).map_err(|e| {
        InterchangeError::new("INT-CLI-INPUT", format!("reading {}: {e}", path.display()))
    })
}

fn write_bytes(path: &Path, bytes: &[u8]) -> InterchangeResult<()> {
    std::fs::write(path, bytes).map_err(|e| {
        InterchangeError::new("INT-CLI-IO", format!("writing {}: {e}", path.display()))
    })
}

fn write_report(path: &Path, report: &LossReport) -> InterchangeResult<()> {
    let mut text = report.to_json();
    text.push('\n');
    write_bytes(path, text.as_bytes())
}
