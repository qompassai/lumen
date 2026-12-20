//! Command-line surface over `sprite-motion-core`.
//!
//! Argument parsing is hand-rolled: the workspace is dependency-free
//! by design, and this surface is small enough that a parser library
//! would cost more than it saves. The testable entry point is
//! [`run`]; `main` only wires stdio and the exit code.
//!
//! Clip files are JSON: one clip object or an array of them, in the
//! frozen clip shape (see `sprite-motion-core::freeze`). On input,
//! `start`/`end`/`blend` may be omitted and default to the full range
//! with no blend; everything the CLI writes is the strict frozen
//! form.

#![forbid(unsafe_code)]

pub mod import_partrig;
pub mod meister_client;

use std::io::Write;
use std::path::PathBuf;

use sprite_motion_core::export::{self, ExportType, Layout, Settings};
use sprite_motion_core::freeze::{clip_from_value, freeze_clips, freeze_hash, thaw_clip};
use sprite_motion_core::frozen;
use sprite_motion_core::geom::Point;
use sprite_motion_core::guide::{guided, parse_guide};
use sprite_motion_core::image::{Image, decode_png};
use sprite_motion_core::json::{self, Value};
use sprite_motion_core::pose::Clip;
use sprite_motion_core::rig::{LayerImage, RigData};
use sprite_motion_core::sha256;
use sprite_motion_core::tracking::{Landmark, track_frames};
use sprite_motion_core::{animal, pose};

const USAGE: &str = "\
sprite-motion — sprite rig, motion freeze, and sheet export

USAGE:
  sprite-motion version
  sprite-motion presets [--animals]
  sprite-motion rig <art.png> [--layer <part>:<path.png>]...
  sprite-motion rig-animal [--joints <joints.json>]
  sprite-motion freeze <clips.json> [-o <out.json>]
  sprite-motion thaw <frozen.json>
  sprite-motion freeze-spec <clips.json> [-o <out.json>]
  sprite-motion thaw-spec <frozen-spec.json>
  sprite-motion import-partrig <joined-values.json> <out-dir>
  sprite-motion register <frozen-spec.json> --character <id> --rig-hash <hex> --label sfw|nsfw [--art-hash <hex>]... [--provenance <text>] [--meister-bin <path> --project <id> [--store-root <path>] [--record-id <id>]]
  sprite-motion sample (<clips.json> | --preset <name>) --frame <i> --progress <f> [--no-loop]
  sprite-motion dump-preset <name> [-o <out.json>]
  sprite-motion guide-eval <guide.json> --channel <id> --t <seconds>
  sprite-motion guide-check <guide.json>
  sprite-motion guide-apply <art.png> <clips.json> <guide.json> [-o <out.json>]
  sprite-motion reanchor <frozen-spec.json> <art.png> [-o <out.json>]
  sprite-motion track <art.png> <landmarks.json> [track options]
  sprite-motion export <art.png> <clips.json> <out-dir> [options]

TRACK OPTIONS:
  --fps <n>          frame rate, default 30
  --name <name>      clip name, default \"tracked\"
  --aspect <f>       frame width/height, default from the art
  --smooth <f>       solver smoothing, default 0.55
  --threshold <f>    landmark score threshold, default 0.5
  -o <out.json>      write the tracked clip here instead of stdout

EXPORT OPTIONS:
  --preset <name>      add a built-in preset clip (repeatable)
  --size <W>x<H>       frame size, default 128x128 (8..=2048)
  --padding <n>        cell padding px, default 0 (0..=128)
  --columns <n>        grid columns, default 8
  --layout rows|grid   default rows
  --type all|sheet|frames   default all
  --project <name>     ZIP name, default \"project\"
  --character <name>   atlas meta.character, default \"character\"
  --expect-hash <hex>  sha256 of the frozen clip set; refuse on mismatch
";

const MAX_PIXELS: usize = 64_000_000;

/// Run the CLI. Returns the process exit code: 0 ok, 1 runtime error,
/// 2 usage error.
pub fn run(args: &[String], stdout: &mut dyn Write, stderr: &mut dyn Write) -> i32 {
    let Some((cmd, rest)) = args.split_first() else {
        let _ = write!(stderr, "{USAGE}");
        return 2;
    };
    let result = match cmd.as_str() {
        "version" => {
            let _ = writeln!(stdout, "sprite-motion {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "help" | "--help" | "-h" => {
            let _ = write!(stdout, "{USAGE}");
            Ok(())
        }
        "presets" => cmd_presets(rest, stdout),
        "rig" => cmd_rig(rest, stdout),
        "rig-animal" => cmd_rig_animal(rest, stdout),
        "freeze" => cmd_freeze(rest, stdout),
        "thaw" => cmd_thaw(rest, stdout),
        "freeze-spec" => cmd_freeze_spec(rest, stdout),
        "import-partrig" => cmd_import_partrig(rest, stdout),
        "thaw-spec" => cmd_thaw_spec(rest, stdout),
        "register" => cmd_register(rest, stdout),
        "sample" => cmd_sample(rest, stdout),
        "dump-preset" => cmd_dump_preset(rest, stdout),
        "guide-eval" => cmd_guide_eval(rest, stdout),
        "guide-check" => cmd_guide_check(rest, stdout),
        "guide-apply" => cmd_guide_apply(rest, stdout),
        "reanchor" => cmd_reanchor(rest, stdout),
        "track" => cmd_track(rest, stdout),
        "export" => cmd_export(rest, stdout),
        other => Err(format!("unknown command `{other}`\n\n{USAGE}")),
    };
    match result {
        Ok(()) => 0,
        Err(message) => {
            let _ = writeln!(stderr, "error: {message}");
            1
        }
    }
}

fn read_json_file(path: &str) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("read {path}: {e}"))?;
    json::parse(&text).map_err(|e| format!("parse {path}: {e}"))
}

fn read_png(path: &str) -> Result<Image, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read {path}: {e}"))?;
    decode_png(&bytes, MAX_PIXELS).map_err(|e| format!("decode {path}: {e}"))
}

