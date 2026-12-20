//! MCP server surface over `sprite-motion-core`.
//!
//! A hand-rolled JSON-RPC 2.0 stdio server (newline-delimited, the
//! MCP stdio transport), following the estate's Gantry precedent: a
//! small, inspectable tool surface with digest discipline — a pack
//! request may pin the sha256 of the frozen clip set, and a mismatch
//! is refused with error `-32077` (edited-after-freeze), never
//! silently exported.
//!
//! The testable entry point is [`Server::handle`]; `main` only wires
//! stdin/stdout lines to it. Tools take filesystem paths for art and
//! write export files under a caller-named directory: this server is
//! a local stdio process serving the local estate, not a network
//! service.

#![forbid(unsafe_code)]

use std::path::PathBuf;

use sprite_motion_core::export::{self, Settings};
use sprite_motion_core::freeze::{clip_from_value, freeze_clips, freeze_hash, thaw_clip};
use sprite_motion_core::frozen;
use sprite_motion_core::guide::{guided, parse_guide};
use sprite_motion_core::image::{Image, decode_png};
use sprite_motion_core::json::{self, Value};
use sprite_motion_core::pose::Clip;
use sprite_motion_core::rig::{LayerImage, RigData};
use sprite_motion_core::sha256;
use sprite_motion_core::tracking::{Landmark, track_frames};
use sprite_motion_core::{animal, pose};

/// JSON-RPC error code for the edited-after-freeze refusal.
pub const ERR_EDITED_AFTER_FREEZE: i64 = -32077;

const MAX_PIXELS: usize = 64_000_000;

/// The MCP server state. Stateless across calls today; the struct
/// exists so session state has a home that is not a global.
#[derive(Debug, Default)]
pub struct Server {
    initialized: bool,
}

