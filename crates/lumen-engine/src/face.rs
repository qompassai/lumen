//! Facestate (M4 mechanism extract): the face group of a
//! motion-clip/2 document, solved per frame into channel
//! values consumed by `eval`.
//!
//! What the face group is (specification of record:
//! `torogao-format`'s `FORMATS.md` registry entry for
//! `torogao-motion-clip/2`, whose `fac` golden is built from
//! `Fac_` morph channels; channel taxonomy from the
//! facestate contract in `torogao-motion-clip`'s facetrack
//! specification): the clip's morph channels whose target
//! names a face channel —
//!
//! - a morph the rig declares as a face channel
//!   (`"face": true` on the rig's morph declaration — the
//!   rig-declared panel, whatever the morph is named), or
//! - a panel morph channel, named `Fac_*` (a morph weight in
//!   `[0, 1]`, the facecurves value range), or
//! - a material channel, named `mat.*`, bound by name to a
//!   material property; the closed material table below is
//!   the contract's table of record, and a `mat.` name
//!   outside it can never bind, so it refuses at load.
//!
//! Face-ness is therefore a rig declaration plus the two
//! name classes, never a name alone: an ordinary morph the
//! rig does not declare (a body's `smile`, say) is not a
//! face channel and never enters the face solve.
//!
//! A *face block* in this module is one face channel's
//! authored key track within one clip: target plus keys, in
//! file order (the `clip::Channel` the validator already
//! builds — extended here, not forked). The solve samples
//! each block at the clip's effective frame with the
//! evaluator's own channel semantics (step / linear /
//! Hermite), so a face value at a frame is the same number
//! the morph path would produce for that track alone.
//!
//! Composition: blocks from several loaded clips that name
//! the same channel compose by summation, clamped to the
//! channel's range — the expression-composition rule of the
//! face-script specification (weights sum, then clamp).
//! Within one clip a duplicate target is already refused by
//! the clip validator (`TG-CLIP-DUP-CHANNEL`), so summation
//! only ever arises across clips. Channels that are not face
//! channels keep the evaluator's last-clip-wins behaviour,
//! untouched.
//!
//! Validation is at clip load (the evaluator's seat, beside
//! its unknown-target check): malformed face content is a
//! typed [`FaceError`] in the format's `TG-FACE-*` vocabulary
//! (the codes the format owns for face data), never a repair,
//! a clamp, or a silent drop. Solving itself is total: every
//! input that reaches it has already been validated.

use std::fmt;

use crate::clip::{Channel, Clip};
use crate::eval::{effective_frame, evaluate_channel};
use crate::rig::Rig;

/// Prefix naming a panel morph (face) channel.
pub const FACE_CHANNEL_PREFIX: &str = "Fac_";
/// Prefix naming a material channel.
pub const MATERIAL_CHANNEL_PREFIX: &str = "mat.";
/// Inclusive lower bound of a panel morph channel's weight
/// (the facecurves value range).
pub const FACE_VALUE_MIN: f32 = 0.0;
/// Inclusive upper bound of a panel morph channel's weight.
pub const FACE_VALUE_MAX: f32 = 1.0;
/// Tolerance on the iris pattern weights summing to <= 1
/// (the facestate contract's tolerance).
pub const PATTERN_SUM_TOLERANCE: f32 = 1e-6;

/// One material channel of the facestate contract: a scalar
/// face-group channel under the `mat.` prefix, bound by name
/// to a material property, with its value range.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaterialChannel {
    /// The reserved channel id.
    pub id: &'static str,
    /// Inclusive lower bound of the channel's value.
    pub min: f32,
    /// Inclusive upper bound of the channel's value.
    pub max: f32,
}

/// The material channels of record. The three pattern
/// weights must additionally sum to <= 1 + tolerance at
/// every frame (checked at load, at every key frame of any
/// pattern channel).
pub const MATERIAL_CHANNELS: &[MaterialChannel] = &[
    MaterialChannel {
        id: "mat.iris_emissive_hue",
        min: 0.0,
        max: 360.0,
    },
    MaterialChannel {
        id: "mat.iris_emissive_intensity",
        min: 0.0,
        max: 1.0,
    },
    MaterialChannel {
        id: "mat.iris_pattern_natural",
        min: 0.0,
        max: 1.0,
    },
    MaterialChannel {
        id: "mat.iris_pattern_heart",
        min: 0.0,
        max: 1.0,
    },
    MaterialChannel {
        id: "mat.iris_pattern_spiral",
        min: 0.0,
        max: 1.0,
    },
    MaterialChannel {
        id: "mat.flush",
        min: 0.0,
        max: 1.0,
    },
];

/// The three iris pattern channels, in table order.
const PATTERN_CHANNELS: [&str; 3] = [
    "mat.iris_pattern_natural",
    "mat.iris_pattern_heart",
    "mat.iris_pattern_spiral",
];