/// Parse a clip document: one clip object or an array of them.
/// Missing `start`/`end`/`blend` default to the full range, no blend.
pub fn loose_clips(value: &Value) -> Result<Vec<Clip>, String> {
    let items: Vec<&Value> = match value {
        Value::Arr(items) => items.iter().collect(),
        Value::Obj(_) => vec![value],
        _ => return Err("clip document must be a clip object or an array of clips".to_string()),
    };
    let mut clips = Vec::with_capacity(items.len());
    for item in items {
        let mut pairs: Vec<(String, Value)> = match item {
            Value::Obj(pairs) => pairs.clone(),
            _ => return Err("each clip must be an object".to_string()),
        };
        let frames_len = pairs
            .iter()
            .find(|(k, _)| k == "frames")
            .and_then(|(_, v)| v.as_arr())
            .map_or(0, |frames| frames.len());
        let mut ensure = |key: &str, default: f64| {
            if !pairs.iter().any(|(k, _)| k == key) {
                pairs.push((key.to_string(), Value::Num(default)));
            }
        };
        ensure("start", 0.0);
        ensure("end", frames_len.saturating_sub(1) as f64);
        ensure("blend", 0.0);
        let clip = clip_from_value(&Value::Obj(pairs)).map_err(|e| e.to_string())?;
        clips.push(clip);
    }
    Ok(clips)
}

fn load_clips_file(path: &str) -> Result<Vec<Clip>, String> {
    loose_clips(&read_json_file(path)?)
}

/// The sha256 of the frozen clip set — the digest `--expect-hash`
/// pins and receipts report.
pub fn clip_set_hash(clips: &[Clip]) -> String {
    sha256::hex(&sha256::sha256(freeze_clips(clips).as_bytes()))
}

fn preset_by_name(name: &str) -> Option<Clip> {
    pose::examples()
        .into_iter()
        .chain(animal::animal_examples())
        .find(|clip| clip.name == name)
}

fn preset_summary(clip: &Clip) -> Value {
    Value::Obj(vec![
        ("name".to_string(), Value::Str(clip.name.clone())),
        ("fps".to_string(), Value::Num(clip.fps)),
        ("frames".to_string(), Value::Num(clip.frames.len() as f64)),
        (
            "channels".to_string(),
            Value::Num(clip.frames.first().map_or(0, Vec::len) as f64),
        ),
        ("sha256".to_string(), Value::Str(freeze_hash(clip))),
    ])
}

fn cmd_presets(args: &[String], stdout: &mut dyn Write) -> Result<(), String> {
    let mut clips = pose::examples();
    if args.iter().any(|a| a == "--animals") {
        clips.extend(animal::animal_examples());
    }
    let list: Vec<Value> = clips.iter().map(preset_summary).collect();
    let _ = writeln!(stdout, "{}", json::write_pretty(&Value::Arr(list)));
    Ok(())
}

fn build_rig(art_path: &str, layer_args: &[String]) -> Result<(Image, RigData), String> {
    let art = read_png(art_path)?;
    let mut layers = vec![LayerImage {
        part: 0,
        image: art.clone(),
    }];
    for spec in layer_args {
        let (part, path) = spec
            .split_once(':')
            .ok_or_else(|| format!("--layer expects <part>:<path>, got `{spec}`"))?;
        let part: usize = part
            .parse()
            .map_err(|_| format!("bad layer part `{part}`"))?;
        layers.push(LayerImage {
            part,
            image: read_png(path)?,
        });
    }
    let rig = RigData::from_art(&art, &layers, Vec::new(), None, &[])
        .map_err(|e| format!("rig from {art_path}: {e}"))?;
    Ok((art, rig))
}

fn rig_summary(rig: &RigData) -> Value {
    let joints: Vec<Value> = rig
        .joints
        .iter()
        .map(|p| Value::Arr(vec![Value::Num(p.x), Value::Num(p.y)]))
        .collect();
    Value::Obj(vec![
        ("width".to_string(), Value::Num(rig.width as f64)),
        ("height_px".to_string(), Value::Num(rig.height_px as f64)),
        ("height".to_string(), Value::Num(rig.height)),
        ("foot_line".to_string(), Value::Num(rig.foot_line)),
        ("upright".to_string(), Value::Num(rig.upright)),
        ("ankle_shift".to_string(), Value::Num(rig.ankle_shift)),
        ("animal".to_string(), Value::Bool(rig.animal)),
        ("joints".to_string(), Value::Arr(joints)),
        (
            "offsets".to_string(),
            Value::Arr(rig.offsets.iter().map(|&v| Value::Num(v)).collect()),
        ),
        ("meshes".to_string(), Value::Num(rig.meshes.len() as f64)),
        (
            "mesh_triangles".to_string(),
            Value::Num(rig.meshes.iter().map(|m| m.tris.len()).sum::<usize>() as f64),
        ),
    ])
}

fn layer_args_of(args: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--layer" && i + 1 < args.len() {
            out.push(args[i + 1].clone());
            i += 2;
        } else {
            i += 1;
        }
    }
    out
}

fn cmd_rig(args: &[String], stdout: &mut dyn Write) -> Result<(), String> {
    let art = args
        .first()
        .ok_or_else(|| "rig expects <art.png>".to_string())?;
    let (_, rig) = build_rig(art, &layer_args_of(&args[1..]))?;
    let _ = writeln!(stdout, "{}", json::write_pretty(&rig_summary(&rig)));
    Ok(())
}

/// Parse a joints document: an array of `[x, y]` pairs.
fn parse_joints(value: &Value) -> Result<Vec<Point>, String> {
    let items = value
        .as_arr()
        .ok_or("joints document must be an array of [x, y] pairs")?;
    let mut joints = Vec::with_capacity(items.len());
    for item in items {
        let pair = item
            .as_arr()
            .filter(|pair| pair.len() == 2)
            .ok_or("each joint must be an [x, y] pair")?;
        let x = pair[0].as_f64().ok_or("joint x must be a number")?;
        let y = pair[1].as_f64().ok_or("joint y must be a number")?;
        joints.push(Point::new(x, y));
    }
    Ok(joints)
}

