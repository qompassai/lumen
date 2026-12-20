//! The PartRig importer (Lane S1, Phase B): fathom-decoded
//! `SexPoseData` values (the extraction seat's joined-values
//! envelope) -> frozen `sprite-part/1` documents.
//!
//! Drift discipline (Q3): every key field passes the code-declared
//! detectors — phase / ease in [0, 1], easeBack in [0, 2], finite
//! TRS, cells inside the sheet grid. A field that fires a detector
//! is carried as a **named refusal** in the import report (pose /
//! clip / track / field / value / detector) and its key is dropped
//! from the frozen document: never silently ingested, never
//! silently dropped.
//!
//! Control gate: the boyActions sets (2 actions x 20 parts x 3
//! keys at phases 0 / 0.5 / 1.0, ease 1.0) must reproduce exactly;
//! the importer verifies this itself and fails the import if the
//! control does not hold.
//!
//! The fathom envelope encodes f32 values as `{"@r4": "<hex>"}`
//! where the hex is the value's IEEE-754 bit pattern written as an
//! 8-digit hex integer (proven against the recovered code's own
//! field defaults: `analPenisOffsetY = 8.7f` encodes as `410b3333`,
//! `boyLoopLength = 1000f` as `447a0000`).

use sprite_motion_core::json::{self, Value};
use sprite_motion_core::partrig::{
    CellMode, Clock, ClockKind, EventClock, EventKey, EventTrack, PartClip, PartDef, PartKey,
    PartSheet, PartTrack, PoseDocument, ReactionTable, TrackChannel, TrackKind, freeze_pose,
    pose_document, reaction_table_document,
};

/// Texture size the source's UV stepping addresses: the part
/// materials step a 2048x2048 texture in 64-px cells (recovered
/// `Tex.SetAdv2` divides offsets by 2048).
const TEXTURE_SIZE: u32 = 2048;
/// The grid the 64-px cells make over the texture.
const GRID: i32 = 2048 / 64;

/// One named refusal: a source field the detectors rejected.
#[derive(Debug, Clone, PartialEq)]
pub struct Refusal {
    pub pose: String,
    pub clip: String,
    pub track: String,
    pub key_index: Option<usize>,
    pub field: String,
    pub value: String,
    pub detector: String,
}

impl Refusal {
    fn value(&self) -> Value {
        Value::Obj(vec![
            ("clip".to_string(), Value::Str(self.clip.clone())),
            ("detector".to_string(), Value::Str(self.detector.clone())),
            ("field".to_string(), Value::Str(self.field.clone())),
            (
                "key_index".to_string(),
                self.key_index.map_or(Value::Null, |i| Value::Num(i as f64)),
            ),
            ("pose".to_string(), Value::Str(self.pose.clone())),
            ("track".to_string(), Value::Str(self.track.clone())),
            ("value".to_string(), Value::Str(self.value.clone())),
        ])
    }
}

/// The import's product: files to write (name, bytes) and the
/// report value.
pub struct ImportOutcome {
    pub files: Vec<(String, String)>,
    pub report: Value,
}

/// Decode one fathom envelope value: `@r4` / `@r8` hex-bit-pattern
/// objects become numbers; everything else recurses unchanged.
fn decode(value: &Value) -> Value {
    match value {
        Value::Obj(pairs) if pairs.len() == 1 => {
            let (key, inner) = &pairs[0];
            if key == "@r4"
                && let Some(hex) = inner.as_str()
                && let Ok(bits) = u32::from_str_radix(hex, 16)
            {
                return Value::Num(f64::from(f32::from_bits(bits)));
            }
            if key == "@r8"
                && let Some(hex) = inner.as_str()
                && let Ok(bits) = u64::from_str_radix(hex, 16)
            {
                return Value::Num(f64::from_bits(bits));
            }
            value.clone()
        }
        Value::Obj(pairs) => {
            Value::Obj(pairs.iter().map(|(k, v)| (k.clone(), decode(v))).collect())
        }
        Value::Arr(items) => Value::Arr(items.iter().map(decode).collect()),
        other => other.clone(),
    }
}