/// What a face-group channel id is, under the contract.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FaceChannelClass {
    /// A panel morph-weight track (`Fac_*`).
    Morph,
    /// A material-parameter track from [`MATERIAL_CHANNELS`].
    Material(&'static MaterialChannel),
}

/// A typed refusal from the face layer: a stable `TG-FACE-`
/// code plus a human message, in the clip validator's shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FaceError {
    code: &'static str,
    message: String,
}

impl FaceError {
    fn new(code: &'static str, message: impl Into<String>) -> FaceError {
        FaceError {
            code,
            message: message.into(),
        }
    }

    /// The stable machine-readable code (for example
    /// `TG-FACE-VALUE-RANGE`).
    pub fn code(&self) -> &'static str {
        self.code
    }

    /// The human-readable explanation.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for FaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for FaceError {}

/// The result type every face operation returns.
pub type FaceResult<T> = Result<T, FaceError>;

/// Classifies one channel as a face block, when it is one:
/// a morph channel targeting a `Fac_*` panel channel or a
/// `mat.*` material channel. Any other channel is not part
/// of the face group. A `mat.*` name outside the material
/// table classifies as no class here; [`validate_clip_face`]
/// is the seat that refuses it, so classification alone
/// never silently drops a material track.
pub fn face_block_class(channel: &Channel) -> Option<FaceChannelClass> {
    if channel.kind != "morph" {
        return None;
    }
    if channel.name.starts_with(FACE_CHANNEL_PREFIX) {
        return Some(FaceChannelClass::Morph);
    }
    if channel.name.starts_with(MATERIAL_CHANNEL_PREFIX) {
        return MATERIAL_CHANNELS
            .iter()
            .find(|entry| entry.id == channel.name)
            .map(FaceChannelClass::Material);
    }
    None
}

/// True when the channel belongs to the face group: a morph
/// channel the rig declares as a face channel, a `Fac_*`
/// panel channel, or a `mat.*` material channel — counting
/// a `mat.*` morph channel whose name is outside the
/// material table (it is face-group content that validation
/// refuses, never a plain morph).
pub fn is_face_channel(channel: &Channel, rig: &Rig) -> bool {
    if channel.kind != "morph" {
        return false;
    }
    channel.name.starts_with(FACE_CHANNEL_PREFIX)
        || channel.name.starts_with(MATERIAL_CHANNEL_PREFIX)
        || rig
            .morphs
            .iter()
            .any(|morph| morph.id == channel.name && morph.face)
}

/// The inclusive value range of one face channel, when the
/// channel is a face channel: a material channel takes its
/// table range; a panel morph — `Fac_*` or rig-declared —
/// takes the facecurves weight range.
pub fn channel_range(channel: &Channel, rig: &Rig) -> Option<(f32, f32)> {
    match face_block_class(channel) {
        Some(FaceChannelClass::Material(entry)) => Some((entry.min, entry.max)),
        Some(FaceChannelClass::Morph) => Some((FACE_VALUE_MIN, FACE_VALUE_MAX)),
        None => {
            if is_face_channel(channel, rig) {
                Some((FACE_VALUE_MIN, FACE_VALUE_MAX))
            } else {
                None
            }
        }
    }
}

/// Clamps one composed face value to its channel's range.
/// Unclamped inputs are refused at load; this clamp is the
/// composition rule for summed blocks, not a repair.
pub fn clamp_face_value(channel: &Channel, rig: &Rig, value: f32) -> f32 {
    match channel_range(channel, rig) {
        Some((min, max)) => value.clamp(min, max),
        None => value,
    }
}

/// Validates every face block of a parsed clip: material
/// names resolve against the table, every key value sits in
/// its channel's range, and the iris pattern weights sum to
/// <= 1 + tolerance at every key frame of any pattern
/// channel. First failure wins, in file order.
pub fn validate_clip_face(clip: &Clip, rig: &Rig) -> FaceResult<()> {
    for channel in &clip.channels {
        if !is_face_channel(channel, rig) {
            continue;
        }
        if channel.name.starts_with(MATERIAL_CHANNEL_PREFIX) && face_block_class(channel).is_none()
        {
            return Err(FaceError::new(
                "TG-FACE-UNKNOWN-CHANNEL",
                format!(
                    "material channel {:?} is not in the material channel table",
                    channel.name
                ),
            ));
        }
        let (min, max) =
            channel_range(channel, rig).expect("a face channel has a range by construction");
        for key in &channel.keys {
            let value = key.value.first().copied().unwrap_or(0.0);
            if !value.is_finite() || value < min || value > max {
                return Err(FaceError::new(
                    "TG-FACE-VALUE-RANGE",
                    format!(
                        "face channel {:?} key at frame {} carries value {value}, \
                         outside {min}..={max}",
                        channel.name, key.frame
                    ),
                ));
            }
        }
    }
    validate_pattern_sum(clip)
}

