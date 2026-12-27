//! Skeletal clip sources: motion-clip documents in lumen's
//! clip format of record, parsed by `lumen_engine`'s clip
//! parser (field-strict, typed errors) and sampled here by
//! bone name (spec §3: the layer fixes the sampling contract,
//! not the clip encoding).
//!
//! A clip provides, per bone name, TRS keys over time. The
//! layer samples at fractional frames: `step` holds, `linear`
//! interpolates (quaternions slerp), `cubic` evaluates the
//! Hermite segment from the keys' tangents. Bones and
//! properties a clip does not name are absent from the sample
//! — the caller holds the skeleton's rest pose for them.
//!
//! The zero-events law (spec §3): a clip document carrying an
//! `events` track refuses at load (`LG3-402`,
//! `clip_events_forbidden`). Hit timing lives in staging
//! documents, never in clips.

use std::collections::BTreeMap;

use lumen_engine::clip::{Clip, parse_clip};
use serde_json::Value;

use crate::math::{Quat, Vec3};
use crate::spec::{AnimDoc, ClipRef};
use crate::world::Assets;
use crate::{Game3dResult, err};

/// One bone's sampled TRS components at a frame; `None` =
/// the clip does not animate that property of that bone.
#[derive(Debug, Clone, Copy, Default)]
pub struct SampledTrs {
    pub t: Option<Vec3>,
    pub r: Option<Quat>,
    pub s: Option<Vec3>,
}

struct IndexedClip {
    clip: Clip,
    /// (bone name, property) -> channel index.
    channels: BTreeMap<(String, String), usize>,
    fps: f64,
}

/// All clips named by one anim document, loaded and indexed.
pub struct ClipBank {
    clips: BTreeMap<String, IndexedClip>,
}

impl ClipBank {
    pub fn load(doc: &AnimDoc, assets: &dyn Assets) -> Game3dResult<ClipBank> {
        let mut clips = BTreeMap::new();
        for (clip_id, clip_ref) in &doc.clips {
            let indexed = load_clip(clip_id, clip_ref, assets)?;
            clips.insert(clip_id.clone(), indexed);
        }
        Ok(ClipBank { clips })
    }

    /// The clip's frame rate (frames per second).
    pub fn fps(&self, clip_id: &str) -> Game3dResult<f64> {
        Ok(self.get(clip_id)?.fps)
    }

    /// The clip's frame span (range_end - range_start).
    pub fn span_frames(&self, clip_id: &str) -> Game3dResult<f64> {
        let indexed = self.get(clip_id)?;
        Ok((indexed.clip.range_end - indexed.clip.range_start) as f64)
    }

    /// The clip's first frame.
    pub fn start_frame(&self, clip_id: &str) -> Game3dResult<f64> {
        Ok(self.get(clip_id)?.clip.range_start as f64)
    }

    /// Sample one bone of one clip at a fractional frame.
    pub fn sample(&self, clip_id: &str, bone: &str, frame: f64) -> Game3dResult<SampledTrs> {
        let indexed = self.get(clip_id)?;
        let mut out = SampledTrs::default();
        if let Some(ch) = channel(indexed, bone, "translation") {
            out.t = Some(sample_vec3(ch, frame));
        }
        if let Some(ch) = channel(indexed, bone, "rotation") {
            out.r = Some(sample_quat(ch, frame));
        }
        if let Some(ch) = channel(indexed, bone, "scale") {
            out.s = Some(sample_vec3(ch, frame));
        }
        Ok(out)
    }

    fn get(&self, clip_id: &str) -> Game3dResult<&IndexedClip> {
        self.clips.get(clip_id).ok_or_else(|| {
            crate::Game3dError::new("LG3-404", format!("clip `{clip_id}` was not loaded"))
        })
    }
}

fn channel<'a>(
    indexed: &'a IndexedClip,
    bone: &str,
    property: &str,
) -> Option<&'a lumen_engine::clip::Channel> {
    let idx = indexed
        .channels
        .get(&(bone.to_string(), property.to_string()))?;
    indexed.clip.channels.get(*idx)
}