fn get<'a>(value: &'a Value, key: &str, ctx: &str) -> Result<&'a Value, String> {
    value
        .get(key)
        .ok_or_else(|| format!("{ctx}: missing field `{key}`"))
}

fn get_f64(value: &Value, key: &str, ctx: &str) -> Result<f64, String> {
    get(value, key, ctx)?
        .as_f64()
        .ok_or_else(|| format!("{ctx}: field `{key}` must be a number"))
}

fn get_i32(value: &Value, key: &str, ctx: &str) -> Result<i32, String> {
    let n = get_f64(value, key, ctx)?;
    if n != n.trunc() || n.abs() > f64::from(i32::MAX) {
        return Err(format!("{ctx}: field `{key}` must be an integer"));
    }
    #[allow(clippy::cast_possible_truncation)]
    Ok(n as i32)
}

fn get_str<'a>(value: &'a Value, key: &str, ctx: &str) -> Result<&'a str, String> {
    get(value, key, ctx)?
        .as_str()
        .ok_or_else(|| format!("{ctx}: field `{key}` must be a string"))
}

fn get_bool(value: &Value, key: &str, ctx: &str) -> Result<bool, String> {
    get(value, key, ctx)?
        .as_bool()
        .ok_or_else(|| format!("{ctx}: field `{key}` must be a boolean"))
}

fn get_arr<'a>(value: &'a Value, key: &str, ctx: &str) -> Result<&'a [Value], String> {
    get(value, key, ctx)?
        .as_arr()
        .ok_or_else(|| format!("{ctx}: field `{key}` must be an array"))
}

fn vec3(value: &Value, key: &str, ctx: &str) -> Result<[f64; 3], String> {
    let v = get(value, key, ctx)?;
    Ok([
        get_f64(v, "x", ctx)?,
        get_f64(v, "y", ctx)?,
        get_f64(v, "z", ctx)?,
    ])
}

/// The Q3 detectors over one source keyframe. On any refusal the
/// key is dropped whole: a partially-drifted key is not data.
fn convert_key(
    raw: &Value,
    pose: &str,
    clip: &str,
    track: &str,
    index: usize,
    refusals: &mut Vec<Refusal>,
) -> Result<Option<PartKey>, String> {
    let ctx = format!("pose `{pose}` clip `{clip}` track `{track}` key {index}");
    let phase = get_f64(raw, "phase", &ctx)?;
    let ease = get_f64(raw, "ease", &ctx)?;
    let ease_back = get_f64(raw, "easeBack", &ctx)?;
    let pos = vec3(raw, "localPosition", &ctx)?;
    let euler = vec3(raw, "localEulerAngles", &ctx)?;
    let scale = vec3(raw, "localScale", &ctx)?;
    let uv_x = get_i32(raw, "uvX", &ctx)?;
    let uv_y = get_i32(raw, "uvY", &ctx)?;
    let mut bad = false;
    let mut refuse = |field: &str, value: f64, detector: &str, bad: &mut bool| {
        refusals.push(Refusal {
            pose: pose.to_string(),
            clip: clip.to_string(),
            track: track.to_string(),
            key_index: Some(index),
            field: field.to_string(),
            value: format!("{value}"),
            detector: detector.to_string(),
        });
        *bad = true;
    };
    for (field, value, range) in [
        ("phase", phase, (0.0, 1.0)),
        ("ease", ease, (0.0, 1.0)),
        ("easeBack", ease_back, (0.0, 2.0)),
    ] {
        if !value.is_finite() {
            refuse(field, value, "non-finite value", &mut bad);
        } else if value < range.0 || value > range.1 {
            refuse(
                field,
                value,
                "declared [Range] (SexPoseData.cs: phase/ease [0,1], easeBack [0,2])",
                &mut bad,
            );
        }
    }
    for (field, vec) in [
        ("localPosition", pos),
        ("localEulerAngles", euler),
        ("localScale", scale),
    ] {
        for (axis, value) in vec.iter().enumerate() {
            if !value.is_finite() {
                refuse(
                    &format!("{field}.{axis}"),
                    *value,
                    "non-finite value",
                    &mut bad,
                );
            }
        }
    }
    if !(0..GRID).contains(&uv_x) || !(0..GRID).contains(&uv_y) {
        refusals.push(Refusal {
            pose: pose.to_string(),
            clip: clip.to_string(),
            track: track.to_string(),
            key_index: Some(index),
            field: "uvCell".to_string(),
            value: format!("({uv_x}, {uv_y})"),
            detector: "cell outside the 32x32 sheet grid".to_string(),
        });
        bad = true;
    }
    if bad {
        return Ok(None);
    }
    Ok(Some(PartKey {
        phase,
        ease,
        ease_back,
        pos,
        euler_deg: euler,
        scale,
        uv_cell: Some((uv_x, uv_y)),
    }))
}