fn points_value(points: &[Point]) -> Value {
    Value::Arr(
        points
            .iter()
            .map(|p| Value::Arr(vec![Value::Num(p.x), Value::Num(p.y)]))
            .collect(),
    )
}

/// The summary both animal surfaces report: the 23-joint topology
/// (names + parents), the bind body joints, the floor bookkeeping,
/// and the rest-pose FK solve (19 body points + 4 tail links).
#[allow(clippy::cast_precision_loss)] // JSON numbers are f64; parent indices are < 23
fn animal_rig_summary(rig: &RigData) -> Value {
    let solved = animal::animal_points(&rig.joints, &vec![0.0; 25]);
    Value::Obj(vec![
        ("kind".to_string(), Value::Str("animal23".to_string())),
        ("span".to_string(), Value::Num(animal::SPAN)),
        ("height".to_string(), Value::Num(rig.height)),
        ("foot_line".to_string(), Value::Num(rig.foot_line)),
        ("upright".to_string(), Value::Num(rig.upright)),
        ("body_joints".to_string(), points_value(&rig.joints)),
        ("solved_rest".to_string(), points_value(&solved)),
        (
            "joint_names".to_string(),
            Value::Arr(
                animal::ANIMAL_JOINTS
                    .iter()
                    .map(|name| Value::Str((*name).to_string()))
                    .collect(),
            ),
        ),
        (
            "parents".to_string(),
            Value::Arr(
                animal::ANIMAL_PARENTS
                    .iter()
                    .map(|&p| Value::Num(p as f64))
                    .collect(),
            ),
        ),
    ])
}

/// Build the quadruped rig: the rest stance by default, or the 19
/// body joints from `--joints <file>` (an array of `[x, y]` pairs).
/// Construction refusals (wrong joint count, non-finite coordinate)
/// surface by name with a non-zero exit.
fn cmd_rig_animal(args: &[String], stdout: &mut dyn Write) -> Result<(), String> {
    let mut joints = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--joints" && i + 1 < args.len() {
            joints = parse_joints(&read_json_file(&args[i + 1])?)?;
            i += 2;
        } else {
            return Err(format!("unknown rig-animal argument `{}`", args[i]));
        }
    }
    let rig = RigData::animal(joints).map_err(|e| e.to_string())?;
    let _ = writeln!(stdout, "{}", json::write_pretty(&animal_rig_summary(&rig)));
    Ok(())
}

fn cmd_freeze(args: &[String], stdout: &mut dyn Write) -> Result<(), String> {
    let input = args
        .first()
        .ok_or_else(|| "freeze expects <clips.json>".to_string())?;
    let clips = load_clips_file(input)?;
    let frozen = freeze_clips(&clips);
    let mut out_path: Option<&str> = None;
    let mut i = 1;
    while i < args.len() {
        if args[i] == "-o" && i + 1 < args.len() {
            out_path = Some(&args[i + 1]);
            i += 2;
        } else {
            i += 1;
        }
    }
    match out_path {
        Some(path) => {
            std::fs::write(path, &frozen).map_err(|e| format!("write {path}: {e}"))?;
        }
        None => {
            let _ = writeln!(stdout, "{frozen}");
        }
    }
    let _ = writeln!(
        stdout,
        "{}",
        json::write_pretty(&Value::Obj(vec![
            ("clips".to_string(), Value::Num(clips.len() as f64)),
            ("sha256".to_string(), Value::Str(clip_set_hash(&clips))),
        ]))
    );
    Ok(())
}

fn cmd_thaw(args: &[String], stdout: &mut dyn Write) -> Result<(), String> {
    let input = args
        .first()
        .ok_or_else(|| "thaw expects <frozen.json>".to_string())?;
    let text = std::fs::read_to_string(input).map_err(|e| format!("read {input}: {e}"))?;
    let value = json::parse(&text).map_err(|e| format!("parse {input}: {e}"))?;
    let clips = match &value {
        Value::Arr(_) => loose_clips(&value)?,
        _ => vec![thaw_clip(&text).map_err(|e| e.to_string())?],
    };
    let summaries: Vec<Value> = clips.iter().map(preset_summary).collect();
    let _ = writeln!(
        stdout,
        "{}",
        json::write_pretty(&Value::Obj(vec![
            ("clips".to_string(), Value::Arr(summaries)),
            ("sha256".to_string(), Value::Str(clip_set_hash(&clips))),
        ]))
    );
    Ok(())
}

/// The L1 by-hand freeze: quantise candidate clips into
/// `sprite-motion/1` frozen documents (see
/// `sprite-motion-core::frozen`). Refusals from the freeze surface
/// here by name, with a non-zero exit.
fn cmd_import_partrig(args: &[String], stdout: &mut dyn Write) -> Result<(), String> {
    let input = args
        .first()
        .ok_or_else(|| "import-partrig expects <joined-values.json> <out-dir>".to_string())?;
    let out_dir = args
        .get(1)
        .ok_or_else(|| "import-partrig expects <joined-values.json> <out-dir>".to_string())?;
    let text = std::fs::read_to_string(input).map_err(|e| format!("read {input}: {e}"))?;
    let outcome = import_partrig::run_import(&text)?;
    std::fs::create_dir_all(out_dir).map_err(|e| format!("create {out_dir}: {e}"))?;
    for (name, bytes) in &outcome.files {
        let path = format!("{out_dir}/{name}");
        std::fs::write(&path, bytes).map_err(|e| format!("write {path}: {e}"))?;
    }
    let report_text = json::write_pretty(&outcome.report);
    let report_path = format!("{out_dir}/import-report.json");
    std::fs::write(&report_path, &report_text).map_err(|e| format!("write {report_path}: {e}"))?;
    let _ = writeln!(stdout, "{report_text}");
    Ok(())
}

