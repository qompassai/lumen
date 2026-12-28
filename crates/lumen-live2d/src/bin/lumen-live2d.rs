//! lumen-live2d — the command surface for lumen's Live2D
//! runtime and editing: census a model set, render a posed
//! frame, sweep a parameter over its bound geometry, emit a
//! model set from an estate flat-rig spec, and extract a
//! spec back out of a model set.
//!
//! Exit codes: 0 success, 1 a named refusal from the crate,
//! 2 usage. Output is plain `key value` lines on stdout.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use lumen_live2d::eval::{
    ParamState, PhysicsState, apply_expression, apply_motion, evaluate, step_physics,
};
use lumen_live2d::spec::{Spec, spec_from_model};
use lumen_live2d::write::write_model_set;
use lumen_live2d::{Live2dError, ModelSet, load_model_set};
use lumen_render::AtlasImage;
use sha2::{Digest, Sha256};

const USAGE: &str = "\
usage:
  lumen-live2d census <model-dir>
  lumen-live2d render <model-dir> --out <frame.png>
      [--param <Id>=<value>]... [--motion <file-or-group> --time <seconds>]
      [--expression <name>] [--physics-steps <n>] [--width <pixels>]
      [--background <rrggbbaa>]
  lumen-live2d sweep <model-dir> <parameter> <from> <to> <steps>
  lumen-live2d write <spec.json> <out-dir>
  lumen-live2d spec <model-dir> [--out <spec.json>]
  lumen-live2d drive [--port <port>] [--host <host>] [--allow <plugin-name>]...
      (param-inject/1 WebSocket endpoint; --allow is the host
      consent act: each named plugin is minted a token it
      claims once via AuthenticationTokenRequest)
";

enum RunError {
    Crate(Live2dError),
    Usage(String),
}

impl From<Live2dError> for RunError {
    fn from(error: Live2dError) -> RunError {
        RunError::Crate(error)
    }
}

