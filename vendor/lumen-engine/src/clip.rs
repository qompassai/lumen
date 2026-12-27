//! The `torogao-motion-clip/2` validator and freeze pipeline
//! (M1 mechanism extract; specification of record:
//! `torogao-format`'s `FORMATS.md` registry entry for
//! `torogao-motion-clip/2`, with bounds from that crate's
//! `limits.rs`).
//!
//! A motion clip is a canonical JSON document: hand-authored
//! keys on integer frames, explicit Hermite tangents, pose
//! provenance, shader modules under a closed uniform contract,
//! and an append-only op log. A *working* document may carry
//! edit-time tangent modes; a *frozen* document carries a
//! freeze block whose SHA-256 covers the canonical form of the
//! document without it, and may not carry anything the freeze
//! was required to resolve.
//!
//! Checks run in specification order and stop at the first
//! failure, so the reported error is deterministic. Nothing is
//! repaired, dropped, or clamped here — invalid input is a
//! typed [`ClipError`] carrying the spec's `TG-CLIP-*` code
//! vocabulary.
//!
//! Bound resolution note (recorded for U1): where the task
//! brief's parenthetical bound list and the `/2` registry entry
//! differ, the stricter bound is enforced — channels use the
//! registry's 1 024 (stricter than 4 096), keys per channel use
//! the brief's 36 000 (stricter than the registry's 65 536),
//! and the clip range span is capped at 36 000 frames. The
//! magnitude cap (1e6) and the quaternion unit tolerance come
//! from the `limits.rs` table the registry points at.
//!
//! Exposure section (OpenToonz adaptation Item 1, Owner
//! ruling 2026-12-01): a document may carry an `exposure`
//! section — discrete exposure tracks (asset id + hold span
//! per cell) alongside the continuous channels, modelled by
//! the self-contained `lumen-exposure` crate. The section is
//! optional; its census (every track tiles the clip range
//! exactly — a gap or an overlap is a typed refusal) runs as
//! part of validation, so the freeze is gated on it. Documents
//! without the section are untouched by it.
//!
//! Segments annotation (motion-clip/2 registry amendment,
//! Owner ruling 2026-12-07): a document may also carry the
//! optional `segments` annotation — `{start, end, desc}`
//! entries tiling the clip range exactly, each carrying a
//! free-form description. The annotation is non-semantic: no
//! report field, key, or evaluation input reads it; the one
//! derived value it moves is the freeze digest, which covers
//! it like every other field. Its census runs as part of
//! validation, after the op log and before the freeze, so the
//! freeze is gated on it — the mirror image of the exposure
//! census above, which this core contributes and torogao
//! carries untouched. Documents without the field are
//! untouched by it.
//!
//! Shader Naga gate (clip-validator parity cure, 2026-12-20):
//! torogao-format's side of this contract has run its shader
//! modules through a full Naga parse + validation since its
//! rung H6, recording each module's SPIR-V hash in the freeze
//! block (`shader_spirv`). This core's validator historically
//! read shader source only through the `var<uniform>`
//! substring scan and the contract allowlists, so WGSL that
//! declared the right uniforms but did not parse — or did
//! not type-check — passed here while torogao refused it.
//! The cure brings this side to parity of rigour: after every
//! contract check (contract errors keep their codes and
//! precedence), each module's source is parsed and validated
//! by Naga under the same flags torogao uses, refusing as
//! `TG-CLIP-SHADER-NAGA`; the freeze records `shader_spirv`
//! exactly as torogao's does, and a frozen document carrying
//! the list is held to its exact reproduction. This is a
//! validation gate on the shared contract only — lumen still
//! compiles and executes no shaders; its renderer stays the
//! CPU sprite renderer and CPU composite graph.

use std::fmt;

use serde_json::Value;

use crate::canonical::{sha256_hex, to_canonical_json};

/// Maximum document size, in bytes (16 MiB). (limits table:
/// `INPUT_BYTES_MAX`.)
pub const DOCUMENT_BYTES_MAX: usize = 16_777_216;
/// Maximum clip name / field length, in bytes.
pub const NAME_BYTES_MAX: usize = 128;
/// Maximum channels in one clip (registry bound, stricter of
/// the two tables).
pub const CHANNELS_MAX: usize = 1024;
/// Maximum keys in one channel (brief bound, stricter of the
/// two tables).
pub const KEYS_PER_CHANNEL_MAX: usize = 36_000;
/// Maximum span of a clip's frame range, in frames.
pub const FRAMES_MAX: i64 = 36_000;
/// Maximum shader modules in one clip.
pub const SHADER_MODULES_MAX: usize = 32;
/// Maximum shader module source length, in bytes.
pub const SHADER_SOURCE_BYTES_MAX: usize = 262_144;
/// Maximum declared uniforms in one shader module.
pub const UNIFORMS_PER_MODULE_MAX: usize = 64;
/// Maximum op log entries in one clip.
pub const OP_LOG_MAX: usize = 100_000;
/// Maximum segment-annotation entries in one clip (registry
/// bound: `CLIP_SEGMENTS_MAX` in the spec's limits table).
pub const SEGMENTS_MAX: usize = 65_536;
/// Maximum segment-annotation description length, in bytes
/// (registry bound: `CLIP_SEGMENT_DESC_BYTES_MAX`, equal to
/// the timeline layer's description cap by specification).
pub const SEGMENT_DESC_BYTES_MAX: usize = 1024;
/// Maximum absolute value of any value/tangent component.
pub const VALUE_MAGNITUDE_MAX: f64 = 1e6;
/// A rotation key's quaternion must be unit within this
/// tolerance (evaluation normalizes; the format refuses
/// anything further from unit than this).
pub const QUAT_UNIT_TOLERANCE: f64 = 1e-3;

/// The format stamp. This constant is the one match site for
/// the token; every comparison goes through it.
pub const MOTION_CLIP_FORMAT: &str = "torogao-motion-clip/2";

/// The closed list of shader stage hooks, in the renderer's
/// composition order.
pub const SHADER_HOOKS: [&str; 3] = ["skinning_assist", "morph_assist", "post_skin_displacement"];

/// The key types: the craft vocabulary, stored as data.
pub const KEY_TYPES: [&str; 4] = ["keyframe", "breakdown", "moving_hold", "extreme"];

/// Tangent modes a document may name. Automatic modes are
/// edit-time only: a working document may carry them, a frozen
/// one may not.
pub const TANGENT_MODES: [&str; 6] = [
    "explicit",
    "free",
    "aligned",
    "vector",
    "auto",
    "auto_clamped",
];

/// A typed refusal from the motion-clip validator: a stable
/// `TG-CLIP-` code plus a human message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipError {
    code: &'static str,
    message: String,
}

impl ClipError {
    fn new(code: &'static str, message: impl Into<String>) -> ClipError {
        ClipError {
            code,
            message: message.into(),
        }
    }

    /// The stable machine-readable code (for example
    /// `TG-CLIP-FLOAT-FRAME`).
    pub fn code(&self) -> &'static str {
        self.code
    }

    /// The human-readable explanation.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for ClipError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ClipError {}

/// The result type every motion-clip operation returns.
pub type ClipResult<T> = Result<T, ClipError>;

/// What a successful validation established about the document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipReport {
    /// The clip's name.
    pub name: String,
    /// The target rig identity (lowercase hex SHA-256).
    pub rig: String,
    /// Frame-rate numerator.
    pub rate_num: u64,
    /// Frame-rate denominator.
    pub rate_den: u64,
    /// First frame of the clip range.
    pub range_start: i64,
    /// Last frame of the clip range.
    pub range_end: i64,
    /// The loop range, when the clip loops.
    pub loop_range: Option<(i64, i64)>,
    /// Channel count.
    pub channels: usize,
    /// Total key count across channels.
    pub keys: usize,
    /// Exposure track count (0 when the document carries no
    /// exposure section).
    pub exposure_tracks: usize,
    /// Total exposure cell count across tracks.
    pub exposure_cells: usize,
    /// Shader module names, in document order.
    pub shader_modules: Vec<String>,
    /// The freeze hash recorded by the document, when frozen.
    pub freeze_sha256: Option<String>,
    /// The freeze hash computed over the canonical form. For a
    /// frozen document this equals `freeze_sha256`; for a
    /// working document it is the hash a freeze would record.
    pub computed_sha256: String,
}

