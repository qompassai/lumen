//! The adapter-facing source motion model. A format adapter
//! (plan Phases 1–3) reads foreign bytes and produces a
//! [`SourceMotion`]: per-joint local keys in **profile
//! space** (profile units, profile frame), at integer source
//! frames, plus scalar morph keys. The retarget core consumes
//! exactly this model and nothing else — no adapter detail
//! leaks past it.
//!
//! A rotation key is either a quaternion or an Euler triple
//! with its **declared** order: BVH channel orders vary per
//! joint and per file and are read from the file, never
//! assumed (plan §1.3). The core honours the declaration; a
//! file whose declaration is wrong produces a census-visible
//! wrong motion, which is what the convention controls exist
//! to catch.

use serde_json::{Value, json};

use crate::math::{EulerOrder, Quat, Vec3, q_from_euler, q_norm};

/// One rotation key value: a quaternion, or an Euler triple
/// (angles indexed by axis, X/Y/Z) with its declared order
/// and unit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RotationKey {
    /// A unit quaternion `[x, y, z, w]`.
    Quat(Quat),
    /// Euler angles with a declared composition order.
    Euler {
        /// Angles indexed by axis (0 = X, 1 = Y, 2 = Z).
        angles: [f64; 3],
        /// The declared composition order.
        order: EulerOrder,
        /// True when the angles are in degrees (AMC, most
        /// BVH tooling), false for radians (SMD).
        degrees: bool,
    },
}

impl RotationKey {
    /// The key as a quaternion, honouring the declaration.
    pub fn to_quat(&self) -> Quat {
        match self {
            RotationKey::Quat(q) => q_norm(*q),
            RotationKey::Euler {
                angles,
                order,
                degrees,
            } => q_from_euler(*order, *angles, *degrees),
        }
    }

    fn to_value(self) -> Value {
        match self {
            RotationKey::Quat(q) => json!({"quat": q}),
            RotationKey::Euler {
                angles,
                order,
                degrees,
            } => json!({
                "euler": angles,
                "order": order.token(),
                "degrees": degrees,
            }),
        }
    }
}

/// One key of a joint channel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JointKey {
    /// Integer source frame.
    pub frame: i64,
    /// Local translation in profile units; `None` rides the
    /// rest offset.
    pub translation: Option<Vec3>,
    /// Local rotation; `None` rides the rest rotation.
    pub rotation: Option<RotationKey>,
}

/// One joint's channel: keys at strictly increasing frames.
#[derive(Debug, Clone, PartialEq)]
pub struct JointChannel {
    /// The profile joint name.
    pub joint: String,
    /// Keys in frame order.
    pub keys: Vec<JointKey>,
}

/// One morph's channel: scalar weight keys.
#[derive(Debug, Clone, PartialEq)]
pub struct MorphChannel {
    /// The profile morph name.
    pub morph: String,
    /// `(frame, weight)` keys at strictly increasing frames.
    pub keys: Vec<(i64, f64)>,
}

/// A source motion in profile space.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceMotion {
    /// The profile this motion is expressed against.
    pub profile: String,
    /// Seconds per source frame (BVH frame time; the
    /// reciprocal of the source rate).
    pub frame_time: f64,
    /// Joint channels.
    pub joints: Vec<JointChannel>,
    /// Morph channels.
    pub morphs: Vec<MorphChannel>,
}

impl SourceMotion {
    /// The last keyed source frame across all channels, or 0
    /// for an empty motion.
    pub fn last_frame(&self) -> i64 {
        let mut last = 0;
        for ch in &self.joints {
            if let Some(k) = ch.keys.last() {
                last = last.max(k.frame);
            }
        }
        for ch in &self.morphs {
            if let Some((f, _)) = ch.keys.last() {
                last = last.max(*f);
            }
        }
        last
    }

    /// The canonical JSON serialization of the motion — the
    /// bytes the ingest record's source-motion hash covers.
    /// Pure function of the motion's content.
    pub fn to_value(&self) -> Value {
        let joints: Vec<Value> = self
            .joints
            .iter()
            .map(|ch| {
                json!({
                    "joint": ch.joint,
                    "keys": ch.keys.iter().map(|k| {
                        json!({
                            "frame": k.frame,
                            "translation": k.translation,
                            "rotation": k.rotation.map(|r| r.to_value()),
                        })
                    }).collect::<Vec<_>>(),
                })
            })
            .collect();
        let morphs: Vec<Value> = self
            .morphs
            .iter()
            .map(|ch| {
                json!({
                    "morph": ch.morph,
                    "keys": ch.keys.iter().map(|(f, w)| json!({"frame": f, "weight": w})).collect::<Vec<_>>(),
                })
            })
            .collect();
        json!({
            "profile": self.profile,
            "frame_time": self.frame_time,
            "joints": joints,
            "morphs": morphs,
        })
    }

    /// SHA-256 of the motion's canonical serialization.
    pub fn hash(&self) -> String {
        lumen_engine::canonical::sha256_hex(
            lumen_engine::canonical::to_canonical_json(&self.to_value()).as_bytes(),
        )
    }
}
