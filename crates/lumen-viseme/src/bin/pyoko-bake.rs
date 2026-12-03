//! pyoko-bake: the `torogao-pyoko/1` command-line
//! converter. Reads a pyoko IR document (the offline
//! export of pyoko 0.5.0) and writes the converted
//! 60 Hz track document — the same
//! `torogao-viseme-track/1` shape the Rhubarb route's
//! `viseme-bake` emits.
//!
//! Usage:
//!   pyoko-bake <ir-file> <track-file> [--duration <seconds>]
//!
//! `--duration` is the source audio's true duration in
//! seconds; absent one, the IR document's own duration
//! is the converted duration (see the conversion law in
//! `lumen_viseme::pyoko`). The conversion report is
//! printed on stdout — including the parameters the
//! mapping table ledgers as unmapped, by name; failures
//! print their `TP-` code on stderr and exit non-zero.
//! The track file is written via a temporary sibling
//! and a rename, so a failed conversion never leaves a
//! partial track.

use lumen_viseme::error::{VisemeError, VisemeResult};
use lumen_viseme::{PyokoMap, convert, parse_ir, sha256_hex};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn main() -> ExitCode {
    match run() {
        Ok(report) => {
            println!("{report}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("pyoko-bake: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> VisemeResult<String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (ir_path, track_path, duration) = parse_args(&args)?;
    let bytes = std::fs::read(&ir_path).map_err(|err| {
        VisemeError::new(
            "TP-IO",
            format!("cannot read IR file {}: {err}", ir_path.display()),
        )
    })?;
    let ir = parse_ir(&bytes)?;
    let map = PyokoMap::load()?;
    let source_sha256 = sha256_hex(&bytes);
    let track = convert(&ir, &map, &source_sha256, duration)?;
    write_atomic(&track_path, track.to_json().as_bytes())?;
    let report = track.report;
    Ok(format!(
        "converted {} frame(s) from {} keyframe(s): {} channel track(s) -> {}; \
         unmapped parameters (no governed Fac_ home): {}",
        report.frames,
        report.keyframes_in,
        report.tracks_emitted,
        track_path.display(),
        report.parameters_unmapped.join(", ")
    ))
}

fn parse_args(args: &[String]) -> VisemeResult<(PathBuf, PathBuf, Option<f64>)> {
    let usage = "usage: pyoko-bake <ir-file> <track-file> [--duration <seconds>]";
    if args.len() < 2 {
        return Err(VisemeError::new("TP-USAGE", usage));
    }
    let mut duration: Option<f64> = None;
    let mut rest = &args[2..];
    while !rest.is_empty() {
        match rest[0].as_str() {
            "--duration" => {
                let value = rest.get(1).ok_or_else(|| {
                    VisemeError::new("TP-USAGE", "--duration needs a value in seconds")
                })?;
                duration = Some(value.parse().map_err(|_| {
                    VisemeError::new(
                        "TP-USAGE",
                        format!("--duration value {value:?} is not a number"),
                    )
                })?);
                rest = &rest[2..];
            }
            other => {
                return Err(VisemeError::new(
                    "TP-USAGE",
                    format!("unknown argument {other:?}; {usage}"),
                ));
            }
        }
    }
    Ok((PathBuf::from(&args[0]), PathBuf::from(&args[1]), duration))
}

fn write_atomic(path: &Path, bytes: &[u8]) -> VisemeResult<()> {
    let mut temp_name = path.as_os_str().to_owned();
    temp_name.push(".tmp");
    let temp = PathBuf::from(temp_name);
    std::fs::write(&temp, bytes).map_err(|err| {
        VisemeError::new("TP-IO", format!("cannot write {}: {err}", temp.display()))
    })?;
    std::fs::rename(&temp, path).map_err(|err| {
        VisemeError::new(
            "TP-IO",
            format!(
                "cannot rename {} to {}: {err}",
                temp.display(),
                path.display()
            ),
        )
    })?;
    Ok(())
}