fn usage(message: impl Into<String>) -> RunError {
    RunError::Usage(message.into())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::from(0),
        Err(RunError::Crate(error)) => {
            eprintln!("error: {error}");
            ExitCode::from(1)
        }
        Err(RunError::Usage(message)) => {
            eprintln!("usage error: {message}\n{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn run(args: &[String]) -> Result<(), RunError> {
    let (command, rest) = args
        .split_first()
        .ok_or_else(|| usage("no command given"))?;
    match command.as_str() {
        "census" => {
            let dir = single_dir(rest)?;
            census(&load_model_set(dir)?);
            Ok(())
        }
        "render" => render_command(rest),
        "sweep" => sweep_command(rest),
        "write" => write_command(rest),
        "spec" => spec_command(rest),
        "drive" => drive_command(rest),
        other => Err(usage(format!("unknown command '{other}'"))),
    }
}

fn single_dir(rest: &[String]) -> Result<&Path, RunError> {
    if rest.len() != 1 {
        return Err(usage("expected exactly one model directory"));
    }
    Ok(Path::new(&rest[0]))
}

fn census(set: &ModelSet) {
    let moc = &set.moc;
    let warp = moc
        .deformers
        .iter()
        .filter(|deformer| matches!(deformer.kind, lumen_live2d::moc3::DeformerKind::Warp))
        .count();
    println!("model {}", set.moc_file);
    println!(
        "canvas ppu={} origin={},{} size={}x{}",
        moc.canvas.pixels_per_unit,
        moc.canvas.origin[0],
        moc.canvas.origin[1],
        moc.canvas.width,
        moc.canvas.height
    );
    println!(
        "parts {} parameters {} drawables {} deformers {} (warp {} rotation {})",
        moc.parts.len(),
        moc.parameters.len(),
        moc.drawables.len(),
        moc.deformers.len(),
        warp,
        moc.deformers.len() - warp
    );
    println!(
        "bindings {} keys_recovered {}",
        moc.bindings.len(),
        moc.keys_recovered
    );
    println!("draw_order_groups {}", moc.draw_order_groups.len());
    println!(
        "textures {} physics {} motions {} expressions {} groups {}",
        set.textures.len(),
        set.physics.is_some(),
        set.motions.len(),
        set.expressions.len(),
        set.groups.len()
    );
}

/// Loads a model set's textures as renderer atlases.
fn load_textures(set: &ModelSet) -> Result<Vec<AtlasImage>, RunError> {
    let mut textures = Vec::with_capacity(set.textures.len());
    for relative in &set.textures {
        let path = set.dir.join(relative);
        let bytes = std::fs::read(&path).map_err(|error| {
            Live2dError::new(
                "LMN-L2D-003",
                format!("cannot read {}: {error}", path.display()),
            )
        })?;
        let image = AtlasImage::decode_png(&bytes).map_err(|error| {
            Live2dError::new(
                "LMN-L2D-002",
                format!("texture {} refused: {error}", path.display()),
            )
        })?;
        textures.push(image);
    }
    Ok(textures)
}

fn parse_f32(text: &str, what: &str) -> Result<f32, RunError> {
    text.parse::<f32>()
        .map_err(|_| usage(format!("{what} '{text}' is not a number")))
}

fn render_command(rest: &[String]) -> Result<(), RunError> {
    let (dir, flags) = rest
        .split_first()
        .ok_or_else(|| usage("render needs a model directory"))?;
    let set = load_model_set(Path::new(dir))?;
    let mut out: Option<PathBuf> = None;
    let mut params: Vec<(String, f32)> = Vec::new();
    let mut motion_name: Option<String> = None;
    let mut time = 0.0_f32;
    let mut expression_name: Option<String> = None;
    let mut physics_steps = 0_usize;
    let mut width: Option<u32> = None;
    let mut background = [0_u8; 4];
    let mut flags = flags.iter();
    while let Some(flag) = flags.next() {
        let value = |flags: &mut std::slice::Iter<'_, String>| {
            flags
                .next()
                .cloned()
                .ok_or_else(|| usage(format!("{flag} needs a value")))
        };
        match flag.as_str() {
            "--out" => out = Some(PathBuf::from(value(&mut flags)?)),
            "--param" => {
                let text = value(&mut flags)?;
                let (id, number) = text
                    .split_once('=')
                    .ok_or_else(|| usage(format!("--param '{text}' is not Id=value")))?;
                params.push((id.to_string(), parse_f32(number, "--param value")?));
            }
            "--motion" => motion_name = Some(value(&mut flags)?),
            "--time" => time = parse_f32(&value(&mut flags)?, "--time")?,
            "--expression" => expression_name = Some(value(&mut flags)?),
            "--physics-steps" => {
                physics_steps = value(&mut flags)?
                    .parse::<usize>()
                    .map_err(|_| usage("--physics-steps is not a count"))?;
            }
            "--width" => {
                width = Some(
                    value(&mut flags)?
                        .parse::<u32>()
                        .map_err(|_| usage("--width is not a pixel count"))?,
                );
            }
            "--background" => {
                let text = value(&mut flags)?;
                if text.len() != 8 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                    return Err(usage("--background is not rrggbbaa hex"));
                }
                for (index, channel) in background.iter_mut().enumerate() {
                    *channel = u8::from_str_radix(&text[2 * index..2 * index + 2], 16)
                        .expect("hex checked above");
                }
            }
            other => return Err(usage(format!("unknown render flag '{other}'"))),
        }
    }
    let out = out.ok_or_else(|| usage("render needs --out"))?;
    let mut state = ParamState::defaults(&set.moc);
    for (id, value) in &params {
        state.set(&set.moc, id, *value)?;
    }
    if let Some(name) = &motion_name {
        let motion = set
            .motions
            .iter()
            .find(|motion| motion.file == *name || motion.group == *name)
            .ok_or_else(|| {
                Live2dError::new(
                    "LMN-L2D-001",
                    format!("no motion named '{name}' in the model set"),
                )
            })?;
        apply_motion(&set.moc, &mut state, &motion.document, time)?;
    }
    if let Some(name) = &expression_name {
        let expression = set
            .expressions
            .iter()
            .find(|expression| expression.name == *name)
            .ok_or_else(|| {
                Live2dError::new(
                    "LMN-L2D-001",
                    format!("no expression named '{name}' in the model set"),
                )
            })?;
        apply_expression(&set.moc, &mut state, &expression.document)?;
    }
    if physics_steps > 0 {
        let (_, document) = set.physics.as_ref().ok_or_else(|| {
            Live2dError::new(
                "LMN-L2D-001",
                "--physics-steps given but the model set carries no physics3 document",
            )
        })?;
        let mut physics = PhysicsState::new();
        for _ in 0..physics_steps {
            step_physics(&set.moc, &mut state, document, 1.0 / 60.0, &mut physics)?;
        }
    }
    let out_width = width.unwrap_or_else(|| (set.moc.canvas.width.round() as u32).clamp(1, 2048));
    let out_height = ((f64::from(out_width) * f64::from(set.moc.canvas.height)
        / f64::from(set.moc.canvas.width))
    .round() as u32)
        .max(1);
    let textures = load_textures(&set)?;
    let posed = evaluate(&set.moc, &state);
    let outcome = lumen_live2d::render::render(
        &set.moc, &posed, &textures, out_width, out_height, background,
    )?;
    outcome.frame.save_png(&out).map_err(|error| {
        Live2dError::new(
            "LMN-L2D-003",
            format!("cannot write {}: {error}", out.display()),
        )
    })?;
    println!("size {}x{}", out_width, out_height);
    println!("hash {}", outcome.frame.hash());
    println!("non_background {}", outcome.non_background_pixels);
    Ok(())
}

