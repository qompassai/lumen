//! Video-mocap draft adapter — Mocap Transposition
//! Programme Phase B.
//!
//! Reads a draft `torogao-motion-clip/2` document as emitted
//! by the estate video-mocap pipeline (`tools/mocap`, see
//! `~/workspace/mocap-pipeline-20261127/RECORD.md`) and
//! produces a [`SourceMotion`] against the `mocap-canonical`
//! profile, so a capture made once on Prima's canonical rig
//! can be transposed to every other character through the
//! same retarget core — no second retarget implementation.
//!
//! Channel discipline (ingest law, Decision 7 — named loss
//! census, never silent):
//!
//! - joint **rotation** channels carry quaternion keys
//!   verbatim (the pipeline emits local rotations against
//!   the canonical rig's rest pose);
//! - the root joint's **translation** channel becomes root
//!   translation keys (the pipeline emits it on
//!   `mixamorig:Hips` only; a translation channel on any
//!   other joint is carried on that joint's keys, where the
//!   core measures and records it as a loss);
//! - **finger-flexion** channels are joint rotation channels
//!   naming the profile's finger joints, so they map by name
//!   like any other joint channel;
//! - **face** channels (`mocapface.<name>` parameter
//!   channels) are parameter/morph-class auxiliaries: the
//!   profile declares the 15 names as its morph set, and the
//!   adapter carries them as morph channels. Whether a
//!   target binds them is the mapping document's authored
//!   decision (map or authored drop), never the adapter's.
//!
//! Refusals, all by name:
//!
//! - a draft whose `rig` stamp is not the canonical rig of
//!   record refuses (`LMN-ING-MOCAP-RIG`);
//! - a channel naming a joint or auxiliary the profile does
//!   not declare refuses (`LMN-ING-UNKNOWN-JOINT`);
//! - a channel class the adapter does not carry refuses
//!   (`LMN-ING-MOCAP`).

use std::collections::BTreeMap;

use serde_json::{Value, json};

use lumen_engine::rig::Rig;

use crate::mapping::Mapping;
use crate::motion::{JointChannel, JointKey, MorphChannel, RotationKey, SourceMotion};
use crate::profile::Profile;
use crate::retarget::{IngestOutput, IngestRequest, ingest};
use crate::{IngestError, IngestResult};

/// This adapter's identity + version, pinned into every
/// adapter-level ingest record (Decision 7).
pub const MOCAP_ADAPTER_ID: &str = "lumen-ingest-mocap/1";

/// The canonical rig of record for mocap drafts: the
/// hierarchy hash stamped into every draft the pipeline
/// emits (Prima canonical-162; see the mocap pipeline
/// record, Phase 2). A draft stamped with any other rig
/// refuses by name.
pub const CANONICAL_RIG_HASH: &str =
    "a570e608f574d0968be507ec18ea77403b2d16aa366489cff962d5024d33754e";

/// Maximum channels in one mocap draft.
pub const MOCAP_CHANNELS_MAX: usize = 256;
/// Maximum total keys across a draft's channels.
pub const MOCAP_KEYS_MAX: usize = 1_000_000;

fn mocap_err(message: impl Into<String>) -> IngestError {
    IngestError::new("LMN-ING-MOCAP", message)
}

/// One joint's merged keys while a draft is converted:
/// frame -> (translation, rotation).
type KeyMap = BTreeMap<i64, (Option<[f64; 3]>, Option<RotationKey>)>;