fn obj(pairs: Vec<(&str, Value)>) -> Value {
    Value::Obj(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

fn text_content(text: String) -> Value {
    obj(vec![(
        "content",
        Value::Arr(vec![obj(vec![
            ("type", Value::Str("text".to_string())),
            ("text", Value::Str(text)),
        ])]),
    )])
}

fn tool_ok(value: &Value) -> Value {
    text_content(json::write_pretty(value))
}

fn tool_err(message: &str) -> Value {
    let mut result = text_content(message.to_string());
    if let Value::Obj(pairs) = &mut result {
        pairs.push(("isError".to_string(), Value::Bool(true)));
    }
    result
}

fn rpc_error(id: &Value, code: i64, message: &str, data: Option<Value>) -> Value {
    let mut error = vec![
        ("code".to_string(), Value::Num(code as f64)),
        ("message".to_string(), Value::Str(message.to_string())),
    ];
    if let Some(data) = data {
        error.push(("data".to_string(), data));
    }
    obj(vec![
        ("jsonrpc", Value::Str("2.0".to_string())),
        ("id", id.clone()),
        ("error", Value::Obj(error)),
    ])
}

fn rpc_result(id: &Value, result: Value) -> Value {
    obj(vec![
        ("jsonrpc", Value::Str("2.0".to_string())),
        ("id", id.clone()),
        ("result", result),
    ])
}

fn tool_defs() -> Value {
    let clip_doc = "A clip object or array of clip objects in the frozen clip shape (start/end/blend optional).";
    let tools = vec![
        (
            "sprite_motion_presets",
            "List the built-in preset clips (name, fps, frame count, frozen sha256).",
            obj(vec![
                ("type", Value::Str("object".to_string())),
                (
                    "properties",
                    obj(vec![(
                        "animals",
                        obj(vec![
                            ("type", Value::Str("boolean".to_string())),
                            (
                                "description",
                                Value::Str("Also list the quadruped presets.".to_string()),
                            ),
                        ]),
                    )]),
                ),
            ]),
        ),
        (
            "sprite_motion_rig_inspect",
            "Build the rig for a character PNG and report joints, bind offsets, and mesh counts.",
            obj(vec![
                ("type", Value::Str("object".to_string())),
                (
                    "properties",
                    obj(vec![(
                        "art_path",
                        obj(vec![("type", Value::Str("string".to_string()))]),
                    )]),
                ),
                (
                    "required",
                    Value::Arr(vec![Value::Str("art_path".to_string())]),
                ),
            ]),
        ),
        (
            "sprite_motion_rig_animal",
            "Build the quadruped (23-joint) rig and report its topology, bind joints, and rest-pose solve.",
            obj(vec![
                ("type", Value::Str("object".to_string())),
                (
                    "properties",
                    obj(vec![(
                        "joints",
                        obj(vec![
                            ("type", Value::Str("array".to_string())),
                            (
                                "description",
                                Value::Str(
                                    "Optional 19 body joints as [x, y] pairs; omit for the rest stance."
                                        .to_string(),
                                ),
                            ),
                        ]),
                    )]),
                ),
            ]),
        ),
        (
            "sprite_motion_clip_freeze",
            "Freeze a clip document into the canonical frozen form (D-1397) and return its sha256.",
            obj(vec![
                ("type", Value::Str("object".to_string())),
                (
                    "properties",
                    obj(vec![(
                        "clips",
                        obj(vec![("description", Value::Str(clip_doc.to_string()))]),
                    )]),
                ),
                (
                    "required",
                    Value::Arr(vec![Value::Str("clips".to_string())]),
                ),
            ]),
        ),
        (
            "sprite_motion_clip_thaw",
            "Validate a frozen clip document and report clip summaries plus the set sha256.",
            obj(vec![
                ("type", Value::Str("object".to_string())),
                (
                    "properties",
                    obj(vec![(
                        "frozen",
                        obj(vec![("type", Value::Str("string".to_string()))]),
                    )]),
                ),
                (
                    "required",
                    Value::Arr(vec![Value::Str("frozen".to_string())]),
                ),
            ]),
        ),
        (
            "sprite_motion_guide_check",
            "Parse and validate an OpenSprite/curves-1 motion guide file; report channels and allowances.",
            obj(vec![
                ("type", Value::Str("object".to_string())),
                (
                    "properties",
                    obj(vec![(
                        "path",
                        obj(vec![("type", Value::Str("string".to_string()))]),
                    )]),
                ),
                ("required", Value::Arr(vec![Value::Str("path".to_string())])),
            ]),
        ),
        (
            "sprite_motion_clip_reanchor",
            "Re-anchor planted feet in a sprite-motion/1 frozen document against the rig built from a character PNG; returns the per-clip drift report and the updated document.",
            obj(vec![
                ("type", Value::Str("object".to_string())),
                (
                    "properties",
                    obj(vec![
                        (
                            "frozen",
                            obj(vec![("type", Value::Str("string".to_string()))]),
                        ),
                        (
                            "art_path",
                            obj(vec![("type", Value::Str("string".to_string()))]),
                        ),
                    ]),
                ),
                (
                    "required",
                    Value::Arr(vec![
                        Value::Str("frozen".to_string()),
                        Value::Str("art_path".to_string()),
                    ]),
                ),
            ]),
        ),
        (
            "sprite_motion_guide_apply",
            "Apply an OpenSprite/curves-1 motion guide (document text) to every frame of a clip set against the rig built from a character PNG; returns the guided clips in the frozen clip form.",
            obj(vec![
                ("type", Value::Str("object".to_string())),
                (
                    "properties",
                    obj(vec![
                        (
                            "clips",
                            obj(vec![("description", Value::Str(clip_doc.to_string()))]),
                        ),
                        (
                            "guide",
                            obj(vec![("type", Value::Str("string".to_string()))]),
                        ),
                        (
                            "art_path",
                            obj(vec![("type", Value::Str("string".to_string()))]),
                        ),
                    ]),
                ),
                (
                    "required",
                    Value::Arr(vec![
                        Value::Str("clips".to_string()),
                        Value::Str("guide".to_string()),
                        Value::Str("art_path".to_string()),
                    ]),
                ),
            ]),
        ),
        (
            "sprite_motion_track",
            "Track a recorded landmark sequence (array of frames of [x, y] or [x, y, visibility] entries, normalised coordinates; fixture data only, no pose model) into a candidate clip against the rig built from a character PNG.",
            obj(vec![
                ("type", Value::Str("object".to_string())),
                (
                    "properties",
                    obj(vec![
                        (
                            "art_path",
                            obj(vec![("type", Value::Str("string".to_string()))]),
                        ),
                        (
                            "frames",
                            obj(vec![("type", Value::Str("array".to_string()))]),
                        ),
                        (
                            "fps",
                            obj(vec![("type", Value::Str("number".to_string()))]),
                        ),
                        (
                            "name",
                            obj(vec![("type", Value::Str("string".to_string()))]),
                        ),
                        (
                            "aspect",
                            obj(vec![("type", Value::Str("number".to_string()))]),
                        ),
                        (
                            "smooth",
                            obj(vec![("type", Value::Str("number".to_string()))]),
                        ),
                        (
                            "threshold",
                            obj(vec![("type", Value::Str("number".to_string()))]),
                        ),
                    ]),
                ),
                (
                    "required",
                    Value::Arr(vec![
                        Value::Str("art_path".to_string()),
                        Value::Str("frames".to_string()),
                    ]),
                ),
            ]),
        ),
        (
            "sprite_motion_export_pack",
            "Pack a sprite sheet + atlas.json + frames ZIP for a character PNG and clip set, writing files under out_dir. Pin expect_hash to the frozen set sha256 to refuse edited inputs.",
            obj(vec![
                ("type", Value::Str("object".to_string())),
                (
                    "properties",
                    obj(vec![
                        (
                            "art_path",
                            obj(vec![("type", Value::Str("string".to_string()))]),
                        ),
                        (
                            "clips",
                            obj(vec![("description", Value::Str(clip_doc.to_string()))]),
                        ),
                        (
                            "out_dir",
                            obj(vec![("type", Value::Str("string".to_string()))]),
                        ),
                        (
                            "project",
                            obj(vec![("type", Value::Str("string".to_string()))]),
                        ),
                        (
                            "character",
                            obj(vec![("type", Value::Str("string".to_string()))]),
                        ),
                        (
                            "expect_hash",
                            obj(vec![("type", Value::Str("string".to_string()))]),
                        ),
                    ]),
                ),
                (
                    "required",
                    Value::Arr(vec![
                        Value::Str("art_path".to_string()),
                        Value::Str("clips".to_string()),
                        Value::Str("out_dir".to_string()),
                    ]),
                ),
            ]),
        ),
    ];
    Value::Arr(
        tools
            .into_iter()
            .map(|(name, description, schema)| {
                obj(vec![
                    ("name", Value::Str(name.to_string())),
                    ("description", Value::Str(description.to_string())),
                    ("inputSchema", schema),
                ])
            })
            .collect(),
    )
}

// ---------------------------------------------------------------------------
// Shared core helpers (surface-local; the CLI carries its own copies —
// surfaces never depend on each other).
// ---------------------------------------------------------------------------

fn loose_clips(value: &Value) -> Result<Vec<Clip>, String> {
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
        for (key, default) in [
            ("start", 0.0),
            ("end", frames_len.saturating_sub(1) as f64),
            ("blend", 0.0),
        ] {
            if !pairs.iter().any(|(k, _)| k == key) {
                pairs.push((key.to_string(), Value::Num(default)));
            }
        }
        clips.push(clip_from_value(&Value::Obj(pairs)).map_err(|e| e.to_string())?);
    }
    Ok(clips)
}

fn clip_set_hash(clips: &[Clip]) -> String {
    sha256::hex(&sha256::sha256(freeze_clips(clips).as_bytes()))
}

fn clip_summary(clip: &Clip) -> Value {
    obj(vec![
        ("name", Value::Str(clip.name.clone())),
        ("fps", Value::Num(clip.fps)),
        ("frames", Value::Num(clip.frames.len() as f64)),
        (
            "channels",
            Value::Num(clip.frames.first().map_or(0, Vec::len) as f64),
        ),
        ("sha256", Value::Str(freeze_hash(clip))),
    ])
}

fn read_png(path: &str) -> Result<Image, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("read {path}: {e}"))?;
    decode_png(&bytes, MAX_PIXELS).map_err(|e| format!("decode {path}: {e}"))
}