/// One key of a channel, in the typed model the evaluator
/// consumes. Components are f32 (the evaluator's arithmetic).
#[derive(Debug, Clone, PartialEq)]
pub struct Key {
    /// Integer frame inside the clip range.
    pub frame: i64,
    /// Value components: 1 (scalar), 3 (vec3), or 4 (quaternion).
    pub value: Vec<f32>,
    /// The interpolation mode of the segment this key opens:
    /// `step`, `linear`, or `cubic`. The final key's is `step`.
    pub interp: String,
    /// Hermite in-tangent, present exactly when the previous
    /// key's segment is cubic.
    pub in_tangent: Option<Vec<f32>>,
    /// Hermite out-tangent, present exactly when this key's
    /// segment is cubic.
    pub out_tangent: Option<Vec<f32>>,
}

/// One channel: a target plus its keys, in file order.
#[derive(Debug, Clone, PartialEq)]
pub struct Channel {
    /// Target kind: `joint`, `morph`, or `parameter`.
    pub kind: String,
    /// Target name (a joint, morph, or parameter id).
    pub name: String,
    /// Target property: `translation`/`rotation`/`scale` for a
    /// joint, `weight` for a morph, `value` for a parameter.
    pub property: String,
    /// Keys at strictly increasing frames.
    pub keys: Vec<Key>,
}

/// A validated motion-clip document in typed form.
#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    /// The clip's name.
    pub name: String,
    /// The target rig identity (lowercase hex SHA-256).
    pub rig: String,
    /// Frame-rate numerator.
    pub rate_num: u64,
    /// Frame-rate denominator.
    pub rate_den: u64,
    /// First frame of the clip range.
    pub range_start: i64,
    /// Last frame of the clip range.
    pub range_end: i64,
    /// The loop range, when the clip loops.
    pub loop_range: Option<(i64, i64)>,
    /// Channels in file order.
    pub channels: Vec<Channel>,
    /// Exposure tracks in file order (empty when the document
    /// carries no exposure section).
    pub exposure: Vec<lumen_exposure::ExposureTrack>,
    /// The freeze hash, when the document is frozen.
    pub freeze_sha256: Option<String>,
    /// SHA-256 of the canonical form (freeze block removed).
    pub computed_sha256: String,
    /// The canonical byte form (freeze block removed).
    pub canonical: String,
}

/// The canonical byte form of a motion-clip document: the
/// canonical JSON writer over the document with its freeze
/// block removed. The freeze hash covers exactly these bytes.
pub fn canonical_bytes(doc: &Value) -> String {
    let mut stripped = doc.clone();
    if let Some(object) = stripped.as_object_mut() {
        object.remove("freeze");
    }
    to_canonical_json(&stripped)
}

/// The freeze hash of a document: lowercase hex SHA-256 of its
/// canonical bytes.
pub fn freeze_hash(doc: &Value) -> String {
    sha256_hex(canonical_bytes(doc).as_bytes())
}

/// Validates a motion-clip document from its bytes and returns
/// the typed model. A document carrying a freeze block is held
/// to the frozen rules (resolution complete, hash reproduces);
/// one without, to the working rules.
pub fn parse_clip(bytes: &[u8]) -> ClipResult<Clip> {
    if bytes.len() > DOCUMENT_BYTES_MAX {
        return Err(ClipError::new(
            "TG-CLIP-TOO-LARGE",
            format!(
                "document is {} bytes, over the {DOCUMENT_BYTES_MAX} byte limit",
                bytes.len()
            ),
        ));
    }
    let doc: Value = serde_json::from_slice(bytes).map_err(|error| {
        ClipError::new("TG-CLIP-NOT-JSON", format!("document is not JSON: {error}"))
    })?;
    let report = validate_document(&doc)?;
    let channels = typed_channels(&doc)?;
    let exposure = lumen_exposure::tracks_from_document(&doc, report.range_start, report.range_end)
        .map_err(|error| ClipError::new(error.code(), error.message().to_string()))?;
    Ok(Clip {
        name: report.name,
        rig: report.rig,
        rate_num: report.rate_num,
        rate_den: report.rate_den,
        range_start: report.range_start,
        range_end: report.range_end,
        loop_range: report.loop_range,
        channels,
        exposure,
        freeze_sha256: report.freeze_sha256,
        computed_sha256: report.computed_sha256,
        canonical: canonical_bytes(&doc),
    })
}

/// Validates a motion-clip document from its bytes.
pub fn validate_clip(bytes: &[u8]) -> ClipResult<ClipReport> {
    if bytes.len() > DOCUMENT_BYTES_MAX {
        return Err(ClipError::new(
            "TG-CLIP-TOO-LARGE",
            format!(
                "document is {} bytes, over the {DOCUMENT_BYTES_MAX} byte limit",
                bytes.len()
            ),
        ));
    }
    let doc: Value = serde_json::from_slice(bytes).map_err(|error| {
        ClipError::new("TG-CLIP-NOT-JSON", format!("document is not JSON: {error}"))
    })?;
    validate_document(&doc)
}

/// Validates an already-parsed document (see [`validate_clip`]).
pub fn validate_document(doc: &Value) -> ClipResult<ClipReport> {
    let root = doc.as_object().ok_or_else(|| {
        ClipError::new("TG-CLIP-NOT-OBJECT", "the document root is not an object")
    })?;
    let frozen = root.contains_key("freeze");
    match root.get("format").and_then(Value::as_str) {
        Some(token) if token == MOTION_CLIP_FORMAT => {}
        Some(token) => {
            return Err(ClipError::new(
                "TG-CLIP-FORMAT",
                format!("format stamp is {token:?}, not {MOTION_CLIP_FORMAT:?}"),
            ));
        }
        None => {
            return Err(ClipError::new(
                "TG-CLIP-FORMAT",
                "the format field is missing or not a string",
            ));
        }
    }
    let name = required_string(root, "name", NAME_BYTES_MAX)?;
    let rig = required_string(root, "rig", 64)?;
    if !is_lower_hex(&rig, 64) {
        return Err(ClipError::new(
            "TG-CLIP-RIG-IDENTITY",
            "rig is not a 64-digit lowercase hex SHA-256 of the hierarchy definition",
        ));
    }
    let rate = required_object(root, "rate")?;
    let rate_num = required_positive_u64(rate, "num", "rate")?;
    let rate_den = required_positive_u64(rate, "den", "rate")?;
    let range = required_object(root, "range")?;
    let range_start = required_frame(range, "start", "range")?;
    let range_end = required_frame(range, "end", "range")?;
    if range_start < 0 || range_end < range_start {
        return Err(ClipError::new(
            "TG-CLIP-RANGE",
            format!("range {range_start}..={range_end} is empty or negative"),
        ));
    }
    if range_end - range_start > FRAMES_MAX {
        return Err(ClipError::new(
            "TG-CLIP-RANGE",
            format!(
                "range spans {} frames, over the {FRAMES_MAX} frame limit",
                range_end - range_start
            ),
        ));
    }
    let loop_range = validate_loop(root, range_start, range_end)?;
    let channels = required_array(root, "channels")?;
    if channels.is_empty() {
        return Err(ClipError::new(
            "TG-CLIP-CHANNELS-EMPTY",
            "the clip carries no channels",
        ));
    }
    if channels.len() > CHANNELS_MAX {
        return Err(ClipError::new(
            "TG-CLIP-TOO-MANY-CHANNELS",
            format!("{} channels, over the {CHANNELS_MAX} limit", channels.len()),
        ));
    }
    let mut parameters: Vec<String> = Vec::new();
    let mut seen_targets: Vec<(String, String, String)> = Vec::new();
    let mut total_keys = 0usize;
    for (index, channel) in channels.iter().enumerate() {
        total_keys += validate_channel(
            channel,
            index,
            range_start,
            range_end,
            frozen,
            &mut parameters,
            &mut seen_targets,
        )?;
    }
    let shader_modules = validate_shaders(root, &parameters)?;
    // The exposure census: every track tiles the clip range
    // exactly. This runs inside validation, so it gates the
    // freeze (freeze_document validates) as well as the parse.
    let exposure = lumen_exposure::tracks_from_document(doc, range_start, range_end)
        .map_err(|error| ClipError::new(error.code(), error.message().to_string()))?;
    let exposure_cells = exposure.iter().map(|track| track.cells.len()).sum();
    validate_op_log(root)?;
    // The segment-annotation census (registry amendment,
    // 2026-12-07): the spans must tile the clip range
    // exactly. This runs inside validation, after the op log
    // and before the freeze, so it gates the freeze as the
    // exposure census does. The census establishes only that
    // the annotation is well-formed; nothing downstream
    // reads it.
    if let Some(segments) = root.get("segments") {
        validate_segments(segments, range_start, range_end)?;
    }
    let freeze_sha256 = validate_freeze(root, doc, frozen)?;
    Ok(ClipReport {
        name,
        rig,
        rate_num,
        rate_den,
        range_start,
        range_end,
        loop_range,
        channels: channels.len(),
        keys: total_keys,
        exposure_tracks: exposure.len(),
        exposure_cells,
        shader_modules,
        freeze_sha256,
        computed_sha256: freeze_hash(doc),
    })
}

