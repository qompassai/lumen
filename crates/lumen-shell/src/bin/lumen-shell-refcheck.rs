//! lumen-shell-refcheck — the independent reference driver
//! for the U4 proof gate.
//!
//! It deliberately does NOT use `lumen_shell::Playback`: it
//! parses the project's stage document itself, drives a
//! `lumen-engine` session directly (seek-driven, where the
//! shell's verify is step-driven), renders through
//! `lumen-render`, and writes the same digest-line format.
//! The shell's `--verify` output must match this file line
//! for line; the pose hashes are additionally pinned against
//! the design section 7 proof values of record by the
//! callers.
//!
//! Usage: `lumen-shell-refcheck --project <dir> --out <file>`
//! Exit codes: 0 ok, 2 refusal (load/evaluate/render error).

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use lumen_engine::eval::EngineSession;
use lumen_engine::rig::Rig;
use lumen_render::{AtlasImage, Scene, Stage};
use serde_json::Value;

fn fail(message: &str) -> ExitCode {
    eprintln!("refcheck refused: {message}");
    ExitCode::from(2)
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|error| format!("reading {} failed: {error}", path.display()))
}

fn run(project_dir: &Path, out_path: &Path) -> Result<(), String> {
    let stage_doc: Value = serde_json::from_slice(&read(&project_dir.join("stage.json"))?)
        .map_err(|error| format!("stage document is not valid JSON: {error}"))?;
    let object = stage_doc
        .as_object()
        .ok_or("stage document is not a JSON object")?;
    let rig_rel = object
        .get("rig")
        .and_then(Value::as_str)
        .ok_or("stage rig path missing")?;
    let clip_rel = object
        .get("clip")
        .and_then(Value::as_str)
        .ok_or("stage clip path missing")?;
    let canvas = object
        .get("canvas")
        .and_then(Value::as_object)
        .ok_or("stage canvas missing")?;
    let width = canvas
        .get("width")
        .and_then(Value::as_u64)
        .ok_or("stage canvas width missing")? as u32;
    let height = canvas
        .get("height")
        .and_then(Value::as_u64)
        .ok_or("stage canvas height missing")? as u32;
    let background_raw = object
        .get("background")
        .and_then(Value::as_array)
        .ok_or("stage background missing")?;
    let mut background = [0u8; 4];
    for (index, component) in background_raw.iter().enumerate().take(4) {
        background[index] = component
            .as_u64()
            .ok_or("stage background component is not an integer")?
            as u8;
    }
    let ppu = object
        .get("pixels_per_unit")
        .and_then(Value::as_f64)
        .ok_or("stage pixels_per_unit missing")? as f32;
    let origin_raw = object
        .get("origin")
        .and_then(Value::as_array)
        .ok_or("stage origin missing")?;
    let origin = [
        origin_raw[0]
            .as_f64()
            .ok_or("stage origin is not numeric")? as f32,
        origin_raw[1]
            .as_f64()
            .ok_or("stage origin is not numeric")? as f32,
    ];
    let stage =
        Stage::new(width, height, background, ppu, origin).map_err(|error| error.to_string())?;

    let rig = Rig::parse(&read(&project_dir.join(rig_rel))?)
        .map_err(|error| format!("rig rejected: {error}"))?;
    let mut session = EngineSession::new(rig.clone());
    let clip = session
        .load_clip(&read(&project_dir.join(clip_rel))?)
        .map_err(|error| format!("clip rejected: {error}"))?;

    let atlases = object
        .get("atlases")
        .and_then(Value::as_object)
        .ok_or("stage atlases missing")?;
    let mut scene = Scene::new(stage);
    for binding in &rig.sprites {
        let columns = atlases
            .get(&binding.atlas)
            .and_then(|spec| spec.get("columns"))
            .and_then(Value::as_u64)
            .ok_or("stage declares no grid for a binding atlas")? as u32;
        let image = AtlasImage::decode_png(&read(&project_dir.join(&binding.atlas))?)
            .map_err(|error| format!("atlas rejected: {error}"))?;
        scene
            .add_atlas(&binding.atlas, image, columns)
            .map_err(|error| format!("scene rejected: {error}"))?;
    }

    let mut lines = Vec::new();
    for frame in clip.range_start..=clip.range_end {
        session
            .seek(frame)
            .map_err(|error| format!("seek rejected: {error}"))?;
        let pose = session.pose();
        let rendered = scene
            .render(&rig, pose)
            .map_err(|error| format!("render rejected: {error}"))?;
        lines.push(format!("{} {} {}", frame, pose.hash(), rendered.hash()));
    }
    std::fs::write(out_path, lines.join("\n") + "\n")
        .map_err(|error| format!("writing {} failed: {error}", out_path.display()))?;
    println!(
        "refcheck: {} frames {}..={} written to {}",
        lines.len(),
        clip.range_start,
        clip.range_end,
        out_path.display()
    );
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut project: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--project" => {
                index += 1;
                project = args.get(index).map(PathBuf::from);
            }
            "--out" => {
                index += 1;
                out = args.get(index).map(PathBuf::from);
            }
            other => {
                eprintln!("unknown argument {other:?}");
                return ExitCode::from(2);
            }
        }
        index += 1;
    }
    let (Some(project), Some(out)) = (project, out) else {
        eprintln!("usage: lumen-shell-refcheck --project <dir> --out <file>");
        return ExitCode::from(2);
    };
    match run(&project, &out) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => fail(&message),
    }
}