fn build_rig(art_path: &str) -> Result<RigData, String> {
    let art = read_png(art_path)?;
    let layers = vec![LayerImage {
        part: 0,
        image: art.clone(),
    }];
    RigData::from_art(&art, &layers, Vec::new(), None, &[])
        .map_err(|e| format!("rig from {art_path}: {e}"))
}

// ---------------------------------------------------------------------------
// Tool implementations. Each returns the result value, or an error
// message for the tool-level (isError) channel.
// ---------------------------------------------------------------------------

fn tool_presets(args: &Value) -> Result<Value, String> {
    let mut clips = pose::examples();
    if args
        .get("animals")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        clips.extend(animal::animal_examples());
    }
    Ok(Value::Arr(clips.iter().map(clip_summary).collect()))
}

fn tool_rig_inspect(args: &Value) -> Result<Value, String> {
    let art_path = args
        .get("art_path")
        .and_then(Value::as_str)
        .ok_or("art_path is required")?;
    let rig = build_rig(art_path)?;
    let joints: Vec<Value> = rig
        .joints
        .iter()
        .map(|p| Value::Arr(vec![Value::Num(p.x), Value::Num(p.y)]))
        .collect();
    Ok(obj(vec![
        ("width", Value::Num(rig.width as f64)),
        ("height_px", Value::Num(rig.height_px as f64)),
        ("height", Value::Num(rig.height)),
        ("foot_line", Value::Num(rig.foot_line)),
        ("upright", Value::Num(rig.upright)),
        ("ankle_shift", Value::Num(rig.ankle_shift)),
        ("animal", Value::Bool(rig.animal)),
        ("joints", Value::Arr(joints)),
        (
            "offsets",
            Value::Arr(rig.offsets.iter().map(|&v| Value::Num(v)).collect()),
        ),
        ("meshes", Value::Num(rig.meshes.len() as f64)),
        (
            "mesh_triangles",
            Value::Num(rig.meshes.iter().map(|m| m.tris.len()).sum::<usize>() as f64),
        ),
    ]))
}

