//! lumen-face-conductor — the dual-track facial conductor (B2).
//! The missing layer above lumen-viseme (phoneme shapes) and
//! lumen-facestate (expression recipes): two coupled tracks,
//! phoneme ∥ emotion, each with its own set/update/cache
//! semantics, plus a combined set; authoring in clip form and
//! frame form; a shape manager holding channel values; dedicated
//! eye channels and a blink track; phoneme markers carrying
//! dialogue-timing positions; and baked sequences — a bake
//! operation producing a byte-stable artefact and a player that
//! reproduces it deterministically.

#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConductorError { code: &'static str, message: String }
impl ConductorError {
    pub fn new(code: &'static str, m: impl Into<String>) -> Self { Self { code, message: m.into() } }
    pub fn code(&self) -> &'static str { self.code }
}
impl fmt::Display for ConductorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "{}: {}", self.code, self.message) }
}
impl std::error::Error for ConductorError {}
pub type Result<T> = std::result::Result<T, ConductorError>;
fn err<T>(code: &'static str, m: impl Into<String>) -> Result<T> { Err(ConductorError::new(code, m)) }
fn check_unit(v: f32, what: &str) -> Result<()> {
    if !v.is_finite() || !(0.0..=1.0).contains(&v) { return err("LFC-RANGE", format!("{what} outside 0..=1")); }
    Ok(())
}

/// Channel values by name — the shape-manager surface. Values
/// are unit-range weights.
pub type ChannelValues = BTreeMap<String, f32>;

fn check_values(v: &ChannelValues) -> Result<()> {
    for (k, x) in v { if k.is_empty() { return err("LFC-EMPTY-CHANNEL", "empty channel name"); } check_unit(*x, k)?; }
    Ok(())
}

/// One track's cached state: the last set values plus a
/// generation counter that increments on every accepted set.
/// The two tracks cache independently — setting one never
/// touches the other's cache or generation.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TrackCache { pub values: ChannelValues, pub generation: u64 }

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EyeControl { pub open: f32, pub gaze_x: f32, pub gaze_y: f32 }
impl Default for EyeControl { fn default() -> Self { Self { open: 1.0, gaze_x: 0.0, gaze_y: 0.0 } } }

/// A phoneme marker carrying its dialogue-timing position.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhonemeMarker { pub phoneme: String, pub start: f32, pub end: f32, pub dialogue_line: u32 }

/// The conductor. Combined channel resolution: phoneme channels
/// and emotion channels merge; on a name collision the emotion
/// value wins (expression colours the mouth shape, it does not
/// add to it). Eye channels are dedicated and never merged.
#[derive(Debug, Clone, Default)]
pub struct Conductor {
    phoneme: TrackCache,
    emotion: TrackCache,
    pub eye_key: ChannelValues,
    pub eye: EyeControl,
    pub markers: Vec<PhonemeMarker>,
}
impl Conductor {
    pub fn new() -> Self { Self::default() }
    pub fn set_phoneme(&mut self, values: ChannelValues) -> Result<()> {
        check_values(&values)?;
        self.phoneme.values = values; self.phoneme.generation += 1; Ok(())
    }
    pub fn set_emotion(&mut self, values: ChannelValues) -> Result<()> {
        check_values(&values)?;
        self.emotion.values = values; self.emotion.generation += 1; Ok(())
    }
    /// Combined set: both tracks update atomically — if either
    /// side is invalid, neither cache changes.
    pub fn set_phoneme_and_emotion(&mut self, phoneme: ChannelValues, emotion: ChannelValues) -> Result<()> {
        check_values(&phoneme)?; check_values(&emotion)?;
        self.phoneme.values = phoneme; self.phoneme.generation += 1;
        self.emotion.values = emotion; self.emotion.generation += 1;
        Ok(())
    }
    pub fn phoneme_cache(&self) -> &TrackCache { &self.phoneme }
    pub fn emotion_cache(&self) -> &TrackCache { &self.emotion }
    pub fn set_eye_key(&mut self, values: ChannelValues) -> Result<()> { check_values(&values)?; self.eye_key = values; Ok(()) }
    pub fn set_eye_control(&mut self, eye: EyeControl) -> Result<()> {
        check_unit(eye.open, "eye.open")?;
        if !eye.gaze_x.is_finite() || !(-1.0..=1.0).contains(&eye.gaze_x) || !eye.gaze_y.is_finite() || !(-1.0..=1.0).contains(&eye.gaze_y) {
            return err("LFC-RANGE", "gaze outside -1..=1");
        }
        self.eye = eye; Ok(())
    }
    pub fn add_marker(&mut self, m: PhonemeMarker) -> Result<()> {
        if m.phoneme.is_empty() { return err("LFC-EMPTY-PHONEME", "marker phoneme empty"); }
        if !m.start.is_finite() || !m.end.is_finite() || m.start < 0.0 || m.end <= m.start { return err("LFC-MARKER-RANGE", "marker end must exceed start >= 0"); }
        self.markers.push(m); Ok(())
    }
    /// The shape manager's combined channel values at this state.
    pub fn combined_channels(&self) -> ChannelValues {
        let mut out = self.phoneme.values.clone();
        for (k, v) in &self.emotion.values { out.insert(k.clone(), *v); }
        out
    }
    pub fn marker_at(&self, time: f32) -> Option<&PhonemeMarker> {
        self.markers.iter().find(|m| time >= m.start && time < m.end)
    }
}

/// Deterministic blink track: closed amount is a triangle wave
/// over each blink interval; 0 outside intervals.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlinkTrack { pub blinks: Vec<(f32, f32)> } // (start, duration)
impl BlinkTrack {
    pub fn new(mut blinks: Vec<(f32, f32)>) -> Result<Self> {
        for (s, d) in &blinks { if !s.is_finite() || !d.is_finite() || *s < 0.0 || *d <= 0.0 { return err("LFC-BLINK-RANGE", "blink start/duration"); } }
        blinks.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        for w in blinks.windows(2) { if w[1].0 < w[0].0 + w[0].1 { return err("LFC-BLINK-OVERLAP", "overlapping blinks"); } }
        Ok(Self { blinks })
    }
    pub fn closed_at(&self, t: f32) -> f32 {
        for (s, d) in &self.blinks {
            if t >= *s && t <= s + d { let a = (t - s) / d; return if a < 0.5 { a * 2.0 } else { (1.0 - a) * 2.0 }; }
        }
        0.0
    }
}

/// Clip-form authoring: timed keys per track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConductorClip {
    pub phoneme_keys: Vec<(f32, ChannelValues)>,
    pub emotion_keys: Vec<(f32, ChannelValues)>,
    pub eye_keys: Vec<(f32, ChannelValues)>,
    pub blink: BlinkTrack,
    pub markers: Vec<PhonemeMarker>,
    pub duration: f32,
}
/// Frame-form authoring: one combined state per frame at a rate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConductorFrames { pub fps: u32, pub frames: Vec<ChannelValues> }

