//! `estate-faceparams/1` extended stream reader and the
//! governed `Param*` -> `Fac_` mapping (VTuber grill item 3,
//! lumen leg, 2026-12-28).
//!
//! The stream format of record is the C4 facetrack design
//! (hatch sumus C4 lane), as amended 2026-12-28: the header
//! declares the flat face set in `params` and the parameter
//! groups in `groups`; a frame carries the face set under
//! `p`, group channels under `g` (distinct from `p`), gesture
//! events under `gestures`, and numeric evidence under `aux`.
//! An absent group in a frame means that block is not present
//! that frame — it is not held and not default-filled.
//! Face-only legacy takes (no `groups`, no `g`, no
//! `gestures`) parse unchanged.
//!
//! Groups (built-in spec, generated from the executable spec
//! of record, `facetrack/groups.py` `GROUP_SPEC`): `pose`
//! (33 MediaPipe pose landmarks x X/Y/Z/V = 132 channels),
//! `hand_left` and `hand_right` (21 hand landmarks x X/Y/Z =
//! 63 each). Channel id = PascalCased landmark name + `_` +
//! axis; defaults 0.0. Pose ranges (amended 2026-12-28:
//! pose landmarks are an extrapolated body estimate, not
//! frame coordinates): X in -1..3, Y in -1..6, Z in -5..5,
//! V in 0..1. Hand ranges: X/Y in 0..1, Z in -2..2.
//!
//! Refusals are named, never silent and never a panic. The
//! message of every refusal carries its stable name:
//! `unknown_group_id`, `unknown_group_channel`,
//! `group_channel_out_of_range`, `unknown_face_param`,
//! `param_out_of_range`, `unknown_gesture_type`,
//! `gesture_none_not_event`, `gesture_unknown_hand`,
//! `gesture_score_out_of_range`.
//!
//! The mapping ([`FACE_PARAM_MAP`]) follows the inverse
//! discipline of the viseme bake's governed mapping
//! (lumen-viseme's pyoko map): carriage, not retargeting —
//! a parameter drives only a `Fac_` channel that genuinely
//! names the same motion, and a parameter with no governed
//! morph home is ledgered as unmapped with its reason, the
//! way the pyoko map ledgers `head_pitch`/`head_yaw` (a
//! head-bone rotation, not a face morph). Group channels
//! have no genuine named target in this crate: the panel
//! vocabulary is face morphs only, and rig-core's puppet
//! parameters are per-rig declarations, not a fixed named
//! surface. So [`apply_face_frame`] reports every group
//! channel it was given by name in
//! `refused_group_channels` — mapped-or-refused, zero
//! silent drops. Gesture events surface as discrete
//! [`GestureEvent`] records on the applied frame, never
//! folded into channel data.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::error::{FacestateError, FacestateResult};
use crate::limits::FACESTATE_BYTES_MAX;

/// The stream format token.
pub const FACEPARAMS_FORMAT: &str = "estate-faceparams/1";

/// Maximum frames in one take (ten minutes at 60 Hz, the
/// same bound the lip-sync format uses for keys).
pub const FACEPARAMS_FRAMES_MAX: usize = 36_000;

const REFUSED: &str = "TG-FACESTATE-REFUSED";
const MALFORMED: &str = "TG-FACESTATE-MALFORMED";

fn refused(message: impl Into<String>) -> FacestateError {
    FacestateError::new(REFUSED, message.into())
}

fn malformed(message: impl Into<String>) -> FacestateError {
    FacestateError::new(MALFORMED, message.into())
}

/// One channel's declared range and default.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChannelSpec {
    /// Channel / parameter id.
    pub id: &'static str,
    /// Minimum value.
    pub min: f64,
    /// Maximum value.
    pub max: f64,
    /// Default value.
    pub default: f64,
}

/// The built-in face set: the 11 `estate-faceparams/1`
/// parameters, in spec order (id, min, max, default).
pub const FACE_PARAM_SPEC: &[ChannelSpec] = &[
    ChannelSpec {
        id: "ParamAngleX",
        min: -30.0,
        max: 30.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "ParamAngleY",
        min: -30.0,
        max: 30.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "ParamAngleZ",
        min: -30.0,
        max: 30.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "ParamEyeLOpen",
        min: 0.0,
        max: 1.0,
        default: 1.0,
    },
    ChannelSpec {
        id: "ParamEyeROpen",
        min: 0.0,
        max: 1.0,
        default: 1.0,
    },
    ChannelSpec {
        id: "ParamEyeBallX",
        min: -1.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "ParamEyeBallY",
        min: -1.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "ParamBrowLY",
        min: -1.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "ParamBrowRY",
        min: -1.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "ParamMouthOpenY",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "ParamMouthForm",
        min: -1.0,
        max: 1.0,
        default: 0.0,
    },
];