#[allow(clippy::cast_precision_loss)] // JSON numbers are f64; parent indices are < 23
fn tool_rig_animal(args: &Value) -> Result<Value, String> {
    let mut joints = Vec::new();
    if let Some(items) = args.get("joints") {
        let items = items
            .as_arr()
            .ok_or("joints must be an array of [x, y] pairs")?;
        for item in items {
            let pair = item
                .as_arr()
                .filter(|pair| pair.len() == 2)
                .ok_or("each joint must be an [x, y] pair")?;
            let x = pair[0].as_f64().ok_or("joint x must be a number")?;
            let y = pair[1].as_f64().ok_or("joint y must be a number")?;
            joints.push(sprite_motion_core::geom::Point::new(x, y));
        }
    }
    let rig = RigData::animal(joints).map_err(|e| e.to_string())?;
    let points = |points: &[sprite_motion_core::geom::Point]| {
        Value::Arr(
            points
                .iter()
                .map(|p| Value::Arr(vec![Value::Num(p.x), Value::Num(p.y)]))
                .collect(),
        )
    };
    let solved = animal::animal_points(&rig.joints, &vec![0.0; 25]);
    Ok(obj(vec![
        ("kind", Value::Str("animal23".to_string())),
        ("span", Value::Num(animal::SPAN)),
        ("height", Value::Num(rig.height)),
        ("foot_line", Value::Num(rig.foot_line)),
        ("upright", Value::Num(rig.upright)),
        ("body_joints", points(&rig.joints)),
        ("solved_rest", points(&solved)),
        (
            "joint_names",
            Value::Arr(
                animal::ANIMAL_JOINTS
                    .iter()
                    .map(|name| Value::Str((*name).to_string()))
                    .collect(),
            ),
        ),
        (
            "parents",
            Value::Arr(
                animal::ANIMAL_PARENTS
                    .iter()
                    .map(|&p| Value::Num(p as f64))
                    .collect(),
            ),
        ),
    ]))
}