/// The pattern-sum rule, sampled at the union of the three
/// pattern channels' key frames (the sampled sum is
/// piecewise-linear between key frames, so its extremes on
/// the authored segments sit at key frames of the channels
/// that compose it).
fn validate_pattern_sum(clip: &Clip) -> FaceResult<()> {
    let blocks: Vec<&Channel> = PATTERN_CHANNELS
        .iter()
        .filter_map(|id| {
            clip.channels
                .iter()
                .find(|channel| channel.kind == "morph" && channel.name == *id)
        })
        .collect();
    if blocks.is_empty() {
        return Ok(());
    }
    let mut frames: Vec<i64> = Vec::new();
    for block in &blocks {
        for key in &block.keys {
            if !frames.contains(&key.frame) {
                frames.push(key.frame);
            }
        }
    }
    frames.sort_unstable();
    for frame in frames {
        let sum: f32 = blocks
            .iter()
            .map(|block| {
                evaluate_channel(block, frame)
                    .first()
                    .copied()
                    .unwrap_or(0.0)
            })
            .sum();
        if sum > 1.0 + PATTERN_SUM_TOLERANCE {
            return Err(FaceError::new(
                "TG-FACE-PATTERN-SUM",
                format!("iris pattern weights sum to {sum} at frame {frame}, past 1"),
            ));
        }
    }
    Ok(())
}

/// Solves one clip's face group at one session frame: every
/// face block sampled at the clip's effective frame, in file
/// order, as (channel id, value) pairs. Composition across
/// clips (summation + clamp) is the evaluator's seat, which
/// owns the loaded clip set.
pub fn solve_clip_face(clip: &Clip, rig: &Rig, frame: i64) -> Vec<(String, f32)> {
    let clip_frame = effective_frame(clip, frame);
    let mut out = Vec::new();
    for channel in &clip.channels {
        if is_face_channel(channel, rig) {
            let value = evaluate_channel(channel, clip_frame)
                .first()
                .copied()
                .unwrap_or(0.0);
            out.push((channel.name.clone(), value));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::Key;

    fn block(name: &str, keys: Vec<(i64, f32)>) -> Channel {
        Channel {
            kind: "morph".to_string(),
            name: name.to_string(),
            property: "weight".to_string(),
            keys: keys
                .into_iter()
                .map(|(frame, value)| Key {
                    frame,
                    value: vec![value],
                    interp: "step".to_string(),
                    in_tangent: None,
                    out_tangent: None,
                })
                .collect(),
        }
    }

    fn plain_rig() -> Rig {
        let doc = serde_json::json!({
            "format": "lumen-rig/1",
            "name": "face-unit",
            "nodes": [{"id": "head", "parent": null, "translation": [0.0, 0.0, 0.0]}],
            "parameters": [],
            "morphs": [{"id": "smile", "node": "head", "face": true}],
            "sprites": []
        });
        Rig::from_value(&doc).expect("unit rig parses")
    }

    #[test]
    fn classification_follows_the_taxonomy() {
        assert_eq!(
            face_block_class(&block("Fac_EyeBlink_L", vec![(0, 0.0)])),
            Some(FaceChannelClass::Morph)
        );
        assert_eq!(
            face_block_class(&block("mat.flush", vec![(0, 0.0)])),
            Some(FaceChannelClass::Material(&MATERIAL_CHANNELS[5]))
        );
        assert_eq!(face_block_class(&block("smile", vec![(0, 0.0)])), None);
        let rig = plain_rig();
        assert!(is_face_channel(&block("mat.unknown", vec![(0, 0.0)]), &rig));
        assert_eq!(
            face_block_class(&block("mat.unknown", vec![(0, 0.0)])),
            None
        );
        // A rig-declared face morph is a face channel by
        // declaration, whatever its name; an undeclared one
        // is not.
        assert!(is_face_channel(&block("smile", vec![(0, 0.0)]), &rig));
        assert!(!is_face_channel(&block("frown", vec![(0, 0.0)]), &rig));
    }

    #[test]
    fn clamp_uses_the_channel_range() {
        let rig = plain_rig();
        let hue = block("mat.iris_emissive_hue", vec![(0, 0.0)]);
        assert_eq!(clamp_face_value(&hue, &rig, 400.0), 360.0);
        let blink = block("Fac_EyeBlink_L", vec![(0, 0.0)]);
        assert_eq!(clamp_face_value(&blink, &rig, 1.5), 1.0);
        assert_eq!(clamp_face_value(&blink, &rig, -0.5), 0.0);
        // A rig-declared face morph clamps to the panel range.
        let smile = block("smile", vec![(0, 0.0)]);
        assert_eq!(clamp_face_value(&smile, &rig, 1.5), 1.0);
    }
}
