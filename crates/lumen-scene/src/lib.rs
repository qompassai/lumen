//! Scene composition over lumen's engine core.
//!
//! The state and scene mechanism is `motion-scene-core`, shared
//! byte for byte with the other engine that bundles it. This
//! crate supplies lumen's motion-clip/2 stack through the
//! crate's clip seam and loads scenes over it:
//!
//! ```text
//! let mut player = lumen_scene::load_scene(scene, &sets, &clips)?;
//! player.set_float("look", 0.8)?;
//! let frame = player.step()?;
//! player.swap("alpha", "alternate")?;
//! ```
//!
//! Sampling is f64 over the f32 keys `lumen-engine` stores, by
//! the format's law: the segment-start key's mode decides;
//! cubic is Hermite over per-frame tangents; linear rotations
//! slerp; a cubic rotation is renormalized; end keys hold.
//! Values therefore differ from an f64 engine's by the key
//! quantization and by nothing else.

use lumen_engine::clip::{Channel, Clip, Key, freeze_hash, parse_clip, validate_clip};
use lumen_engine::eval::effective_frame;
use motion_scene_core::clip_seam::{
    ChannelHead, ChannelKind, ClipEngine, ClipFacts, ClipFault, ClipPlayback,
};
use motion_scene_core::motion_scene::{ScenePlayer, SceneResult, parse_scene};
use serde_json::Value;

pub use motion_scene_core::{motion_scene, motion_state};

/// Above this cosine two rotations are near enough that slerp's
/// sine quotient loses precision; the arc is blended linearly.
const SLERP_LINEAR_COSINE: f64 = 0.9995;

/// Lumen's motion-clip/2 stack behind the shared seam.
#[derive(Debug, Clone, Copy, Default)]
pub struct LumenClipEngine;

/// Loads a frozen scene with its state sets and clips. Every
/// reference is checked here, so a later swap cannot fail on a
/// document the scene names.
pub fn load_scene(scene: &[u8], state_sets: &[&[u8]], clips: &[&[u8]]) -> SceneResult<ScenePlayer> {
    let scene = parse_scene(&LumenClipEngine, scene)?;
    ScenePlayer::load(&LumenClipEngine, scene, state_sets, clips)
}

impl ClipEngine for LumenClipEngine {
    fn freeze_hash(&self, doc: &Value) -> String {
        freeze_hash(doc)
    }

    fn inspect_clip(&self, bytes: &[u8]) -> Result<ClipFacts, ClipFault> {
        let report = validate_clip(bytes).map_err(|e| ClipFault::new(e.code(), e.message()))?;
        Ok(ClipFacts {
            name: report.name,
            rig: report.rig,
            freeze_sha256: report.freeze_sha256,
        })
    }

    fn open_clip(&self, bytes: &[u8]) -> Result<Box<dyn ClipPlayback>, ClipFault> {
        let clip = parse_clip(bytes).map_err(|e| ClipFault::new(e.code(), e.message()))?;
        let heads = clip
            .channels
            .iter()
            .map(head)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Box::new(LumenPlayback { clip, heads }))
    }
}

fn head(channel: &Channel) -> Result<ChannelHead, ClipFault> {
    let kind = match channel.kind.as_str() {
        "joint" => ChannelKind::Joint,
        "morph" => ChannelKind::Morph,
        "parameter" => ChannelKind::Parameter,
        other => {
            return Err(ClipFault::new(
                "LUMEN-SCENE-CHANNEL-KIND",
                format!("channel kind {other:?} is not numeric"),
            ));
        }
    };
    Ok(ChannelHead {
        kind,
        name: channel.name.clone(),
        property: channel.property.clone(),
        components: channel.keys.first().map_or(0, |key| key.value.len()),
    })
}

#[derive(Debug)]
struct LumenPlayback {
    clip: Clip,
    heads: Vec<ChannelHead>,
}

impl ClipPlayback for LumenPlayback {
    fn frame_span(&self) -> (i64, i64) {
        (self.clip.range_start, self.clip.range_end)
    }