/// One built-in parameter group: its id and channel specs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroupSpec {
    /// Group id (`pose`, `hand_left`, `hand_right`).
    pub id: &'static str,
    /// The group's channels, in MediaPipe topology order.
    pub channels: &'static [ChannelSpec],
}

/// The built-in group spec (generated from
/// `facetrack/groups.py` `GROUP_SPEC`, the executable spec
/// of record — do not hand-edit the channel lists).
pub const GROUP_SPEC: &[GroupSpec] = &[
    GroupSpec {
        id: "pose",
        channels: POSE_CHANNELS,
    },
    GroupSpec {
        id: "hand_left",
        channels: HAND_LEFT_CHANNELS,
    },
    GroupSpec {
        id: "hand_right",
        channels: HAND_RIGHT_CHANNELS,
    },
];

fn builtin_group(id: &str) -> Option<&'static GroupSpec> {
    GROUP_SPEC.iter().find(|group| group.id == id)
}

fn builtin_face_param(id: &str) -> Option<&'static ChannelSpec> {
    FACE_PARAM_SPEC.iter().find(|spec| spec.id == id)
}

/// Gesture event types: the MediaPipe Gesture Recognizer
/// canned categories that are events. The category `"None"`
/// is a valid recognizer output but never an event; it is
/// refused in a stream as `gesture_none_not_event`.
pub const GESTURE_EVENT_TYPES: &[&str] = &[
    "Closed_Fist",
    "Open_Palm",
    "Pointing_Up",
    "Thumb_Down",
    "Thumb_Up",
    "Victory",
    "ILoveYou",
];

/// One discrete gesture event, as carried on a frame's
/// `gestures` list and surfaced to the caller unchanged.
#[derive(Debug, Clone, PartialEq)]
pub struct GestureEvent {
    /// Gesture type (one of [`GESTURE_EVENT_TYPES`]).
    pub gesture_type: String,
    /// Person's hand: `"L"` or `"R"`.
    pub hand: String,
    /// Frame time in seconds.
    pub t: f64,
    /// Recognizer score, 0..1.
    pub score: f64,
}

/// A take header: the declared face set and groups.
#[derive(Debug, Clone, PartialEq)]
pub struct FaceHeader {
    /// Declared face parameters (the header's `params`).
    pub params: Vec<ChannelSpec>,
    /// Declared groups (the header's `groups`); empty on a
    /// face-only legacy take.
    pub groups: Vec<GroupSpec>,
}

/// One parsed frame.
#[derive(Debug, Clone, PartialEq)]
pub struct FaceFrame {
    /// Frame index.
    pub i: u64,
    /// Frame time in seconds.
    pub t: f64,
    /// Whether the face block is present this frame.
    pub face: bool,
    /// Face parameter values by id (the frame's `p`).
    pub p: BTreeMap<String, f64>,
    /// Group channel values by group id then channel id
    /// (the frame's `g`); an absent group is not present.
    pub g: BTreeMap<String, BTreeMap<String, f64>>,
    /// Gesture events on this frame, in stream order.
    pub gestures: Vec<GestureEvent>,
    /// Numeric evidence carried beside the channels (the
    /// frame's `aux`); evidence, not events, never driven.
    pub aux: BTreeMap<String, f64>,
}

/// A parsed, validated take.
#[derive(Debug, Clone, PartialEq)]
pub struct FaceTake {
    /// The take header.
    pub header: FaceHeader,
    /// The take's frames, in stream order.
    pub frames: Vec<FaceFrame>,
}

/// One row of the governed `Param*` -> `Fac_` mapping
/// table ([`FACE_PARAM_MAP`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FaceMapping {
    /// The `estate-faceparams/1` parameter id.
    pub param: &'static str,
    /// The `Fac_` channels this parameter drives (empty
    /// when `mapped` is false).
    pub fac_channels: &'static [&'static str],
    /// Whether a genuine named `Fac_` target exists.
    pub mapped: bool,
    /// The carriage rule, or the reason no target exists.
    pub rule: &'static str,
}

