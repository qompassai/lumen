//! The in-engine consumer of the `lumen-rigdrive/1` stream
//! (rig-contract follow-on, 2026-12-29): the facestate
//! rig-drive (`lumen_facestate::rigdrive`) produces the
//! stream; until this module nothing inside the engine
//! consumed it. The consumer binds a stream to a
//! [`crate::rig::Rig`] and lowers it into the engine's own
//! motion-clip format (`torogao-motion-clip/2`), so the
//! evaluator drives the rig from the stream through the
//! engine's ordinary clip path — no second pose machinery.
//!
//! Terms of the consumption, per the contract:
//! - refusals are named, never silent: a stream whose header
//!   is not `lumen-rigdrive/1`, a malformed line, a frame
//!   sequence that does not strictly increase, a bone the
//!   header never declared, a target (or the root) the rig
//!   has no node for, and a quaternion outside the rig's
//!   unit tolerance each refuse the whole consumption with
//!   an `LMN-RD-*` code;
//! - no rest-fill: the clip carries a key exactly where the
//!   stream carries a value — one translation key per frame
//!   for the root, one rotation key per driven bone per
//!   frame it is driven in — and nothing else. A bone the
//!   stream drives in some frames and not others has keys
//!   only at the driven frames (its absence elsewhere is the
//!   driver's own named refusal, recorded in the drive
//!   report; the consumer does not paper over it);
//! - no smoothing and no interpolation: every key is a
//!   `step` key, so an evaluated driven frame returns the
//!   stream's value exactly;
//! - nothing is dropped silently: the consumer report
//!   (`lumen-rigdrive-consumer/1`) censuses the stream's
//!   declared targets that no frame drives and the rig's
//!   nodes the stream never targets, by name.
//!
//! The clip's rig identity is the SHA-256 of the rig
//! document's canonical form — a hash of the hierarchy
//! definition, in the clip format's posture — and every
//! stream target is additionally verified against the rig
//! itself by name before any channel is minted.

use std::collections::BTreeMap;
use std::fmt;

use serde_json::{Value, json};

use crate::canonical::{sha256_hex, to_canonical_json};
use crate::clip::MOTION_CLIP_FORMAT;
use crate::rig::{QUAT_UNIT_TOLERANCE, Rig};

/// The driven target stream format this module consumes.
pub const RIGDRIVE_FORMAT: &str = "lumen-rigdrive/1";
/// The consumer report format.
pub const CONSUMER_REPORT_FORMAT: &str = "lumen-rigdrive-consumer/1";

/// The stream header does not declare `lumen-rigdrive/1`.
pub const LMN_RD_FORMAT: &str = "LMN-RD-FORMAT";
/// A stream line or block is not the JSON shape the format
/// carries.
pub const LMN_RD_TYPE: &str = "LMN-RD-TYPE";
/// A frame names a bone the stream header never declared.
pub const LMN_RD_HEADER: &str = "LMN-RD-HEADER";
/// A stream target (or the root) is not a node of the rig.
pub const LMN_RD_UNKNOWN_TARGET: &str = "LMN-RD-UNKNOWN-TARGET";
/// A bone quaternion is non-finite or outside the unit
/// tolerance.
pub const LMN_RD_QUATERNION: &str = "LMN-RD-QUATERNION";
/// Frame indices do not strictly increase (or go negative).
pub const LMN_RD_FRAME_ORDER: &str = "LMN-RD-FRAME-ORDER";
/// The stream carries no frames.
pub const LMN_RD_EMPTY: &str = "LMN-RD-EMPTY";

/// A consumer refusal: a stable `LMN-RD-` code and the
/// human-readable explanation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RigdriveError {
    code: &'static str,
    message: String,
}

impl RigdriveError {
    /// Builds a refusal.
    pub fn new(code: &'static str, message: impl Into<String>) -> RigdriveError {
        RigdriveError {
            code,
            message: message.into(),
        }
    }

    /// The stable refusal code.
    pub fn code(&self) -> &'static str {
        self.code
    }

    /// The human-readable explanation.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for RigdriveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for RigdriveError {}

/// The result type every consumer operation returns.
pub type RigdriveResult<T> = Result<T, RigdriveError>;

fn refusal<T>(code: &'static str, message: String) -> RigdriveResult<T> {
    Err(RigdriveError::new(code, message))
}

