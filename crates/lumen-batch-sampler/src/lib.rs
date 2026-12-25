//! lumen-batch-sampler — deterministic batch curve sampler (B1).
//! Clips registered by name; bones as flat index/parent arrays;
//! curves addressed by generic curve IDs; a batch sampling
//! operation producing posed bone arrays from (clip set,
//! per-clip weights, time). Pure decide()-style core: no clock,
//! no randomness, no I/O. Same inputs, byte-identical pose out.

#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt;

pub const MAX_BONES: usize = 1024;
pub const MAX_CLIPS: usize = 256;
pub const MAX_KEYS_PER_CURVE: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SamplerError { code: &'static str, message: String }
impl SamplerError {
    pub fn new(code: &'static str, m: impl Into<String>) -> Self { Self { code, message: m.into() } }
    pub fn code(&self) -> &'static str { self.code }
}
impl fmt::Display for SamplerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "{}: {}", self.code, self.message) }
}
impl std::error::Error for SamplerError {}
pub type Result<T> = std::result::Result<T, SamplerError>;
fn err<T>(code: &'static str, m: impl Into<String>) -> Result<T> { Err(SamplerError::new(code, m)) }

/// Generic curve identifier. Curves are addressed by ID alone;
/// the binding table says which bone channel a curve drives.
pub type CurveId = u32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Channel { PosX, PosY, PosZ, RotX, RotY, RotZ, RotW, ScaleX, ScaleY, ScaleZ }
impl Channel {
    fn slot(self) -> usize {
        match self { Channel::PosX=>0, Channel::PosY=>1, Channel::PosZ=>2, Channel::RotX=>3, Channel::RotY=>4, Channel::RotZ=>5, Channel::RotW=>6, Channel::ScaleX=>7, Channel::ScaleY=>8, Channel::ScaleZ=>9 }
    }
}

/// One bone's local transform. Quaternions are (x, y, z, w).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BoneTransform { pub pos: [f32; 3], pub quat: [f32; 4], pub scale: [f32; 3] }
impl Default for BoneTransform {
    fn default() -> Self { Self { pos: [0.0; 3], quat: [0.0, 0.0, 0.0, 1.0], scale: [1.0; 3] } }
}
impl BoneTransform {
    fn channel_value(&self, c: Channel) -> f32 {
        match c { Channel::PosX=>self.pos[0], Channel::PosY=>self.pos[1], Channel::PosZ=>self.pos[2],
            Channel::RotX=>self.quat[0], Channel::RotY=>self.quat[1], Channel::RotZ=>self.quat[2], Channel::RotW=>self.quat[3],
            Channel::ScaleX=>self.scale[0], Channel::ScaleY=>self.scale[1], Channel::ScaleZ=>self.scale[2] }
    }
    fn set_channel(&mut self, c: Channel, v: f32) {
        match c { Channel::PosX=>self.pos[0]=v, Channel::PosY=>self.pos[1]=v, Channel::PosZ=>self.pos[2]=v,
            Channel::RotX=>self.quat[0]=v, Channel::RotY=>self.quat[1]=v, Channel::RotZ=>self.quat[2]=v, Channel::RotW=>self.quat[3]=v,
            Channel::ScaleX=>self.scale[0]=v, Channel::ScaleY=>self.scale[1]=v, Channel::ScaleZ=>self.scale[2]=v }
    }
}

/// Flat bone hierarchy: `parents[i]` is the parent index of bone
/// `i`, or -1 for a root. Validated acyclic-by-construction
/// (every parent index is strictly less than its bone index).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Skeleton { pub parents: Vec<i32> }
impl Skeleton {
    pub fn new(parents: Vec<i32>) -> Result<Self> {
        if parents.is_empty() { return err("LBS-EMPTY-SKELETON", "skeleton has no bones"); }
        if parents.len() > MAX_BONES { return err("LBS-TOO-MANY-BONES", "bone count over bound"); }
        for (i, p) in parents.iter().enumerate() {
            if *p < -1 || *p >= i as i32 { return err("LBS-BAD-PARENT", format!("bone {i} parent {p}")); }
        }
        Ok(Self { parents })
    }
    pub fn bone_count(&self) -> usize { self.parents.len() }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Key { pub time: f32, pub value: f32 }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Curve { pub id: CurveId, pub keys: Vec<Key> }
impl Curve {
    /// Linear interpolation, clamped at both ends. Keys must be
    /// strictly increasing in time (checked at clip build).
    pub fn value_at(&self, t: f32) -> f32 {
        let ks = &self.keys;
        if t <= ks[0].time { return ks[0].value; }
        let last = ks[ks.len() - 1];
        if t >= last.time { return last.value; }
        for w in ks.windows(2) {
            if t >= w[0].time && t <= w[1].time {
                let span = w[1].time - w[0].time;
                let a = (t - w[0].time) / span;
                return w[0].value + (w[1].value - w[0].value) * a;
            }
        }
        last.value
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CurveBinding { pub curve: CurveId, pub bone: usize, pub channel: Channel }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub name: String,
    pub duration: f32,
    pub curves: Vec<Curve>,
    pub bindings: Vec<CurveBinding>,
}
impl Clip {
    pub fn new(name: impl Into<String>, duration: f32, curves: Vec<Curve>, bindings: Vec<CurveBinding>, skeleton: &Skeleton) -> Result<Self> {
        let name = name.into();
        if name.is_empty() { return err("LBS-EMPTY-NAME", "clip name empty"); }
        if !duration.is_finite() || duration <= 0.0 { return err("LBS-BAD-DURATION", "duration must be finite and > 0"); }
        let mut seen = std::collections::BTreeSet::new();
        for c in &curves {
            if !seen.insert(c.id) { return err("LBS-DUP-CURVE", format!("curve {} twice", c.id)); }
            if c.keys.is_empty() || c.keys.len() > MAX_KEYS_PER_CURVE { return err("LBS-BAD-KEYS", format!("curve {} key count", c.id)); }
            for k in &c.keys { if !k.time.is_finite() || !k.value.is_finite() { return err("LBS-NONFINITE", "key time/value"); } }
            for w in c.keys.windows(2) { if w[1].time <= w[0].time { return err("LBS-KEY-ORDER", format!("curve {} keys not increasing", c.id)); } }
            if c.keys[0].time < 0.0 || c.keys[c.keys.len()-1].time > duration { return err("LBS-KEY-RANGE", format!("curve {} key outside duration", c.id)); }
        }
        for b in &bindings {
            if b.bone >= skeleton.bone_count() { return err("LBS-BAD-BONE", format!("binding bone {}", b.bone)); }
            if !seen.contains(&b.curve) { return err("LBS-UNKNOWN-CURVE", format!("binding curve {}", b.curve)); }
        }
        Ok(Self { name, duration, curves, bindings })
    }
    /// Sample this clip alone at `time` over a rest pose.
    pub fn sample(&self, skeleton: &Skeleton, rest: &[BoneTransform], time: f32) -> Result<Vec<BoneTransform>> {
        if rest.len() != skeleton.bone_count() { return err("LBS-REST-LEN", "rest pose length != bone count"); }
        if !time.is_finite() || time < 0.0 { return err("LBS-BAD-TIME", "time must be finite and >= 0"); }
        let t = time % self.duration;
        let mut out = rest.to_vec();
        let by_id: BTreeMap<CurveId, &Curve> = self.curves.iter().map(|c| (c.id, c)).collect();
        for b in &self.bindings {
            let v = by_id[&b.curve].value_at(t);
            out[b.bone].set_channel(b.channel, v);
        }
        Ok(out)
    }
}

/// Clip registry keyed by name.
#[derive(Debug, Default)]
pub struct Registry { clips: BTreeMap<String, Clip> }
impl Registry {
    pub fn new() -> Self { Self::default() }
    pub fn register(&mut self, clip: Clip) -> Result<()> {
        if self.clips.len() >= MAX_CLIPS { return err("LBS-TOO-MANY-CLIPS", "registry full"); }
        if self.clips.contains_key(&clip.name) { return err("LBS-DUP-CLIP", format!("clip '{}' already registered", clip.name)); }
        self.clips.insert(clip.name.clone(), clip);
        Ok(())
    }
    pub fn get(&self, name: &str) -> Result<&Clip> {
        self.clips.get(name).ok_or_else(|| SamplerError::new("LBS-UNKNOWN-CLIP", format!("no clip '{name}'")))
    }
    pub fn len(&self) -> usize { self.clips.len() }
    pub fn is_empty(&self) -> bool { self.clips.is_empty() }
}

/// One weighted clip contribution to a batch sample.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeightedClip { pub clip: String, pub weight: f32, pub time: f32 }

/// The batch sampling operation: posed bone array from
/// (clip set, per-clip weights, per-clip times). Weights are
/// normalised; quaternion blends align signs against the first
/// contributing clip, then normalise. Zero total weight and
/// unknown clips are refusals, never silent rest poses.
pub fn sample_batch(registry: &Registry, skeleton: &Skeleton, rest: &[BoneTransform], batch: &[WeightedClip]) -> Result<Vec<BoneTransform>> {
    if batch.is_empty() { return err("LBS-EMPTY-BATCH", "batch has no clips"); }
    let mut total = 0.0f32;
    for w in batch {
        if !w.weight.is_finite() || w.weight < 0.0 { return err("LBS-BAD-WEIGHT", format!("clip '{}' weight", w.clip)); }
        total += w.weight;
    }
    if total <= 0.0 { return err("LBS-ZERO-WEIGHT", "total weight is zero"); }
    // Accumulate per-bone per-channel weighted sums over rest for
    // unbound channels: rest contributes with the residual weight
    // only when total < 1 is NOT assumed — weights normalise to 1,
    // so unbound channels stay at rest exactly.
    let n = skeleton.bone_count();
    let mut acc = vec![[0.0f32; 10]; n];
    let mut bound = vec![[false; 10]; n];
    let mut first_quat: Vec<Option<[f32; 4]>> = vec![None; n];
    for w in batch {
        let clip = registry.get(&w.clip)?;
        let pose = clip.sample(skeleton, rest, w.time)?;
        let wn = w.weight / total;
        let bound_here: std::collections::BTreeSet<(usize, usize)> = clip.bindings.iter().map(|b| (b.bone, b.channel.slot())).collect();
        for (bi, bone) in pose.iter().enumerate() {
            for slot in 0..10usize {
                let ch = [Channel::PosX,Channel::PosY,Channel::PosZ,Channel::RotX,Channel::RotY,Channel::RotZ,Channel::RotW,Channel::ScaleX,Channel::ScaleY,Channel::ScaleZ][slot];
                if bound_here.contains(&(bi, slot)) {
                    bound[bi][slot] = true;
                    let mut v = bone.channel_value(ch);
                    if slot >= 3 && slot <= 6 {
                        // sign-align quaternion components against first contributor
                        match first_quat[bi] {
                            None => { if slot == 3 { first_quat[bi] = Some(bone.quat); } }
                            Some(fq) => {
                                let dot: f32 = bone.quat.iter().zip(fq.iter()).map(|(a, b)| a * b).sum();
                                if dot < 0.0 && slot == 3 { /* handled below per-bone */ let _ = &fq; }
                                if dot < 0.0 { v = -v; }
                            }
                        }
                    }
                    acc[bi][slot] += wn * v;
                }
            }
        }
    }
    let mut out = rest.to_vec();
    for bi in 0..n {
        for slot in 0..10usize {
            if bound[bi][slot] {
                let ch = [Channel::PosX,Channel::PosY,Channel::PosZ,Channel::RotX,Channel::RotY,Channel::RotZ,Channel::RotW,Channel::ScaleX,Channel::ScaleY,Channel::ScaleZ][slot];
                out[bi].set_channel(ch, acc[bi][slot]);
            }
        }
        // renormalise blended quaternion
        let q = out[bi].quat;
        let len = (q[0]*q[0] + q[1]*q[1] + q[2]*q[2] + q[3]*q[3]).sqrt();
        if bound[bi][3] || bound[bi][4] || bound[bi][5] || bound[bi][6] {
            if len > 1e-6 { out[bi].quat = [q[0]/len, q[1]/len, q[2]/len, q[3]/len]; }
            else { out[bi].quat = rest[bi].quat; }
        }
    }
    Ok(out)
}

/// Canonical byte form of a pose (little-endian f32 channels in
/// bone order) — the determinism surface for twin-run checks.
pub fn pose_bytes(pose: &[BoneTransform]) -> Vec<u8> {
    let mut v = Vec::with_capacity(pose.len() * 40);
    for b in pose {
        for x in b.pos.iter().chain(b.quat.iter()).chain(b.scale.iter()) { v.extend_from_slice(&x.to_le_bytes()); }
    }
    v
}
pub fn pose_hash(pose: &[BoneTransform]) -> String {
    let mut h = Sha256::new(); h.update(pose_bytes(pose));
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Typed control parameter — the Animage-shaped input vocabulary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ControlParam {
    Float(f32), Int(i64), Vec2([f32; 2]), Vec3([f32; 3]), Vec4([f32; 4]),
    PosQuat { pos: [f32; 3], quat: [f32; 4] },
    PosQuatWithScale { pos: [f32; 3], quat: [f32; 4], scale: [f32; 3] },
}

/// The Animage-shaped component contract: typed control params
/// in, last-frame bone state in, posed bones out. This foundation
/// component blends two named clips: `mix` (Float, 0..=1) is the
/// second clip's weight, `time` (Float) the shared sample time,
/// and `root_offset` (PosQuat, optional) is applied to bone 0.
#[derive(Debug, Clone)]
pub struct AnimageComponent { pub clip_a: String, pub clip_b: String }
impl AnimageComponent {
    pub fn evaluate(&self, registry: &Registry, skeleton: &Skeleton, params: &BTreeMap<String, ControlParam>, last_frame: &[BoneTransform]) -> Result<Vec<BoneTransform>> {
        if last_frame.len() != skeleton.bone_count() { return err("LBS-REST-LEN", "last-frame length != bone count"); }
        let mix = match params.get("mix") { Some(ControlParam::Float(v)) => *v, Some(_) => return err("LBS-PARAM-TYPE", "mix must be Float"), None => 0.0 };
        if !mix.is_finite() || !(0.0..=1.0).contains(&mix) { return err("LBS-PARAM-RANGE", "mix outside 0..=1"); }
        let time = match params.get("time") { Some(ControlParam::Float(v)) => *v, Some(_) => return err("LBS-PARAM-TYPE", "time must be Float"), None => 0.0 };
        let batch = vec![
            WeightedClip { clip: self.clip_a.clone(), weight: 1.0 - mix, time },
            WeightedClip { clip: self.clip_b.clone(), weight: mix, time },
        ];
        let mut out = sample_batch(registry, skeleton, last_frame, &batch)?;
        if let Some(p) = params.get("root_offset") {
            match p {
                ControlParam::PosQuat { pos, .. } => { out[0].pos = *pos; }
                ControlParam::PosQuatWithScale { pos, quat, scale } => { out[0].pos = *pos; out[0].quat = *quat; out[0].scale = *scale; }
                _ => return err("LBS-PARAM-TYPE", "root_offset must be PosQuat/PosQuatWithScale"),
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn skel() -> Skeleton { Skeleton::new(vec![-1, 0, 1]).unwrap() }
    fn rest(s: &Skeleton) -> Vec<BoneTransform> { vec![BoneTransform::default(); s.bone_count()] }
    fn clip(name: &str, v: f32) -> Clip {
        let s = skel();
        Clip::new(name, 1.0,
            vec![Curve { id: 7, keys: vec![Key { time: 0.0, value: 0.0 }, Key { time: 1.0, value: v }] }],
            vec![CurveBinding { curve: 7, bone: 1, channel: Channel::PosX }], &s).unwrap()
    }
    fn reg() -> Registry { let mut r = Registry::new(); r.register(clip("a", 2.0)).unwrap(); r.register(clip("b", 4.0)).unwrap(); r }

    // validation
    #[test] fn single_clip_sample_interpolates() {
        let s = skel(); let r = reg();
        let p = r.get("a").unwrap().sample(&s, &rest(&s), 0.5).unwrap();
        assert_eq!(p[1].pos[0], 1.0);
    }
    #[test] fn weighted_blend_is_normalised() {
        let s = skel(); let r = reg();
        let p = sample_batch(&r, &s, &rest(&s), &[
            WeightedClip { clip: "a".into(), weight: 1.0, time: 0.5 },
            WeightedClip { clip: "b".into(), weight: 1.0, time: 0.5 }]).unwrap();
        assert_eq!(p[1].pos[0], 1.5);
    }
    #[test] fn twin_run_pose_bytes_identical() {
        let s = skel(); let r = reg();
        let b = [WeightedClip { clip: "a".into(), weight: 0.25, time: 0.3 }, WeightedClip { clip: "b".into(), weight: 0.75, time: 0.3 }];
        let h1 = pose_hash(&sample_batch(&r, &s, &rest(&s), &b).unwrap());
        let h2 = pose_hash(&sample_batch(&r, &s, &rest(&s), &b).unwrap());
        assert_eq!(h1, h2);
    }
    #[test] fn component_contract_blends_and_offsets() {
        let s = skel(); let r = reg();
        let c = AnimageComponent { clip_a: "a".into(), clip_b: "b".into() };
        let mut params = BTreeMap::new();
        params.insert("mix".into(), ControlParam::Float(0.5));
        params.insert("time".into(), ControlParam::Float(0.5));
        params.insert("root_offset".into(), ControlParam::PosQuat { pos: [9.0, 0.0, 0.0], quat: [0.0, 0.0, 0.0, 1.0] });
        let out = c.evaluate(&r, &s, &params, &rest(&s)).unwrap();
        assert_eq!(out[1].pos[0], 1.5);
        assert_eq!(out[0].pos[0], 9.0);
    }
    // adversarial
    #[test] fn refuses_duplicate_clip_and_curve() {
        let mut r = reg();
        assert_eq!(r.register(clip("a", 1.0)).unwrap_err().code(), "LBS-DUP-CLIP");
        let s = skel();
        let bad = Clip::new("x", 1.0, vec![Curve { id: 1, keys: vec![Key{time:0.0,value:0.0}] }, Curve { id: 1, keys: vec![Key{time:0.0,value:0.0}] }], vec![], &s);
        assert_eq!(bad.unwrap_err().code(), "LBS-DUP-CURVE");
    }
    #[test] fn refuses_bad_parent_and_cycles() {
        assert_eq!(Skeleton::new(vec![-1, 5]).unwrap_err().code(), "LBS-BAD-PARENT");
        assert_eq!(Skeleton::new(vec![0]).unwrap_err().code(), "LBS-BAD-PARENT");
        assert_eq!(Skeleton::new(vec![]).unwrap_err().code(), "LBS-EMPTY-SKELETON");
    }
    #[test] fn refuses_zero_weight_unknown_clip_negative_time() {
        let s = skel(); let r = reg();
        assert_eq!(sample_batch(&r, &s, &rest(&s), &[WeightedClip{clip:"a".into(),weight:0.0,time:0.0}]).unwrap_err().code(), "LBS-ZERO-WEIGHT");
        assert_eq!(sample_batch(&r, &s, &rest(&s), &[WeightedClip{clip:"nope".into(),weight:1.0,time:0.0}]).unwrap_err().code(), "LBS-UNKNOWN-CLIP");
        assert_eq!(r.get("a").unwrap().sample(&s, &rest(&s), -1.0).unwrap_err().code(), "LBS-BAD-TIME");
    }
    #[test] fn refuses_unordered_keys_and_wrong_param_type() {
        let s = skel();
        let bad = Clip::new("x", 1.0, vec![Curve { id: 1, keys: vec![Key{time:0.5,value:0.0}, Key{time:0.25,value:0.0}] }], vec![], &s);
        assert_eq!(bad.unwrap_err().code(), "LBS-KEY-ORDER");
        let r = reg();
        let c = AnimageComponent { clip_a: "a".into(), clip_b: "b".into() };
        let mut params = BTreeMap::new();
        params.insert("mix".into(), ControlParam::Int(3));
        assert_eq!(c.evaluate(&r, &s, &params, &rest(&s)).unwrap_err().code(), "LBS-PARAM-TYPE");
        params.insert("mix".into(), ControlParam::Float(2.0));
        assert_eq!(c.evaluate(&r, &s, &params, &rest(&s)).unwrap_err().code(), "LBS-PARAM-RANGE");
    }
}
