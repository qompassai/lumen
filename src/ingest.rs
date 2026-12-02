//! Ingest surface: the `lumen-ingest` retarget core served as an
//! MCP tool (C-03 §7 parity wiring, 2026-11-30).
//!
//! The four input documents travel as raw JSON text, not typed
//! values: the core's contract is byte-level (profile, mapping and
//! rig documents are hash-pinned, and the frozen clip is a
//! canonical byte string), so the surface parses exactly the bytes
//! the caller sent — `Profile::parse` / `Mapping::parse` consume
//! bytes by design. The response carries the frozen clip as its
//! canonical byte string (as text) plus the SHA-256 of those bytes,
//! so a caller can verify the freeze mechanically against any
//! prior ingest of the same inputs, whichever surface ran it.
//!
//! The SourceMotion document shape is the one the estate's ingest
//! drivers consume (profile name, frame_time, per-joint key lists
//! with quat rotations, per-morph key lists); building the core's
//! `SourceMotion` from it is surface plumbing here, mirroring the
//! C-03 driver's reader. Euler rotation keys are refused, as there.

use crate::engine::rig::Rig;
use crate::ingest_core::mapping::Mapping;
use crate::ingest_core::motion::{JointChannel, JointKey, MorphChannel, RotationKey, SourceMotion};
use crate::ingest_core::profile::Profile;
use crate::ingest_core::retarget::{DeviationBounds, IngestRequest, ingest};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// Request for `lumen_ingest_clip`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct IngestClipReq {
    /// Source skeleton profile document, as raw JSON text.
    pub profile: String,
    /// Mapping document (`lumen-ingest-mapping/1`), as raw JSON text.
    pub mapping: String,
    /// Target rig document (`lumen-rig/1`), as raw JSON text.
    pub rig: String,
    /// Source motion document (SourceMotion JSON shape), as raw JSON text.
    pub motion: String,
    /// The frozen clip's name.
    pub clip_name: String,
    /// Clip frame-rate numerator.
    pub rate_num: u64,
    /// Clip frame-rate denominator.
    pub rate_den: u64,
}

fn arr3(v: &Value) -> Option<[f64; 3]> {
    let a = v.as_array()?;
    if a.len() != 3 {
        return None;
    }
    Some([a[0].as_f64()?, a[1].as_f64()?, a[2].as_f64()?])
}

fn arr4(v: &Value) -> Option<[f64; 4]> {
    let a = v.as_array()?;
    if a.len() != 4 {
        return None;
    }
    Some([
        a[0].as_f64()?,
        a[1].as_f64()?,
        a[2].as_f64()?,
        a[3].as_f64()?,
    ])
}

/// Build the core's `SourceMotion` from its document shape (the
/// shape the estate's ingest drivers read; see module docs).
fn motion_from_value(doc: &Value) -> Result<SourceMotion, String> {
    let profile = doc
        .get("profile")
        .and_then(Value::as_str)
        .ok_or("motion.profile")?
        .to_string();
    let frame_time = doc
        .get("frame_time")
        .and_then(Value::as_f64)
        .ok_or("motion.frame_time")?;
    let mut joints = Vec::new();
    for ch in doc
        .get("joints")
        .and_then(Value::as_array)
        .ok_or("motion.joints")?
    {
        let joint = ch
            .get("joint")
            .and_then(Value::as_str)
            .ok_or("joint name")?
            .to_string();
        let mut keys = Vec::new();
        for k in ch
            .get("keys")
            .and_then(Value::as_array)
            .ok_or("joint keys")?
        {
            let frame = k.get("frame").and_then(Value::as_i64).ok_or("key frame")?;
            let translation = match k.get("translation") {
                None | Some(Value::Null) => None,
                Some(v) => Some(arr3(v).ok_or("key translation")?),
            };
            let rotation = match k.get("rotation") {
                None | Some(Value::Null) => None,
                Some(v) => {
                    if let Some(q) = v.get("quat") {
                        Some(RotationKey::Quat(arr4(q).ok_or("key quat")?))
                    } else {
                        return Err(
                            "euler rotation keys not supported by the ingest surface".into()
                        );
                    }
                }
            };
            keys.push(JointKey {
                frame,
                translation,
                rotation,
            });
        }
        joints.push(JointChannel { joint, keys });
    }
    let mut morphs = Vec::new();
    if let Some(ms) = doc.get("morphs").and_then(Value::as_array) {
        for ch in ms {
            let morph = ch
                .get("morph")
                .and_then(Value::as_str)
                .ok_or("morph name")?
                .to_string();
            let mut keys = Vec::new();
            for k in ch
                .get("keys")
                .and_then(Value::as_array)
                .ok_or("morph keys")?
            {
                keys.push((
                    k.get("frame")
                        .and_then(Value::as_i64)
                        .ok_or("morph frame")?,
                    k.get("weight")
                        .and_then(Value::as_f64)
                        .ok_or("morph weight")?,
                ));
            }
            morphs.push(MorphChannel { morph, keys });
        }
    }
    Ok(SourceMotion {
        profile,
        frame_time,
        joints,
        morphs,
    })
}

/// Run one ingest through the retarget core and return the frozen
/// clip (canonical bytes as text), its SHA-256, and the ingest
/// record. Refusals carry the core's typed error code.
pub fn ingest_clip(req: &IngestClipReq) -> Result<Value, String> {
    let profile = Profile::parse(req.profile.as_bytes())
        .map_err(|e| format!("{}: {}", e.code(), e.message()))?;
    let mapping = Mapping::parse(req.mapping.as_bytes())
        .map_err(|e| format!("{}: {}", e.code(), e.message()))?;
    let rig_doc: Value =
        serde_json::from_slice(req.rig.as_bytes()).map_err(|e| format!("rig document: {e}"))?;
    let rig = Rig::from_value(&rig_doc).map_err(|e| format!("rig: {e:?}"))?;
    let motion_doc: Value = serde_json::from_slice(req.motion.as_bytes())
        .map_err(|e| format!("motion document: {e}"))?;
    let motion = motion_from_value(&motion_doc)?;
    let request = IngestRequest {
        clip_name: req.clip_name.clone(),
        rate_num: req.rate_num,
        rate_den: req.rate_den,
        bounds: DeviationBounds::default(),
        rotation_mode: crate::ingest_core::retarget::RotationMode::WorldDelta,
        contact_lock: false,
    };
    let out = ingest(&profile, &mapping, &rig, &rig_doc, &motion, &request)
        .map_err(|e| format!("REFUSED {}: {}", e.code(), e.message()))?;
    let clip_sha256 = format!("{:x}", Sha256::digest(&out.clip_bytes));
    let clip_json =
        String::from_utf8(out.clip_bytes).map_err(|e| format!("clip bytes are not UTF-8: {e}"))?;
    Ok(json!({
        "clip_json": clip_json,
        "clip_sha256": clip_sha256,
        "clip_freeze_sha256": out.record.clip_freeze_sha256,
        "record": out.record.to_value(),
    }))
}