    fn has_loop(&self) -> bool {
        self.clip.loop_range.is_some()
    }

    fn effective_frame(&self, frame: i64) -> i64 {
        effective_frame(&self.clip, frame)
    }

    fn channels(&self) -> &[ChannelHead] {
        &self.heads
    }

    fn sample(&self, channel: usize, t: f64) -> Vec<f64> {
        sample_channel(&self.clip.channels[channel], t)
    }
}

/// Samples one channel at frame `t` in f64.
pub fn sample_channel(channel: &Channel, t: f64) -> Vec<f64> {
    let keys = &channel.keys;
    assert!(!keys.is_empty(), "a parsed channel always has keys");
    // The first key after `t` closes the segment.
    let next = keys.partition_point(|key| key.frame as f64 <= t);
    if next == 0 || next == keys.len() {
        return wide(&keys[next.saturating_sub(1)].value);
    }
    let (a, b) = (&keys[next - 1], &keys[next]);
    let span = (b.frame - a.frame) as f64;
    let u = (t - a.frame as f64) / span;
    if u == 0.0 {
        return wide(&a.value);
    }
    match (a.interp.as_str(), a.value.len()) {
        ("step", _) => wide(&a.value),
        ("cubic", 4) => unit(hermite(a, b, span, u)),
        ("cubic", _) => hermite(a, b, span, u),
        (_, 4) => slerp(unit(wide(&a.value)), unit(wide(&b.value)), u),
        _ => lerp(&wide(&a.value), &wide(&b.value), u),
    }
}

fn wide(values: &[f32]) -> Vec<f64> {
    values.iter().map(|&v| f64::from(v)).collect()
}

fn lerp(a: &[f64], b: &[f64], u: f64) -> Vec<f64> {
    a.iter().zip(b).map(|(x, y)| x + (y - x) * u).collect()
}

fn hermite(a: &Key, b: &Key, span: f64, u: f64) -> Vec<f64> {
    let (u2, u3) = (u * u, u * u * u);
    let (h00, h10) = (2.0 * u3 - 3.0 * u2 + 1.0, u3 - 2.0 * u2 + u);
    let (h01, h11) = (3.0 * u2 - 2.0 * u3, u3 - u2);
    // A missing tangent reads as zero.
    let slope = |tangent: &Option<Vec<f32>>, i: usize| -> f64 {
        let component = tangent.as_ref().and_then(|t| t.get(i));
        component.map_or(0.0, |&v| f64::from(v))
    };
    (0..a.value.len())
        .map(|i| {
            h00 * f64::from(a.value[i])
                + h10 * span * slope(&a.out_tangent, i)
                + h01 * f64::from(b.value[i])
                + h11 * span * slope(&b.in_tangent, i)
        })
        .collect()
}

fn unit(q: Vec<f64>) -> Vec<f64> {
    let length = q.iter().map(|v| v * v).sum::<f64>().sqrt();
    if length == 0.0 {
        return vec![0.0, 0.0, 0.0, 1.0];
    }
    q.iter().map(|v| v / length).collect()
}

/// Slerp along the short arc; inputs are unit length.
fn slerp(a: Vec<f64>, b: Vec<f64>, u: f64) -> Vec<f64> {
    let signed: f64 = a.iter().zip(&b).map(|(x, y)| x * y).sum();
    let toward = if signed < 0.0 { -1.0 } else { 1.0 };
    let cosine = signed.abs();
    if cosine > SLERP_LINEAR_COSINE {
        let b: Vec<f64> = b.iter().map(|v| v * toward).collect();
        return unit(lerp(&a, &b, u));
    }
    let angle = cosine.min(1.0).acos();
    let from = ((1.0 - u) * angle).sin() / angle.sin();
    let to = toward * (u * angle).sin() / angle.sin();
    a.iter().zip(&b).map(|(x, y)| from * x + to * y).collect()
}