/// Converts mocap draft bytes into profile space for the
/// retarget core, plus the adapter's named loss census.
/// See the module docs for the channel discipline and the
/// refusal classes.
pub fn to_source_motion(
    bytes: &[u8],
    profile: &Profile,
) -> IngestResult<(SourceMotion, Vec<String>)> {
    let doc: Value = serde_json::from_slice(bytes)
        .map_err(|error| mocap_err(format!("mocap draft is not JSON: {error}")))?;
    let root = doc
        .as_object()
        .ok_or_else(|| mocap_err("the mocap draft root is not an object"))?;
    match root.get("format").and_then(Value::as_str) {
        Some("torogao-motion-clip/2") => {}
        Some(token) => {
            return Err(mocap_err(format!(
                "format stamp is {token:?}, not \"torogao-motion-clip/2\""
            )));
        }
        None => return Err(mocap_err("the format field is missing or not a string")),
    }
    match root.get("rig").and_then(Value::as_str) {
        Some(hash) if hash == CANONICAL_RIG_HASH => {}
        Some(hash) => {
            return Err(IngestError::new(
                "LMN-ING-MOCAP-RIG",
                format!(
                    "mocap draft is stamped for rig {hash:?}, not the canonical rig \
                     of record {CANONICAL_RIG_HASH:?}; refusing rather than \
                     transposing a foreign rig's motion by name alone"
                ),
            ));
        }
        None => return Err(mocap_err("the rig field is missing or not a string")),
    }
    let rate = root
        .get("rate")
        .and_then(Value::as_object)
        .ok_or_else(|| mocap_err("rate is missing or not an object"))?;
    let rate_num = rate
        .get("num")
        .and_then(Value::as_u64)
        .filter(|v| *v >= 1)
        .ok_or_else(|| mocap_err("rate.num is missing or not a positive integer"))?;
    let rate_den = rate
        .get("den")
        .and_then(Value::as_u64)
        .filter(|v| *v >= 1)
        .ok_or_else(|| mocap_err("rate.den is missing or not a positive integer"))?;
    let frame_time = rate_den as f64 / rate_num as f64;

    let channels = root
        .get("channels")
        .and_then(Value::as_array)
        .ok_or_else(|| mocap_err("channels is missing or not an array"))?;
    if channels.len() > MOCAP_CHANNELS_MAX {
        return Err(mocap_err(format!(
            "{} channels, over the {MOCAP_CHANNELS_MAX} limit",
            channels.len()
        )));
    }

    let mut joint_keys: BTreeMap<String, KeyMap> = BTreeMap::new();
    let mut morph_keys: BTreeMap<String, Vec<(i64, f64)>> = BTreeMap::new();
    let mut seen: Vec<(String, String, String)> = Vec::new();
    let mut total_keys = 0usize;
    let mut finger_channels = 0usize;

    for (index, channel) in channels.iter().enumerate() {
        let chan = channel
            .as_object()
            .ok_or_else(|| mocap_err(format!("channel {index} is not an object")))?;
        let target = chan
            .get("target")
            .and_then(Value::as_object)
            .ok_or_else(|| mocap_err(format!("channel {index} target is missing")))?;
        let kind = target
            .get("kind")
            .and_then(Value::as_str)
            .ok_or_else(|| mocap_err(format!("channel {index} target.kind is missing")))?;
        let name = target
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| mocap_err(format!("channel {index} target.name is missing")))?;
        let property = target
            .get("property")
            .and_then(Value::as_str)
            .ok_or_else(|| mocap_err(format!("channel {index} target.property is missing")))?;
        let identity = (kind.to_string(), name.to_string(), property.to_string());
        if seen.contains(&identity) {
            return Err(mocap_err(format!(
                "duplicate channel {kind}:{name}:{property}"
            )));
        }
        seen.push(identity);
        let keys = chan
            .get("keys")
            .and_then(Value::as_array)
            .ok_or_else(|| mocap_err(format!("channel {kind}:{name} keys are missing")))?;
        if keys.is_empty() {
            return Err(mocap_err(format!("channel {kind}:{name} carries no keys")));
        }
        total_keys += keys.len();
        if total_keys > MOCAP_KEYS_MAX {
            return Err(mocap_err(format!(
                "draft carries over {MOCAP_KEYS_MAX} keys in total"
            )));
        }
        match (kind, property) {
            ("joint", "rotation") | ("joint", "translation") => {
                if profile.joint_index(name).is_none() {
                    return Err(IngestError::new(
                        "LMN-ING-UNKNOWN-JOINT",
                        format!(
                            "mocap channel names joint {name:?}, which profile {:?} \
                             does not declare; refusing rather than dropping it silently",
                            profile.name
                        ),
                    ));
                }
                if property == "rotation" && is_finger_joint(name) {
                    finger_channels += 1;
                }
                let entry = joint_keys.entry(name.to_string()).or_default();
                let mut previous: Option<i64> = None;
                for key in keys {
                    let (frame, value) = parse_key(key, kind, name)?;
                    if previous.is_some_and(|p| frame <= p) {
                        return Err(mocap_err(format!(
                            "channel joint:{name} keys are not strictly increasing \
                             (frame {frame} after {previous:?})"
                        )));
                    }
                    previous = Some(frame);
                    let slot = entry.entry(frame).or_insert((None, None));
                    if property == "rotation" {
                        let quat = number_array::<4>(&value, kind, name)?;
                        slot.1 = Some(RotationKey::Quat(quat));
                    } else {
                        slot.0 = Some(number_array::<3>(&value, kind, name)?);
                    }
                }
            }
            ("parameter", "value") | ("morph", "weight") => {
                if !profile.morphs.iter().any(|m| m == name) {
                    return Err(IngestError::new(
                        "LMN-ING-UNKNOWN-JOINT",
                        format!(
                            "mocap channel names auxiliary {name:?}, which profile {:?} \
                             does not declare; refusing rather than dropping it silently",
                            profile.name
                        ),
                    ));
                }
                let mut parsed = Vec::with_capacity(keys.len());
                let mut previous: Option<i64> = None;
                for key in keys {
                    let (frame, value) = parse_key(key, kind, name)?;
                    if previous.is_some_and(|p| frame <= p) {
                        return Err(mocap_err(format!(
                            "channel {kind}:{name} keys are not strictly increasing \
                             (frame {frame} after {previous:?})"
                        )));
                    }
                    previous = Some(frame);
                    let scalar = value.as_f64().filter(|v| v.is_finite()).ok_or_else(|| {
                        mocap_err(format!(
                            "channel {kind}:{name} key at frame {frame} is not a finite number"
                        ))
                    })?;
                    parsed.push((frame, scalar));
                }
                morph_keys.insert(name.to_string(), parsed);
            }
            _ => {
                return Err(mocap_err(format!(
                    "channel class {kind}:{property} (channel {name:?}) is not one \
                     the mocap adapter carries; refusing rather than dropping it silently"
                )));
            }
        }
    }

    // Channels are emitted in profile order, not draft
    // order, so the source motion (and its hash) is a pure
    // function of the draft's content.
    let mut joints: Vec<JointChannel> = Vec::new();
    for joint in &profile.joints {
        if let Some(map) = joint_keys.remove(&joint.name) {
            joints.push(JointChannel {
                joint: joint.name.clone(),
                keys: map
                    .into_iter()
                    .map(|(frame, (translation, rotation))| JointKey {
                        frame,
                        translation,
                        rotation,
                    })
                    .collect(),
            });
        }
    }
    let mut morphs: Vec<MorphChannel> = Vec::new();
    for morph in &profile.morphs {
        if let Some(keys) = morph_keys.remove(morph) {
            morphs.push(MorphChannel {
                morph: morph.clone(),
                keys,
            });
        }
    }

    let mut losses = Vec::new();
    if finger_channels > 0 {
        losses.push(format!(
            "mocap: {finger_channels} finger-flexion rotation channels carried as \
             joint channels naming the profile's finger joints (flexion only; \
             spread and twist are not observed by the pipeline)"
        ));
    }
    if !morphs.is_empty() {
        losses.push(format!(
            "mocap: {} face parameter channels (mocapface.*) carried as morph \
             channels — parameter/morph-class auxiliaries declared by the \
             mocap-canonical profile; binding to target morphs is the mapping \
             document's authored decision",
            morphs.len()
        ));
    }

    Ok((
        SourceMotion {
            profile: profile.name.clone(),
            frame_time,
            joints,
            morphs,
        },
        losses,
    ))
}