/// One consumption: the lowered clip document, its canonical
/// bytes (the form [`crate::eval::Evaluator::load_clip`]
/// takes), and the consumer report.
#[derive(Debug)]
pub struct ConsumedClip {
    /// The `torogao-motion-clip/2` document.
    pub document: Value,
    /// The document's canonical bytes.
    pub bytes: Vec<u8>,
    /// The `lumen-rigdrive-consumer/1` report.
    pub report: Value,
}

/// One parsed stream frame.
struct StreamFrame {
    index: i64,
    root: [f64; 3],
    bones: BTreeMap<String, [f64; 4]>,
}

fn vec_of<const N: usize>(value: Option<&Value>, context: &str) -> RigdriveResult<[f64; N]> {
    let items = value
        .and_then(Value::as_array)
        .ok_or_else(|| RigdriveError::new(LMN_RD_TYPE, format!("{context} is not an array")))?;
    if items.len() != N {
        return refusal(
            LMN_RD_TYPE,
            format!("{context} carries {} components, not {N}", items.len()),
        );
    }
    let mut out = [0.0; N];
    for (slot, item) in out.iter_mut().zip(items) {
        match item.as_f64() {
            Some(v) if v.is_finite() => *slot = v,
            _ => {
                return refusal(
                    LMN_RD_TYPE,
                    format!("{context} carries a non-finite or non-number component"),
                );
            }
        }
    }
    Ok(out)
}