fn cmd_freeze_spec(args: &[String], stdout: &mut dyn Write) -> Result<(), String> {
    let input = args
        .first()
        .ok_or_else(|| "freeze-spec expects <clips.json>".to_string())?;
    let clips = load_clips_file(input)?;
    let mut documents = Vec::with_capacity(clips.len());
    let mut summaries = Vec::with_capacity(clips.len());
    for clip in &clips {
        let spec = frozen::freeze_clip(clip).map_err(|e| e.to_string())?;
        summaries.push(Value::Obj(vec![
            ("name".to_string(), Value::Str(spec.name.clone())),
            ("sha256".to_string(), Value::Str(frozen::frozen_hash(&spec))),
        ]));
        documents.push(frozen::frozen_document_value(&spec));
    }
    let text = json::write_compact(&Value::Arr(documents));
    let mut out_path: Option<&str> = None;
    let mut i = 1;
    while i < args.len() {
        if args[i] == "-o" && i + 1 < args.len() {
            out_path = Some(&args[i + 1]);
            i += 2;
        } else {
            i += 1;
        }
    }
    match out_path {
        Some(path) => {
            std::fs::write(path, &text).map_err(|e| format!("write {path}: {e}"))?;
        }
        None => {
            let _ = writeln!(stdout, "{text}");
        }
    }
    let _ = writeln!(
        stdout,
        "{}",
        json::write_pretty(&Value::Obj(vec![
            ("clips".to_string(), Value::Num(clips.len() as f64)),
            ("frozen".to_string(), Value::Arr(summaries)),
        ]))
    );
    Ok(())
}

/// Read `sprite-motion/1` frozen documents back: every document is
/// re-validated under the frozen rules (hash included) before its
/// candidate-form summary is printed.
fn cmd_thaw_spec(args: &[String], stdout: &mut dyn Write) -> Result<(), String> {
    let input = args
        .first()
        .ok_or_else(|| "thaw-spec expects <frozen-spec.json>".to_string())?;
    let text = std::fs::read_to_string(input).map_err(|e| format!("read {input}: {e}"))?;
    let value = json::parse(&text).map_err(|e| format!("parse {input}: {e}"))?;
    let documents: Vec<&Value> = match &value {
        Value::Arr(items) => items.iter().collect(),
        _ => vec![&value],
    };
    let mut clips = Vec::with_capacity(documents.len());
    for document in documents {
        let spec = frozen::frozen_from_value(document).map_err(|e| e.to_string())?;
        clips.push(frozen::thaw_to_candidate(&spec));
    }
    let summaries: Vec<Value> = clips.iter().map(preset_summary).collect();
    let _ = writeln!(
        stdout,
        "{}",
        json::write_pretty(&Value::Obj(vec![
            ("clips".to_string(), Value::Arr(summaries)),
            ("sha256".to_string(), Value::Str(clip_set_hash(&clips))),
        ]))
    );
    Ok(())
}

/// Emit the meister-spine `sprite-motion` manifest entry for one
/// frozen clip (DESIGN §7): hashes are computed from the frozen spec
/// itself, never trusted from the caller. With `--meister-bin` the
/// verb goes further: it registers the entry into that meister's
/// registry store and verifies it by reading it back from the
/// spine (see `meister_client`).
fn cmd_register(args: &[String], stdout: &mut dyn Write) -> Result<(), String> {
    use sprite_motion_core::registration::{ContentLabel, Registration};
    let input = args
        .first()
        .ok_or_else(|| "register expects <frozen-spec.json>".to_string())?;
    let text = std::fs::read_to_string(input).map_err(|e| format!("read {input}: {e}"))?;
    // Accept either a single frozen document or the array form
    // `freeze-spec` writes; an array registers its first clip.
    let value = json::parse(&text).map_err(|e| e.to_string())?;
    let document = match &value {
        Value::Arr(items) => items
            .first()
            .ok_or_else(|| "register: frozen document array is empty".to_string())?,
        single => single,
    };
    let clip = frozen::frozen_from_value(document).map_err(|e| e.to_string())?;
    let clip_hash = frozen::frozen_hash(&clip);
    let mut character: Option<String> = None;
    let mut rig_hash: Option<String> = None;
    let mut label: Option<ContentLabel> = None;
    let mut art_hashes: Vec<String> = Vec::new();
    let mut provenance = String::new();
    let mut meister_bin: Option<String> = None;
    let mut project: Option<String> = None;
    let mut store_root: Option<String> = None;
    let mut record_id: Option<String> = None;
    let mut i = 1;
    while i < args.len() {
        let value = args
            .get(i + 1)
            .ok_or_else(|| format!("register: {} expects a value", args[i]))?;
        match args[i].as_str() {
            "--character" => character = Some(value.clone()),
            "--rig-hash" => rig_hash = Some(value.clone()),
            "--label" => {
                label = Some(ContentLabel::from_tag(value).map_err(|e| e.to_string())?);
            }
            "--art-hash" => art_hashes.push(value.clone()),
            "--provenance" => provenance = value.clone(),
            "--meister-bin" => meister_bin = Some(value.clone()),
            "--project" => project = Some(value.clone()),
            "--store-root" => store_root = Some(value.clone()),
            "--record-id" => record_id = Some(value.clone()),
            other => return Err(format!("register: unknown option {other}")),
        }
        i += 2;
    }
    let registration = Registration::new(
        character.ok_or("register: --character is required")?,
        rig_hash.ok_or("register: --rig-hash is required")?,
        art_hashes,
        vec![clip_hash],
        label.ok_or("register: --label is required")?,
        provenance,
    )
    .map_err(|e| e.to_string())?;
    let _ = writeln!(stdout, "{}", registration.to_json());
    if let Some(bin) = meister_bin {
        // The registry-store half of the verb (DESIGN §7): the
        // manifest is carried into a live meister and read back
        // from the spine before the verb reports success. The
        // lane gate needs evidence, and the registration's
        // provenance is that evidence — refuse early and by
        // name when it is missing.
        let project = project.ok_or("register: --meister-bin requires --project")?;
        if registration.provenance.is_empty() {
            return Err(
                "register: --meister-bin requires --provenance (the meister lane gate requires evidence)"
                    .to_string(),
            );
        }
        let record_id =
            record_id.unwrap_or_else(|| format!("sprite-motion-{}", registration.character_id));
        let mut client =
            meister_client::MeisterClient::spawn(&bin, store_root.as_deref(), "assets")?;
        let body = client.register(&project, &registration, &record_id)?;
        let stored = client.get(&project, &registration.character_id)?;
        if stored != registration {
            return Err(format!(
                "register: the stored manifest differs from the emitted one: {}",
                stored.to_json()
            ));
        }
        let _ = writeln!(
            stdout,
            "{}",
            json::write_compact(&Value::Obj(vec![(
                "meister".to_string(),
                Value::Obj(vec![
                    ("project_id".to_string(), Value::Str(project)),
                    (
                        "record_path".to_string(),
                        body.get("record_path").cloned().unwrap_or(Value::Null),
                    ),
                    (
                        "status".to_string(),
                        body.get("status").cloned().unwrap_or(Value::Null),
                    ),
                    ("verified".to_string(), Value::Bool(true)),
                ]),
            )]))
        );
    }
    Ok(())
}