/// The governed mapping table, one row per face parameter.
/// Carriage, not retargeting: a signed parameter drives
/// the positive-named channel with its positive part and
/// the negative-named channel with its negative magnitude.
pub const FACE_PARAM_MAP: &[FaceMapping] = &[
    FaceMapping {
        param: "ParamAngleX",
        fac_channels: &[],
        mapped: false,
        rule: "head yaw rotation; no Fac_ morph home — a head rotation, not a face morph (the pyoko map ledgers head_yaw the same way)",
    },
    FaceMapping {
        param: "ParamAngleY",
        fac_channels: &[],
        mapped: false,
        rule: "head pitch rotation; no Fac_ morph home — a head rotation, not a face morph (the pyoko map ledgers head_pitch the same way)",
    },
    FaceMapping {
        param: "ParamAngleZ",
        fac_channels: &[],
        mapped: false,
        rule: "head roll rotation; no Fac_ morph home — a head rotation, not a face morph",
    },
    FaceMapping {
        param: "ParamEyeLOpen",
        fac_channels: &["Fac_Eye_L_Open"],
        mapped: true,
        rule: "identity: openness 0..1 onto the left-eye open morph",
    },
    FaceMapping {
        param: "ParamEyeROpen",
        fac_channels: &["Fac_Eye_R_Open"],
        mapped: true,
        rule: "identity: openness 0..1 onto the right-eye open morph",
    },
    FaceMapping {
        param: "ParamEyeBallX",
        fac_channels: &[],
        mapped: false,
        rule: "gaze; no governed Fac_ gaze channel exists (Fac_Pupil_Heart is a heart-pupil effect morph, not gaze)",
    },
    FaceMapping {
        param: "ParamEyeBallY",
        fac_channels: &[],
        mapped: false,
        rule: "gaze; no governed Fac_ gaze channel exists (Fac_Pupil_Heart is a heart-pupil effect morph, not gaze)",
    },
    FaceMapping {
        param: "ParamBrowLY",
        fac_channels: &["Fac_Ebr_Up", "Fac_Ebr_Down"],
        mapped: true,
        rule: "signed, combined with ParamBrowRY (the panel brow channels are shared, not per-side): the two brows' mean positive part drives Fac_Ebr_Up, their mean negative magnitude drives Fac_Ebr_Down",
    },
    FaceMapping {
        param: "ParamBrowRY",
        fac_channels: &["Fac_Ebr_Up", "Fac_Ebr_Down"],
        mapped: true,
        rule: "signed, combined with ParamBrowLY (the panel brow channels are shared, not per-side): the two brows' mean positive part drives Fac_Ebr_Up, their mean negative magnitude drives Fac_Ebr_Down",
    },
    FaceMapping {
        param: "ParamMouthOpenY",
        fac_channels: &["Fac_Mth_Open"],
        mapped: true,
        rule: "identity: openness 0..1 onto the mouth-open morph",
    },
    FaceMapping {
        param: "ParamMouthForm",
        fac_channels: &[
            "Fac_Mth_Smile",
            "Fac_Mth_L_Up",
            "Fac_Mth_R_Up",
            "Fac_Mth_L_Down",
            "Fac_Mth_R_Down",
        ],
        mapped: true,
        rule: "signed: positive (smile) drives Fac_Mth_Smile and both lip-corner Up channels; negative (frown) drives both lip-corner Down channels",
    },
];

/// The result of applying one frame: the driven `Fac_`
/// state, plus every input that did not drive a channel,
/// named. Nothing is dropped silently.
#[derive(Debug, Clone, PartialEq)]
pub struct AppliedFaceFrame {
    /// Driven `Fac_` channel values (only channels a
    /// parameter drives; a driven channel reads 0.0 when
    /// its parameter is at its neutral end).
    pub fac: BTreeMap<String, f64>,
    /// Face parameters with no governed `Fac_` home, in
    /// [`FACE_PARAM_MAP`] order (see its `rule` for each
    /// reason).
    pub unmapped_params: Vec<String>,
    /// Group channels with no genuine named target, named
    /// `group/channel`, sorted.
    pub refused_group_channels: Vec<String>,
    /// The frame's gesture events, as discrete records.
    pub gestures: Vec<GestureEvent>,
}

