//! Motion-guide stabilisation: authored curves that a tracked
//! performance is soft-clamped toward. (SPEC-RE §5.)
//!
//! Document format `OpenSprite/curves-1` (the legacy alias
//! `SpriteRig/curves-1` is accepted with identical channels). Channels
//! 0/1 are in fractions of character height; channels 2..=19 and 21
//! are in degrees. Channel 20 (the cycle phase) is never guidable.

use crate::geom::{clamp01, wrap};
use crate::json::{self, Value};
use crate::pose::{Pose, solve};
use crate::rig::RigData;
use crate::{CoreError, CoreResult};

/// One guide channel: monotone-Hermite keys `[[t, v], ...]` plus the
/// soft-clamp allowance (same unit as the channel).
#[derive(Debug, Clone, PartialEq)]
pub struct Curve {
    pub keys: Vec<[f64; 2]>,
    pub allowance: f64,
}

/// A parsed, validated motion guide.
#[derive(Debug, Clone, PartialEq)]
pub struct Guide {
    pub format: String,
    /// Channels in ascending id order.
    pub channels: Vec<(u8, Curve)>,
    pub ground: bool,
}

const ERR_CHOOSE: &str = "Choose an OpenSprite motion guide.";
const ERR_KEYS: &str = "Invalid motion guide keyframes.";

/// Parse and validate a motion-guide document. Every validation rule
/// of the reference is enforced: format tag, channel id set
/// (0..=19 and 21), key shape, time range `[0, 86400]` and strict
/// increase, value range (1 for channels 0/1, 1080 otherwise), and
/// allowance in `[0, 180]` (0 = hard lock).
///
/// # Errors
/// Returns [`CoreError::Guide`] with the reference's own message
/// for the first violation found: the choose-a-guide message for
/// an unparseable document, a wrong format tag, or an empty
/// channel set; the invalid-keyframes message for any channel,
/// key, or allowance violation.
pub fn parse_guide(raw: &str) -> CoreResult<Guide> {
    let data = json::parse(raw).map_err(|_| CoreError::Guide(ERR_CHOOSE.to_string()))?;
    let format = data.get("format").and_then(Value::as_str).unwrap_or("");
    if format != "OpenSprite/curves-1" && format != "SpriteRig/curves-1" {
        return Err(CoreError::Guide(ERR_CHOOSE.to_string()));
    }
    let channels_obj = match data.get("channels") {
        Some(Value::Obj(pairs)) if !pairs.is_empty() => pairs,
        _ => return Err(CoreError::Guide(ERR_CHOOSE.to_string())),
    };
    let mut channels: Vec<(u8, Curve)> = Vec::new();
    for (id_text, curve) in channels_obj {
        let id: u8 = match parse_channel_id(id_text) {
            Some(id) => id,
            None => return Err(CoreError::Guide(ERR_KEYS.to_string())),
        };
        let keys_value = curve.get("keys").and_then(Value::as_arr);
        let allowance = curve.get("allowance").and_then(Value::as_f64);
        let (Some(keys_value), Some(allowance)) = (keys_value, allowance) else {
            return Err(CoreError::Guide(ERR_KEYS.to_string()));
        };
        if keys_value.is_empty() || !allowance.is_finite() || !(0.0..=180.0).contains(&allowance) {
            return Err(CoreError::Guide(ERR_KEYS.to_string()));
        }
        let value_bound = if id < 2 { 1.0 } else { 1080.0 };
        let mut keys: Vec<[f64; 2]> = Vec::with_capacity(keys_value.len());
        for (idx, key) in keys_value.iter().enumerate() {
            let pair = key.as_arr();
            let valid = match pair {
                Some(pair) if pair.len() == 2 => {
                    let t = pair[0].as_f64();
                    let v = pair[1].as_f64();
                    match (t, v) {
                        (Some(t), Some(v)) => {
                            t.is_finite()
                                && v.is_finite()
                                && (0.0..=86400.0).contains(&t)
                                && v.abs() <= value_bound
                                && (idx == 0 || t > keys[idx - 1][0])
                        }
                        _ => false,
                    }
                }
                _ => false,
            };
            if !valid {
                return Err(CoreError::Guide(ERR_KEYS.to_string()));
            }
            let pair = pair.unwrap_or(&[]);
            keys.push([
                pair[0].as_f64().unwrap_or(0.0),
                pair[1].as_f64().unwrap_or(0.0),
            ]);
        }
        channels.push((id, Curve { keys, allowance }));
    }
    channels.sort_by_key(|(id, _)| *id);
    Ok(Guide {
        format: format.to_string(),
        channels,
        ground: data.get("ground").and_then(Value::as_bool).unwrap_or(false),
    })
}