fn validate_loop(
    root: &serde_json::Map<String, Value>,
    range_start: i64,
    range_end: i64,
) -> ClipResult<Option<(i64, i64)>> {
    match root.get("loop") {
        None | Some(Value::Null) => Ok(None),
        Some(value) => {
            let object = value.as_object().ok_or_else(|| {
                ClipError::new("TG-CLIP-WRONG-TYPE", "loop is not an object or null")
            })?;
            let start = required_frame(object, "start", "loop")?;
            let end = required_frame(object, "end", "loop")?;
            if start < range_start || end > range_end || start >= end {
                return Err(ClipError::new(
                    "TG-CLIP-LOOP-RANGE",
                    format!(
                        "loop {start}..={end} is not a non-empty sub-range of \
                         {range_start}..={range_end}"
                    ),
                ));
            }
            Ok(Some((start, end)))
        }
    }
}

fn validate_shaders(
    root: &serde_json::Map<String, Value>,
    parameters: &[String],
) -> ClipResult<Vec<String>> {
    let mut shader_modules = Vec::new();
    if let Some(value) = root.get("shaders") {
        let modules = value
            .as_array()
            .ok_or_else(|| ClipError::new("TG-CLIP-WRONG-TYPE", "shaders is not an array"))?;
        if modules.len() > SHADER_MODULES_MAX {
            return Err(ClipError::new(
                "TG-CLIP-TOO-MANY-SHADERS",
                format!(
                    "{} shader modules, over the {SHADER_MODULES_MAX} limit",
                    modules.len()
                ),
            ));
        }
        for (index, module) in modules.iter().enumerate() {
            let module_name = validate_shader_module(module, index, parameters)?;
            if shader_modules.contains(&module_name) {
                return Err(ClipError::new(
                    "TG-CLIP-SHADER-NAME-DUP",
                    format!("shader module name {module_name:?} is used twice"),
                ));
            }
            shader_modules.push(module_name);
        }
    }
    Ok(shader_modules)
}

fn validate_op_log(root: &serde_json::Map<String, Value>) -> ClipResult<()> {
    let op_log = required_array(root, "op_log")?;
    if op_log.is_empty() {
        return Err(ClipError::new(
            "TG-CLIP-OPLOG-EMPTY",
            "the op log is empty; a clip carries its authoring provenance",
        ));
    }
    if op_log.len() > OP_LOG_MAX {
        return Err(ClipError::new(
            "TG-CLIP-OPLOG-TOO-LONG",
            format!(
                "{} op log entries, over the {OP_LOG_MAX} limit",
                op_log.len()
            ),
        ));
    }
    for (index, entry) in op_log.iter().enumerate() {
        let entry = entry.as_object().ok_or_else(|| {
            ClipError::new(
                "TG-CLIP-WRONG-TYPE",
                format!("op_log[{index}] is not an object"),
            )
        })?;
        let seq = entry.get("seq").and_then(Value::as_i64);
        if seq != i64::try_from(index).ok() {
            return Err(ClipError::new(
                "TG-CLIP-OPLOG-SEQ",
                format!("op_log[{index}] has seq {seq:?}, expected {index}"),
            ));
        }
        match entry.get("actor").and_then(Value::as_str) {
            Some("human") | Some("converter") | Some("agent") => {}
            _ => {
                return Err(ClipError::new(
                    "TG-CLIP-OPLOG-ACTOR",
                    format!("op_log[{index}] actor is not human, converter, or agent"),
                ));
            }
        }
        required_string(entry, "session", NAME_BYTES_MAX)
            .map_err(|error| prefix(error, &format!("op_log[{index}]")))?;
        required_string(entry, "op", NAME_BYTES_MAX)
            .map_err(|error| prefix(error, &format!("op_log[{index}]")))?;
    }
    Ok(())
}

/// The segment-annotation census (registry amendment,
/// 2026-12-07), ported from the spec implementation in
/// `torogao-format` — the same conditions, the same
/// `TG-CLIP-*` codes. The annotation is optional; when
/// present it must be a non-empty array of `{start, end,
/// desc}` entries whose spans tile the clip range exactly —
/// first span opens at the range start, each span opens
/// where the previous closed, the last closes at the range
/// end, and no span is empty or inverted (a one-frame range
/// carries exactly one span, itself one frame wide in the
/// degenerate sense: `start == end == range start`). A float
/// frame refuses with the format's own `TG-CLIP-FLOAT-FRAME`,
/// as everywhere. Descriptions are strings of at most
/// [`SEGMENT_DESC_BYTES_MAX`] bytes. The census derives
/// nothing: no report field, key, or evaluation input ever
/// reads the annotation.
fn validate_segments(segments: &Value, range_start: i64, range_end: i64) -> ClipResult<()> {
    let entries = segments
        .as_array()
        .ok_or_else(|| ClipError::new("TG-CLIP-WRONG-TYPE", "segments is not an array"))?;
    if entries.is_empty() {
        return Err(ClipError::new(
            "TG-CLIP-SEGMENTS-EMPTY",
            "the segments annotation is empty; omit the field instead",
        ));
    }
    if entries.len() > SEGMENTS_MAX {
        return Err(ClipError::new(
            "TG-CLIP-TOO-MANY-SEGMENTS",
            format!(
                "{} segment annotations, over the {SEGMENTS_MAX} limit",
                entries.len()
            ),
        ));
    }
    let degenerate = range_start == range_end;
    let mut expected_start = range_start;
    for (index, entry) in entries.iter().enumerate() {
        let context = format!("segments[{index}]");
        let entry = entry.as_object().ok_or_else(|| {
            ClipError::new("TG-CLIP-WRONG-TYPE", format!("{context} is not an object"))
        })?;
        let start = required_frame(entry, "start", &context)?;
        let end = required_frame(entry, "end", &context)?;
        if start != expected_start {
            let shape = if start > expected_start {
                format!("a gap: {expected_start}..{start} is covered by no segment")
            } else {
                format!("an overlap: the previous segment already covers frame {start}")
            };
            return Err(ClipError::new(
                "TG-CLIP-SEGMENT-TILING",
                format!("{context} opens at {start}, expected {expected_start}: {shape}"),
            ));
        }
        if end < start || (end == start && !(degenerate && entries.len() == 1)) {
            return Err(ClipError::new(
                "TG-CLIP-SEGMENT-TILING",
                format!("{context} span {start}..={end} is empty or inverted"),
            ));
        }
        if degenerate && entries.len() == 1 && end != range_end {
            return Err(ClipError::new(
                "TG-CLIP-SEGMENT-TILING",
                format!(
                    "{context} span {start}..={end} does not close on the one-frame range \
                     {range_start}..={range_end}"
                ),
            ));
        }
        match entry.get("desc") {
            Some(Value::String(text)) if text.len() <= SEGMENT_DESC_BYTES_MAX => {}
            Some(Value::String(text)) => {
                return Err(ClipError::new(
                    "TG-CLIP-SEGMENT-DESC",
                    format!(
                        "{context} desc is {} bytes, over the {SEGMENT_DESC_BYTES_MAX} limit",
                        text.len()
                    ),
                ));
            }
            Some(_) => {
                return Err(ClipError::new(
                    "TG-CLIP-SEGMENT-DESC",
                    format!("{context} desc is not a string"),
                ));
            }
            None => {
                return Err(ClipError::new(
                    "TG-CLIP-SEGMENT-DESC",
                    format!("{context} carries no desc"),
                ));
            }
        }
        expected_start = end;
    }
    if expected_start != range_end {
        return Err(ClipError::new(
            "TG-CLIP-SEGMENT-TILING",
            format!(
                "the segments end at {expected_start}, leaving the range end {range_end} uncovered"
            ),
        ));
    }
    Ok(())
}