/// Sample one clip fractionally through the core's `between`
/// sampler (Fritsch–Butland Hermite, EVALUATOR-SPEC §3.1) and print
/// the pose channels as a JSON array. This is the hand-usable form
/// of the fractional sampler: whole-frame index + sub-frame
/// progress, exactly the mapping the verified playback model uses.
fn cmd_sample(args: &[String], stdout: &mut dyn Write) -> Result<(), String> {
    let mut clips: Option<Vec<Clip>> = None;
    let mut frame: Option<usize> = None;
    let mut progress: Option<f64> = None;
    let mut loop_ = true;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--preset" => {
                let name = args.get(i + 1).ok_or("sample: --preset expects a name")?;
                clips = Some(vec![
                    preset_by_name(name)
                        .ok_or_else(|| format!("sample: unknown preset `{name}`"))?,
                ]);
                i += 2;
            }
            "--frame" => {
                frame = Some(
                    args.get(i + 1)
                        .ok_or("sample: --frame expects an index")?
                        .parse()
                        .map_err(|_| "sample: --frame is not an index".to_string())?,
                );
                i += 2;
            }
            "--progress" => {
                progress = Some(
                    args.get(i + 1)
                        .ok_or("sample: --progress expects a number")?
                        .parse()
                        .map_err(|_| "sample: --progress is not a number".to_string())?,
                );
                i += 2;
            }
            "--no-loop" => {
                loop_ = false;
                i += 1;
            }
            path if clips.is_none() => {
                clips = Some(load_clips_file(path)?);
                i += 1;
            }
            other => return Err(format!("sample: unknown argument {other}")),
        }
    }
    let clips = clips.ok_or("sample: a clips file or --preset is required")?;
    let clip = clips.first().ok_or("sample: no clips in the input")?;
    let frame = frame.ok_or("sample: --frame is required")?;
    let progress = progress.ok_or("sample: --progress is required")?;
    if !progress.is_finite() || !(0.0..=1.0).contains(&progress) {
        return Err("sample: --progress must lie in [0, 1]".into());
    }
    let sampled = pose::between(clip, frame, progress, loop_);
    let channels: Vec<Value> = sampled.iter().map(|v| Value::Num(*v)).collect();
    let _ = writeln!(
        stdout,
        "{}",
        json::write_compact(&Value::Obj(vec![
            ("clip".to_string(), Value::Str(clip.name.clone())),
            ("frame".to_string(), Value::Num(frame as f64)),
            ("progress".to_string(), Value::Num(progress)),
            ("pose".to_string(), Value::Arr(channels)),
        ]))
    );
    Ok(())
}

/// Write one built-in preset clip in the loose clips-JSON form the
/// other verbs read, so preset motion data can be inspected,
/// diffed, and fed to `sample`/`freeze`/`export` as a file.
fn cmd_dump_preset(args: &[String], stdout: &mut dyn Write) -> Result<(), String> {
    use sprite_motion_core::freeze::clip_value;
    let name = args.first().ok_or("dump-preset expects <name>")?;
    let clip =
        preset_by_name(name).ok_or_else(|| format!("dump-preset: unknown preset `{name}`"))?;
    let text = json::write_pretty(&Value::Arr(vec![clip_value(&clip)]));
    if let Some(path) = out_path_arg(args, 1) {
        std::fs::write(path, format!("{text}\n")).map_err(|e| format!("write {path}: {e}"))?;
    } else {
        let _ = writeln!(stdout, "{text}");
    }
    Ok(())
}

/// Evaluate one guide channel's curve at time `t` (seconds) through
/// the core's open-track Fritsch–Butland evaluation
/// (EVALUATOR-SPEC §3.1/§3.3) and print the value.
fn cmd_guide_eval(args: &[String], stdout: &mut dyn Write) -> Result<(), String> {
    use sprite_motion_core::guide::curve_value;
    let input = args
        .first()
        .ok_or_else(|| "guide-eval expects <guide.json>".to_string())?;
    let text = std::fs::read_to_string(input).map_err(|e| format!("read {input}: {e}"))?;
    let guide = parse_guide(&text).map_err(|e| e.to_string())?;
    let mut channel: Option<u8> = None;
    let mut t: Option<f64> = None;
    let mut i = 1;
    while i < args.len() {
        let value = args
            .get(i + 1)
            .ok_or_else(|| format!("guide-eval: {} expects a value", args[i]))?;
        match args[i].as_str() {
            "--channel" => {
                channel = Some(
                    value
                        .parse()
                        .map_err(|_| "guide-eval: --channel is not an id".to_string())?,
                );
            }
            "--t" => {
                t = Some(
                    value
                        .parse()
                        .map_err(|_| "guide-eval: --t is not a number".to_string())?,
                );
            }
            other => return Err(format!("guide-eval: unknown option {other}")),
        }
        i += 2;
    }
    let channel = channel.ok_or("guide-eval: --channel is required")?;
    let t = t.ok_or("guide-eval: --t is required")?;
    if !t.is_finite() {
        return Err("guide-eval: --t must be finite".into());
    }
    let curve = guide
        .channels
        .iter()
        .find(|(id, _)| *id == channel)
        .ok_or_else(|| format!("guide-eval: guide has no channel {channel}"))?;
    let value = curve_value(&curve.1.keys, t);
    let _ = writeln!(
        stdout,
        "{}",
        json::write_compact(&Value::Obj(vec![
            ("channel".to_string(), Value::Num(f64::from(channel))),
            ("t".to_string(), Value::Num(t)),
            ("value".to_string(), Value::Num(value)),
        ]))
    );
    Ok(())
}

