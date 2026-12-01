//! The deformer: deterministic evaluation of a puppet at a
//! frame.
//!
//! Bone pose comes from the document's animation tracks. Each
//! bone's sampled angle offset is clamped to the bone's declared
//! limits — and the clamp is *reported*, never silent: an
//! evaluation carries one [`LimitEvent`] per (bone, frame) whose
//! requested offset exceeded its limits, naming the requested
//! and applied values. The skinning itself is plain linear blend
//! skinning in document space: each bone rigidly rotates space
//! about its posed head by its accumulated chain delta, vertices
//! blend their bones' results by weight, and rigidity then
//! scales the displacement toward the rest position.
//!
//! Evaluation is a pure function of (document, frame): fixed
//! iteration order (bones in document order, weight entries in
//! stored order), no randomness, no time source. Evaluating the
//! same document at the same frame twice produces byte-identical
//! output under canonical serialization.

use crate::model::{BoneTrack, Puppet, RootKey};

/// A bone's posed state at the evaluated frame.
#[derive(Debug, Clone, PartialEq)]
pub struct BoneWorld {
    /// Posed head position, document coordinates.
    pub head: [f64; 2],
    /// Posed absolute angle (rest angle + accumulated delta).
    pub angle: f64,
    /// Accumulated chain delta: the sum of clamped pose offsets
    /// from the chain's root down to and including this bone.
    /// This is the rotation the bone applies to rest space.
    pub chain_delta: f64,
    /// The clamped offset this bone's own track requested at
    /// this frame (equals the sampled offset when no clamp
    /// occurred).
    pub applied_offset: f64,
}

/// One angle-limit clamp, reported per the data contract: the
/// track asked for `requested`, the bone's limits applied
/// `applied`. Evaluation never silently exceeds a limit, and
/// never silently clamps one either.
#[derive(Debug, Clone, PartialEq)]
pub struct LimitEvent {
    pub bone: u32,
    pub frame: i64,
    pub requested: f64,
    pub applied: f64,
}

/// The result of evaluating a puppet at one frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Evaluation {
    pub frame: i64,
    /// Deformed vertex positions, in vertex order.
    pub vertices: Vec<[f64; 2]>,
    /// Posed bones, in bone order — the authoring surface draws
    /// the skeleton from this.
    pub bones: Vec<BoneWorld>,
    /// Every limit clamp that occurred at this frame.
    pub limit_events: Vec<LimitEvent>,
}

fn sample_angle_track(track: &BoneTrack, frame: i64) -> f64 {
    sample_keys(track.keys.iter().map(|k| (k.frame, k.offset)), frame)
}

fn sample_root_track(keys: &[RootKey], frame: i64) -> [f64; 2] {
    if keys.is_empty() {
        return [0.0, 0.0];
    }
    if frame <= keys[0].frame {
        return keys[0].offset;
    }
    let last = &keys[keys.len() - 1];
    if frame >= last.frame {
        return last.offset;
    }
    for pair in keys.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if frame >= a.frame && frame <= b.frame {
            let t = (frame - a.frame) as f64 / (b.frame - a.frame) as f64;
            return [
                a.offset[0] + (b.offset[0] - a.offset[0]) * t,
                a.offset[1] + (b.offset[1] - a.offset[1]) * t,
            ];
        }
    }
    last.offset
}

fn sample_keys(keys: impl Iterator<Item = (i64, f64)>, frame: i64) -> f64 {
    let keys: Vec<(i64, f64)> = keys.collect();
    if keys.is_empty() {
        return 0.0;
    }
    if frame <= keys[0].0 {
        return keys[0].1;
    }
    let last = keys[keys.len() - 1];
    if frame >= last.0 {
        return last.1;
    }
    for pair in keys.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if frame >= a.0 && frame <= b.0 {
            let t = (frame - a.0) as f64 / (b.0 - a.0) as f64;
            return a.1 + (b.1 - a.1) * t;
        }
    }
    last.1
}

fn rotate(delta: f64, v: [f64; 2]) -> [f64; 2] {
    let (sin, cos) = delta.sin_cos();
    [cos * v[0] - sin * v[1], sin * v[0] + cos * v[1]]
}

impl Puppet {
    /// Evaluates the puppet at `frame`. The document is assumed
    /// validated ([`Puppet::validate`]); evaluation itself never
    /// fails and never repairs — invalid documents are refused
    /// at load and at freeze time, upstream of here.
    pub fn evaluate(&self, frame: i64) -> Evaluation {
        let root_offset = sample_root_track(&self.animation.root_keys, frame);
        let mut limit_events = Vec::new();
        let mut worlds: Vec<BoneWorld> = Vec::with_capacity(self.bones.len());
        for (i, bone) in self.bones.iter().enumerate() {
            let requested = self
                .animation
                .bone_tracks
                .iter()
                .find(|t| t.bone as usize == i)
                .map(|t| sample_angle_track(t, frame))
                .unwrap_or(0.0);
            let applied = requested.clamp(bone.angle_min, bone.angle_max);
            if applied != requested {
                limit_events.push(LimitEvent {
                    bone: i as u32,
                    frame,
                    requested,
                    applied,
                });
            }
            let (parent_delta, head) = match bone.parent {
                None => (
                    0.0,
                    [
                        bone.rest_head[0] + root_offset[0],
                        bone.rest_head[1] + root_offset[1],
                    ],
                ),
                Some(parent) => {
                    let p = &worlds[parent as usize];
                    let parent_bone = &self.bones[parent as usize];
                    let rest_offset = [
                        bone.rest_head[0] - parent_bone.rest_head[0],
                        bone.rest_head[1] - parent_bone.rest_head[1],
                    ];
                    let rotated = rotate(p.chain_delta, rest_offset);
                    (
                        p.chain_delta,
                        [p.head[0] + rotated[0], p.head[1] + rotated[1]],
                    )
                }
            };
            let chain_delta = parent_delta + applied;
            worlds.push(BoneWorld {
                head,
                angle: bone.rest_angle + chain_delta,
                chain_delta,
                applied_offset: applied,
            });
        }
        let mut vertices = Vec::with_capacity(self.mesh.vertices.len());
        for (i, rest) in self.mesh.vertices.iter().enumerate() {
            let vw = &self.weights[i];
            if vw.entries.is_empty() {
                vertices.push(*rest);
                continue;
            }
            let mut skinned = [0.0f64, 0.0f64];
            for entry in &vw.entries {
                let bone = &self.bones[entry.bone as usize];
                let world = &worlds[entry.bone as usize];
                let relative = [rest[0] - bone.rest_head[0], rest[1] - bone.rest_head[1]];
                let rotated = rotate(world.chain_delta, relative);
                skinned[0] += entry.weight * (world.head[0] + rotated[0]);
                skinned[1] += entry.weight * (world.head[1] + rotated[1]);
            }
            let rigidity = self.rigidity[i];
            vertices.push([
                rest[0] + (1.0 - rigidity) * (skinned[0] - rest[0]),
                rest[1] + (1.0 - rigidity) * (skinned[1] - rest[1]),
            ]);
        }
        Evaluation {
            frame,
            vertices,
            bones: worlds,
            limit_events,
        }
    }
}