/// Consumes one `lumen-rigdrive/1` stream against `rig` (the
/// parsed form of `rig_document`), lowering it to a motion
/// clip named `name` at the given frame rate. The rate is
/// informational — evaluation is frame-based — and is the
/// caller's to state (the stream carries frame indices and
/// timestamps, not a rate).
pub fn consume_stream(
    stream: &str,
    rig: &Rig,
    rig_document: &Value,
    name: &str,
    rate_num: u64,
    rate_den: u64,
) -> RigdriveResult<ConsumedClip> {
    let mut lines = stream.lines().filter(|l| !l.trim().is_empty());
    let header_line = lines
        .next()
        .ok_or_else(|| RigdriveError::new(LMN_RD_EMPTY, "the stream is empty"))?;
    let header: Value = serde_json::from_str(header_line).map_err(|e| {
        RigdriveError::new(LMN_RD_TYPE, format!("the stream header is not JSON: {e}"))
    })?;
    match header.get("format").and_then(Value::as_str) {
        Some(token) if token == RIGDRIVE_FORMAT => {}
        Some(token) => {
            return refusal(
                LMN_RD_FORMAT,
                format!("stream format is {token:?}, not {RIGDRIVE_FORMAT:?}"),
            );
        }
        None => {
            return refusal(
                LMN_RD_FORMAT,
                "the stream header carries no format token".into(),
            );
        }
    }
    let root_id = header
        .get("root")
        .and_then(Value::as_str)
        .ok_or_else(|| RigdriveError::new(LMN_RD_TYPE, "the stream header carries no root id"))?
        .to_string();
    let declared: Vec<String> = header
        .get("targets")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            RigdriveError::new(LMN_RD_TYPE, "the stream header carries no targets array")
        })?
        .iter()
        .map(|t| {
            t.as_str()
                .map(str::to_string)
                .ok_or_else(|| RigdriveError::new(LMN_RD_TYPE, "a header target is not a string"))
        })
        .collect::<RigdriveResult<Vec<String>>>()?;
    if rig.node_index(&root_id).is_none() {
        return refusal(
            LMN_RD_UNKNOWN_TARGET,
            format!(
                "stream root {root_id:?} is not a node of rig {:?}",
                rig.name
            ),
        );
    }
    for target in &declared {
        if rig.node_index(target).is_none() {
            return refusal(
                LMN_RD_UNKNOWN_TARGET,
                format!(
                    "stream target {target:?} is not a node of rig {:?}",
                    rig.name
                ),
            );
        }
    }

    let mut frames: Vec<StreamFrame> = Vec::new();
    for line in lines {
        let frame: Value = serde_json::from_str(line).map_err(|e| {
            RigdriveError::new(LMN_RD_TYPE, format!("a stream frame is not JSON: {e}"))
        })?;
        let index = frame.get("i").and_then(Value::as_i64).ok_or_else(|| {
            RigdriveError::new(LMN_RD_TYPE, "a stream frame carries no integer index")
        })?;
        if index < 0 {
            return refusal(
                LMN_RD_FRAME_ORDER,
                format!("frame index {index} is negative"),
            );
        }
        if let Some(prev) = frames.last()
            && index <= prev.index
        {
            return refusal(
                LMN_RD_FRAME_ORDER,
                format!(
                    "frame index {index} does not strictly follow {}",
                    prev.index
                ),
            );
        }
        let context = format!("frame {index} root");
        let root = vec_of::<3>(frame.get("root"), &context)?;
        let bones_obj = frame
            .get("bones")
            .and_then(Value::as_object)
            .ok_or_else(|| {
                RigdriveError::new(
                    LMN_RD_TYPE,
                    format!("frame {index} carries no bones object"),
                )
            })?;
        let mut bones = BTreeMap::new();
        for (id, value) in bones_obj {
            if !declared.contains(id) {
                return refusal(
                    LMN_RD_HEADER,
                    format!("frame {index} drives {id:?}, which the header never declared"),
                );
            }
            let context = format!("frame {index} bone {id}");
            let q = vec_of::<4>(Some(value), &context)?;
            let norm = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
            if (norm - 1.0).abs() > f64::from(QUAT_UNIT_TOLERANCE) {
                return refusal(
                    LMN_RD_QUATERNION,
                    format!(
                        "frame {index} bone {id} quaternion norm {norm} is outside the \
                         {QUAT_UNIT_TOLERANCE} unit tolerance"
                    ),
                );
            }
            bones.insert(id.clone(), q);
        }
        frames.push(StreamFrame { index, root, bones });
    }
    if frames.is_empty() {
        return refusal(LMN_RD_EMPTY, "the stream carries no frames".into());
    }

    // Lower to channels: the root's translation, then one
    // rotation channel per driven bone, in header order. A
    // key exists exactly where the stream carries a value.
    let mut channels: Vec<Value> = Vec::new();
    let root_keys: Vec<Value> = frames
        .iter()
        .map(|f| {
            json!({
                "frame": f.index,
                "value": [f.root[0], f.root[1], f.root[2]],
                "interp": "step",
            })
        })
        .collect();
    channels.push(json!({
        "target": {"kind": "joint", "name": root_id, "property": "translation"},
        "keys": root_keys,
    }));
    let mut driven_targets: Vec<String> = Vec::new();
    let mut total_keys = frames.len();
    for target in &declared {
        let keys: Vec<Value> = frames
            .iter()
            .filter_map(|f| {
                f.bones.get(target).map(|q| {
                    json!({
                        "frame": f.index,
                        // The stream carries [w, x, y, z]; the
                        // engine's rig/clip convention is
                        // [x, y, z, w] (rig.rs) — permute,
                        // component-exact.
                        "value": [q[1], q[2], q[3], q[0]],
                        "interp": "step",
                    })
                })
            })
            .collect();
        if keys.is_empty() {
            continue;
        }
        total_keys += keys.len();
        driven_targets.push(target.clone());
        channels.push(json!({
            "target": {"kind": "joint", "name": target, "property": "rotation"},
            "keys": keys,
        }));
    }

    let range_start = frames.first().expect("frames checked").index;
    let range_end = frames.last().expect("frames checked").index;
    let rig_identity = sha256_hex(to_canonical_json(rig_document).as_bytes());
    let document = json!({
        "format": MOTION_CLIP_FORMAT,
        "name": name,
        "rig": rig_identity,
        "rate": {"num": rate_num, "den": rate_den},
        "range": {"start": range_start, "end": range_end},
        "channels": channels,
        "op_log": [{
            "seq": 0,
            "actor": "converter",
            "session": "lumen-rigdrive-consumer",
            "op": "consume",
        }],
    });
    let bytes = to_canonical_json(&document).into_bytes();

    let undriven_targets: Vec<&String> = declared
        .iter()
        .filter(|t| !driven_targets.contains(t))
        .collect();
    let undriven_rig_nodes: Vec<&String> = rig
        .nodes
        .iter()
        .map(|n| &n.id)
        .filter(|id| *id != &root_id && !declared.contains(id))
        .collect();
    let report = json!({
        "format": CONSUMER_REPORT_FORMAT,
        "stream_format": RIGDRIVE_FORMAT,
        "rig": rig_identity,
        "rig_name": rig.name,
        "root": root_id,
        "frames": frames.len(),
        "range": {"start": range_start, "end": range_end},
        "rotation_channels": driven_targets.len(),
        "keys": total_keys,
        "driven_targets": driven_targets,
        "undriven_targets": undriven_targets,
        "undriven_rig_nodes": undriven_rig_nodes,
    });
    Ok(ConsumedClip {
        document,
        bytes,
        report,
    })
}