/// Applies one frame's face set through [`FACE_PARAM_MAP`]
/// and reports the rest by name. Brow combination: when
/// only one brow parameter is present it alone forms the
/// mean. A face parameter the table does not name cannot
/// reach here — the reader refuses it at parse time.
pub fn apply_face_frame(frame: &FaceFrame) -> AppliedFaceFrame {
    let mut fac: BTreeMap<String, f64> = BTreeMap::new();
    let mut unmapped_params: Vec<String> = Vec::new();
    for row in FACE_PARAM_MAP {
        let Some(value) = frame.p.get(row.param) else {
            continue;
        };
        if !row.mapped {
            unmapped_params.push(row.param.to_string());
            continue;
        }
        match row.param {
            // Brows are combined; handled once, below.
            "ParamBrowLY" | "ParamBrowRY" => {}
            "ParamEyeLOpen" => {
                fac.insert("Fac_Eye_L_Open".to_string(), *value);
            }
            "ParamEyeROpen" => {
                fac.insert("Fac_Eye_R_Open".to_string(), *value);
            }
            "ParamMouthOpenY" => {
                fac.insert("Fac_Mth_Open".to_string(), *value);
            }
            "ParamMouthForm" => {
                fac.insert("Fac_Mth_Smile".to_string(), value.max(0.0));
                fac.insert("Fac_Mth_L_Up".to_string(), value.max(0.0));
                fac.insert("Fac_Mth_R_Up".to_string(), value.max(0.0));
                fac.insert("Fac_Mth_L_Down".to_string(), (-value).max(0.0));
                fac.insert("Fac_Mth_R_Down".to_string(), (-value).max(0.0));
            }
            _ => {
                // A mapped row with no apply arm is a table
                // defect; name it rather than drop it.
                unmapped_params.push(row.param.to_string());
            }
        }
    }
    let brows: Vec<f64> = ["ParamBrowLY", "ParamBrowRY"]
        .iter()
        .filter_map(|id| frame.p.get(*id).copied())
        .collect();
    if !brows.is_empty() {
        let mean = brows.iter().sum::<f64>() / brows.len() as f64;
        fac.insert("Fac_Ebr_Up".to_string(), mean.max(0.0));
        fac.insert("Fac_Ebr_Down".to_string(), (-mean).max(0.0));
    }
    let mut refused_group_channels: Vec<String> = Vec::new();
    for (group_id, block) in &frame.g {
        for channel_id in block.keys() {
            refused_group_channels.push(format!("{group_id}/{channel_id}"));
        }
    }
    refused_group_channels.sort();
    AppliedFaceFrame {
        fac,
        unmapped_params,
        refused_group_channels,
        gestures: frame.gestures.clone(),
    }
}

/// Parses and validates one `estate-faceparams/1` stream
/// (JSONL: header line, then one line per frame), extended
/// with the group and gesture amendment. Bounded by
/// [`FACESTATE_BYTES_MAX`] and [`FACEPARAMS_FRAMES_MAX`].
/// Every refusal is named (see the module docs); malformed
/// JSON or field shapes are `TG-FACESTATE-MALFORMED`.
pub fn parse_faceparams_stream(text: &str) -> FacestateResult<FaceTake> {
    if text.len() > FACESTATE_BYTES_MAX {
        return Err(malformed(format!(
            "take is {} bytes, over the bound {FACESTATE_BYTES_MAX}",
            text.len()
        )));
    }
    let mut lines = text.lines().filter(|line| !line.trim().is_empty());
    let header_line = lines
        .next()
        .ok_or_else(|| malformed("take carries no header line"))?;
    let header_value: Value = serde_json::from_str(header_line)
        .map_err(|error| malformed(format!("header does not parse: {error}")))?;
    let header = parse_header(&header_value)?;
    let mut frames = Vec::new();
    for line in lines {
        if frames.len() >= FACEPARAMS_FRAMES_MAX {
            return Err(malformed(format!(
                "take carries more than {FACEPARAMS_FRAMES_MAX} frames"
            )));
        }
        let value: Value = serde_json::from_str(line)
            .map_err(|error| malformed(format!("frame does not parse: {error}")))?;
        frames.push(parse_frame(&header, &value)?);
    }
    Ok(FaceTake { header, frames })
}

fn field<'a>(value: &'a Value, key: &str, what: &str) -> FacestateResult<&'a Value> {
    value
        .get(key)
        .ok_or_else(|| malformed(format!("{what} carries no {key} field")))
}

fn as_f64(value: &Value, what: &str) -> FacestateResult<f64> {
    let number = value
        .as_f64()
        .ok_or_else(|| malformed(format!("{what} is not a number")))?;
    if number.is_finite() {
        Ok(number)
    } else {
        Err(malformed(format!("{what} is not finite")))
    }
}

fn spec_from_json(value: &Value, what: &str) -> FacestateResult<(String, f64, f64, f64)> {
    let id = value
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| malformed(format!("{what} carries no string id")))?
        .to_string();
    let min = as_f64(field(value, "min", what)?, &format!("{what} {id} min"))?;
    let max = as_f64(field(value, "max", what)?, &format!("{what} {id} max"))?;
    let default = as_f64(
        field(value, "default", what)?,
        &format!("{what} {id} default"),
    )?;
    if !(min < max && (min..=max).contains(&default)) {
        return Err(malformed(format!(
            "{what} {id} declares min {min}, max {max}, default {default}"
        )));
    }
    Ok((id, min, max, default))
}

