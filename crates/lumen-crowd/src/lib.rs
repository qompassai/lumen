//! lumen-crowd — crowd animation foundation (B4).
//! Three data-shaped pieces over lumen-batch-sampler: a
//! clip-texture baker (clips sampled into a frames × bone
//! channels vertical atlas artefact, byte-identical twin bake),
//! a OneState-class CPU animation-graph sampler (single-state
//! graph script as data over the B1 sampler), and a montage
//! data model (prioritised clip segments over agents, with a
//! deterministic evaluator).

#![forbid(unsafe_code)]

use lumen_batch_sampler::{BoneTransform, Registry, SamplerError, Skeleton, WeightedClip, sample_batch};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrowdError { code: &'static str, message: String }
impl CrowdError {
    pub fn new(code: &'static str, m: impl Into<String>) -> Self { Self { code, message: m.into() } }
    pub fn code(&self) -> &'static str { self.code }
}
impl fmt::Display for CrowdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "{}: {}", self.code, self.message) }
}
impl std::error::Error for CrowdError {}
impl From<SamplerError> for CrowdError {
    fn from(e: SamplerError) -> Self { CrowdError::new("LCROWD-SAMPLER", e.to_string()) }
}
pub type Result<T> = std::result::Result<T, CrowdError>;
fn err<T>(code: &'static str, m: impl Into<String>) -> Result<T> { Err(CrowdError::new(code, m)) }

pub const CHANNELS_PER_BONE: usize = 10; // pos3 + quat4 + scale3

/// A baked clip texture: a vertical atlas — one row per frame,
/// each row holding every bone's 10 channels in bone order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipTexture {
    pub clip: String,
    pub fps: u32,
    pub frames: u32,
    pub bones: u32,
    /// Row-major atlas data: frames × (bones × 10).
    pub data: Vec<f32>,
}
impl ClipTexture {
    pub fn row(&self, frame: u32) -> Result<&[f32]> {
        if frame >= self.frames { return err("LCROWD-FRAME-RANGE", "frame outside atlas"); }
        let w = self.bones as usize * CHANNELS_PER_BONE;
        Ok(&self.data[frame as usize * w..(frame as usize + 1) * w])
    }
    pub fn pose_at(&self, frame: u32) -> Result<Vec<BoneTransform>> {
        let row = self.row(frame)?;
        let mut out = Vec::with_capacity(self.bones as usize);
        for b in 0..self.bones as usize {
            let o = b * CHANNELS_PER_BONE;
            out.push(BoneTransform { pos: [row[o], row[o+1], row[o+2]], quat: [row[o+3], row[o+4], row[o+5], row[o+6]], scale: [row[o+7], row[o+8], row[o+9]] });
        }
        Ok(out)
    }
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(self.data.len() * 4 + 32);
        v.extend_from_slice(self.clip.as_bytes()); v.push(0);
        for x in [self.fps, self.frames, self.bones] { v.extend_from_slice(&x.to_le_bytes()); }
        for x in &self.data { v.extend_from_slice(&x.to_le_bytes()); }
        v
    }
    pub fn hash(&self) -> String { let mut h = Sha256::new(); h.update(self.to_bytes()); h.finalize().iter().map(|b| format!("{b:02x}")).collect() }
}

/// Bake one registered clip into a clip texture at `fps`.
pub fn bake_clip_texture(registry: &Registry, skeleton: &Skeleton, rest: &[BoneTransform], clip_name: &str, fps: u32) -> Result<ClipTexture> {
    if fps == 0 || fps > 240 { return err("LCROWD-BAD-FPS", "fps outside 1..=240"); }
    let clip = registry.get(clip_name)?;
    let frames = (clip.duration * fps as f32).ceil() as u32;
    if frames == 0 { return err("LCROWD-EMPTY", "clip bakes to zero frames"); }
    let mut data = Vec::with_capacity(frames as usize * skeleton.bone_count() * CHANNELS_PER_BONE);
    for f in 0..frames {
        let t = f as f32 / fps as f32;
        let pose = sample_batch(registry, skeleton, rest, &[WeightedClip { clip: clip_name.to_string(), weight: 1.0, time: t }])?;
        for b in &pose { for x in b.pos.iter().chain(b.quat.iter()).chain(b.scale.iter()) { data.push(*x); } }
    }
    Ok(ClipTexture { clip: clip_name.to_string(), fps, frames, bones: skeleton.bone_count() as u32, data })
}