fn hold_last(keys: &[(f32, ChannelValues)], t: f32) -> ChannelValues {
    let mut cur = ChannelValues::new();
    for (kt, v) in keys { if *kt <= t { cur = v.clone(); } else { break; } }
    cur
}

/// One evaluated facial state (what a bake frame stores).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FaceFrame { pub channels: ChannelValues, pub eye_open: f32, pub blink_closed: f32 }

/// Bake a clip-form sequence at `fps` into a byte-stable
/// artefact: canonical JSON of the frame list plus a SHA-256.
/// Twin bakes of the same clip are byte-identical.
pub fn bake(clip: &ConductorClip, fps: u32) -> Result<Vec<u8>> {
    if fps == 0 || fps > 240 { return err("LFC-BAD-FPS", "fps outside 1..=240"); }
    if !clip.duration.is_finite() || clip.duration <= 0.0 { return err("LFC-BAD-DURATION", "duration"); }
    for (t, v) in clip.phoneme_keys.iter().chain(clip.emotion_keys.iter()).chain(clip.eye_keys.iter()) {
        if !t.is_finite() || *t < 0.0 || *t > clip.duration { return err("LFC-KEY-RANGE", "key time outside duration"); }
        check_values(v)?;
    }
    let n = (clip.duration * fps as f32).ceil() as usize;
    let mut frames = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f32 / fps as f32;
        let mut c = Conductor::new();
        c.set_phoneme(hold_last(&clip.phoneme_keys, t))?;
        c.set_emotion(hold_last(&clip.emotion_keys, t))?;
        c.set_eye_key(hold_last(&clip.eye_keys, t))?;
        frames.push(FaceFrame { channels: c.combined_channels(), eye_open: c.eye.open, blink_closed: clip.blink.closed_at(t) });
    }
    let body = serde_json::to_vec(&frames).map_err(|e| ConductorError::new("LFC-SERIALIZE", e.to_string()))?;
    let mut h = Sha256::new(); h.update(&body);
    let hash: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    let mut out = format!("lumen-face-bake/1 fps={fps} frames={} sha256={hash}\n", frames.len()).into_bytes();
    out.extend_from_slice(&body);
    Ok(out)
}