fn cmd_guide_check(args: &[String], stdout: &mut dyn Write) -> Result<(), String> {
    let input = args
        .first()
        .ok_or_else(|| "guide-check expects <guide.json>".to_string())?;
    let text = std::fs::read_to_string(input).map_err(|e| format!("read {input}: {e}"))?;
    let guide = parse_guide(&text).map_err(|e| e.to_string())?;
    let channels: Vec<Value> = guide
        .channels
        .iter()
        .map(|(id, curve)| {
            Value::Obj(vec![
                ("id".to_string(), Value::Num(*id as f64)),
                ("keys".to_string(), Value::Num(curve.keys.len() as f64)),
                ("allowance".to_string(), Value::Num(curve.allowance)),
            ])
        })
        .collect();
    let _ = writeln!(
        stdout,
        "{}",
        json::write_pretty(&Value::Obj(vec![
            ("format".to_string(), Value::Str(guide.format.clone())),
            ("ground".to_string(), Value::Bool(guide.ground)),
            ("channels".to_string(), Value::Arr(channels)),
        ]))
    );
    Ok(())
}

/// Scan `args[from..]` for a `-o <path>` pair.
fn out_path_arg(args: &[String], from: usize) -> Option<&str> {
    let mut i = from;
    while i < args.len() {
        if args[i] == "-o" && i + 1 < args.len() {
            return Some(&args[i + 1]);
        }
        i += 1;
    }
    None
}

/// Write a text payload to the `-o` path when one was given, else
/// to stdout.
fn write_payload(
    payload: &str,
    out_path: Option<&str>,
    stdout: &mut dyn Write,
) -> Result<(), String> {
    if let Some(path) = out_path {
        std::fs::write(path, payload).map_err(|e| format!("write {path}: {e}"))
    } else {
        let _ = writeln!(stdout, "{payload}");
        Ok(())
    }
}

/// Apply a motion guide to every frame of every clip (frame time
/// is the frame index over the clip's fps, in seconds — the guide
/// curve domain) against the rig built from the art, and write the
/// guided clips in the frozen clip form. Guide refusals surface by
/// name with a non-zero exit.
// Cast adjudication: the report summary converts bounded counts (frames under the 3,600 freeze cap, channels ≤ 25, clip counts) and canvas pixel dimensions to f64 for JSON; every value sits far below 2^52, so each cast is exact.
#[allow(clippy::cast_precision_loss)]
fn cmd_guide_apply(args: &[String], stdout: &mut dyn Write) -> Result<(), String> {
    let art = args
        .first()
        .ok_or_else(|| "guide-apply expects <art.png> <clips.json> <guide.json>".to_string())?;
    let clips_path = args
        .get(1)
        .ok_or_else(|| "guide-apply expects <art.png> <clips.json> <guide.json>".to_string())?;
    let guide_path = args
        .get(2)
        .ok_or_else(|| "guide-apply expects <art.png> <clips.json> <guide.json>".to_string())?;
    let (_, rig) = build_rig(art, &[])?;
    let clips = load_clips_file(clips_path)?;
    let text =
        std::fs::read_to_string(guide_path).map_err(|e| format!("read {guide_path}: {e}"))?;
    let guide = parse_guide(&text).map_err(|e| e.to_string())?;
    let mut guided_clips = Vec::with_capacity(clips.len());
    for clip in &clips {
        let mut out_clip = clip.clone();
        out_clip.frames = clip
            .frames
            .iter()
            .enumerate()
            .map(|(index, frame)| {
                #[allow(clippy::cast_precision_loss)]
                // frame counts are far inside f64's exact range
                let t = index as f64 / clip.fps;
                guided(frame, Some(&guide), t, &rig)
            })
            .collect();
        guided_clips.push(out_clip);
    }
    write_payload(&freeze_clips(&guided_clips), out_path_arg(args, 3), stdout)?;
    let _ = writeln!(
        stdout,
        "{}",
        json::write_pretty(&Value::Obj(vec![
            ("clips".to_string(), Value::Num(guided_clips.len() as f64)),
            (
                "sha256".to_string(),
                Value::Str(clip_set_hash(&guided_clips)),
            ),
        ]))
    );
    Ok(())
}