fn tool_clip_freeze(args: &Value) -> Result<Value, String> {
    let doc = args.get("clips").ok_or("clips is required")?;
    let clips = loose_clips(doc)?;
    Ok(obj(vec![
        ("frozen", Value::Str(freeze_clips(&clips))),
        ("sha256", Value::Str(clip_set_hash(&clips))),
        ("clips", Value::Num(clips.len() as f64)),
    ]))
}

fn tool_clip_thaw(args: &Value) -> Result<Value, String> {
    let frozen = args
        .get("frozen")
        .and_then(Value::as_str)
        .ok_or("frozen is required")?;
    let value = json::parse(frozen).map_err(|e| format!("parse frozen: {e}"))?;
    let clips = match &value {
        Value::Arr(_) => loose_clips(&value)?,
        _ => vec![thaw_clip(frozen).map_err(|e| e.to_string())?],
    };
    Ok(obj(vec![
        (
            "clips",
            Value::Arr(clips.iter().map(clip_summary).collect()),
        ),
        ("sha256", Value::Str(clip_set_hash(&clips))),
    ]))
}

fn tool_guide_check(args: &Value) -> Result<Value, String> {
    let path = args
        .get("path")
        .and_then(Value::as_str)
        .ok_or("path is required")?;
    let text = std::fs::read_to_string(path).map_err(|e| format!("read {path}: {e}"))?;
    let guide = parse_guide(&text).map_err(|e| e.to_string())?;
    let channels: Vec<Value> = guide
        .channels
        .iter()
        .map(|(id, curve)| {
            obj(vec![
                ("id", Value::Num(*id as f64)),
                ("keys", Value::Num(curve.keys.len() as f64)),
                ("allowance", Value::Num(curve.allowance)),
            ])
        })
        .collect();
    Ok(obj(vec![
        ("format", Value::Str(guide.format.clone())),
        ("ground", Value::Bool(guide.ground)),
        ("channels", Value::Arr(channels)),
    ]))
}

// Cast adjudication: the tool report converts bounded counts (frames under the 3,600 freeze cap, channels ≤ 25, clip counts) and canvas pixel dimensions to f64 for JSON; every value sits far below 2^52, so each cast is exact.
#[allow(clippy::cast_precision_loss)]
fn tool_clip_reanchor(args: &Value) -> Result<Value, String> {
    let frozen_text = args
        .get("frozen")
        .and_then(Value::as_str)
        .ok_or("frozen is required")?;
    let art_path = args
        .get("art_path")
        .and_then(Value::as_str)
        .ok_or("art_path is required")?;
    let rig = build_rig(art_path)?;
    let value = json::parse(frozen_text).map_err(|e| format!("parse frozen: {e}"))?;
    let documents: Vec<&Value> = match &value {
        Value::Arr(items) => items.iter().collect(),
        _ => vec![&value],
    };
    let mut out_documents = Vec::with_capacity(documents.len());
    let mut reports = Vec::with_capacity(documents.len());
    for document in documents {
        let mut spec = frozen::frozen_from_value(document).map_err(|e| e.to_string())?;
        let report = frozen::reanchor_feet(&mut spec, &rig).map_err(|e| e.to_string())?;
        reports.push(obj(vec![
            ("name", Value::Str(spec.name.clone())),
            ("sha256", Value::Str(frozen::frozen_hash(&spec))),
            ("frames", Value::Num(report.frames_total as f64)),
            ("frames_planted", Value::Num(report.frames_planted as f64)),
            ("frames_adjusted", Value::Num(report.frames_adjusted as f64)),
            (
                "max_correction_milli",
                Value::Num(f64::from(report.max_correction_milli)),
            ),
            ("max_offset_before", Value::Num(report.max_offset_before)),
            ("max_drift_after", Value::Num(report.max_drift_after)),
        ]));
        out_documents.push(frozen::frozen_document_value(&spec));
    }
    Ok(obj(vec![
        ("clips", Value::Arr(reports)),
        (
            "frozen",
            Value::Str(json::write_compact(&Value::Arr(out_documents))),
        ),
    ]))
}