fn sweep_command(rest: &[String]) -> Result<(), RunError> {
    if rest.len() != 5 {
        return Err(usage(
            "sweep needs <model-dir> <parameter> <from> <to> <steps>",
        ));
    }
    let set = load_model_set(Path::new(&rest[0]))?;
    let parameter = &rest[1];
    let from = parse_f32(&rest[2], "from")?;
    let to = parse_f32(&rest[3], "to")?;
    let steps: usize = rest[4].parse().map_err(|_| usage("steps is not a count"))?;
    if steps == 0 {
        return Err(usage("steps must be at least 1"));
    }
    let mut first_positions: Vec<Vec<f32>> = Vec::new();
    let mut overall = 0.0_f32;
    for step in 0..=steps {
        let value = from + (to - from) * (step as f32 / steps as f32);
        let mut state = ParamState::defaults(&set.moc);
        state.set(&set.moc, parameter, value)?;
        let posed = evaluate(&set.moc, &state);
        let mut hasher = Sha256::new();
        for drawable in &posed {
            for component in &drawable.positions {
                hasher.update(component.to_le_bytes());
            }
            hasher.update(drawable.opacity.to_le_bytes());
            hasher.update(drawable.draw_order.to_le_bytes());
        }
        let hash = format!("{:x}", hasher.finalize());
        if step == 0 {
            first_positions = posed
                .iter()
                .map(|drawable| drawable.positions.clone())
                .collect();
        }
        let mut max_displacement = 0.0_f32;
        for (index, drawable) in posed.iter().enumerate() {
            for (vertex, pair) in drawable.positions.as_chunks::<2>().0.iter().enumerate() {
                let first = &first_positions[index][2 * vertex..2 * vertex + 2];
                let dx = pair[0] - first[0];
                let dy = pair[1] - first[1];
                max_displacement = max_displacement.max((dx * dx + dy * dy).sqrt());
            }
        }
        overall = overall.max(max_displacement);
        println!(
            "step {step} value {value} hash {} max_displacement {max_displacement}",
            &hash[..16]
        );
    }
    println!("max_displacement_overall {overall}");
    Ok(())
}

fn write_command(rest: &[String]) -> Result<(), RunError> {
    if rest.len() != 2 {
        return Err(usage("write needs <spec.json> <out-dir>"));
    }
    let bytes = std::fs::read(&rest[0]).map_err(|error| {
        Live2dError::new("LMN-L2D-003", format!("cannot read {}: {error}", rest[0]))
    })?;
    let document: serde_json::Value = serde_json::from_slice(&bytes).map_err(|error| {
        Live2dError::new(
            "LMN-L2D-001",
            format!("{} is not valid JSON: {error}", rest[0]),
        )
    })?;
    let spec = Spec::parse(&document)?;
    let report = write_model_set(&spec, Path::new(&rest[1]))?;
    for (name, bytes) in &report.files {
        println!("wrote {name} {bytes}");
    }
    println!("total {}", report.bytes_written);
    Ok(())
}

fn spec_command(rest: &[String]) -> Result<(), RunError> {
    let (dir, flags) = rest
        .split_first()
        .ok_or_else(|| usage("spec needs a model directory"))?;
    let set = load_model_set(Path::new(dir))?;
    let mut out: Option<PathBuf> = None;
    let mut flags = flags.iter();
    while let Some(flag) = flags.next() {
        match flag.as_str() {
            "--out" => {
                out = Some(PathBuf::from(
                    flags.next().ok_or_else(|| usage("--out needs a value"))?,
                ));
            }
            other => return Err(usage(format!("unknown spec flag '{other}'"))),
        }
    }
    let spec = spec_from_model(&set)?;
    let text = serde_json::to_string_pretty(&spec.to_document()).expect("spec document serializes");
    match out {
        Some(path) => {
            std::fs::write(&path, text).map_err(|error| {
                Live2dError::new(
                    "LMN-L2D-003",
                    format!("cannot write {}: {error}", path.display()),
                )
            })?;
            println!("wrote {}", path.display());
        }
        None => println!("{text}"),
    }
    Ok(())
}

fn drive_command(rest: &[String]) -> Result<(), RunError> {
    let mut port = lumen_live2d::drive::DEFAULT_PORT;
    let mut host = "127.0.0.1".to_string();
    let mut allow: Vec<String> = Vec::new();
    let mut flags = rest.iter();
    while let Some(flag) = flags.next() {
        let value = |flags: &mut std::slice::Iter<'_, String>| {
            flags
                .next()
                .cloned()
                .ok_or_else(|| usage(format!("{flag} needs a value")))
        };
        match flag.as_str() {
            "--port" => {
                port = value(&mut flags)?
                    .parse::<u16>()
                    .map_err(|_| usage("--port is not a port number"))?;
            }
            "--host" => host = value(&mut flags)?,
            "--allow" => allow.push(value(&mut flags)?),
            other => return Err(usage(format!("unknown drive flag '{other}'"))),
        }
    }
    let mut drive = lumen_live2d::drive::Drive::new();
    for plugin in &allow {
        drive.allow_plugin(
            plugin,
            &["create_parameters", "inject_parameters", "subscribe_events"],
        )?;
        println!("allowed {plugin}");
    }
    println!("listening ws://{host}:{port}");
    lumen_live2d::drive::serve(
        &host,
        port,
        std::sync::Arc::new(std::sync::Mutex::new(drive)),
    )?;
    Ok(())
}