/// True for the canonical finger-chain joint names
/// (`mixamorig:<Side>Hand<Finger><1-3>`).
fn is_finger_joint(name: &str) -> bool {
    let Some(rest) = name
        .strip_prefix("mixamorig:LeftHand")
        .or_else(|| name.strip_prefix("mixamorig:RightHand"))
    else {
        return false;
    };
    ["Thumb", "Index", "Middle", "Ring", "Pinky"]
        .iter()
        .any(|finger| {
            rest.strip_prefix(finger)
                .is_some_and(|k| matches!(k, "1" | "2" | "3"))
        })
}

/// One draft key: its integer frame and raw value.
fn parse_key(key: &Value, kind: &str, name: &str) -> IngestResult<(i64, Value)> {
    let obj = key
        .as_object()
        .ok_or_else(|| mocap_err(format!("channel {kind}:{name} carries a non-object key")))?;
    let frame = obj
        .get("frame")
        .and_then(Value::as_i64)
        .filter(|f| *f >= 0)
        .ok_or_else(|| {
            mocap_err(format!(
                "channel {kind}:{name} key frame is missing or negative"
            ))
        })?;
    let value = obj.get("value").cloned().ok_or_else(|| {
        mocap_err(format!(
            "channel {kind}:{name} key at frame {frame} has no value"
        ))
    })?;
    Ok((frame, value))
}