/// Convert one source part (a track) of a clip.
fn convert_track(
    raw: &Value,
    pose: &str,
    clip: &str,
    kind: TrackKind,
    refusals: &mut Vec<Refusal>,
    census: &mut (usize, usize),
) -> Result<Option<PartTrack>, String> {
    let part_id = get_i32(raw, "partId", "track")?;
    let label = get_str(raw, "label", "track")?.to_string();
    let track_type = get_i32(raw, "trackType", "track")?;
    let channel = match track_type {
        0 => TrackChannel::Trs,
        1 => TrackChannel::UvCell,
        other => {
            refusals.push(Refusal {
                pose: pose.to_string(),
                clip: clip.to_string(),
                track: label.clone(),
                key_index: None,
                field: "trackType".to_string(),
                value: format!("{other}"),
                detector: "unknown TrackType ordinal (0=Transform, 1=UvCell)".to_string(),
            });
            return Ok(None);
        }
    };
    let track_desc = format!("part {part_id} (`{label}`)");
    let raw_keys = get_arr(raw, "keyframes", "track")?;
    let mut keys = Vec::with_capacity(raw_keys.len());
    for (index, raw_key) in raw_keys.iter().enumerate() {
        census.0 += 1;
        if let Some(key) = convert_key(raw_key, pose, clip, &track_desc, index, refusals)? {
            census.1 += 1;
            keys.push(key);
        }
    }
    if keys.is_empty() {
        return Ok(None);
    }
    Ok(Some(PartTrack {
        part_id,
        label,
        channel,
        kind,
        cell_mode: CellMode::Stepped,
        keys,
    }))
}

fn convert_event_key(
    raw: &Value,
    pose: &str,
    clip: &str,
    index: usize,
    refusals: &mut Vec<Refusal>,
) -> Result<Option<EventKey>, String> {
    let ctx = format!("pose `{pose}` clip `{clip}` event {index}");
    let phase = get_f64(raw, "phase", &ctx)?;
    if !phase.is_finite() || !(0.0..=1.0).contains(&phase) {
        refusals.push(Refusal {
            pose: pose.to_string(),
            clip: clip.to_string(),
            track: "events".to_string(),
            key_index: Some(index),
            field: "phase".to_string(),
            value: format!("{phase}"),
            detector: "declared [Range] (EventKey.phase [0,1])".to_string(),
        });
        return Ok(None);
    }
    Ok(Some(EventKey {
        phase,
        kind: get_i32(raw, "type", &ctx)?,
        param: get_str(raw, "param", &ctx)?.to_string(),
        volume: get_f64(raw, "volume", &ctx)?,
    }))
}

/// Resolve a serialized loop length under the Q2 rule: a value
/// > 1 governs; ≤ 1 is unset and falls back.
fn resolve_loop(serialized: f64, fallback: u32, ctx: &str) -> Result<u32, String> {
    if serialized > 1.0 {
        if serialized != serialized.trunc() || serialized > f64::from(u32::MAX) {
            return Err(format!(
                "{ctx}: serialized loop length {serialized} is not a whole tick count"
            ));
        }
        #[allow(clippy::cast_possible_truncation)]
        Ok(serialized as u32)
    } else {
        Ok(fallback)
    }
}