fn validate_freeze(
    root: &serde_json::Map<String, Value>,
    doc: &Value,
    frozen: bool,
) -> ClipResult<Option<String>> {
    if !frozen {
        return Ok(None);
    }
    let freeze = required_object(root, "freeze")?;
    let recorded = required_string(freeze, "sha256", 64)?;
    if !is_lower_hex(&recorded, 64) {
        return Err(ClipError::new(
            "TG-CLIP-FREEZE-FIELD",
            "freeze.sha256 is not a 64-digit lowercase hex digest",
        ));
    }
    required_string(freeze, "compiler", NAME_BYTES_MAX).map_err(|error| prefix(error, "freeze"))?;
    required_string(freeze, "band", 64).map_err(|error| prefix(error, "freeze"))?;
    let computed = freeze_hash(doc);
    if computed != recorded {
        return Err(ClipError::new(
            "TG-CLIP-FREEZE-MISMATCH",
            format!(
                "freeze hash mismatch: recorded {recorded}, computed {computed} \
                 over the canonical form"
            ),
        ));
    }
    // The Naga gate's freeze half: a freeze block that
    // carries a `shader_spirv` list holds it to exact
    // reproduction from the shader sources (module names and
    // SPIR-V hashes, in document order), recomputed through
    // Naga end to end. A missing list is a legacy (pre-gate)
    // freeze and reads as before; a present one that does
    // not reproduce refuses.
    if let Some(recorded_spirv) = freeze.get("shader_spirv") {
        let expected = shader_spirv_field(doc)?;
        if expected.as_ref() != Some(recorded_spirv) {
            return Err(ClipError::new(
                "TG-CLIP-FREEZE-SPIRV-MISMATCH",
                "freeze.shader_spirv does not reproduce from the shader sources",
            ));
        }
    }
    Ok(Some(recorded))
}

/// Freezes a working document: validates it, refuses anything
/// the freeze must resolve (edit-time tangent modes), and
/// returns the document with its freeze block inserted. The
/// input is not mutated.
pub fn freeze_document(doc: &Value, compiler: &str, band: &str) -> ClipResult<Value> {
    let root = doc.as_object().ok_or_else(|| {
        ClipError::new("TG-CLIP-NOT-OBJECT", "the document root is not an object")
    })?;
    if root.contains_key("freeze") {
        return Err(ClipError::new(
            "TG-CLIP-ALREADY-FROZEN",
            "the document already carries a freeze block; edit a thawed copy",
        ));
    }
    validate_document(doc)?;
    if let Some(channels) = root.get("channels").and_then(Value::as_array) {
        for (index, channel) in channels.iter().enumerate() {
            if let Some(keys) = channel.get("keys").and_then(Value::as_array) {
                for (key_index, key) in keys.iter().enumerate() {
                    if let Some(mode) = key.get("tangent_mode").and_then(Value::as_str)
                        && mode != "explicit"
                    {
                        return Err(ClipError::new(
                            "TG-CLIP-UNRESOLVED-TANGENT",
                            format!(
                                "channel {index} key {key_index} carries edit-time \
                                     tangent mode {mode:?}; the freeze resolves every \
                                     mode to explicit tangents"
                            ),
                        ));
                    }
                }
            }
        }
    }
    let mut frozen_doc = doc.clone();
    let hash = freeze_hash(&frozen_doc);
    let mut freeze = serde_json::json!({
        "band": band,
        "compiler": compiler,
        "sha256": hash,
    });
    // The Naga gate's freeze half: a clip carrying shaders
    // freezes with each module's SPIR-V hash recorded in the
    // freeze block. The field is additive — the freeze hash
    // does not cover the freeze block, and shader-less
    // freezes are byte-identical to the pre-gate form.
    if let Some(entries) = shader_spirv_field(&frozen_doc)? {
        freeze
            .as_object_mut()
            .expect("the freeze block is an object")
            .insert("shader_spirv".to_string(), entries);
    }
    frozen_doc
        .as_object_mut()
        .expect("validated as an object")
        .insert("freeze".to_string(), freeze);
    validate_document(&frozen_doc)?;
    Ok(frozen_doc)
}

/// Builds the typed channel model from a validated document.
/// Only called after [`validate_document`] has passed, so the
/// shape reads below cannot fail on a validated document; any
/// surprise is a typed refusal, never a panic.
fn typed_channels(doc: &Value) -> ClipResult<Vec<Channel>> {
    let raw = doc
        .get("channels")
        .and_then(Value::as_array)
        .ok_or_else(|| ClipError::new("TG-CLIP-WRONG-TYPE", "channels is not an array"))?;
    let mut channels = Vec::with_capacity(raw.len());
    for raw_channel in raw {
        let target = raw_channel
            .get("target")
            .ok_or_else(|| ClipError::new("TG-CLIP-MISSING-FIELD", "channel target"))?;
        let text = |field: &str| -> ClipResult<String> {
            target
                .get(field)
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| {
                    ClipError::new(
                        "TG-CLIP-WRONG-TYPE",
                        format!("target.{field} is not a string"),
                    )
                })
        };
        let property = text("property")?;
        let mut keys = Vec::new();
        let raw_keys = raw_channel
            .get("keys")
            .and_then(Value::as_array)
            .ok_or_else(|| ClipError::new("TG-CLIP-WRONG-TYPE", "keys is not an array"))?;
        for raw_key in raw_keys {
            keys.push(typed_key(raw_key, &property)?);
        }
        channels.push(Channel {
            kind: text("kind")?,
            name: text("name")?,
            property,
            keys,
        });
    }
    Ok(channels)
}

fn typed_key(raw_key: &Value, property: &str) -> ClipResult<Key> {
    let frame = raw_key
        .get("frame")
        .and_then(Value::as_i64)
        .ok_or_else(|| ClipError::new("TG-CLIP-WRONG-TYPE", "key frame is not an integer"))?;
    let interp = raw_key
        .get("interp")
        .and_then(Value::as_str)
        .ok_or_else(|| ClipError::new("TG-CLIP-WRONG-TYPE", "key interp is not a string"))?
        .to_string();
    let value = raw_key
        .get("value")
        .ok_or_else(|| ClipError::new("TG-CLIP-MISSING-FIELD", "key value"))?;
    let components = |v: &Value| -> ClipResult<Vec<f32>> { value_components_typed(v, property) };
    Ok(Key {
        frame,
        value: components(value)?,
        interp,
        in_tangent: match raw_key.get("in_tangent") {
            Some(t) => Some(components(t)?),
            None => None,
        },
        out_tangent: match raw_key.get("out_tangent") {
            Some(t) => Some(components(t)?),
            None => None,
        },
    })
}

fn value_components_typed(value: &Value, property: &str) -> ClipResult<Vec<f32>> {
    if value_components(property) == 0 {
        let number = value
            .as_f64()
            .ok_or_else(|| ClipError::new("TG-CLIP-VALUE-SHAPE", "scalar value is not a number"))?;
        return Ok(vec![number as f32]);
    }
    let items = value
        .as_array()
        .ok_or_else(|| ClipError::new("TG-CLIP-VALUE-SHAPE", "vector value is not an array"))?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let number = item.as_f64().ok_or_else(|| {
            ClipError::new("TG-CLIP-VALUE-SHAPE", "vector component is not a number")
        })?;
        out.push(number as f32);
    }
    Ok(out)
}

fn prefix(error: ClipError, context: &str) -> ClipError {
    ClipError::new(error.code, format!("{context}: {}", error.message))
}

fn is_lower_hex(text: &str, digits: usize) -> bool {
    text.len() == digits
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn required_object<'a>(
    parent: &'a serde_json::Map<String, Value>,
    field: &str,
) -> ClipResult<&'a serde_json::Map<String, Value>> {
    match parent.get(field) {
        Some(Value::Object(object)) => Ok(object),
        Some(_) => Err(ClipError::new(
            "TG-CLIP-WRONG-TYPE",
            format!("{field} is not an object"),
        )),
        None => Err(ClipError::new(
            "TG-CLIP-MISSING-FIELD",
            format!("required field {field} is missing"),
        )),
    }
}

fn required_array<'a>(
    parent: &'a serde_json::Map<String, Value>,
    field: &str,
) -> ClipResult<&'a Vec<Value>> {
    match parent.get(field) {
        Some(Value::Array(items)) => Ok(items),
        Some(_) => Err(ClipError::new(
            "TG-CLIP-WRONG-TYPE",
            format!("{field} is not an array"),
        )),
        None => Err(ClipError::new(
            "TG-CLIP-MISSING-FIELD",
            format!("required field {field} is missing"),
        )),
    }
}

fn required_string(
    parent: &serde_json::Map<String, Value>,
    field: &str,
    max_bytes: usize,
) -> ClipResult<String> {
    match parent.get(field) {
        Some(Value::String(text)) => {
            if text.is_empty() {
                Err(ClipError::new(
                    "TG-CLIP-MISSING-FIELD",
                    format!("{field} is empty"),
                ))
            } else if text.len() > max_bytes {
                Err(ClipError::new(
                    "TG-CLIP-FIELD-TOO-LONG",
                    format!(
                        "{field} is {} bytes, over the {max_bytes} limit",
                        text.len()
                    ),
                ))
            } else {
                Ok(text.clone())
            }
        }
        Some(_) => Err(ClipError::new(
            "TG-CLIP-WRONG-TYPE",
            format!("{field} is not a string"),
        )),
        None => Err(ClipError::new(
            "TG-CLIP-MISSING-FIELD",
            format!("required field {field} is missing"),
        )),
    }
}