/// Frame-form → clip-independent bake: frames are already the
/// combined states; eye/blink default to open/no-blink.
pub fn bake_frames(frames: &ConductorFrames) -> Result<Vec<u8>> {
    if frames.fps == 0 || frames.frames.is_empty() { return err("LFC-BAD-FPS", "frame form needs fps >= 1 and >= 1 frame"); }
    for f in &frames.frames { check_values(f)?; }
    let clip_frames: Vec<FaceFrame> = frames.frames.iter().map(|c| FaceFrame { channels: c.clone(), eye_open: 1.0, blink_closed: 0.0 }).collect();
    let body = serde_json::to_vec(&clip_frames).map_err(|e| ConductorError::new("LFC-SERIALIZE", e.to_string()))?;
    let mut h = Sha256::new(); h.update(&body);
    let hash: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    let mut out = format!("lumen-face-bake/1 fps={} frames={} sha256={hash}\n", frames.fps, clip_frames.len()).into_bytes();
    out.extend_from_slice(&body);
    Ok(out)
}

/// Player for baked artefacts: parses the header, verifies the
/// hash, and reproduces frames deterministically (hold-last at
/// the artefact's own frame rate).
#[derive(Debug)]
pub struct BakedPlayer { pub fps: u32, frames: Vec<FaceFrame> }
impl BakedPlayer {
    pub fn load(artefact: &[u8]) -> Result<Self> {
        let text = std::str::from_utf8(artefact).map_err(|_| ConductorError::new("LFC-BAD-ARTEFACT", "not utf8"))?;
        let (head, body) = text.split_once('\n').ok_or_else(|| ConductorError::new("LFC-BAD-ARTEFACT", "no header"))?;
        if !head.starts_with("lumen-face-bake/1 ") { return err("LFC-BAD-ARTEFACT", "bad magic"); }
        let fps: u32 = head.split_whitespace().find_map(|p| p.strip_prefix("fps=")).and_then(|v| v.parse().ok())
            .ok_or_else(|| ConductorError::new("LFC-BAD-ARTEFACT", "no fps"))?;
        let claimed = head.split_whitespace().find_map(|p| p.strip_prefix("sha256=")).unwrap_or("");
        let mut h = Sha256::new(); h.update(body.as_bytes());
        let actual: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if actual != claimed { return err("LFC-HASH-MISMATCH", "artefact hash mismatch"); }
        let frames: Vec<FaceFrame> = serde_json::from_str(body).map_err(|e| ConductorError::new("LFC-BAD-ARTEFACT", e.to_string()))?;
        Ok(Self { fps, frames })
    }
    pub fn frame_at(&self, time: f32) -> Result<FaceFrame> {
        if !time.is_finite() || time < 0.0 { return err("LFC-BAD-TIME", "time"); }
        if self.frames.is_empty() { return err("LFC-BAD-ARTEFACT", "no frames"); }
        let idx = ((time * self.fps as f32) as usize).min(self.frames.len() - 1);
        Ok(self.frames[idx].clone())
    }
    pub fn frame_count(&self) -> usize { self.frames.len() }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn vals(pairs: &[(&str, f32)]) -> ChannelValues { pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect() }
    fn clip() -> ConductorClip {
        ConductorClip {
            phoneme_keys: vec![(0.0, vals(&[("mouth_a", 1.0)])), (0.5, vals(&[("mouth_o", 1.0)]))],
            emotion_keys: vec![(0.0, vals(&[("brow", 0.2)])), (0.5, vals(&[("brow", 0.9)]))],
            eye_keys: vec![(0.0, vals(&[("eye_wide", 0.5)]))],
            blink: BlinkTrack::new(vec![(0.25, 0.1)]).unwrap(),
            markers: vec![], duration: 1.0,
        }
    }
    // validation
    #[test] fn tracks_cache_independently() {
        let mut c = Conductor::new();
        c.set_phoneme(vals(&[("mouth_a", 1.0)])).unwrap();
        assert_eq!(c.phoneme_cache().generation, 1);
        assert_eq!(c.emotion_cache().generation, 0);
        c.set_emotion(vals(&[("brow", 0.5)])).unwrap();
        assert_eq!(c.phoneme_cache().generation, 1);
        assert_eq!(c.emotion_cache().generation, 1);
    }
    #[test] fn combined_set_and_emotion_wins_collision() {
        let mut c = Conductor::new();
        c.set_phoneme_and_emotion(vals(&[("shared", 0.3), ("mouth_a", 1.0)]), vals(&[("shared", 0.8)])).unwrap();
        let combined = c.combined_channels();
        assert_eq!(combined["shared"], 0.8);
        assert_eq!(combined["mouth_a"], 1.0);
    }
    #[test] fn blink_triangle_and_marker_lookup() {
        let b = BlinkTrack::new(vec![(1.0, 0.2)]).unwrap();
        assert_eq!(b.closed_at(0.5), 0.0);
        assert!((b.closed_at(1.1) - 1.0).abs() < 1e-6);
        let mut c = Conductor::new();
        c.add_marker(PhonemeMarker { phoneme: "a".into(), start: 0.0, end: 0.4, dialogue_line: 3 }).unwrap();
        assert_eq!(c.marker_at(0.2).unwrap().dialogue_line, 3);
        assert!(c.marker_at(0.9).is_none());
    }
    #[test] fn bake_twin_identical_and_player_reproduces() {
        let a = bake(&clip(), 10).unwrap();
        let b = bake(&clip(), 10).unwrap();
        assert_eq!(a, b);
        let p = BakedPlayer::load(&a).unwrap();
        assert_eq!(p.frame_count(), 10);
        assert_eq!(p.frame_at(0.0).unwrap().channels["mouth_a"], 1.0);
        assert_eq!(p.frame_at(0.6).unwrap().channels["mouth_o"], 1.0);
        assert!(p.frame_at(0.3).unwrap().blink_closed > 0.0);
    }
    #[test] fn frame_form_bakes() {
        let f = ConductorFrames { fps: 30, frames: vec![vals(&[("mouth_a", 0.5)])] };
        let a = bake_frames(&f).unwrap();
        assert_eq!(BakedPlayer::load(&a).unwrap().frame_count(), 1);
    }
    // adversarial
    #[test] fn combined_set_is_atomic_on_invalid_side() {
        let mut c = Conductor::new();
        c.set_phoneme(vals(&[("mouth_a", 1.0)])).unwrap();
        let bad = c.set_phoneme_and_emotion(vals(&[("mouth_o", 1.0)]), vals(&[("brow", 2.0)]));
        assert_eq!(bad.unwrap_err().code(), "LFC-RANGE");
        assert_eq!(c.phoneme_cache().generation, 1);
        assert!(c.phoneme_cache().values.contains_key("mouth_a"));
    }
    #[test] fn refuses_out_of_range_gaze_and_bad_markers() {
        let mut c = Conductor::new();
        assert_eq!(c.set_eye_control(EyeControl { open: 1.0, gaze_x: 2.0, gaze_y: 0.0 }).unwrap_err().code(), "LFC-RANGE");
        assert_eq!(c.add_marker(PhonemeMarker { phoneme: "a".into(), start: 0.5, end: 0.5, dialogue_line: 0 }).unwrap_err().code(), "LFC-MARKER-RANGE");
        assert_eq!(c.add_marker(PhonemeMarker { phoneme: "".into(), start: 0.0, end: 0.5, dialogue_line: 0 }).unwrap_err().code(), "LFC-EMPTY-PHONEME");
    }
    #[test] fn refuses_overlapping_blinks_and_tampered_artefact() {
        assert_eq!(BlinkTrack::new(vec![(0.0, 0.5), (0.25, 0.5)]).unwrap_err().code(), "LFC-BLINK-OVERLAP");
        let mut a = bake(&clip(), 10).unwrap();
        let last = a.len() - 2;
        a[last] = if a[last] == b'0' { b'1' } else { b'0' };
        assert_eq!(BakedPlayer::load(&a).unwrap_err().code(), "LFC-HASH-MISMATCH");
        assert_eq!(bake(&clip(), 0).unwrap_err().code(), "LFC-BAD-FPS");
    }
}