/// Import one decoded `SexPoseData` value.
#[allow(clippy::too_many_lines)]
#[allow(clippy::cast_precision_loss)]
fn import_pose(
    raw: &Value,
    path_id: i32,
    refusals: &mut Vec<Refusal>,
) -> Result<(Vec<(String, String)>, Value), String> {
    let name = get_str(raw, "poseName", "pose")?.to_string();
    let ctx = format!("pose `{name}`");
    let flip_y = get_bool(raw, "flipY", &ctx)?;
    let female_ticks = resolve_loop(get_f64(raw, "femaleLoopLength", &ctx)?, 628, &ctx)?;
    let boy_ticks = resolve_loop(get_f64(raw, "boyLoopLength", &ctx)?, 1000, &ctx)?;
    let raw_parts = get_arr(raw, "parts", &ctx)?;
    let mut census = (0_usize, 0_usize);

    // Sheet part table, in source order; flip_of links an
    // F-prefixed label to the part named by the rest of the label.
    let labels: Vec<String> = raw_parts
        .iter()
        .map(|p| get_str(p, "label", "part").unwrap_or("").to_string())
        .collect();
    let mut sheet_parts = Vec::with_capacity(raw_parts.len());
    for (index, raw_part) in raw_parts.iter().enumerate() {
        let label = labels[index].clone();
        let flip_of = label
            .strip_prefix('F')
            .filter(|rest| labels.iter().any(|l| l == rest))
            .map(str::to_string);
        let home_cell = get_arr(raw_part, "keyframes", "part")?
            .first()
            .map(|k| {
                Ok::<(i32, i32), String>((
                    get_i32(k, "uvX", "part key")?,
                    get_i32(k, "uvY", "part key")?,
                ))
            })
            .transpose()?;
        sheet_parts.push(PartDef {
            part_id: get_i32(raw_part, "partId", "part")?,
            name: label,
            home_cell,
            pivot_milli: [0, 0],
            #[allow(clippy::cast_possible_truncation)]
            draw_order: index as i32,
            flip_of,
        });
    }
    let sheet = PartSheet {
        name: format!("{name} sheet"),
        // Per-part material texture identity is not carried in
        // SexPoseData (parts are scene meshes); the sheet records
        // the proven atlas geometry and names the gap rather than
        // inventing a texture. See the lane record.
        texture: "unresolved-part-atlas".to_string(),
        texture_size: [TEXTURE_SIZE, TEXTURE_SIZE],
        cell_size: [64, 64],
        ppu_milli: 100_000,
        parts: sheet_parts,
    };

    // Base clips: the pose's parts[] split by clock — female parts
    // (partId < 1000) on the female loop, boy rig parts
    // (partId >= 1000) on the boy loop (Q2).
    let mut female_tracks = Vec::new();
    let mut boy_tracks = Vec::new();
    for raw_part in raw_parts {
        let part_id = get_i32(raw_part, "partId", "part")?;
        let target = if part_id < 1000 {
            &mut female_tracks
        } else {
            &mut boy_tracks
        };
        if let Some(track) = convert_track(
            raw_part,
            &name,
            "base",
            TrackKind::Absolute,
            refusals,
            &mut census,
        )? {
            target.push(track);
        }
    }
    let mut clips = Vec::new();
    if !female_tracks.is_empty() {
        clips.push(PartClip {
            name: "base-female".to_string(),
            clock: Clock::new(ClockKind::FemaleLoop, female_ticks),
            tracks: female_tracks,
            events: vec![],
        });
    }
    if !boy_tracks.is_empty() {
        clips.push(PartClip {
            name: "base-boy".to_string(),
            clock: Clock::new(ClockKind::BoyLoop, boy_ticks),
            tracks: boy_tracks,
            events: vec![],
        });
    }

    // Boy actions: absolute tracks on the boy clock.
    for raw_action in get_arr(raw, "boyActions", &ctx)? {
        let action_name = get_str(raw_action, "actionName", "boy action")?.to_string();
        let mut tracks = Vec::new();
        for raw_part in get_arr(raw_action, "parts", "boy action")? {
            if let Some(track) = convert_track(
                raw_part,
                &name,
                &action_name,
                TrackKind::Absolute,
                refusals,
                &mut census,
            )? {
                tracks.push(track);
            }
        }
        clips.push(PartClip {
            name: action_name,
            clock: Clock::new(ClockKind::BoyLoop, boy_ticks),
            tracks,
            events: vec![],
        });
    }

    // Reaction clips: additive tracks, one-shot over durationFrames.
    for raw_clip in get_arr(raw, "clips", &ctx)? {
        let clip_name = get_str(raw_clip, "name", "clip")?.to_string();
        let duration = get_i32(raw_clip, "durationFrames", "clip")?;
        if duration < 1 {
            return Err(format!(
                "{ctx} clip `{clip_name}`: durationFrames {duration} < 1"
            ));
        }
        let mut tracks = Vec::new();
        for raw_part in get_arr(raw_clip, "parts", "clip")? {
            if let Some(track) = convert_track(
                raw_part,
                &name,
                &clip_name,
                TrackKind::Additive,
                refusals,
                &mut census,
            )? {
                tracks.push(track);
            }
        }
        let mut events = Vec::new();
        for (index, raw_event) in get_arr(raw_clip, "events", "clip")?.iter().enumerate() {
            if let Some(event) = convert_event_key(raw_event, &name, &clip_name, index, refusals)? {
                events.push(event);
            }
        }
        clips.push(PartClip {
            name: clip_name,
            clock: Clock::new(ClockKind::OneShot, duration as u32),
            tracks,
            events,
        });
    }

    // Pose-level event tracks.
    let mut event_tracks = Vec::new();
    for raw_track in get_arr(raw, "eventTracks", &ctx)? {
        let label = get_str(raw_track, "label", "event track")?.to_string();
        let clock_ordinal = get_i32(raw_track, "clock", "event track")?;
        let clock = match EventClock::from_ordinal(clock_ordinal) {
            Ok(clock) => clock,
            Err(_) => {
                refusals.push(Refusal {
                    pose: name.clone(),
                    clip: "eventTracks".to_string(),
                    track: label.clone(),
                    key_index: None,
                    field: "clock".to_string(),
                    value: format!("{clock_ordinal}"),
                    detector: "unknown SexEventClock ordinal".to_string(),
                });
                continue;
            }
        };
        let mut keys = Vec::new();
        for (index, raw_key) in get_arr(raw_track, "keys", "event track")?
            .iter()
            .enumerate()
        {
            if let Some(key) = convert_event_key(
                raw_key,
                &name,
                &format!("eventTracks[{label}]"),
                index,
                refusals,
            )? {
                keys.push(key);
            }
        }
        event_tracks.push(EventTrack { label, clock, keys });
    }

    let pose = PoseDocument {
        name: name.clone(),
        flip_y,
        sheet,
        clips,
        event_tracks,
    };
    let frozen = freeze_pose(&pose).map_err(|e| format!("{ctx}: freeze refused: {e}"))?;

    // Control gate: every boyActions set is 20 parts x 3 keys at
    // phases 0 / 500 / 1000 milli with ease 1000 milli, all kept.
    let mut control_keys = 0_usize;
    let mut control_exact = true;
    for clip in &frozen.clips {
        let is_action = raw
            .get("boyActions")
            .and_then(Value::as_arr)
            .is_some_and(|actions| {
                actions.iter().any(|a| {
                    a.get("actionName").and_then(Value::as_str) == Some(clip.name.as_str())
                })
            });
        if !is_action {
            continue;
        }
        if clip.tracks.len() != 20 {
            control_exact = false;
        }
        for track in &clip.tracks {
            if track.keys.len() != 3 {
                control_exact = false;
            }
            for (index, key) in track.keys.iter().enumerate() {
                control_keys += 1;
                let expected_phase = [0, 500, 1000][index.min(2)];
                if key.phase_milli != expected_phase || key.ease_milli != 1000 {
                    control_exact = false;
                }
            }
        }
    }

    let mut bindings = Vec::new();
    for raw_binding in get_arr(raw, "reactionBindings", &ctx)? {
        bindings.push((
            get_str(raw_binding, "trigger", "binding")?.to_string(),
            get_str(raw_binding, "clipName", "binding")?.to_string(),
        ));
    }
    let table = ReactionTable {
        pose: name.clone(),
        bindings,
    };

    let clip_reports: Vec<Value> = frozen
        .clips
        .iter()
        .map(|clip| {
            Value::Obj(vec![
                (
                    "clock".to_string(),
                    Value::Str(clip.clock.kind.tag().to_string()),
                ),
                (
                    "keys".to_string(),
                    Value::Num(clip.tracks.iter().map(|t| t.keys.len()).sum::<usize>() as f64),
                ),
                ("name".to_string(), Value::Str(clip.name.clone())),
                (
                    "tick_length".to_string(),
                    Value::Num(f64::from(clip.clock.tick_length)),
                ),
                ("tracks".to_string(), Value::Num(clip.tracks.len() as f64)),
            ])
        })
        .collect();
    let report = Value::Obj(vec![
        (
            "boy_actions_control".to_string(),
            Value::Obj(vec![
                ("checked_keys".to_string(), Value::Num(control_keys as f64)),
                ("exact".to_string(), Value::Bool(control_exact)),
            ]),
        ),
        ("clips".to_string(), Value::Arr(clip_reports)),
        ("flip_y".to_string(), Value::Bool(flip_y)),
        ("keys_in".to_string(), Value::Num(census.0 as f64)),
        ("keys_kept".to_string(), Value::Num(census.1 as f64)),
        ("name".to_string(), Value::Str(name.clone())),
        ("path_id".to_string(), Value::Num(f64::from(path_id))),
        (
            "sheet_parts".to_string(),
            Value::Num(frozen.sheet.parts.len() as f64),
        ),
    ]);
    if !control_exact {
        return Err(format!(
            "{ctx}: boyActions control gate FAILED ({control_keys} keys checked)"
        ));
    }
    Ok((
        vec![
            (format!("pose-{path_id}.json"), pose_document(&frozen)),
            (
                format!("reactions-{path_id}.json"),
                reaction_table_document(&table),
            ),
        ],
        report,
    ))
}