fn required_positive_u64(
    parent: &serde_json::Map<String, Value>,
    field: &str,
    context: &str,
) -> ClipResult<u64> {
    match parent.get(field) {
        Some(value) => match value.as_u64() {
            Some(number) if number > 0 => Ok(number),
            _ => Err(ClipError::new(
                "TG-CLIP-RATE",
                format!("{context}.{field} is not a positive integer"),
            )),
        },
        None => Err(ClipError::new(
            "TG-CLIP-MISSING-FIELD",
            format!("required field {context}.{field} is missing"),
        )),
    }
}

/// Reads an integer frame. A float frame — even an integral
/// one — is the typed refusal the format exists to make: time
/// is integer frames.
fn required_frame(
    parent: &serde_json::Map<String, Value>,
    field: &str,
    context: &str,
) -> ClipResult<i64> {
    match parent.get(field) {
        Some(value) => {
            if let Some(frame) = value.as_i64() {
                Ok(frame)
            } else if let Some(frame) = value.as_u64() {
                i64::try_from(frame).map_err(|_| {
                    ClipError::new(
                        "TG-CLIP-FRAME-OUT-OF-RANGE",
                        format!("{context}.{field} exceeds the integer frame range"),
                    )
                })
            } else if value.is_f64() {
                Err(ClipError::new(
                    "TG-CLIP-FLOAT-FRAME",
                    format!("{context}.{field} is a float; frames are integers"),
                ))
            } else {
                Err(ClipError::new(
                    "TG-CLIP-WRONG-TYPE",
                    format!("{context}.{field} is not an integer frame"),
                ))
            }
        }
        None => Err(ClipError::new(
            "TG-CLIP-MISSING-FIELD",
            format!("required field {context}.{field} is missing"),
        )),
    }
}

/// The shape a value (or tangent) must have for a property:
/// its component count, or 0 for a scalar.
fn value_components(property: &str) -> usize {
    match property {
        "translation" | "scale" => 3,
        "rotation" => 4,
        _ => 0,
    }
}

/// Checks one value against its property's shape: finite
/// components within the magnitude cap, and a rotation value
/// is never the zero quaternion and is unit within tolerance.
fn validate_value(value: &Value, property: &str, context: &str) -> ClipResult<()> {
    validate_components(value, property, context, true)
}

/// Checks one tangent: same shape/finiteness/magnitude rules
/// and the zero-quaternion refusal, but no unit-norm rule —
/// a tangent is a derivative, not a rotation.
fn validate_tangent(value: &Value, property: &str, context: &str) -> ClipResult<()> {
    validate_components(value, property, context, false)
}