/// Re-anchor planted feet in `sprite-motion/1` frozen documents
/// (see `sprite_motion_core::frozen::reanchor_feet`) against the
/// rig built from the art. The updated documents are written in
/// full (the freeze block is re-stamped); the per-clip report
/// carries the measured drift against the plant bound.
// Cast adjudication: the report summary converts bounded counts (frames under the 3,600 freeze cap, channels ≤ 25, clip counts) and canvas pixel dimensions to f64 for JSON; every value sits far below 2^52, so each cast is exact.
#[allow(clippy::cast_precision_loss)]
fn cmd_reanchor(args: &[String], stdout: &mut dyn Write) -> Result<(), String> {
    let input = args
        .first()
        .ok_or_else(|| "reanchor expects <frozen-spec.json> <art.png>".to_string())?;
    let art = args
        .get(1)
        .ok_or_else(|| "reanchor expects <frozen-spec.json> <art.png>".to_string())?;
    let (_, rig) = build_rig(art, &[])?;
    let text = std::fs::read_to_string(input).map_err(|e| format!("read {input}: {e}"))?;
    let value = json::parse(&text).map_err(|e| format!("parse {input}: {e}"))?;
    let documents: Vec<&Value> = match &value {
        Value::Arr(items) => items.iter().collect(),
        _ => vec![&value],
    };
    let mut out_documents = Vec::with_capacity(documents.len());
    let mut summaries = Vec::with_capacity(documents.len());
    for document in documents {
        let mut spec = frozen::frozen_from_value(document).map_err(|e| e.to_string())?;
        let report = frozen::reanchor_feet(&mut spec, &rig).map_err(|e| e.to_string())?;
        summaries.push(Value::Obj(vec![
            ("name".to_string(), Value::Str(spec.name.clone())),
            ("sha256".to_string(), Value::Str(frozen::frozen_hash(&spec))),
            ("frames".to_string(), Value::Num(report.frames_total as f64)),
            (
                "frames_planted".to_string(),
                Value::Num(report.frames_planted as f64),
            ),
            (
                "frames_adjusted".to_string(),
                Value::Num(report.frames_adjusted as f64),
            ),
            (
                "max_correction_milli".to_string(),
                Value::Num(f64::from(report.max_correction_milli)),
            ),
            (
                "max_offset_before".to_string(),
                Value::Num(report.max_offset_before),
            ),
            (
                "max_drift_after".to_string(),
                Value::Num(report.max_drift_after),
            ),
        ]));
        out_documents.push(frozen::frozen_document_value(&spec));
    }
    let text = json::write_compact(&Value::Arr(out_documents));
    write_payload(&text, out_path_arg(args, 2), stdout)?;
    let _ = writeln!(
        stdout,
        "{}",
        json::write_pretty(&Value::Obj(vec![(
            "reanchored".to_string(),
            Value::Arr(summaries),
        )]))
    );
    Ok(())
}

/// Parse a landmarks document: an array of frames, each an array
/// of `[x, y]` or `[x, y, visibility]` entries in normalised
/// image coordinates (recorded fixture data — no pose model is
/// involved at any point in this surface).
fn parse_landmarks(value: &Value) -> Result<Vec<Vec<Landmark>>, String> {
    let frames = value
        .as_arr()
        .ok_or("landmarks document must be an array of frames")?;
    let mut out = Vec::with_capacity(frames.len());
    for frame in frames {
        let marks = frame
            .as_arr()
            .ok_or("each frame must be an array of landmarks")?;
        let mut parsed = Vec::with_capacity(marks.len());
        for mark in marks {
            let pair = mark
                .as_arr()
                .filter(|pair| pair.len() == 2 || pair.len() == 3)
                .ok_or("each landmark must be [x, y] or [x, y, visibility]")?;
            let x = pair[0].as_f64().ok_or("landmark x must be a number")?;
            let y = pair[1].as_f64().ok_or("landmark y must be a number")?;
            let visibility = if pair.len() == 3 {
                Some(
                    pair[2]
                        .as_f64()
                        .ok_or("landmark visibility must be a number")?,
                )
            } else {
                None
            };
            parsed.push(Landmark { x, y, visibility });
        }
        out.push(parsed);
    }
    Ok(out)
}

/// Track a recorded landmark sequence into a candidate clip (see
/// `sprite_motion_core::tracking::track_frames`) against the rig
/// built from the art, and write the clip in the frozen clip form.
// Cast adjudication: the report summary converts bounded counts (frames under the 3,600 freeze cap, channels ≤ 25, clip counts) and canvas pixel dimensions to f64 for JSON; every value sits far below 2^52, so each cast is exact.
#[allow(clippy::cast_precision_loss)]
fn cmd_track(args: &[String], stdout: &mut dyn Write) -> Result<(), String> {
    let art = args
        .first()
        .ok_or_else(|| "track expects <art.png> <landmarks.json>".to_string())?;
    let landmarks_path = args
        .get(1)
        .ok_or_else(|| "track expects <art.png> <landmarks.json>".to_string())?;
    let mut fps = 30.0_f64;
    let mut name = "tracked".to_string();
    let mut aspect: Option<f64> = None;
    let mut smooth = 0.55_f64;
    let mut threshold = 0.5_f64;
    let mut out_path: Option<String> = None;
    let mut i = 2;
    while i < args.len() {
        let take = |i: &mut usize| -> Result<String, String> {
            *i += 1;
            args.get(*i)
                .cloned()
                .ok_or_else(|| "missing option value".to_string())
        };
        match args[i].as_str() {
            "--fps" => fps = take(&mut i)?.parse().map_err(|_| "bad --fps".to_string())?,
            "--name" => name = take(&mut i)?,
            "--aspect" => {
                aspect = Some(
                    take(&mut i)?
                        .parse()
                        .map_err(|_| "bad --aspect".to_string())?,
                );
            }
            "--smooth" => {
                smooth = take(&mut i)?
                    .parse()
                    .map_err(|_| "bad --smooth".to_string())?;
            }
            "--threshold" => {
                threshold = take(&mut i)?
                    .parse()
                    .map_err(|_| "bad --threshold".to_string())?;
            }
            "-o" => out_path = Some(take(&mut i)?),
            other => return Err(format!("unknown track option `{other}`")),
        }
        i += 1;
    }
    let (_, rig) = build_rig(art, &[])?;
    let aspect = match aspect {
        Some(aspect) => aspect,
        None if rig.height_px > 0 => rig.width as f64 / rig.height_px as f64,
        None => 1.0,
    };
    let frames = parse_landmarks(&read_json_file(landmarks_path)?)?;
    let clip = track_frames(&rig, &frames, fps, &name, aspect, smooth, threshold)
        .map_err(|e| e.to_string())?;
    let summary = Value::Obj(vec![
        ("name".to_string(), Value::Str(clip.name.clone())),
        ("frames".to_string(), Value::Num(clip.frames.len() as f64)),
        (
            "channels".to_string(),
            Value::Num(clip.frames.first().map_or(0, Vec::len) as f64),
        ),
        (
            "sha256".to_string(),
            Value::Str(clip_set_hash(std::slice::from_ref(&clip))),
        ),
    ]);
    write_payload(&freeze_clips(&[clip]), out_path.as_deref(), stdout)?;
    let _ = writeln!(stdout, "{}", json::write_pretty(&summary));
    Ok(())
}