/// OneState-class graph script as data: a single state playing
/// one clip, with a speed and a per-agent phase offset — the
/// CPU graph sampler evaluates it over the B1 sampler.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OneState { pub clip: String, pub speed: f32, pub looping: bool }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Agent { pub phase: f32 }
pub fn sample_one_state(registry: &Registry, skeleton: &Skeleton, rest: &[BoneTransform], graph: &OneState, agent: &Agent, time: f32) -> Result<Vec<BoneTransform>> {
    if !graph.speed.is_finite() || graph.speed <= 0.0 { return err("LCROWD-BAD-SPEED", "speed must be finite and > 0"); }
    if !agent.phase.is_finite() || !time.is_finite() || time < 0.0 { return err("LCROWD-BAD-TIME", "phase/time"); }
    let clip = registry.get(&graph.clip)?;
    let mut t = (time * graph.speed + agent.phase) % clip.duration;
    if !graph.looping && time * graph.speed + agent.phase >= clip.duration { t = clip.duration - f32::EPSILON; }
    Ok(sample_batch(registry, skeleton, rest, &[WeightedClip { clip: graph.clip.clone(), weight: 1.0, time: t }])?)
}

/// A montage: prioritised clip segments over agent ranges.
/// Higher priority wins; ties break by segment order (data
/// order is the deterministic tiebreak of record).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MontageSegment { pub clip: String, pub priority: i32, pub start: f32, pub duration: f32, pub agent_from: u32, pub agent_to: u32 }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Montage { pub segments: Vec<MontageSegment> }
impl Montage {
    pub fn validate(&self, registry: &Registry) -> Result<()> {
        for s in &self.segments {
            registry.get(&s.clip)?;
            if !s.start.is_finite() || s.start < 0.0 || !s.duration.is_finite() || s.duration <= 0.0 { return err("LCROWD-BAD-SEGMENT", "segment start/duration"); }
            if s.agent_from > s.agent_to { return err("LCROWD-BAD-AGENTS", "agent range inverted"); }
        }
        Ok(())
    }
    /// The winning segment for one agent at one time, if any.
    pub fn active_segment(&self, agent: u32, time: f32) -> Option<&MontageSegment> {
        let mut best: Option<&MontageSegment> = None;
        for s in &self.segments {
            if agent >= s.agent_from && agent <= s.agent_to && time >= s.start && time < s.start + s.duration {
                match best { None => best = Some(s), Some(b) if s.priority > b.priority => best = Some(s), _ => {} }
            }
        }
        best
    }
    /// Evaluate every agent's pose at `time`; agents with no
    /// active segment hold the rest pose.
    pub fn evaluate(&self, registry: &Registry, skeleton: &Skeleton, rest: &[BoneTransform], agents: u32, time: f32) -> Result<Vec<Vec<BoneTransform>>> {
        self.validate(registry)?;
        if !time.is_finite() || time < 0.0 { return err("LCROWD-BAD-TIME", "time"); }
        let mut out = Vec::with_capacity(agents as usize);
        for a in 0..agents {
            match self.active_segment(a, time) {
                Some(s) => out.push(sample_batch(registry, skeleton, rest, &[WeightedClip { clip: s.clip.clone(), weight: 1.0, time: time - s.start }])?),
                None => out.push(rest.to_vec()),
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumen_batch_sampler::{Channel, Clip, Curve, CurveBinding, Key};
    fn fixture() -> (Registry, Skeleton, Vec<BoneTransform>) {
        let s = Skeleton::new(vec![-1, 0]).unwrap();
        let rest = vec![BoneTransform::default(); 2];
        let mut r = Registry::new();
        for (name, v) in [("walk", 2.0), ("wave", 4.0)] {
            r.register(Clip::new(name, 1.0,
                vec![Curve { id: 1, keys: vec![Key { time: 0.0, value: 0.0 }, Key { time: 1.0, value: v }] }],
                vec![CurveBinding { curve: 1, bone: 1, channel: Channel::PosX }], &s).unwrap()).unwrap();
        }
        (r, s, rest)
    }
    // validation
    #[test] fn clip_texture_layout_and_roundtrip() {
        let (r, s, rest) = fixture();
        let tex = bake_clip_texture(&r, &s, &rest, "walk", 10).unwrap();
        assert_eq!(tex.frames, 10);
        assert_eq!(tex.bones, 2);
        assert_eq!(tex.data.len(), 10 * 2 * CHANNELS_PER_BONE);
        let pose = tex.pose_at(5).unwrap();
        assert_eq!(pose[1].pos[0], 1.0);
    }
    #[test] fn clip_texture_twin_bake_byte_identical() {
        let (r, s, rest) = fixture();
        let a = bake_clip_texture(&r, &s, &rest, "wave", 30).unwrap();
        let b = bake_clip_texture(&r, &s, &rest, "wave", 30).unwrap();
        assert_eq!(a.to_bytes(), b.to_bytes());
        assert_eq!(a.hash(), b.hash());
    }
    #[test] fn one_state_phase_offsets_agents() {
        let (r, s, rest) = fixture();
        let g = OneState { clip: "walk".into(), speed: 1.0, looping: true };
        let p0 = sample_one_state(&r, &s, &rest, &g, &Agent { phase: 0.0 }, 0.0).unwrap();
        let p1 = sample_one_state(&r, &s, &rest, &g, &Agent { phase: 0.5 }, 0.0).unwrap();
        assert_eq!(p0[1].pos[0], 0.0);
        assert_eq!(p1[1].pos[0], 1.0);
    }
    #[test] fn montage_priority_wins_and_rest_holds() {
        let (r, s, rest) = fixture();
        let m = Montage { segments: vec![
            MontageSegment { clip: "walk".into(), priority: 1, start: 0.0, duration: 1.0, agent_from: 0, agent_to: 9 },
            MontageSegment { clip: "wave".into(), priority: 5, start: 0.0, duration: 1.0, agent_from: 0, agent_to: 0 },
        ] };
        let out = m.evaluate(&r, &s, &rest, 2, 0.5).unwrap();
        assert_eq!(out[0][1].pos[0], 2.0); // wave wins for agent 0
        assert_eq!(out[1][1].pos[0], 1.0); // walk for agent 1
        let idle = m.evaluate(&r, &s, &rest, 1, 5.0).unwrap();
        assert_eq!(idle[0], rest);
    }
    // adversarial
    #[test] fn refuses_bad_fps_unknown_clip_frame_range() {
        let (r, s, rest) = fixture();
        assert_eq!(bake_clip_texture(&r, &s, &rest, "walk", 0).unwrap_err().code(), "LCROWD-BAD-FPS");
        assert!(bake_clip_texture(&r, &s, &rest, "nope", 10).is_err());
        let tex = bake_clip_texture(&r, &s, &rest, "walk", 10).unwrap();
        assert_eq!(tex.pose_at(99).unwrap_err().code(), "LCROWD-FRAME-RANGE");
    }
    #[test] fn refuses_bad_speed_and_inverted_segment() {
        let (r, s, rest) = fixture();
        let g = OneState { clip: "walk".into(), speed: 0.0, looping: true };
        assert_eq!(sample_one_state(&r, &s, &rest, &g, &Agent { phase: 0.0 }, 0.0).unwrap_err().code(), "LCROWD-BAD-SPEED");
        let m = Montage { segments: vec![MontageSegment { clip: "walk".into(), priority: 1, start: 0.0, duration: 1.0, agent_from: 5, agent_to: 2 }] };
        assert_eq!(m.validate(&r).unwrap_err().code(), "LCROWD-BAD-AGENTS");
        let m2 = Montage { segments: vec![MontageSegment { clip: "walk".into(), priority: 1, start: 0.0, duration: 0.0, agent_from: 0, agent_to: 1 }] };
        assert_eq!(m2.validate(&r).unwrap_err().code(), "LCROWD-BAD-SEGMENT");
    }
}