fn validate_components(
    value: &Value,
    property: &str,
    context: &str,
    unit_norm: bool,
) -> ClipResult<()> {
    let components = value_components(property);
    if components == 0 {
        return match value.as_f64() {
            Some(number) if number.is_finite() && number.abs() <= VALUE_MAGNITUDE_MAX => Ok(()),
            Some(number) if number.is_finite() => Err(ClipError::new(
                "TG-CLIP-MAGNITUDE",
                format!("{context} component exceeds the {VALUE_MAGNITUDE_MAX} magnitude cap"),
            )),
            Some(_) => Err(ClipError::new(
                "TG-CLIP-NONFINITE",
                format!("{context} is not finite"),
            )),
            None => Err(ClipError::new(
                "TG-CLIP-VALUE-SHAPE",
                format!("{context} is not a scalar number"),
            )),
        };
    }
    let items = value.as_array().ok_or_else(|| {
        ClipError::new(
            "TG-CLIP-VALUE-SHAPE",
            format!("{context} is not an array of {components} numbers"),
        )
    })?;
    if items.len() != components {
        return Err(ClipError::new(
            "TG-CLIP-VALUE-SHAPE",
            format!(
                "{context} has {} components, expected {components}",
                items.len()
            ),
        ));
    }
    let mut norm_sq = 0.0f64;
    for item in items {
        match item.as_f64() {
            Some(number) if number.is_finite() && number.abs() <= VALUE_MAGNITUDE_MAX => {
                norm_sq += number * number;
            }
            Some(number) if number.is_finite() => {
                return Err(ClipError::new(
                    "TG-CLIP-MAGNITUDE",
                    format!("{context} component exceeds the {VALUE_MAGNITUDE_MAX} magnitude cap"),
                ));
            }
            Some(_) => {
                return Err(ClipError::new(
                    "TG-CLIP-NONFINITE",
                    format!("{context} carries a non-finite component"),
                ));
            }
            None => {
                return Err(ClipError::new(
                    "TG-CLIP-VALUE-SHAPE",
                    format!("{context} carries a non-number component"),
                ));
            }
        }
    }
    if property == "rotation" {
        if norm_sq == 0.0 {
            return Err(ClipError::new(
                "TG-CLIP-ZERO-QUATERNION",
                format!("{context} is the zero quaternion"),
            ));
        }
        if unit_norm && (norm_sq.sqrt() - 1.0).abs() > QUAT_UNIT_TOLERANCE {
            return Err(ClipError::new(
                "TG-CLIP-QUATERNION-NORM",
                format!(
                    "{context} quaternion norm {} is outside the {QUAT_UNIT_TOLERANCE} \
                     unit tolerance",
                    norm_sq.sqrt()
                ),
            ));
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn validate_channel(
    channel: &Value,
    index: usize,
    range_start: i64,
    range_end: i64,
    frozen: bool,
    parameters: &mut Vec<String>,
    seen_targets: &mut Vec<(String, String, String)>,
) -> ClipResult<usize> {
    let context = format!("channel {index}");
    let channel = channel.as_object().ok_or_else(|| {
        ClipError::new("TG-CLIP-WRONG-TYPE", format!("{context} is not an object"))
    })?;
    let target = required_object(channel, "target").map_err(|error| prefix(error, &context))?;
    let kind = required_string(target, "kind", 16).map_err(|error| prefix(error, &context))?;
    let target_name =
        required_string(target, "name", NAME_BYTES_MAX).map_err(|error| prefix(error, &context))?;
    let property =
        required_string(target, "property", 16).map_err(|error| prefix(error, &context))?;
    let property_ok = match kind.as_str() {
        "joint" => matches!(property.as_str(), "translation" | "rotation" | "scale"),
        "morph" => property == "weight",
        "parameter" => property == "value",
        _ => {
            return Err(ClipError::new(
                "TG-CLIP-TARGET",
                format!("{context} target kind {kind:?} is not joint, morph, or parameter"),
            ));
        }
    };
    if !property_ok {
        return Err(ClipError::new(
            "TG-CLIP-TARGET",
            format!("{context} property {property:?} does not belong to kind {kind:?}"),
        ));
    }
    let identity = (kind.clone(), target_name.clone(), property.clone());
    if seen_targets.contains(&identity) {
        return Err(ClipError::new(
            "TG-CLIP-DUP-CHANNEL",
            format!("{context} duplicates the channel for {kind} {target_name} {property}"),
        ));
    }
    seen_targets.push(identity);
    if kind == "parameter" {
        parameters.push(target_name.clone());
    }
    let keys = required_array(channel, "keys").map_err(|error| prefix(error, &context))?;
    if keys.is_empty() {
        return Err(ClipError::new(
            "TG-CLIP-KEYS-EMPTY",
            format!("{context} carries no keys"),
        ));
    }
    if keys.len() > KEYS_PER_CHANNEL_MAX {
        return Err(ClipError::new(
            "TG-CLIP-TOO-MANY-KEYS",
            format!(
                "{context} carries {} keys, over the {KEYS_PER_CHANNEL_MAX} limit",
                keys.len()
            ),
        ));
    }
    let interps = validate_interps(keys, &context)?;
    validate_keys(
        keys,
        &context,
        &property,
        &interps,
        range_start,
        range_end,
        frozen,
    )?;
    Ok(keys.len())
}

fn validate_interps(keys: &[Value], context: &str) -> ClipResult<Vec<String>> {
    let mut interps: Vec<String> = Vec::with_capacity(keys.len());
    for (key_index, key) in keys.iter().enumerate() {
        let key = key.as_object().ok_or_else(|| {
            ClipError::new(
                "TG-CLIP-WRONG-TYPE",
                format!("{context} key {key_index} is not an object"),
            )
        })?;
        match key.get("interp").and_then(Value::as_str) {
            Some(mode @ ("step" | "linear" | "cubic")) => interps.push(mode.to_string()),
            Some(other) => {
                return Err(ClipError::new(
                    "TG-CLIP-INTERP",
                    format!(
                        "{context} key {key_index} interp {other:?} is not step, linear, or cubic"
                    ),
                ));
            }
            None => {
                return Err(ClipError::new(
                    "TG-CLIP-INTERP",
                    format!("{context} key {key_index} carries no interp mode"),
                ));
            }
        }
    }
    if interps[keys.len() - 1] != "step" {
        return Err(ClipError::new(
            "TG-CLIP-INTERP",
            format!(
                "{context} final key opens no segment; its interp must be step, not {:?}",
                interps[keys.len() - 1]
            ),
        ));
    }
    Ok(interps)
}

#[allow(clippy::too_many_arguments)]
fn validate_keys(
    keys: &[Value],
    context: &str,
    property: &str,
    interps: &[String],
    range_start: i64,
    range_end: i64,
    frozen: bool,
) -> ClipResult<()> {
    let mut previous_frame: Option<i64> = None;
    for (key_index, key) in keys.iter().enumerate() {
        let key_context = format!("{context} key {key_index}");
        let key = key
            .as_object()
            .expect("keys were checked as objects by validate_interps");
        let frame = required_frame(key, "frame", &key_context)?;
        if frame < range_start || frame > range_end {
            return Err(ClipError::new(
                "TG-CLIP-FRAME-OUT-OF-RANGE",
                format!("{key_context} frame {frame} is outside {range_start}..={range_end}"),
            ));
        }
        if let Some(previous) = previous_frame
            && frame <= previous
        {
            return Err(ClipError::new(
                "TG-CLIP-FRAME-ORDER",
                format!("{key_context} frame {frame} does not strictly follow {previous}"),
            ));
        }
        previous_frame = Some(frame);
        let value = key.get("value").ok_or_else(|| {
            ClipError::new(
                "TG-CLIP-MISSING-FIELD",
                format!("{key_context} carries no value"),
            )
        })?;
        validate_value(value, property, &key_context)?;
        validate_tangents(key, &key_context, property, interps, key_index)?;
        validate_key_metadata(key, &key_context, frozen)?;
    }
    Ok(())
}

fn validate_tangents(
    key: &serde_json::Map<String, Value>,
    key_context: &str,
    property: &str,
    interps: &[String],
    key_index: usize,
) -> ClipResult<()> {
    // A key's out-tangent belongs to the segment it opens; its
    // in-tangent to the segment the previous key opened.
    // Presence anywhere else is stray data.
    let needs_out = interps[key_index] == "cubic";
    let needs_in = key_index > 0 && interps[key_index - 1] == "cubic";
    for (field, needed) in [("in_tangent", needs_in), ("out_tangent", needs_out)] {
        match (key.get(field), needed) {
            (Some(tangent), true) => {
                validate_tangent(tangent, property, &format!("{key_context} {field}"))?;
            }
            (Some(_), false) => {
                return Err(ClipError::new(
                    "TG-CLIP-TANGENT-STRAY",
                    format!("{key_context} carries a {field} no cubic segment uses"),
                ));
            }
            (None, true) => {
                return Err(ClipError::new(
                    "TG-CLIP-TANGENT-MISSING",
                    format!("{key_context} is missing its {field} for a cubic segment"),
                ));
            }
            (None, false) => {}
        }
    }
    Ok(())
}

fn validate_key_metadata(
    key: &serde_json::Map<String, Value>,
    key_context: &str,
    frozen: bool,
) -> ClipResult<()> {
    if let Some(mode) = key.get("tangent_mode") {
        let mode = mode.as_str().ok_or_else(|| {
            ClipError::new(
                "TG-CLIP-WRONG-TYPE",
                format!("{key_context} tangent_mode is not a string"),
            )
        })?;
        if !TANGENT_MODES.contains(&mode) {
            return Err(ClipError::new(
                "TG-CLIP-TANGENT-MODE",
                format!("{key_context} tangent_mode {mode:?} is not a known mode"),
            ));
        }
        if frozen && mode != "explicit" {
            return Err(ClipError::new(
                "TG-CLIP-UNRESOLVED-TANGENT",
                format!(
                    "{key_context} carries edit-time tangent mode {mode:?} in a frozen \
                     document; the freeze resolves every mode to explicit tangents"
                ),
            ));
        }
    }
    if let Some(key_type) = key.get("key_type") {
        match key_type.as_str() {
            Some(kind) if KEY_TYPES.contains(&kind) => {}
            _ => {
                return Err(ClipError::new(
                    "TG-CLIP-KEY-TYPE",
                    format!(
                        "{key_context} key_type is not keyframe, breakdown, moving_hold, \
                         or extreme"
                    ),
                ));
            }
        }
    }
    if let Some(easing) = key.get("easing")
        && easing.as_str().is_none()
    {
        return Err(ClipError::new(
            "TG-CLIP-WRONG-TYPE",
            format!("{key_context} easing provenance is not a string"),
        ));
    }
    if let Some(pose_ref) = key.get("pose_ref") {
        let pose_ref = pose_ref.as_object().ok_or_else(|| {
            ClipError::new(
                "TG-CLIP-WRONG-TYPE",
                format!("{key_context} pose_ref is not an object"),
            )
        })?;
        required_string(pose_ref, "pose", NAME_BYTES_MAX)
            .map_err(|error| prefix(error, key_context))?;
        match pose_ref.get("blend").and_then(Value::as_f64) {
            Some(blend) if blend.is_finite() && (0.0..=1.0).contains(&blend) => {}
            _ => {
                return Err(ClipError::new(
                    "TG-CLIP-POSE-REF",
                    format!("{key_context} pose_ref.blend is not a number in 0..=1"),
                ));
            }
        }
    }
    Ok(())
}

/// The WGSL identifier a contract name is declared under:
/// `param:Desire` is written `param_Desire`; every other
/// contract name is already an identifier.
fn wgsl_identifier(contract_name: &str) -> String {
    contract_name.replace(':', "_")
}

/// Scans WGSL source for `var<uniform>` declarations and
/// returns the declared identifiers, in source order.
fn wgsl_uniform_identifiers(source: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = source;
    while let Some(position) = rest.find("var<uniform>") {
        let after = &rest[position + "var<uniform>".len()..];
        let name: String = after
            .trim_start()
            .chars()
            .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
            .collect();
        if !name.is_empty() {
            found.push(name);
        }
        rest = after;
    }
    found
}

/// Parses WGSL source with Naga and validates the module.
/// The pre-gate validator read shader source only through
/// the `var<uniform>` substring scan, so WGSL that declared
/// the right uniforms but did not parse — or did not
/// type-check — passed. A Naga refusal is the typed refusal
/// `TG-CLIP-SHADER-NAGA`, carrying Naga's diagnostic.
fn naga_validate(source: &str) -> ClipResult<(naga::Module, naga::valid::ModuleInfo)> {
    let module = naga::front::wgsl::parse_str(source).map_err(|error| {
        ClipError::new(
            "TG-CLIP-SHADER-NAGA",
            format!("shader source does not parse as WGSL: {error}"),
        )
    })?;
    // The validator runs with every flag except BINDINGS and
    // STRUCT_LAYOUTS — the same set torogao-format uses, for
    // the same reason: those two measure deployment
    // properties this format deliberately does not carry in
    // source. A module's uniforms are bound by name under the
    // closed contract (the renderer assigns groups and
    // bindings at composition), and host-shareable buffer
    // layout is a property of the composed pipeline, not of a
    // source fragment. Under all() the contract's golden
    // module itself refuses — `tick` has no binding
    // (BINDINGS) and `array<f32, 32>` is not a host-shareable
    // uniform stride (STRUCT_LAYOUTS) — while the semantic
    // flags (expressions, blocks, control-flow uniformity,
    // constants) accept it. (SPIR-V emission determinism is
    // pinned separately, in `spirv_options`: naga's default
    // writer flags are profile-dependent.)
    let flags = naga::valid::ValidationFlags::all()
        - naga::valid::ValidationFlags::BINDINGS
        - naga::valid::ValidationFlags::STRUCT_LAYOUTS;
    let info = naga::valid::Validator::new(flags, naga::valid::Capabilities::all())
        .validate(&module)
        .map_err(|error| {
            ClipError::new(
                "TG-CLIP-SHADER-NAGA",
                format!("shader source fails Naga validation: {error}"),
            )
        })?;
    Ok((module, info))
}

/// The SPIR-V writer options the freeze hash is defined
/// over. Never `Options::default()` alone: naga 30.0.2's
/// default adds `WriterFlags::DEBUG` only when the consuming
/// binary is compiled with debug assertions (naga's
/// `back/spv/mod.rs`, `impl Default for Options`), so the
/// default stream differs by build profile — the DEBUG
/// stream carries `OpName` words the other lacks (301 vs
/// 262 words on the frozen golden module) and the two
/// streams hash differently. That was the recurring
/// `TG-CLIP-FREEZE-SPIRV-MISMATCH` failure: torogao-format
/// recorded its golden from a debug-assertions build, and
/// every release-profile gate here emitted the other
/// stream. The freeze contract is cross-profile, so the
/// flags are pinned in both profiles.
///
/// Pin direction: this core first pinned DEBUG set,
/// matching the golden torogao-format had originally
/// recorded from a debug-assertions build (the 301-word
/// stream, `0ce49337…`); torogao's own golden of record
/// is the plain stream (`d030b3ae…`), and the Owner's
/// 2026-12-27 unification ruling made DEBUG-off the
/// estate form in both trees. The pin therefore removes
/// DEBUG in every profile, and the golden stream here is
/// the plain 262-word stream — verified word-for-word
/// identical to the stream torogao-format emits
/// (spirv-unify lane, 2026-12-27).
fn spirv_options() -> naga::back::spv::Options<'static> {
    let mut options = naga::back::spv::Options::default();
    options.flags.remove(naga::back::spv::WriterFlags::DEBUG);
    options
}

/// The SPIR-V hash of one shader module's source: Naga parse
/// and validation, SPIR-V emission by the pinned writer
/// (naga 30.0.2, pinned options — see `spirv_options`), and
/// the SHA-256 of the emitted words as a little-endian u32
/// byte stream. The hash is defined only across that pinned
/// writer version; a Naga upgrade is a format event (the
/// registry entry for `torogao-motion-clip/2`), on either
/// engine's side.
pub fn shader_spirv_sha256(source: &str) -> ClipResult<String> {
    let (module, info) = naga_validate(source)?;
    let words =
        naga::back::spv::write_vec(&module, &info, &spirv_options(), None).map_err(|error| {
            ClipError::new(
                "TG-CLIP-SHADER-NAGA",
                format!("SPIR-V emission failed: {error}"),
            )
        })?;
    let mut bytes = Vec::with_capacity(words.len() * 4);
    for word in words {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    Ok(sha256_hex(&bytes))
}

/// The `shader_spirv` freeze field for a document: one
/// `{module, sha256}` record per shader module, in document
/// order, or `None` when the clip carries no shader modules.
fn shader_spirv_field(doc: &Value) -> ClipResult<Option<Value>> {
    let Some(modules) = doc.get("shaders").and_then(Value::as_array) else {
        return Ok(None);
    };
    if modules.is_empty() {
        return Ok(None);
    }
    let mut entries = Vec::with_capacity(modules.len());
    for (index, module) in modules.iter().enumerate() {
        let context = format!("shader module {index}");
        let module = module.as_object().ok_or_else(|| {
            ClipError::new("TG-CLIP-WRONG-TYPE", format!("{context} is not an object"))
        })?;
        let name = required_string(module, "name", NAME_BYTES_MAX)
            .map_err(|error| prefix(error, &context))?;
        let source = required_string(module, "source", SHADER_SOURCE_BYTES_MAX)
            .map_err(|error| prefix(error, &context))?;
        entries.push(serde_json::json!({
            "module": name,
            "sha256": shader_spirv_sha256(&source)?,
        }));
    }
    Ok(Some(Value::Array(entries)))
}

fn validate_shader_module(
    module: &Value,
    index: usize,
    parameters: &[String],
) -> ClipResult<String> {
    let context = format!("shader module {index}");
    let module = module.as_object().ok_or_else(|| {
        ClipError::new("TG-CLIP-WRONG-TYPE", format!("{context} is not an object"))
    })?;
    let name =
        required_string(module, "name", NAME_BYTES_MAX).map_err(|error| prefix(error, &context))?;
    let hook = required_string(module, "hook", 32).map_err(|error| prefix(error, &context))?;
    if !SHADER_HOOKS.contains(&hook.as_str()) {
        return Err(ClipError::new(
            "TG-CLIP-HOOK",
            format!("{context} hook {hook:?} is not one of the closed stage hooks"),
        ));
    }
    let source = required_string(module, "source", SHADER_SOURCE_BYTES_MAX)
        .map_err(|error| prefix(error, &context))?;
    let uniforms = required_array(module, "uniforms").map_err(|error| prefix(error, &context))?;
    if uniforms.len() > UNIFORMS_PER_MODULE_MAX {
        return Err(ClipError::new(
            "TG-CLIP-TOO-MANY-UNIFORMS",
            format!(
                "{context} declares {} uniforms, over the {UNIFORMS_PER_MODULE_MAX} limit",
                uniforms.len()
            ),
        ));
    }
    let mut declared: Vec<String> = Vec::new();
    for (uniform_index, uniform) in uniforms.iter().enumerate() {
        let uniform_context = format!("{context} uniform {uniform_index}");
        let uniform = uniform.as_object().ok_or_else(|| {
            ClipError::new(
                "TG-CLIP-WRONG-TYPE",
                format!("{uniform_context} is not an object"),
            )
        })?;
        let uniform_name = required_string(uniform, "name", NAME_BYTES_MAX)
            .map_err(|error| prefix(error, &uniform_context))?;
        let uniform_type = required_string(uniform, "type", 16)
            .map_err(|error| prefix(error, &uniform_context))?;
        validate_uniform(
            &uniform_context,
            &uniform_name,
            &uniform_type,
            &hook,
            parameters,
        )?;
        declared.push(wgsl_identifier(&uniform_name));
    }
    for identifier in wgsl_uniform_identifiers(&source) {
        if !declared.contains(&identifier) {
            return Err(ClipError::new(
                "TG-CLIP-UNDECLARED-UNIFORM",
                format!(
                    "{context} WGSL declares uniform {identifier:?} that its contract does not"
                ),
            ));
        }
    }
    // The Naga gate, after every contract check above
    // (contract errors keep their codes and precedence): Naga
    // parses and validates the source itself, so WGSL that
    // merely declares the right uniforms but does not parse
    // or type-check refuses here — the same final step
    // torogao-format runs on the shared contract.
    naga_validate(&source).map_err(|error| prefix(error, &context))?;
    Ok(name)
}

fn validate_uniform(
    context: &str,
    uniform_name: &str,
    uniform_type: &str,
    hook: &str,
    parameters: &[String],
) -> ClipResult<()> {
    // The wall-clock lint runs before the allowlist: a
    // time-shaped input under any renaming is a refusal.
    // Parameter inputs are clip data by construction and are
    // not linted.
    let lowered = uniform_name.to_ascii_lowercase();
    if !lowered.starts_with("param:")
        && (lowered.contains("time")
            || lowered.contains("clock")
            || lowered.contains("elapsed")
            || lowered.contains("wall"))
    {
        return Err(ClipError::new(
            "TG-CLIP-WALLCLOCK-UNIFORM",
            format!(
                "{context} names a wall-clock-shaped input {uniform_name:?}; the only \
                 time a module may read is the integer tick"
            ),
        ));
    }
    let allowed = match uniform_name {
        "tick" => {
            if uniform_type != "u32" {
                return Err(ClipError::new(
                    "TG-CLIP-TICK-TYPE",
                    format!("{context} declares tick as {uniform_type:?}; the tick is a u32"),
                ));
            }
            true
        }
        "joint_matrices" => {
            matches!(hook, "skinning_assist" | "post_skin_displacement") && uniform_type == "mat4[]"
        }
        "morph_weights" => {
            matches!(hook, "morph_assist" | "post_skin_displacement") && uniform_type == "f32[]"
        }
        _ => {
            if let Some(parameter) = uniform_name.strip_prefix("param:") {
                parameters.iter().any(|known| known == parameter) && uniform_type == "f32"
            } else {
                false
            }
        }
    };
    if !allowed {
        return Err(ClipError::new(
            "TG-CLIP-UNDECLARED-UNIFORM",
            format!(
                "{context} input {uniform_name:?} ({uniform_type}) is outside the uniform \
                 contract for hook {hook:?}"
            ),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal_working() -> Value {
        serde_json::json!({
            "format": MOTION_CLIP_FORMAT,
            "name": "minimal",
            "rig": "a".repeat(64),
            "rate": {"num": 60, "den": 1},
            "range": {"start": 0, "end": 24},
            "loop": null,
            "channels": [{
                "target": {"kind": "joint", "name": "root", "property": "translation"},
                "keys": [
                    {"frame": 0, "value": [0.0, 1.0, 0.0], "interp": "step"},
                    {"frame": 24, "value": [0.0, 1.0, 0.0], "interp": "step"}
                ]
            }],
            "op_log": [{"seq": 0, "actor": "agent", "session": "test", "op": "author"}]
        })
    }

    #[test]
    fn freeze_hash_of_the_empty_canonical_form_is_the_known_constant() {
        let doc = serde_json::json!({"freeze": {"sha256": "x"}});
        assert_eq!(canonical_bytes(&doc), "{}");
        assert_eq!(
            freeze_hash(&doc),
            "44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a"
        );
    }

    /// The frozen golden module's WGSL, byte for byte as
    /// torogao-format froze it (the same source the
    /// `clip_shader_naga` integration fixture carries).
    const GOLDEN_WGSL: &str = "// Hair flutter: a tick-driven wave over the skinned vertex,\n// scaled by the clip's Flutter parameter. The tick is the\n// only time this module ever reads.\nvar<uniform> tick: u32;\nvar<uniform> param_Flutter: f32;\nvar<uniform> joint_matrices: array<mat4x4<f32>, 64>;\nvar<uniform> morph_weights: array<f32, 32>;\nfn flutter_phase() -> f32 {\n  return f32(tick % 48u) / 48.0 * param_Flutter;\n}\n";

    /// Regression for the recurring release-gate failure
    /// (`TG-CLIP-FREEZE-SPIRV-MISMATCH` at every Phase 3
    /// gate): naga's default SPIR-V writer flags add
    /// `WriterFlags::DEBUG` only under debug assertions, so
    /// an unpinned emission hashes differently in release.
    /// The pinned options must carry no DEBUG in any
    /// profile — the estate form since the Owner's
    /// 2026-12-27 unification ruling — and the golden
    /// module must emit the golden stream — 262 words,
    /// torogao-format's recorded hash — in every profile.
    /// This test runs in the release gate, which is where
    /// the failure lived.
    #[test]
    fn spirv_emission_is_pinned_to_the_golden_stream_in_every_profile() {
        assert!(
            !spirv_options()
                .flags
                .contains(naga::back::spv::WriterFlags::DEBUG),
            "the freeze hash is defined over the plain stream; the pin must never carry DEBUG"
        );
        let (module, info) = naga_validate(GOLDEN_WGSL).expect("the golden module validates");
        let words = naga::back::spv::write_vec(&module, &info, &spirv_options(), None)
            .expect("the golden module emits SPIR-V");
        assert_eq!(
            words.len(),
            262,
            "the golden stream is 262 words (the DEBUG stream is 301)"
        );
        assert_eq!(
            shader_spirv_sha256(GOLDEN_WGSL).expect("the golden module hashes"),
            "d030b3aebc8f8f8d42b19cef61d0a13d998c8837951a9cae2dc2cb4e5225797f",
            "the SPIR-V hash reproduces torogao-format's recorded golden in this profile"
        );
    }

    #[test]
    fn freeze_then_validate_round_trips() {
        let frozen = freeze_document(&minimal_working(), "test-compiler 0", "tier2-1e-6")
            .expect("the minimal document freezes");
        let report = validate_document(&frozen).expect("the frozen document validates");
        assert_eq!(report.keys, 2);
        assert!(report.freeze_sha256.is_some());
        let text = to_canonical_json(&frozen);
        let reparsed: Value = serde_json::from_str(&text).expect("canonical text parses");
        assert_eq!(to_canonical_json(&reparsed), text);
    }

    /// A working document carrying one shader module under
    /// the closed contract (the torogao unit fixture, adapted
    /// to this core's minimal document): the module declares
    /// the tick and one clip parameter, and its WGSL declares
    /// exactly those uniforms.
    fn shader_working() -> Value {
        let mut doc = minimal_working();
        doc["channels"]
            .as_array_mut()
            .expect("channels is an array")
            .push(serde_json::json!({
                "target": {"kind": "parameter", "name": "Flutter", "property": "value"},
                "keys": [
                    {"frame": 0, "value": 0.25, "interp": "linear"},
                    {"frame": 24, "value": 0.25, "interp": "step"}
                ]
            }));
        doc["shaders"] = serde_json::json!([{
            "name": "hair_flutter",
            "hook": "post_skin_displacement",
            "uniforms": [
                {"name": "tick", "type": "u32"},
                {"name": "param:Flutter", "type": "f32"}
            ],
            "source": "var<uniform> tick: u32;\nvar<uniform> param_Flutter: f32;\nfn flutter_phase() -> f32 {\n  return f32(tick % 48u) / 48.0 * param_Flutter;\n}\n"
        }]);
        doc
    }

    #[test]
    fn naga_refuses_wgsl_that_only_declares_the_right_uniforms() {
        // The planted-bad control at unit scale: every
        // `var<uniform>` declaration matches the contract, but
        // the function body reads an identifier that does not
        // exist. The pre-gate substring scan passed this shape.
        let mut doc = shader_working();
        doc["shaders"][0]["source"] = serde_json::json!(
            "var<uniform> tick: u32;\nvar<uniform> param_Flutter: f32;\nfn flutter_phase() -> f32 {\n  return f32(tick % 48u) / 48.0 * param_Fluter;\n}\n"
        );
        let refused = validate_document(&doc);
        assert_eq!(
            refused
                .expect_err("undeclared identifier must refuse")
                .code(),
            "TG-CLIP-SHADER-NAGA"
        );
    }

    #[test]
    fn freeze_records_the_spirv_hash_and_it_reproduces() {
        let frozen = freeze_document(&shader_working(), "test-compiler 0", "tier2-1e-6")
            .expect("the shader document freezes");
        let entries = frozen["freeze"]["shader_spirv"]
            .as_array()
            .expect("the freeze carries the SPIR-V list");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["module"], "hair_flutter");
        let hash = entries[0]["sha256"].as_str().expect("hash is a string");
        assert_eq!(hash.len(), 64);
        assert!(
            hash.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        );
        // Deterministic: a second freeze is byte-identical.
        let refrozen = freeze_document(&shader_working(), "test-compiler 0", "tier2-1e-6")
            .expect("freezes again");
        assert_eq!(to_canonical_json(&frozen), to_canonical_json(&refrozen));
        // And the frozen document validates against itself.
        validate_document(&frozen).expect("the frozen document validates");
    }

    #[test]
    fn a_legacy_freeze_without_spirv_still_validates() {
        let mut frozen =
            freeze_document(&shader_working(), "test-compiler 0", "tier2-1e-6").expect("freezes");
        frozen["freeze"]
            .as_object_mut()
            .expect("the freeze block is an object")
            .remove("shader_spirv");
        validate_document(&frozen).expect("the legacy freeze validates");
    }

    #[test]
    fn a_tampered_spirv_hash_refuses() {
        let mut frozen =
            freeze_document(&shader_working(), "test-compiler 0", "tier2-1e-6").expect("freezes");
        frozen["freeze"]["shader_spirv"][0]["sha256"] = serde_json::json!("0".repeat(64));
        let refused = validate_document(&frozen);
        assert_eq!(
            refused
                .expect_err("a tampered SPIR-V hash must refuse")
                .code(),
            "TG-CLIP-FREEZE-SPIRV-MISMATCH"
        );
    }

    #[test]
    fn freeze_refuses_an_automatic_tangent_mode() {
        let mut doc = minimal_working();
        doc["channels"][0]["keys"][0]["tangent_mode"] = Value::String("auto".to_string());
        validate_document(&doc).expect("working document validates");
        let refused = freeze_document(&doc, "test-compiler 0", "tier2-1e-6");
        assert_eq!(
            refused.expect_err("auto must refuse").code(),
            "TG-CLIP-UNRESOLVED-TANGENT"
        );
    }

    #[test]
    fn parse_clip_builds_the_typed_model() {
        let frozen =
            freeze_document(&minimal_working(), "test-compiler 0", "tier2-1e-6").expect("freezes");
        let bytes = to_canonical_json(&frozen);
        let clip = parse_clip(bytes.as_bytes()).expect("parses");
        assert_eq!(clip.channels.len(), 1);
        assert_eq!(clip.channels[0].keys.len(), 2);
        assert_eq!(clip.computed_sha256, clip.freeze_sha256.expect("frozen"));
    }
}