fn load_clip(clip_id: &str, clip_ref: &ClipRef, assets: &dyn Assets) -> Game3dResult<IndexedClip> {
    let bytes = assets.bytes(&clip_ref.source)?;
    // The zero-events law, checked on the raw document before
    // the format parser runs.
    let raw: Value = serde_json::from_slice(&bytes).map_err(|e| {
        crate::Game3dError::new("LG3-401", format!("clip `{clip_id}` is not JSON: {e}"))
    })?;
    if raw
        .as_object()
        .map(|o| o.contains_key("events"))
        .unwrap_or(false)
    {
        return err(
            "LG3-402",
            format!("clip_events_forbidden: clip `{clip_id}` carries an events track"),
        );
    }
    let clip = parse_clip(&bytes).map_err(|e| {
        crate::Game3dError::new(
            "LG3-401",
            format!("clip `{clip_id}` refused: {}: {}", e.code(), e.message()),
        )
    })?;
    if let Some(pin) = &clip_ref.sha256
        && *pin != clip.computed_sha256
    {
        return err(
            "LG3-403",
            format!("clip `{clip_id}` does not match its anim-document sha256 pin"),
        );
    }
    if clip.rate_den == 0 {
        return err(
            "LG3-401",
            format!("clip `{clip_id}` has a zero frame-rate denominator"),
        );
    }
    let fps = clip.rate_num as f64 / clip.rate_den as f64;
    let mut channels = BTreeMap::new();
    for (i, ch) in clip.channels.iter().enumerate() {
        if ch.kind == "joint" {
            channels.insert((ch.name.clone(), ch.property.clone()), i);
        }
    }
    Ok(IndexedClip {
        clip,
        channels,
        fps,
    })
}

/// The key segment governing `frame`: (index of the key that
/// opens the segment, local factor in 0..=1). Out-of-range
/// frames clamp to the end keys with factor 0 / 1 semantics
/// handled by the callers through the returned index.
fn segment(keys: &[lumen_engine::clip::Key], frame: f64) -> (usize, f64) {
    if keys.len() == 1 || frame <= keys[0].frame as f64 {
        return (0, 0.0);
    }
    let last = keys.len() - 1;
    if frame >= keys[last].frame as f64 {
        return (last, 0.0);
    }
    let mut i = 0;
    while i + 1 < keys.len() && (keys[i + 1].frame as f64) <= frame {
        i += 1;
    }
    let span = (keys[i + 1].frame - keys[i].frame) as f64;
    let u = if span > 0.0 {
        (frame - keys[i].frame as f64) / span
    } else {
        0.0
    };
    (i, u)
}

fn hermite(u: f64, v0: f64, m0: f64, v1: f64, m1: f64) -> f64 {
    let u2 = u * u;
    let u3 = u2 * u;
    (2.0 * u3 - 3.0 * u2 + 1.0) * v0
        + (u3 - 2.0 * u2 + u) * m0
        + (-2.0 * u3 + 3.0 * u2) * v1
        + (u3 - u2) * m1
}

fn sample_components(ch: &lumen_engine::clip::Channel, frame: f64, n: usize) -> Vec<f64> {
    let keys = &ch.keys;
    let (i, u) = segment(keys, frame);
    let here = &keys[i];
    let widen = |v: &[f32]| -> Vec<f64> { v.iter().map(|x| f64::from(*x)).collect() };
    if u == 0.0 || i + 1 >= keys.len() {
        return widen(&here.value)[..n].to_vec();
    }
    let next = &keys[i + 1];
    let span = (next.frame - here.frame) as f64;
    match here.interp.as_str() {
        "step" => widen(&here.value)[..n].to_vec(),
        "cubic" => {
            let v0 = widen(&here.value);
            let v1 = widen(&next.value);
            let zero = vec![0.0; n];
            let m0raw = here
                .out_tangent
                .as_deref()
                .map(widen)
                .unwrap_or_else(|| zero.clone());
            let m1raw = next.in_tangent.as_deref().map(widen).unwrap_or(zero);
            (0..n)
                .map(|k| hermite(u, v0[k], m0raw[k] * span, v1[k], m1raw[k] * span))
                .collect()
        }
        // "linear" (and any future interp the format adds
        // after this layer's parser accepted the document):
        // linear is the format's base interpolation.
        _ => {
            let v0 = widen(&here.value);
            let v1 = widen(&next.value);
            (0..n).map(|k| v0[k] + (v1[k] - v0[k]) * u).collect()
        }
    }
}

fn sample_vec3(ch: &lumen_engine::clip::Channel, frame: f64) -> Vec3 {
    let v = sample_components(ch, frame, 3);
    Vec3::new(v[0], v[1], v[2])
}

fn sample_quat(ch: &lumen_engine::clip::Channel, frame: f64) -> Quat {
    let keys = &ch.keys;
    let (i, u) = segment(keys, frame);
    let here = &keys[i];
    if u == 0.0 || i + 1 >= keys.len() || here.interp == "step" {
        let v = &here.value;
        return Quat::new(
            f64::from(v[0]),
            f64::from(v[1]),
            f64::from(v[2]),
            f64::from(v[3]),
        )
        .normalize();
    }
    let next = &keys[i + 1];
    if here.interp == "cubic" {
        let v = sample_components(ch, frame, 4);
        return Quat::new(v[0], v[1], v[2], v[3]).normalize();
    }
    let a = Quat::new(
        f64::from(here.value[0]),
        f64::from(here.value[1]),
        f64::from(here.value[2]),
        f64::from(here.value[3]),
    );
    let b = Quat::new(
        f64::from(next.value[0]),
        f64::from(next.value[1]),
        f64::from(next.value[2]),
        f64::from(next.value[3]),
    );
    a.slerp(b, u)
}