fn parse_header(value: &Value) -> FacestateResult<FaceHeader> {
    let format = value
        .get("format")
        .and_then(Value::as_str)
        .ok_or_else(|| malformed("header carries no string format"))?;
    if format != FACEPARAMS_FORMAT {
        return Err(malformed(format!(
            "header declares format {format}, not {FACEPARAMS_FORMAT}"
        )));
    }
    let mut params: Vec<ChannelSpec> = Vec::new();
    if let Some(declared) = value.get("params") {
        let declared = declared
            .as_array()
            .ok_or_else(|| malformed("header params is not an array"))?;
        for entry in declared {
            let (id, min, max, default) = spec_from_json(entry, "header param")?;
            let Some(builtin) = FACE_PARAM_SPEC.iter().find(|spec| spec.id == id) else {
                return Err(refused(format!("unknown_face_param: {id}")));
            };
            if (min, max, default) != (builtin.min, builtin.max, builtin.default) {
                return Err(refused(format!("face_param_spec_mismatch: {id}")));
            }
            if params.iter().any(|spec: &ChannelSpec| spec.id == id) {
                return Err(malformed(format!("header declares {id} twice")));
            }
            params.push(*builtin);
        }
    }
    let mut groups: Vec<GroupSpec> = Vec::new();
    if let Some(declared) = value.get("groups") {
        let declared = declared
            .as_array()
            .ok_or_else(|| malformed("header groups is not an array"))?;
        for entry in declared {
            let gid = entry
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| malformed("header group carries no string id"))?;
            let Some(builtin) = builtin_group(gid) else {
                return Err(refused(format!("unknown_group_id: {gid}")));
            };
            if groups.iter().any(|group| group.id == gid) {
                return Err(malformed(format!("header declares group {gid} twice")));
            }
            let channels = entry
                .get("channels")
                .and_then(Value::as_array)
                .ok_or_else(|| malformed(format!("header group {gid} channels is not an array")))?;
            for channel in channels {
                let (cid, min, max, default) = spec_from_json(channel, "header group channel")?;
                let Some(spec) = builtin.channels.iter().find(|spec| spec.id == cid) else {
                    return Err(refused(format!("unknown_group_channel: {gid}/{cid}")));
                };
                if (min, max, default) != (spec.min, spec.max, spec.default) {
                    return Err(refused(format!("group_channel_spec_mismatch: {gid}/{cid}")));
                }
            }
            groups.push(*builtin);
        }
    }
    Ok(FaceHeader { params, groups })
}

fn parse_frame(header: &FaceHeader, value: &Value) -> FacestateResult<FaceFrame> {
    let i = value
        .get("i")
        .and_then(Value::as_u64)
        .ok_or_else(|| malformed("frame carries no unsigned i"))?;
    let t = as_f64(field(value, "t", "frame")?, "frame t")?;
    let face = value
        .get("face")
        .and_then(Value::as_bool)
        .ok_or_else(|| malformed("frame carries no bool face"))?;
    let mut p: BTreeMap<String, f64> = BTreeMap::new();
    if let Some(block) = value.get("p") {
        let block = block
            .as_object()
            .ok_or_else(|| malformed("frame p is not an object"))?;
        for (id, raw) in block {
            let Some(builtin) = builtin_face_param(id) else {
                return Err(refused(format!("unknown_face_param: {id}")));
            };
            let spec = header
                .params
                .iter()
                .find(|spec| spec.id == id)
                .unwrap_or(builtin);
            let number = as_f64(raw, &format!("face param {id}"))?;
            if !(spec.min..=spec.max).contains(&number) {
                return Err(refused(format!("param_out_of_range: {id}={number}")));
            }
            p.insert(id.clone(), number);
        }
    }
    let mut g: BTreeMap<String, BTreeMap<String, f64>> = BTreeMap::new();
    if let Some(block) = value.get("g") {
        let block = block
            .as_object()
            .ok_or_else(|| malformed("frame g is not an object"))?;
        for (gid, channels) in block {
            let Some(declared) = header.groups.iter().find(|group| group.id == gid) else {
                return Err(refused(format!("unknown_group_id: {gid}")));
            };
            let channels = channels
                .as_object()
                .ok_or_else(|| malformed(format!("frame g {gid} is not an object")))?;
            let mut out: BTreeMap<String, f64> = BTreeMap::new();
            for (cid, raw) in channels {
                let Some(spec) = declared.channels.iter().find(|spec| spec.id == cid) else {
                    return Err(refused(format!("unknown_group_channel: {gid}/{cid}")));
                };
                let number = as_f64(raw, &format!("group channel {gid}/{cid}"))?;
                if !(spec.min..=spec.max).contains(&number) {
                    return Err(refused(format!(
                        "group_channel_out_of_range: {gid}/{cid}={number}"
                    )));
                }
                out.insert(cid.clone(), number);
            }
            g.insert(gid.clone(), out);
        }
    }
    let mut gestures: Vec<GestureEvent> = Vec::new();
    if let Some(events) = value.get("gestures") {
        let events = events
            .as_array()
            .ok_or_else(|| malformed("frame gestures is not an array"))?;
        for event in events {
            gestures.push(parse_gesture(event)?);
        }
    }
    let mut aux: BTreeMap<String, f64> = BTreeMap::new();
    if let Some(block) = value.get("aux") {
        let block = block
            .as_object()
            .ok_or_else(|| malformed("frame aux is not an object"))?;
        for (id, raw) in block {
            aux.insert(id.clone(), as_f64(raw, &format!("aux {id}"))?);
        }
    }
    Ok(FaceFrame {
        i,
        t,
        face,
        p,
        g,
        gestures,
        aux,
    })
}

