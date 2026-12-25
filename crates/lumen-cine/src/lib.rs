//! lumen-cine — cinematic vocabulary as data (B5).
//! (i) A timeline track-type catalogue: six track kinds with
//! typed clip payloads. (ii) A camera-sequence model: sequences,
//! collections and composites as data, plus the state-event
//! vocabulary a sequence can emit. (iii) Time-effect tracks:
//! freeze and slow-down as keyable timeline data with a
//! deterministic time-scale evaluator. Everything is data plus
//! pure evaluation — no clock, no I/O, no hidden state.

#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CineError { code: &'static str, message: String }
impl CineError {
    pub fn new(code: &'static str, m: impl Into<String>) -> Self { Self { code, message: m.into() } }
    pub fn code(&self) -> &'static str { self.code }
}
impl fmt::Display for CineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "{}: {}", self.code, self.message) }
}
impl std::error::Error for CineError {}
pub type Result<T> = std::result::Result<T, CineError>;
fn err<T>(code: &'static str, m: impl Into<String>) -> Result<T> { Err(CineError::new(code, m)) }
fn check_span(start: f32, duration: f32) -> Result<()> {
    if !start.is_finite() || start < 0.0 || !duration.is_finite() || duration <= 0.0 { return err("LCINE-BAD-SPAN", "start/duration"); }
    Ok(())
}

// ---------- (i) track-type catalogue ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrackKind { AnimationOverride, LookAt, Dialogue, Audio, MaterialRecord, TextureSheet }

/// Typed clip payloads, one per track kind.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ClipPayload {
    AnimationOverride { clip: String, weight: f32 },
    LookAt { target: String, weight: f32 },
    Dialogue { line_id: u32, speaker: String },
    Audio { event: String, volume: f32 },
    MaterialRecord { material: String, property: String, value: f32 },
    TextureSheet { sheet: String, fps: u32, frames: u32 },
}
impl ClipPayload {
    pub fn kind(&self) -> TrackKind {
        match self { ClipPayload::AnimationOverride { .. } => TrackKind::AnimationOverride, ClipPayload::LookAt { .. } => TrackKind::LookAt,
            ClipPayload::Dialogue { .. } => TrackKind::Dialogue, ClipPayload::Audio { .. } => TrackKind::Audio,
            ClipPayload::MaterialRecord { .. } => TrackKind::MaterialRecord, ClipPayload::TextureSheet { .. } => TrackKind::TextureSheet }
    }
    fn validate(&self) -> Result<()> {
        let unit = |v: f32| v.is_finite() && (0.0..=1.0).contains(&v);
        match self {
            ClipPayload::AnimationOverride { clip, weight } => { if clip.is_empty() || !unit(*weight) { return err("LCINE-BAD-PAYLOAD", "animation-override clip/weight"); } }
            ClipPayload::LookAt { target, weight } => { if target.is_empty() || !unit(*weight) { return err("LCINE-BAD-PAYLOAD", "look-at target/weight"); } }
            ClipPayload::Dialogue { speaker, .. } => { if speaker.is_empty() { return err("LCINE-BAD-PAYLOAD", "dialogue speaker"); } }
            ClipPayload::Audio { event, volume } => { if event.is_empty() || !unit(*volume) { return err("LCINE-BAD-PAYLOAD", "audio event/volume"); } }
            ClipPayload::MaterialRecord { material, property, value } => { if material.is_empty() || property.is_empty() || !value.is_finite() { return err("LCINE-BAD-PAYLOAD", "material-record fields"); } }
            ClipPayload::TextureSheet { sheet, fps, frames } => { if sheet.is_empty() || *fps == 0 || *frames == 0 { return err("LCINE-BAD-PAYLOAD", "texture-sheet fields"); } }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimelineClip { pub start: f32, pub duration: f32, pub payload: ClipPayload }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Track { pub kind: TrackKind, pub name: String, pub clips: Vec<TimelineClip> }
impl Track {
    pub fn new(kind: TrackKind, name: impl Into<String>, clips: Vec<TimelineClip>) -> Result<Self> {
        let name = name.into();
        if name.is_empty() { return err("LCINE-EMPTY-NAME", "track name"); }
        for c in &clips {
            check_span(c.start, c.duration)?;
            if c.payload.kind() != kind { return err("LCINE-KIND-MISMATCH", format!("clip payload {:?} on {:?} track", c.payload.kind(), kind)); }
            c.payload.validate()?;
        }
        let mut sorted: Vec<&TimelineClip> = clips.iter().collect();
        sorted.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap());
        for w in sorted.windows(2) { if w[1].start < w[0].start + w[0].duration { return err("LCINE-CLIP-OVERLAP", "clips overlap on one track"); } }
        Ok(Self { kind, name, clips })
    }
    pub fn active_at(&self, t: f32) -> Option<&TimelineClip> {
        self.clips.iter().find(|c| t >= c.start && t < c.start + c.duration)
    }
}

/// The catalogue as data: the six track kinds of record.
pub fn track_catalogue() -> Vec<TrackKind> {
    vec![TrackKind::AnimationOverride, TrackKind::LookAt, TrackKind::Dialogue, TrackKind::Audio, TrackKind::MaterialRecord, TrackKind::TextureSheet]
}

// ---------- (ii) camera sequences + state events ----------

/// The state-event vocabulary a camera sequence can emit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum StateEvent {
    EnableLookAtIk, DisableLookAtIk,
    TimeSlow { factor: f32 },
    TimeSlowByAnim { clip: String, factor: f32 },
    DisableInput, EnableInput,
    DisableMotionBlur, EnableMotionBlur,
    DisableHud, EnableHud,
    BlackCurtain { down: bool },
}
impl StateEvent {
    fn validate(&self) -> Result<()> {
        let ok_factor = |v: f32| v.is_finite() && v > 0.0 && v < 1.0;
        match self {
            StateEvent::TimeSlow { factor } if !ok_factor(*factor) => err("LCINE-BAD-FACTOR", "time-slow factor must be in (0,1)"),
            StateEvent::TimeSlowByAnim { clip, factor } if clip.is_empty() || !ok_factor(*factor) => err("LCINE-BAD-FACTOR", "time-slow-by-anim clip/factor"),
            _ => Ok(()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimedEvent { pub at: f32, pub event: StateEvent }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Shot { pub name: String, pub duration: f32, pub events: Vec<TimedEvent> }
/// A camera sequence: ordered shots, each able to emit events
/// at shot-local times.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraSequence { pub name: String, pub shots: Vec<Shot> }
impl CameraSequence {
    pub fn validate(&self) -> Result<()> {
        if self.name.is_empty() || self.shots.is_empty() { return err("LCINE-BAD-SEQUENCE", "sequence name/shots"); }
        for s in &self.shots {
            if s.name.is_empty() || !s.duration.is_finite() || s.duration <= 0.0 { return err("LCINE-BAD-SHOT", "shot name/duration"); }
            for e in &s.events {
                if !e.at.is_finite() || e.at < 0.0 || e.at > s.duration { return err("LCINE-BAD-EVENT-TIME", "event outside shot"); }
                e.event.validate()?;
            }
        }
        Ok(())
    }
    pub fn duration(&self) -> f32 { self.shots.iter().map(|s| s.duration).sum() }
    /// All events on the sequence timeline, in deterministic
    /// (time, shot-order, event-order) sequence.
    pub fn events(&self) -> Vec<(f32, StateEvent)> {
        let mut out = Vec::new(); let mut base = 0.0f32;
        for s in &self.shots { for e in &s.events { out.push((base + e.at, e.event.clone())); } base += s.duration; }
        out
    }
    pub fn events_up_to(&self, t: f32) -> Vec<StateEvent> {
        self.events().into_iter().filter(|(at, _)| *at <= t).map(|(_, e)| e).collect()
    }
}
/// A collection: named sequences addressed by name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SequenceCollection { pub sequences: Vec<CameraSequence> }
impl SequenceCollection {
    pub fn validate(&self) -> Result<()> {
        let mut names = std::collections::BTreeSet::new();
        for s in &self.sequences { s.validate()?; if !names.insert(s.name.clone()) { return err("LCINE-DUP-SEQUENCE", format!("sequence '{}' twice", s.name)); } }
        Ok(())
    }
    pub fn get(&self, name: &str) -> Result<&CameraSequence> {
        self.sequences.iter().find(|s| s.name == name).ok_or_else(|| CineError::new("LCINE-UNKNOWN-SEQUENCE", format!("no sequence '{name}'")))
    }
}
/// A composite: sequences played back-to-back as one unit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Composite { pub name: String, pub members: Vec<String> }
impl Composite {
    pub fn duration(&self, collection: &SequenceCollection) -> Result<f32> {
        let mut total = 0.0; for m in &self.members { total += collection.get(m)?.duration(); } Ok(total)
    }
    pub fn events(&self, collection: &SequenceCollection) -> Result<Vec<(f32, StateEvent)>> {
        let mut out = Vec::new(); let mut base = 0.0f32;
        for m in &self.members { let s = collection.get(m)?; for (at, e) in s.events() { out.push((base + at, e)); } base += s.duration(); }
        Ok(out)
    }
}

// ---------- (iii) time-effect tracks ----------

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum TimeEffect { Freeze, Slow { factor: f32 } }
impl TimeEffect {
    pub fn scale(self) -> f32 { match self { TimeEffect::Freeze => 0.0, TimeEffect::Slow { factor } => factor } }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimeKey { pub at: f32, pub effect: Option<TimeEffect> } // None = restore normal time
/// A keyable time-effect track. Between keys the last key's
/// effect holds; before the first key time runs at scale 1.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimeTrack { pub keys: Vec<TimeKey> }
impl TimeTrack {
    pub fn new(mut keys: Vec<TimeKey>) -> Result<Self> {
        for k in &keys {
            if !k.at.is_finite() || k.at < 0.0 { return err("LCINE-BAD-KEY", "key time"); }
            if let Some(TimeEffect::Slow { factor }) = k.effect { if !factor.is_finite() || factor <= 0.0 || factor >= 1.0 { return err("LCINE-BAD-FACTOR", "slow factor in (0,1)"); } }
        }
        keys.sort_by(|a, b| a.at.partial_cmp(&b.at).unwrap());
        for w in keys.windows(2) { if w[1].at == w[0].at { return err("LCINE-DUP-KEY", "two keys at one time"); } }
        Ok(Self { keys })
    }
    pub fn scale_at(&self, t: f32) -> f32 {
        let mut scale = 1.0;
        for k in &self.keys { if k.at <= t { scale = k.effect.map(|e| e.scale()).unwrap_or(1.0); } else { break; } }
        scale
    }
    /// Deterministic evaluator: advance timeline time by a real
    /// dt in fixed substeps of at most `max_step`, integrating
    /// the keyed scale. Same inputs, same result, always.
    pub fn advance(&self, from: f32, real_dt: f32, max_step: f32) -> Result<f32> {
        if !from.is_finite() || from < 0.0 || !real_dt.is_finite() || real_dt < 0.0 || !max_step.is_finite() || max_step <= 0.0 {
            return err("LCINE-BAD-ADVANCE", "advance arguments");
        }
        let mut t = from; let mut remaining = real_dt;
        while remaining > 0.0 {
            let step = remaining.min(max_step);
            t += step * self.scale_at(t);
            remaining -= step;
        }
        Ok(t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn dialogue_track() -> Track {
        Track::new(TrackKind::Dialogue, "dlg", vec![TimelineClip { start: 0.0, duration: 1.0, payload: ClipPayload::Dialogue { line_id: 7, speaker: "A".into() } }]).unwrap()
    }
    // validation
    #[test] fn catalogue_has_six_kinds_and_track_activates() {
        assert_eq!(track_catalogue().len(), 6);
        let t = dialogue_track();
        assert!(t.active_at(0.5).is_some());
        assert!(t.active_at(2.0).is_none());
    }
    #[test] fn sequence_events_flatten_with_offsets() {
        let seq = CameraSequence { name: "intro".into(), shots: vec![
            Shot { name: "a".into(), duration: 2.0, events: vec![TimedEvent { at: 0.5, event: StateEvent::BlackCurtain { down: true } }] },
            Shot { name: "b".into(), duration: 1.0, events: vec![TimedEvent { at: 0.0, event: StateEvent::DisableHud }] },
        ] };
        seq.validate().unwrap();
        let evs = seq.events();
        assert_eq!(evs.len(), 2);
        assert_eq!(evs[1].0, 2.0);
        assert_eq!(seq.events_up_to(1.0).len(), 1);
    }
    #[test] fn composite_resolves_through_collection() {
        let seq = CameraSequence { name: "s1".into(), shots: vec![Shot { name: "a".into(), duration: 1.5, events: vec![] }] };
        let col = SequenceCollection { sequences: vec![seq] };
        col.validate().unwrap();
        let comp = Composite { name: "c".into(), members: vec!["s1".into(), "s1".into()] };
        assert_eq!(comp.duration(&col).unwrap(), 3.0);
    }
    #[test] fn time_track_freeze_and_slow_evaluate() {
        let tt = TimeTrack::new(vec![
            TimeKey { at: 1.0, effect: Some(TimeEffect::Freeze) },
            TimeKey { at: 2.0, effect: Some(TimeEffect::Slow { factor: 0.5 }) },
            TimeKey { at: 3.0, effect: None },
        ]).unwrap();
        assert_eq!(tt.scale_at(0.5), 1.0);
        assert_eq!(tt.scale_at(1.5), 0.0);
        assert_eq!(tt.scale_at(2.5), 0.5);
        assert_eq!(tt.scale_at(4.0), 1.0);
        // advance: 0->1 at scale 1, then frozen region holds progress slow
        let end = tt.advance(0.0, 1.0, 0.25).unwrap();
        assert!((end - 1.0).abs() < 1e-6);
        let end2 = tt.advance(0.0, 1.0, 0.25).unwrap();
        assert_eq!(end, end2); // deterministic twin run
    }
    // adversarial
    #[test] fn refuses_kind_mismatch_and_overlap() {
        let bad = Track::new(TrackKind::Dialogue, "x", vec![TimelineClip { start: 0.0, duration: 1.0, payload: ClipPayload::Audio { event: "e".into(), volume: 0.5 } }]);
        assert_eq!(bad.unwrap_err().code(), "LCINE-KIND-MISMATCH");
        let overlap = Track::new(TrackKind::Dialogue, "x", vec![
            TimelineClip { start: 0.0, duration: 2.0, payload: ClipPayload::Dialogue { line_id: 1, speaker: "A".into() } },
            TimelineClip { start: 1.0, duration: 1.0, payload: ClipPayload::Dialogue { line_id: 2, speaker: "B".into() } }]);
        assert_eq!(overlap.unwrap_err().code(), "LCINE-CLIP-OVERLAP");
    }
    #[test] fn refuses_bad_payloads_and_factors() {
        let bad = Track::new(TrackKind::Audio, "x", vec![TimelineClip { start: 0.0, duration: 1.0, payload: ClipPayload::Audio { event: "e".into(), volume: 2.0 } }]);
        assert_eq!(bad.unwrap_err().code(), "LCINE-BAD-PAYLOAD");
        assert_eq!(TimeTrack::new(vec![TimeKey { at: 0.0, effect: Some(TimeEffect::Slow { factor: 1.0 }) }]).unwrap_err().code(), "LCINE-BAD-FACTOR");
        let seq = CameraSequence { name: "s".into(), shots: vec![Shot { name: "a".into(), duration: 1.0, events: vec![TimedEvent { at: 0.0, event: StateEvent::TimeSlow { factor: 1.5 } }] }] };
        assert_eq!(seq.validate().unwrap_err().code(), "LCINE-BAD-FACTOR");
    }
    #[test] fn refuses_duplicate_sequences_keys_and_unknown_member() {
        let seq = CameraSequence { name: "s".into(), shots: vec![Shot { name: "a".into(), duration: 1.0, events: vec![] }] };
        let col = SequenceCollection { sequences: vec![seq.clone(), seq] };
        assert_eq!(col.validate().unwrap_err().code(), "LCINE-DUP-SEQUENCE");
        assert_eq!(TimeTrack::new(vec![TimeKey { at: 1.0, effect: None }, TimeKey { at: 1.0, effect: Some(TimeEffect::Freeze) }]).unwrap_err().code(), "LCINE-DUP-KEY");
        let col2 = SequenceCollection { sequences: vec![] };
        let comp = Composite { name: "c".into(), members: vec!["ghost".into()] };
        assert_eq!(comp.duration(&col2).unwrap_err().code(), "LCINE-UNKNOWN-SEQUENCE");
    }
}