// Cast adjudication: the tool report converts bounded counts (frames under the 3,600 freeze cap, channels ≤ 25, clip counts) and canvas pixel dimensions to f64 for JSON; every value sits far below 2^52, so each cast is exact.
#[allow(clippy::cast_precision_loss)]
fn tool_guide_apply(args: &Value) -> Result<Value, String> {
    let doc = args.get("clips").ok_or("clips is required")?;
    let clips = loose_clips(doc)?;
    let guide_text = args
        .get("guide")
        .and_then(Value::as_str)
        .ok_or("guide is required")?;
    let guide = parse_guide(guide_text).map_err(|e| e.to_string())?;
    let art_path = args
        .get("art_path")
        .and_then(Value::as_str)
        .ok_or("art_path is required")?;
    let rig = build_rig(art_path)?;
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
    Ok(obj(vec![
        ("clips", Value::Str(freeze_clips(&guided_clips))),
        ("sha256", Value::Str(clip_set_hash(&guided_clips))),
        ("count", Value::Num(guided_clips.len() as f64)),
    ]))
}

/// Parse a landmarks argument: an array of frames, each an array
/// of `[x, y]` or `[x, y, visibility]` entries in normalised
/// image coordinates (recorded fixture data — no pose model is
/// involved at any point in this surface).
fn parse_landmarks(value: &Value) -> Result<Vec<Vec<Landmark>>, String> {
    let frames = value
        .as_arr()
        .ok_or("frames must be an array of landmark frames")?;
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

// Cast adjudication: the tool report converts bounded counts (frames under the 3,600 freeze cap, channels ≤ 25, clip counts) and canvas pixel dimensions to f64 for JSON; every value sits far below 2^52, so each cast is exact.
#[allow(clippy::cast_precision_loss)]
fn tool_track(args: &Value) -> Result<Value, String> {
    let art_path = args
        .get("art_path")
        .and_then(Value::as_str)
        .ok_or("art_path is required")?;
    let rig = build_rig(art_path)?;
    let frames_value = args.get("frames").ok_or("frames is required")?;
    let frames = parse_landmarks(frames_value)?;
    let fps = args.get("fps").and_then(Value::as_f64).unwrap_or(30.0);
    let name = args
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("tracked");
    let aspect = match args.get("aspect").and_then(Value::as_f64) {
        Some(aspect) => aspect,
        None if rig.height_px > 0 => rig.width as f64 / rig.height_px as f64,
        None => 1.0,
    };
    let smooth = args.get("smooth").and_then(Value::as_f64).unwrap_or(0.55);
    let threshold = args.get("threshold").and_then(Value::as_f64).unwrap_or(0.5);
    let clip = track_frames(&rig, &frames, fps, name, aspect, smooth, threshold)
        .map_err(|e| e.to_string())?;
    Ok(obj(vec![
        ("name", Value::Str(clip.name.clone())),
        ("frames", Value::Num(clip.frames.len() as f64)),
        (
            "channels",
            Value::Num(clip.frames.first().map_or(0, Vec::len) as f64),
        ),
        (
            "clip",
            Value::Str(freeze_clips(std::slice::from_ref(&clip))),
        ),
        (
            "sha256",
            Value::Str(clip_set_hash(std::slice::from_ref(&clip))),
        ),
    ]))
}

/// The pack tool's refusal channel: unlike ordinary tool errors, a
/// digest mismatch is a protocol-level refusal (`-32077`), mirroring
/// the Gantry surface's edited-after-load behaviour.
enum PackOutcome {
    Done(Value),
    ToolError(String),
    Refused { expected: String, actual: String },
}

fn tool_export_pack(args: &Value) -> PackOutcome {
    let art_path = match args.get("art_path").and_then(Value::as_str) {
        Some(p) => p,
        None => return PackOutcome::ToolError("art_path is required".to_string()),
    };
    let out_dir = match args.get("out_dir").and_then(Value::as_str) {
        Some(p) => PathBuf::from(p),
        None => return PackOutcome::ToolError("out_dir is required".to_string()),
    };
    let doc = match args.get("clips") {
        Some(d) => d,
        None => return PackOutcome::ToolError("clips is required".to_string()),
    };
    let mut clips = match loose_clips(doc) {
        Ok(c) => c,
        Err(e) => return PackOutcome::ToolError(e),
    };
    if let Some(presets) = args.get("presets").and_then(Value::as_arr) {
        for name in presets.iter().filter_map(Value::as_str) {
            let found = pose::examples()
                .into_iter()
                .chain(animal::animal_examples())
                .find(|clip| clip.name == name);
            match found {
                Some(clip) => clips.push(clip),
                None => {
                    return PackOutcome::ToolError(format!("no built-in preset named `{name}`"));
                }
            }
        }
    }
    let hash = clip_set_hash(&clips);
    if let Some(expected) = args.get("expect_hash").and_then(Value::as_str)
        && !expected.eq_ignore_ascii_case(&hash)
    {
        return PackOutcome::Refused {
            expected: expected.to_string(),
            actual: hash,
        };
    }
    let settings = Settings::default();
    let rig = match build_rig(art_path) {
        Ok(r) => r,
        Err(e) => return PackOutcome::ToolError(e),
    };
    let project = args
        .get("project")
        .and_then(Value::as_str)
        .unwrap_or("project");
    let character = args
        .get("character")
        .and_then(Value::as_str)
        .unwrap_or("character");
    let packed = match export::pack(&rig, &clips, &clips, project, character, &settings) {
        Ok(p) => p,
        Err(e) => return PackOutcome::ToolError(e.to_string()),
    };
    if let Err(e) = std::fs::create_dir_all(&out_dir) {
        return PackOutcome::ToolError(format!("create {}: {e}", out_dir.display()));
    }
    for (name, bytes) in &packed.files {
        let path = out_dir.join(name);
        if let Some(parent) = path.parent()
            && let Err(e) = std::fs::create_dir_all(parent)
        {
            return PackOutcome::ToolError(format!("create {}: {e}", parent.display()));
        }
        if let Err(e) = std::fs::write(&path, bytes) {
            return PackOutcome::ToolError(format!("write {}: {e}", path.display()));
        }
    }
    let zip_path = out_dir.join(&packed.zip_name);
    if let Err(e) = std::fs::write(&zip_path, &packed.zip) {
        return PackOutcome::ToolError(format!("write {}: {e}", zip_path.display()));
    }
    PackOutcome::Done(obj(vec![
        ("zip", Value::Str(packed.zip_name.clone())),
        ("zip_bytes", Value::Num(packed.zip.len() as f64)),
        (
            "zip_sha256",
            Value::Str(sha256::hex(&sha256::sha256(&packed.zip))),
        ),
        ("frames", Value::Num(packed.frames.len() as f64)),
        (
            "pivot",
            obj(vec![
                ("x", Value::Num(packed.pivot.x)),
                ("y", Value::Num(packed.pivot.y)),
            ]),
        ),
        ("clips_sha256", Value::Str(hash)),
        ("atlas_json", Value::Str(packed.atlas_json.clone())),
    ]))
}

impl Server {
    /// Handle one JSON-RPC message. Returns the response message, or
    /// `None` for notifications (which never get a response).
    pub fn handle(&mut self, message: &Value) -> Option<Value> {
        let id = message.get("id")?.clone();
        let method = message.get("method").and_then(Value::as_str).unwrap_or("");
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        let response = match method {
            "initialize" => {
                self.initialized = true;
                let version = params
                    .get("protocolVersion")
                    .and_then(Value::as_str)
                    .unwrap_or("2025-06-18")
                    .to_string();
                rpc_result(
                    &id,
                    obj(vec![
                        ("protocolVersion", Value::Str(version)),
                        ("capabilities", obj(vec![("tools", obj(vec![]))])),
                        (
                            "serverInfo",
                            obj(vec![
                                ("name", Value::Str("sprite-motion".to_string())),
                                ("version", Value::Str(env!("CARGO_PKG_VERSION").to_string())),
                            ]),
                        ),
                    ]),
                )
            }
            "ping" => rpc_result(&id, obj(vec![])),
            "tools/list" => rpc_result(&id, obj(vec![("tools", tool_defs())])),
            "tools/call" => {
                let name = params
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let arguments = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| obj(vec![]));
                match name.as_str() {
                    "sprite_motion_presets" => rpc_result(&id, wrap_tool(tool_presets(&arguments))),
                    "sprite_motion_rig_inspect" => {
                        rpc_result(&id, wrap_tool(tool_rig_inspect(&arguments)))
                    }
                    "sprite_motion_rig_animal" => {
                        rpc_result(&id, wrap_tool(tool_rig_animal(&arguments)))
                    }
                    "sprite_motion_clip_freeze" => {
                        rpc_result(&id, wrap_tool(tool_clip_freeze(&arguments)))
                    }
                    "sprite_motion_clip_thaw" => {
                        rpc_result(&id, wrap_tool(tool_clip_thaw(&arguments)))
                    }
                    "sprite_motion_guide_check" => {
                        rpc_result(&id, wrap_tool(tool_guide_check(&arguments)))
                    }
                    "sprite_motion_clip_reanchor" => {
                        rpc_result(&id, wrap_tool(tool_clip_reanchor(&arguments)))
                    }
                    "sprite_motion_guide_apply" => {
                        rpc_result(&id, wrap_tool(tool_guide_apply(&arguments)))
                    }
                    "sprite_motion_track" => rpc_result(&id, wrap_tool(tool_track(&arguments))),
                    "sprite_motion_export_pack" => match tool_export_pack(&arguments) {
                        PackOutcome::Done(value) => rpc_result(&id, tool_ok(&value)),
                        PackOutcome::ToolError(message) => rpc_result(&id, tool_err(&message)),
                        PackOutcome::Refused { expected, actual } => rpc_error(
                            &id,
                            ERR_EDITED_AFTER_FREEZE,
                            "frozen clip set changed since freeze; refusing to export",
                            Some(obj(vec![
                                ("expected", Value::Str(expected)),
                                ("actual", Value::Str(actual)),
                            ])),
                        ),
                    },
                    other => rpc_error(&id, -32602, &format!("unknown tool `{other}`"), None),
                }
            }
            other => rpc_error(&id, -32601, &format!("method not found: {other}"), None),
        };
        Some(response)
    }

    /// Whether an `initialize` request has been handled.
    pub fn is_initialized(&self) -> bool {
        self.initialized
    }
}

fn wrap_tool(result: Result<Value, String>) -> Value {
    match result {
        Ok(value) => tool_ok(&value),
        Err(message) => tool_err(&message),
    }
}