/// Channel ids are `0..=19` or `21`, in canonical decimal form
/// (the reference regex is `/^([0-9]|1[0-9]|21)$/`).
fn parse_channel_id(text: &str) -> Option<u8> {
    let id: u8 = text.parse().ok()?;
    if text != id.to_string() {
        return None;
    }
    if id <= 19 || id == 21 { Some(id) } else { None }
}

/// Evaluate one channel's curve at time `t`: monotone Hermite
/// (Fritsch–Carlson harmonic-mean slopes, zero slope at the ends and
/// at sign changes), holding the end values outside the key range.
#[must_use]
#[allow(clippy::many_single_char_names)] // Hermite basis terms keep their one-letter names
pub fn curve_value(keys: &[[f64; 2]], t: f64) -> f64 {
    let next = keys.iter().position(|row| row[0] > t);
    let next = match next {
        None => return keys[keys.len() - 1][1],
        Some(0) => return keys[0][1],
        Some(n) => n,
    };
    let k = next - 1;
    let a = keys[k];
    let b = keys[k + 1];
    let dur = b[0] - a[0];
    let x = clamp01((t - a[0]) / dur);
    let slope = |j: usize| -> f64 {
        if j < 1 || j == keys.len() - 1 {
            return 0.0;
        }
        let l = (keys[j][1] - keys[j - 1][1]) / (keys[j][0] - keys[j - 1][0]);
        let r = (keys[j + 1][1] - keys[j][1]) / (keys[j + 1][0] - keys[j][0]);
        if l * r > 0.0 {
            2.0 * l * r / (l + r)
        } else {
            0.0
        }
    };
    a[1] + (b[1] - a[1]) * x * x * (3.0 - 2.0 * x)
        + dur * x * (1.0 - x) * ((1.0 - x) * slope(k) - x * slope(k + 1))
}

/// Apply a guide to a pose at time `t`: each guided channel is pulled
/// toward its curve value through a tanh soft clamp of radius
/// `allowance` (an allowance of 0 hard-locks the channel to the
/// curve). With `ground` set, root y is recomputed afterwards so the
/// lower solved foot aligns with the floor. Without a guide the pose
/// is returned unchanged. The input pose is never mutated.
#[must_use]
pub fn guided(p: &Pose, guide: Option<&Guide>, t: f64, rig: &RigData) -> Pose {
    let Some(guide) = guide else {
        return p.clone();
    };
    let mut out = p.clone();
    for (id, curve) in &guide.channels {
        let id = *id as usize;
        let unit = if id < 2 {
            1.0
        } else {
            std::f64::consts::PI / 180.0
        };
        let center = curve_value(&curve.keys, t) * unit;
        let limit = curve.allowance * unit;
        let current = out.get(id).copied().unwrap_or(center);
        let error = if id < 2 {
            current - center
        } else {
            wrap(current - center)
        };
        let value = center
            + if limit == 0.0 {
                0.0
            } else {
                limit * (error / limit).tanh()
            };
        if id >= out.len() {
            out.resize(id + 1, 0.0);
        }
        out[id] = value;
    }
    if guide.ground {
        let r = &rig.joints;
        if out.len() < 21 {
            out.resize(21, 0.0);
        }
        out[1] = 0.0;
        let with_offsets: Pose = out
            .iter()
            .enumerate()
            .map(|(i, v)| v + if i < 19 { rig.offsets[i] } else { 0.0 })
            .collect();
        let q = solve(r, &with_offsets, rig.height);
        out[1] = (rig.ankle_shift - (q[13].y - r[13].y).max(q[17].y - r[17].y)) / rig.height;
    }
    out
}