/// Run the import over a joined-values envelope (JSON text).
#[allow(clippy::cast_precision_loss)]
///
/// # Errors
///
/// A string naming the structural failure: unparseable input, no
/// `SexPoseData` objects, a missing field, a freeze refusal, or a
/// failed boyActions control gate.
pub fn run_import(input_text: &str) -> Result<ImportOutcome, String> {
    let parsed = json::parse(input_text).map_err(|e| format!("parse input: {e}"))?;
    let items = parsed
        .as_arr()
        .ok_or_else(|| "input must be an array of joined values".to_string())?;
    let mut poses: Vec<(i32, &Value)> = Vec::new();
    for item in items {
        let class = item.get("class").and_then(Value::as_str).unwrap_or("");
        if class.ends_with("SexPoseData") {
            let path_id = item
                .get("path_id")
                .and_then(Value::as_f64)
                .ok_or_else(|| "SexPoseData entry missing path_id".to_string())?;
            #[allow(clippy::cast_possible_truncation)]
            poses.push((path_id as i32, item));
        }
    }
    if poses.is_empty() {
        return Err("no SexPoseData objects in the input".to_string());
    }
    poses.sort_by_key(|(path_id, _)| *path_id);
    let mut files = Vec::new();
    let mut pose_reports = Vec::new();
    let mut refusals: Vec<Refusal> = Vec::new();
    for (path_id, item) in poses {
        let values = item
            .get("values")
            .ok_or_else(|| "SexPoseData entry missing values".to_string())?;
        let decoded = decode(values);
        let (pose_files, report) = import_pose(&decoded, path_id, &mut refusals)?;
        files.extend(pose_files);
        pose_reports.push(report);
    }
    let pose_count = pose_reports.len();
    let report = Value::Obj(vec![
        (
            "format".to_string(),
            Value::Str("sprite-part-import/1".to_string()),
        ),
        ("poses".to_string(), Value::Arr(pose_reports)),
        (
            "refusals".to_string(),
            Value::Arr(refusals.iter().map(Refusal::value).collect()),
        ),
        (
            "totals".to_string(),
            Value::Obj(vec![
                ("poses".to_string(), Value::Num(pose_count as f64)),
                ("refusals".to_string(), Value::Num(refusals.len() as f64)),
            ]),
        ),
    ]);
    Ok(ImportOutcome { files, report })
}