struct ExportArgs {
    art: String,
    clips_path: String,
    out_dir: PathBuf,
    presets: Vec<String>,
    settings: Settings,
    project: String,
    character: String,
    expect_hash: Option<String>,
}

fn parse_export_args(args: &[String]) -> Result<ExportArgs, String> {
    if args.len() < 3 {
        return Err("export expects <art.png> <clips.json> <out-dir>".to_string());
    }
    let mut parsed = ExportArgs {
        art: args[0].clone(),
        clips_path: args[1].clone(),
        out_dir: PathBuf::from(&args[2]),
        presets: Vec::new(),
        settings: Settings::default(),
        project: "project".to_string(),
        character: "character".to_string(),
        expect_hash: None,
    };
    let mut i = 3;
    let take = |i: &mut usize| -> Result<String, String> {
        *i += 1;
        args.get(*i)
            .cloned()
            .ok_or_else(|| "missing option value".to_string())
    };
    while i < args.len() {
        match args[i].as_str() {
            "--preset" => {
                let name = take(&mut i)?;
                parsed.presets.push(name);
            }
            "--size" => {
                let spec = take(&mut i)?;
                let (w, h) = spec
                    .split_once('x')
                    .ok_or_else(|| format!("--size expects <W>x<H>, got `{spec}`"))?;
                parsed.settings.w = w.parse().map_err(|_| format!("bad width `{w}`"))?;
                parsed.settings.h = h.parse().map_err(|_| format!("bad height `{h}`"))?;
            }
            "--padding" => {
                parsed.settings.padding = take(&mut i)?
                    .parse()
                    .map_err(|_| "bad --padding".to_string())?;
            }
            "--columns" => {
                parsed.settings.columns = take(&mut i)?
                    .parse()
                    .map_err(|_| "bad --columns".to_string())?;
            }
            "--layout" => match take(&mut i)?.as_str() {
                "rows" => parsed.settings.layout = Layout::Rows,
                "grid" => parsed.settings.layout = Layout::Grid,
                other => return Err(format!("bad --layout `{other}`")),
            },
            "--type" => match take(&mut i)?.as_str() {
                "all" => parsed.settings.export_type = ExportType::All,
                "sheet" => parsed.settings.export_type = ExportType::Sheet,
                "frames" => parsed.settings.export_type = ExportType::Frames,
                other => return Err(format!("bad --type `{other}`")),
            },
            "--project" => parsed.project = take(&mut i)?,
            "--character" => parsed.character = take(&mut i)?,
            "--expect-hash" => parsed.expect_hash = Some(take(&mut i)?),
            other => return Err(format!("unknown export option `{other}`")),
        }
        i += 1;
    }
    Ok(parsed)
}

fn cmd_export(args: &[String], stdout: &mut dyn Write) -> Result<(), String> {
    let parsed = parse_export_args(args)?;
    let mut clips = load_clips_file(&parsed.clips_path)?;
    for name in &parsed.presets {
        let clip =
            preset_by_name(name).ok_or_else(|| format!("no built-in preset named `{name}`"))?;
        clips.push(clip);
    }
    let hash = clip_set_hash(&clips);
    if let Some(expected) = &parsed.expect_hash
        && !expected.eq_ignore_ascii_case(&hash)
    {
        return Err(format!(
            "frozen clip set changed since freeze: expected sha256 {expected}, got {hash}; refusing to export"
        ));
    }
    let (_, rig) = build_rig(&parsed.art, &[])?;
    let packed = export::pack(
        &rig,
        &clips,
        &clips,
        &parsed.project,
        &parsed.character,
        &parsed.settings,
    )
    .map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&parsed.out_dir)
        .map_err(|e| format!("create {}: {e}", parsed.out_dir.display()))?;
    for (name, bytes) in &packed.files {
        let path = parsed.out_dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("create {}: {e}", parent.display()))?;
        }
        std::fs::write(&path, bytes).map_err(|e| format!("write {}: {e}", path.display()))?;
    }
    let zip_path = parsed.out_dir.join(&packed.zip_name);
    std::fs::write(&zip_path, &packed.zip)
        .map_err(|e| format!("write {}: {e}", zip_path.display()))?;
    let receipt = Value::Obj(vec![
        ("zip".to_string(), Value::Str(packed.zip_name.clone())),
        ("zip_bytes".to_string(), Value::Num(packed.zip.len() as f64)),
        (
            "zip_sha256".to_string(),
            Value::Str(sha256::hex(&sha256::sha256(&packed.zip))),
        ),
        ("frames".to_string(), Value::Num(packed.frames.len() as f64)),
        (
            "pivot".to_string(),
            Value::Obj(vec![
                ("x".to_string(), Value::Num(packed.pivot.x)),
                ("y".to_string(), Value::Num(packed.pivot.y)),
            ]),
        ),
        (
            "sheet".to_string(),
            Value::Obj(vec![
                ("w".to_string(), Value::Num(packed.measure.width as f64)),
                ("h".to_string(), Value::Num(packed.measure.height as f64)),
            ]),
        ),
        ("clips_sha256".to_string(), Value::Str(hash)),
        (
            "out_dir".to_string(),
            Value::Str(parsed.out_dir.display().to_string()),
        ),
    ]);
    let _ = writeln!(stdout, "{}", json::write_pretty(&receipt));
    Ok(())
}