/// A fixed-width finite number array from a key value.
fn number_array<const N: usize>(value: &Value, kind: &str, name: &str) -> IngestResult<[f64; N]> {
    let arr = value.as_array().filter(|a| a.len() == N).ok_or_else(|| {
        mocap_err(format!(
            "channel {kind}:{name} value is not a {N}-component array"
        ))
    })?;
    let mut out = [0.0; N];
    for (i, item) in arr.iter().enumerate() {
        out[i] = item.as_f64().filter(|v| v.is_finite()).ok_or_else(|| {
            mocap_err(format!(
                "channel {kind}:{name} value component {i} is not a finite number"
            ))
        })?;
    }
    Ok(out)
}

/// The adapter-level ingest record (Decision 7): the core
/// record plus this adapter's pins — raw draft hash, adapter
/// identity, and the named loss census.
pub fn adapter_record(
    core_record: &Value,
    source_sha256: &str,
    frames: i64,
    frame_time: f64,
    extra_losses: &[String],
) -> Value {
    let mut record = core_record.clone();
    let object = record.as_object_mut().expect("core record is an object");
    object.insert("format_adapter".to_string(), json!(MOCAP_ADAPTER_ID));
    object.insert(
        "source_files".to_string(),
        json!([{"role": "mocap-draft", "sha256": source_sha256}]),
    );
    object.insert(
        "source_frames".to_string(),
        json!({"frames": frames, "frame_time_s": frame_time}),
    );
    let losses = object
        .get_mut("losses")
        .and_then(Value::as_array_mut)
        .expect("core record carries a losses array");
    for loss in extra_losses {
        losses.push(json!(loss));
    }
    record
}

/// Full mocap ingest: convert the draft, retarget, and emit
/// the frozen clip plus the Decision-7 adapter record.
pub fn ingest_mocap(
    bytes: &[u8],
    profile: &Profile,
    mapping: &Mapping,
    rig: &Rig,
    rig_document: &Value,
    request: &IngestRequest,
) -> IngestResult<(IngestOutput, Value)> {
    let (motion, losses) = to_source_motion(bytes, profile)?;
    let frames = motion.last_frame();
    let frame_time = motion.frame_time;
    let output = ingest(profile, mapping, rig, rig_document, &motion, request)?;
    let source_sha256 = lumen_engine::canonical::sha256_hex(bytes);
    let record = adapter_record(
        &output.record.to_value(),
        &source_sha256,
        frames,
        frame_time,
        &losses,
    );
    Ok((output, record))
}