fn parse_gesture(value: &Value) -> FacestateResult<GestureEvent> {
    let gesture_type = value
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| malformed("gesture event carries no string type"))?;
    if gesture_type == "None" {
        return Err(refused("gesture_none_not_event: 'None'"));
    }
    if !GESTURE_EVENT_TYPES.contains(&gesture_type) {
        return Err(refused(format!("unknown_gesture_type: {gesture_type}")));
    }
    let hand = value
        .get("hand")
        .and_then(Value::as_str)
        .ok_or_else(|| malformed("gesture event carries no string hand"))?;
    if hand != "L" && hand != "R" {
        return Err(refused(format!("gesture_unknown_hand: {hand}")));
    }
    let t = as_f64(field(value, "t", "gesture event")?, "gesture event t")?;
    let score = as_f64(
        field(value, "score", "gesture event")?,
        "gesture event score",
    )?;
    if !(0.0..=1.0).contains(&score) {
        return Err(refused(format!("gesture_score_out_of_range: {score}")));
    }
    Ok(GestureEvent {
        gesture_type: gesture_type.to_string(),
        hand: hand.to_string(),
        t,
        score,
    })
}
const POSE_CHANNELS: &[ChannelSpec] = &[
    ChannelSpec {
        id: "Nose_X",
        min: -1.0,
        max: 3.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "Nose_Y",
        min: -1.0,
        max: 6.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "Nose_Z",
        min: -5.0,
        max: 5.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "Nose_V",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftEyeInner_X",
        min: -1.0,
        max: 3.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftEyeInner_Y",
        min: -1.0,
        max: 6.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftEyeInner_Z",
        min: -5.0,
        max: 5.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftEyeInner_V",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftEye_X",
        min: -1.0,
        max: 3.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftEye_Y",
        min: -1.0,
        max: 6.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftEye_Z",
        min: -5.0,
        max: 5.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftEye_V",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftEyeOuter_X",
        min: -1.0,
        max: 3.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftEyeOuter_Y",
        min: -1.0,
        max: 6.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftEyeOuter_Z",
        min: -5.0,
        max: 5.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftEyeOuter_V",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightEyeInner_X",
        min: -1.0,
        max: 3.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightEyeInner_Y",
        min: -1.0,
        max: 6.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightEyeInner_Z",
        min: -5.0,
        max: 5.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightEyeInner_V",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightEye_X",
        min: -1.0,
        max: 3.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightEye_Y",
        min: -1.0,
        max: 6.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightEye_Z",
        min: -5.0,
        max: 5.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightEye_V",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightEyeOuter_X",
        min: -1.0,
        max: 3.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightEyeOuter_Y",
        min: -1.0,
        max: 6.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightEyeOuter_Z",
        min: -5.0,
        max: 5.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightEyeOuter_V",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftEar_X",
        min: -1.0,
        max: 3.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftEar_Y",
        min: -1.0,
        max: 6.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftEar_Z",
        min: -5.0,
        max: 5.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftEar_V",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightEar_X",
        min: -1.0,
        max: 3.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightEar_Y",
        min: -1.0,
        max: 6.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightEar_Z",
        min: -5.0,
        max: 5.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightEar_V",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "MouthLeft_X",
        min: -1.0,
        max: 3.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "MouthLeft_Y",
        min: -1.0,
        max: 6.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "MouthLeft_Z",
        min: -5.0,
        max: 5.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "MouthLeft_V",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "MouthRight_X",
        min: -1.0,
        max: 3.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "MouthRight_Y",
        min: -1.0,
        max: 6.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "MouthRight_Z",
        min: -5.0,
        max: 5.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "MouthRight_V",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftShoulder_X",
        min: -1.0,
        max: 3.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftShoulder_Y",
        min: -1.0,
        max: 6.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftShoulder_Z",
        min: -5.0,
        max: 5.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftShoulder_V",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightShoulder_X",
        min: -1.0,
        max: 3.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightShoulder_Y",
        min: -1.0,
        max: 6.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightShoulder_Z",
        min: -5.0,
        max: 5.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightShoulder_V",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftElbow_X",
        min: -1.0,
        max: 3.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftElbow_Y",
        min: -1.0,
        max: 6.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftElbow_Z",
        min: -5.0,
        max: 5.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftElbow_V",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightElbow_X",
        min: -1.0,
        max: 3.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightElbow_Y",
        min: -1.0,
        max: 6.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightElbow_Z",
        min: -5.0,
        max: 5.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightElbow_V",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftWrist_X",
        min: -1.0,
        max: 3.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftWrist_Y",
        min: -1.0,
        max: 6.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftWrist_Z",
        min: -5.0,
        max: 5.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftWrist_V",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightWrist_X",
        min: -1.0,
        max: 3.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightWrist_Y",
        min: -1.0,
        max: 6.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightWrist_Z",
        min: -5.0,
        max: 5.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightWrist_V",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftPinky_X",
        min: -1.0,
        max: 3.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftPinky_Y",
        min: -1.0,
        max: 6.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftPinky_Z",
        min: -5.0,
        max: 5.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftPinky_V",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightPinky_X",
        min: -1.0,
        max: 3.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightPinky_Y",
        min: -1.0,
        max: 6.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightPinky_Z",
        min: -5.0,
        max: 5.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightPinky_V",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftIndex_X",
        min: -1.0,
        max: 3.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftIndex_Y",
        min: -1.0,
        max: 6.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftIndex_Z",
        min: -5.0,
        max: 5.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftIndex_V",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightIndex_X",
        min: -1.0,
        max: 3.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightIndex_Y",
        min: -1.0,
        max: 6.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightIndex_Z",
        min: -5.0,
        max: 5.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightIndex_V",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftThumb_X",
        min: -1.0,
        max: 3.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftThumb_Y",
        min: -1.0,
        max: 6.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftThumb_Z",
        min: -5.0,
        max: 5.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftThumb_V",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightThumb_X",
        min: -1.0,
        max: 3.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightThumb_Y",
        min: -1.0,
        max: 6.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightThumb_Z",
        min: -5.0,
        max: 5.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightThumb_V",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftHip_X",
        min: -1.0,
        max: 3.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftHip_Y",
        min: -1.0,
        max: 6.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftHip_Z",
        min: -5.0,
        max: 5.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftHip_V",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightHip_X",
        min: -1.0,
        max: 3.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightHip_Y",
        min: -1.0,
        max: 6.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightHip_Z",
        min: -5.0,
        max: 5.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightHip_V",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftKnee_X",
        min: -1.0,
        max: 3.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftKnee_Y",
        min: -1.0,
        max: 6.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftKnee_Z",
        min: -5.0,
        max: 5.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftKnee_V",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightKnee_X",
        min: -1.0,
        max: 3.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightKnee_Y",
        min: -1.0,
        max: 6.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightKnee_Z",
        min: -5.0,
        max: 5.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightKnee_V",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftAnkle_X",
        min: -1.0,
        max: 3.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftAnkle_Y",
        min: -1.0,
        max: 6.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftAnkle_Z",
        min: -5.0,
        max: 5.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftAnkle_V",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightAnkle_X",
        min: -1.0,
        max: 3.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightAnkle_Y",
        min: -1.0,
        max: 6.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightAnkle_Z",
        min: -5.0,
        max: 5.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightAnkle_V",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftHeel_X",
        min: -1.0,
        max: 3.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftHeel_Y",
        min: -1.0,
        max: 6.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftHeel_Z",
        min: -5.0,
        max: 5.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftHeel_V",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightHeel_X",
        min: -1.0,
        max: 3.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightHeel_Y",
        min: -1.0,
        max: 6.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightHeel_Z",
        min: -5.0,
        max: 5.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightHeel_V",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftFootIndex_X",
        min: -1.0,
        max: 3.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftFootIndex_Y",
        min: -1.0,
        max: 6.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftFootIndex_Z",
        min: -5.0,
        max: 5.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "LeftFootIndex_V",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightFootIndex_X",
        min: -1.0,
        max: 3.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightFootIndex_Y",
        min: -1.0,
        max: 6.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightFootIndex_Z",
        min: -5.0,
        max: 5.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RightFootIndex_V",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
];
const HAND_LEFT_CHANNELS: &[ChannelSpec] = &[
    ChannelSpec {
        id: "Wrist_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "Wrist_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "Wrist_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "ThumbCmc_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "ThumbCmc_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "ThumbCmc_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "ThumbMcp_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "ThumbMcp_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "ThumbMcp_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "ThumbIp_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "ThumbIp_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "ThumbIp_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "ThumbTip_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "ThumbTip_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "ThumbTip_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "IndexFingerMcp_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "IndexFingerMcp_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "IndexFingerMcp_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "IndexFingerPip_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "IndexFingerPip_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "IndexFingerPip_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "IndexFingerDip_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "IndexFingerDip_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "IndexFingerDip_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "IndexFingerTip_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "IndexFingerTip_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "IndexFingerTip_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "MiddleFingerMcp_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "MiddleFingerMcp_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "MiddleFingerMcp_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "MiddleFingerPip_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "MiddleFingerPip_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "MiddleFingerPip_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "MiddleFingerDip_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "MiddleFingerDip_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "MiddleFingerDip_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "MiddleFingerTip_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "MiddleFingerTip_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "MiddleFingerTip_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RingFingerMcp_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RingFingerMcp_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RingFingerMcp_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RingFingerPip_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RingFingerPip_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RingFingerPip_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RingFingerDip_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RingFingerDip_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RingFingerDip_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RingFingerTip_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RingFingerTip_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RingFingerTip_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "PinkyMcp_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "PinkyMcp_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "PinkyMcp_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "PinkyPip_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "PinkyPip_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "PinkyPip_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "PinkyDip_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "PinkyDip_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "PinkyDip_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "PinkyTip_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "PinkyTip_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "PinkyTip_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
];
const HAND_RIGHT_CHANNELS: &[ChannelSpec] = &[
    ChannelSpec {
        id: "Wrist_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "Wrist_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "Wrist_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "ThumbCmc_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "ThumbCmc_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "ThumbCmc_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "ThumbMcp_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "ThumbMcp_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "ThumbMcp_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "ThumbIp_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "ThumbIp_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "ThumbIp_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "ThumbTip_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "ThumbTip_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "ThumbTip_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "IndexFingerMcp_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "IndexFingerMcp_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "IndexFingerMcp_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "IndexFingerPip_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "IndexFingerPip_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "IndexFingerPip_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "IndexFingerDip_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "IndexFingerDip_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "IndexFingerDip_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "IndexFingerTip_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "IndexFingerTip_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "IndexFingerTip_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "MiddleFingerMcp_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "MiddleFingerMcp_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "MiddleFingerMcp_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "MiddleFingerPip_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "MiddleFingerPip_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "MiddleFingerPip_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "MiddleFingerDip_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "MiddleFingerDip_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "MiddleFingerDip_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "MiddleFingerTip_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "MiddleFingerTip_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "MiddleFingerTip_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RingFingerMcp_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RingFingerMcp_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RingFingerMcp_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RingFingerPip_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RingFingerPip_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RingFingerPip_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RingFingerDip_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RingFingerDip_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RingFingerDip_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RingFingerTip_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RingFingerTip_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "RingFingerTip_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "PinkyMcp_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "PinkyMcp_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "PinkyMcp_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "PinkyPip_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "PinkyPip_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "PinkyPip_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "PinkyDip_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "PinkyDip_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "PinkyDip_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "PinkyTip_X",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "PinkyTip_Y",
        min: 0.0,
        max: 1.0,
        default: 0.0,
    },
    ChannelSpec {
        id: "PinkyTip_Z",
        min: -2.0,
        max: 2.0,
        default: 0.0,
    },
];
