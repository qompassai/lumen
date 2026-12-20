//! The frozen clip form (D-1397): a canonical serialisation of a clip
//! whose bytes — and therefore whose SHA-256 — are identical for
//! identical clips on every run and platform. Tracked or authored
//! motion enters the estate's shipped animation only through this
//! form: freeze first, then the frozen bytes are the artefact.
//!
//! Canonical form: one compact JSON object with keys in sorted order
//! (`blend, end, fps, frames, name, source, start`); `source` is
//! omitted when unset. Numbers use the JSON shortest round-trip form
//! (see `json::js_number`).

use crate::json::{self, Value};
use crate::pose::{Clip, Pose};
use crate::sha256;
use crate::{CoreError, CoreResult};

/// Serialise one pose as a JSON array of numbers.
fn pose_value(pose: &Pose) -> Value {
    Value::Arr(pose.iter().map(|&v| Value::Num(v)).collect())
}

/// The canonical value for a clip (keys sorted).
pub fn clip_value(clip: &Clip) -> Value {
    let mut pairs: Vec<(String, Value)> = vec![
        ("blend".to_string(), Value::Num(clip.blend as f64)),
        ("end".to_string(), Value::Num(clip.end as f64)),
        ("fps".to_string(), Value::Num(clip.fps)),
        (
            "frames".to_string(),
            Value::Arr(clip.frames.iter().map(pose_value).collect()),
        ),
        ("name".to_string(), Value::Str(clip.name.clone())),
    ];
    if let Some(source) = &clip.source {
        pairs.push(("source".to_string(), Value::Str(source.clone())));
    }
    pairs.push(("start".to_string(), Value::Num(clip.start as f64)));
    pairs.sort_by(|a, b| a.0.cmp(&b.0));
    Value::Obj(pairs)
}

/// The canonical frozen bytes of a clip.
pub fn freeze_clip(clip: &Clip) -> String {
    json::write_compact(&clip_value(clip))
}

/// The canonical frozen bytes of a clip set (a JSON array of frozen
/// clips, in the given order).
pub fn freeze_clips(clips: &[Clip]) -> String {
    json::write_compact(&Value::Arr(clips.iter().map(clip_value).collect()))
}

/// The SHA-256 (lowercase hex) of a clip's frozen bytes.
pub fn freeze_hash(clip: &Clip) -> String {
    sha256::hex(&sha256::sha256(freeze_clip(clip).as_bytes()))
}

/// Parse a frozen clip back. Validates the shape and the trim window;
/// numbers must be finite.
pub fn thaw_clip(text: &str) -> CoreResult<Clip> {
    let value = json::parse(text)?;
    clip_from_value(&value)
}

/// Parse one clip from a JSON value.
pub fn clip_from_value(value: &Value) -> CoreResult<Clip> {
    let shape = |m: &str| CoreError::Shape(m.to_string());
    let name = value
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| shape("clip.name must be a string"))?
        .to_string();
    let fps = value
        .get("fps")
        .and_then(Value::as_f64)
        .ok_or_else(|| shape("clip.fps must be a number"))?;
    let frames_value = value
        .get("frames")
        .and_then(Value::as_arr)
        .ok_or_else(|| shape("clip.frames must be an array"))?;
    let mut frames: Vec<Pose> = Vec::with_capacity(frames_value.len());
    for frame_value in frames_value {
        let channels = frame_value
            .as_arr()
            .ok_or_else(|| shape("each frame must be an array of numbers"))?;
        let mut pose: Pose = Vec::with_capacity(channels.len());
        for channel in channels {
            let v = channel
                .as_f64()
                .ok_or_else(|| shape("pose channels must be numbers"))?;
            if !v.is_finite() {
                return Err(shape("pose channels must be finite"));
            }
            pose.push(v);
        }
        frames.push(pose);
    }
    if frames.is_empty() {
        return Err(shape("clip.frames must not be empty"));
    }
    let count = |key: &str| -> CoreResult<usize> {
        value
            .get(key)
            .and_then(Value::as_f64)
            .and_then(|v| {
                if v >= 0.0 && v == v.trunc() {
                    Some(v as usize)
                } else {
                    None
                }
            })
            .ok_or_else(|| shape("clip window fields must be non-negative integers"))
    };
    let start = count("start")?;
    let end = count("end")?;
    let blend = count("blend")?;
    if start > end || end >= frames.len() {
        return Err(shape("clip trim window lies outside the frames"));
    }
    let source = match value.get("source") {
        None => None,
        Some(Value::Str(s)) => Some(s.clone()),
        Some(_) => return Err(shape("clip.source must be a string when present")),
    };
    Ok(Clip {
        source,
        name,
        fps,
        frames,
        start,
        end,
        blend,
    })
}
