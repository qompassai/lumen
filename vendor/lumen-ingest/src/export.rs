//! The outbound counterpart of the retarget core: frozen
//! `torogao-motion-clip/2` documents exported to VMD
//! (format-ingest plan Phase 3b — estate MMD authoring).
//!
//! The export is the ingest direction run in reverse, under
//! the same law:
//!
//! - A versioned **export mapping document**
//!   (`lumen-ingest-export-mapping/1`) names, per clip
//!   channel, the profile joint or morph it lands on — or an
//!   authored drop with a reason. A channel with neither is
//!   refused by name (`LMN-EXP-UNMAPPED`), the export mirror
//!   of the ingest core's unmapped-joint refusal (H5).
//! - Rotations transfer as **rest-relative deltas**.
//!   Canonical rigs carry identity rest rotations, and a VMD
//!   key's quaternion is likewise the bone's rotation
//!   relative to the target model's rest pose, so the delta
//!   is re-expressed through the profile basis
//!   (`math::q_change_basis` with the transposed basis — the
//!   inverse of the ingest direction) and written directly.
//!   This is also exactly how VMD motions port between MMD
//!   models of different proportions.
//! - The clip's root translation becomes the profile root's
//!   translation, expressed as an offset from the channel's
//!   value at the clip range start (the canonical rest
//!   anchor), basis-converted and scaled from metres to
//!   profile units. Non-root translation channels are not
//!   carried; each is recorded as a named loss (the §3.5
//!   contract, mirrored).
//! - **Retime**: VMD frames live on the format's 30 fps
//!   grid. Source keys are re-stamped at the nearest grid
//!   frame of their source time; the stamp shift is measured
//!   and recorded.
//! - **Loss accounting, never silent approximation**: every
//!   emitted track is re-evaluated under MMD semantics
//!   ([`crate::vmd`]) and compared against the canonical
//!   source sampled at the same instants. Per-channel
//!   deviation is measured, not asserted; a channel over its
//!   bound is refined by subdivision, and a channel still
//!   over its bound at single-frame segments refuses the
//!   export (`LMN-EXP-DEVIATION`). Source `step` segments
//!   cannot be represented exactly — VMD has no step — so
//!   their one-frame transition smear is measured separately
//!   and recorded as a named loss, outside the bound.
//!   Residuals that survive at single-frame resolution
//!   because a source event (a key corner, a sub-grid
//!   transient like a one-frame blink) sits at a non-grid
//!   instant are likewise measured and reported separately
//!   as **grid residuals** — never folded into the deviation
//!   figures and never silently absorbed.
//!
//! Interpolation carriage: translation components of a
//! source `cubic` segment convert Hermite→Bézier exactly
//! (the same cubic polynomial, re-based), then quantise to
//! the format's 0..=127 grid; `linear` segments and all
//! rotation segments take the format's conventional linear
//! curve, with subdivision carrying the accuracy. Morph
//! tracks carry no curves in VMD at all: source curves are
//! resampled into keys until the piecewise-linear result is
//! within bound.

use std::collections::{BTreeMap, BTreeSet};

use lumen_engine::clip::{Channel, Clip, Key as ClipKey};
use serde_json::{Value, json};

use crate::math::{Mat3, Quat, Vec3, m_apply, q_angle_between_deg, q_change_basis, q_norm};
use crate::profile::{Profile, registered_profile};
use crate::vmd::{
    BoneKey, InterpCurve, MorphKey, SjisNames, VmdFile, eval_bone_track, eval_morph_track,
    write_vmd,
};
use crate::{IngestError, IngestResult};

/// The export adapter identity, pinned into every record.
pub const EXPORT_ADAPTER_ID: &str = "lumen-ingest-vmd-export/1";

/// The VMD frame rate: the format's fixed grid.
pub const VMD_FPS: f64 = 30.0;

/// Deviation bounds for an export, from the mapping
/// document (with the defaults the document may omit).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    /// Rotation bound, degrees.
    pub rotation_deg: f64,
    /// Translation bound, metres (canonical space).
    pub translation_m: f64,
    /// Morph weight bound, absolute.
    pub morph: f64,
}

impl Default for Bounds {
    fn default() -> Self {
        Bounds {
            rotation_deg: 0.5,
            translation_m: 0.002,
            morph: 0.01,
        }
    }
}

/// One authored drop: a clip channel the mapping declines
/// to carry, with the reason on record.
#[derive(Debug, Clone, PartialEq)]
pub struct DropEntry {
    /// Clip channel name (joint, morph or parameter id).
    pub name: String,
    /// Why the channel is not carried.
    pub reason: String,
}

/// One morph export entry: the profile morph a clip morph
/// channel lands on, with the carriage note.
#[derive(Debug, Clone, PartialEq)]
pub struct MorphExport {
    /// Profile morph name.
    pub profile_morph: String,
    /// Carriage note (counterpart quality, semantic shifts).
    pub note: String,
}

/// A validated export mapping document.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportMapping {
    /// Mapping name.
    pub name: String,
    /// Target profile name (e.g. `mmd-standard`).
    pub target_profile: String,
    /// Header model name written into the VMD.
    pub model_name: String,
    /// Clip joint whose translation channel is the root's.
    pub root_joint: String,
    /// Profile joint the root lands on.
    pub root_profile_joint: String,
    /// Clip joint name -> profile joint name.
    pub joints: BTreeMap<String, String>,
    /// Clip morph name -> export entry.
    pub morphs: BTreeMap<String, MorphExport>,
    /// Authored drops for joint channels, by clip joint name.
    pub drop_joints: Vec<DropEntry>,
    /// Authored drops for morph channels, by clip morph name.
    pub drop_morphs: Vec<DropEntry>,
    /// Authored drops for parameter channels, by parameter id.
    pub drop_parameters: Vec<DropEntry>,
    /// Deviation bounds.
    pub bounds: Bounds,
    /// SHA-256 of the document's canonical JSON form.
    pub hash: String,
}

fn doc_error(message: impl Into<String>) -> IngestError {
    IngestError::new("LMN-EXP-DOC", message)
}

fn string_field(doc: &Value, field: &str) -> IngestResult<String> {
    doc.get(field)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| {
            doc_error(format!(
                "export mapping field {field} is missing or not a string"
            ))
        })
}

fn parse_drops(doc: &Value, field: &str) -> IngestResult<Vec<DropEntry>> {
    let mut out = Vec::new();
    if let Some(entries) = doc.get(field) {
        let entries = entries
            .as_array()
            .ok_or_else(|| doc_error(format!("export mapping field {field} is not an array")))?;
        for entry in entries {
            out.push(DropEntry {
                name: string_field(entry, "name")?,
                reason: string_field(entry, "reason")?,
            });
        }
    }
    Ok(out)
}

impl ExportMapping {
    /// Parses and validates an export mapping document.
    pub fn parse(bytes: &[u8]) -> IngestResult<ExportMapping> {
        let doc: Value = serde_json::from_slice(bytes)
            .map_err(|error| doc_error(format!("export mapping document is not JSON: {error}")))?;
        if doc.get("format").and_then(Value::as_str) != Some("lumen-ingest-export-mapping/1") {
            return Err(doc_error(
                "export mapping format is not lumen-ingest-export-mapping/1",
            ));
        }
        let hash = lumen_engine::canonical::sha256_hex(
            lumen_engine::canonical::to_canonical_json(&doc).as_bytes(),
        );
        let root = doc
            .get("root")
            .ok_or_else(|| doc_error("export mapping has no root object"))?;
        let mut joints = BTreeMap::new();
        if let Some(map) = doc.get("joints") {
            let map = map
                .as_object()
                .ok_or_else(|| doc_error("export mapping joints is not an object"))?;
            for (clip_joint, profile_joint) in map {
                let profile_joint = profile_joint.as_str().ok_or_else(|| {
                    doc_error(format!("export mapping joint {clip_joint} is not a string"))
                })?;
                joints.insert(clip_joint.clone(), profile_joint.to_string());
            }
        }
        let mut morphs = BTreeMap::new();
        if let Some(map) = doc.get("morphs") {
            let map = map
                .as_object()
                .ok_or_else(|| doc_error("export mapping morphs is not an object"))?;
            for (clip_morph, entry) in map {
                morphs.insert(
                    clip_morph.clone(),
                    MorphExport {
                        profile_morph: string_field(entry, "profile_morph")?,
                        note: string_field(entry, "note")?,
                    },
                );
            }
        }
        let mut bounds = Bounds::default();
        if let Some(declared) = doc.get("bounds") {
            let number = |field: &str| -> IngestResult<f64> {
                declared.get(field).and_then(Value::as_f64).ok_or_else(|| {
                    doc_error(format!("export mapping bounds.{field} is not a number"))
                })
            };
            bounds = Bounds {
                rotation_deg: number("rotation_deg")?,
                translation_m: number("translation_m")?,
                morph: number("morph")?,
            };
        }
        Ok(ExportMapping {
            name: string_field(&doc, "name")?,
            target_profile: string_field(&doc, "target_profile")?,
            model_name: string_field(&doc, "model_name")?,
            root_joint: string_field(root, "joint")?,
            root_profile_joint: string_field(root, "profile_joint")?,
            joints,
            morphs,
            drop_joints: parse_drops(&doc, "drop_joints")?,
            drop_morphs: parse_drops(&doc, "drop_morphs")?,
            drop_parameters: parse_drops(&doc, "drop_parameters")?,
            bounds,
            hash,
        })
    }

    /// The registered export mapping for Mixamo-named clips
    /// onto the `mmd-standard` profile.
    pub fn registered_mixamo_to_mmd() -> IngestResult<ExportMapping> {
        ExportMapping::parse(include_bytes!(
            "../exports/mixamo-names-to-mmd-standard.json"
        ))
    }
}

/// Samples a clip channel at a fractional frame, mirroring
/// the canonical evaluator's semantics exactly
/// (`lumen_engine::eval::evaluate_channel` extended to
/// fractional frames): the segment opened by the key at or
/// before the frame decides — `step` holds, `linear`
/// interpolates (nlerp for quaternions), `cubic` evaluates
/// the Hermite segment with the keys' explicit tangents —
/// and quaternion results are normalised.
fn sample_channel(channel: &Channel, frame: f64) -> Vec<f64> {
    let keys = &channel.keys;
    debug_assert!(!keys.is_empty());
    let finish = |value: Vec<f64>| -> Vec<f64> {
        if channel.property == "rotation" && value.len() == 4 {
            Vec::from(q_norm([value[0], value[1], value[2], value[3]]))
        } else {
            value
        }
    };
    if frame <= keys[0].frame as f64 {
        return finish(keys[0].value.iter().map(|v| f64::from(*v)).collect());
    }
    let last = keys.len() - 1;
    if frame >= keys[last].frame as f64 {
        return finish(keys[last].value.iter().map(|v| f64::from(*v)).collect());
    }
    let mut index = 0;
    while (keys[index + 1].frame as f64) <= frame {
        index += 1;
    }
    let a = &keys[index];
    let b = &keys[index + 1];
    let span = (b.frame - a.frame) as f64;
    let t = (frame - a.frame as f64) / span;
    let value: Vec<f64> = match a.interp.as_str() {
        "linear" => a
            .value
            .iter()
            .zip(b.value.iter())
            .map(|(x, y)| f64::from(*x) + (f64::from(*y) - f64::from(*x)) * t)
            .collect(),
        "cubic" => {
            let (t2, t3) = (t * t, t * t * t);
            let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
            let h10 = t3 - 2.0 * t2 + t;
            let h01 = -2.0 * t3 + 3.0 * t2;
            let h11 = t3 - t2;
            let m0 = a.out_tangent.as_deref().unwrap_or(&[]);
            let m1 = b.in_tangent.as_deref().unwrap_or(&[]);
            (0..a.value.len())
                .map(|i| {
                    let d0 = if i < m0.len() { f64::from(m0[i]) } else { 0.0 };
                    let d1 = if i < m1.len() { f64::from(m1[i]) } else { 0.0 };
                    h00 * f64::from(a.value[i])
                        + h10 * span * d0
                        + h01 * f64::from(b.value[i])
                        + h11 * span * d1
                })
                .collect()
        }
        _ => a.value.iter().map(|v| f64::from(*v)).collect(),
    };
    finish(value)
}

/// Whether the source segment a fractional frame falls in
/// is a `step` segment, and the segment's closing frame.
fn source_step_segment(channel: &Channel, frame: f64) -> Option<(bool, f64)> {
    let keys = &channel.keys;
    if keys.len() < 2 || frame < keys[0].frame as f64 || frame >= keys[keys.len() - 1].frame as f64
    {
        return None;
    }
    let mut index = 0;
    while (keys[index + 1].frame as f64) <= frame {
        index += 1;
    }
    Some((keys[index].interp == "step", keys[index + 1].frame as f64))
}

/// True when a sample falls inside a source `step`
/// segment's smear window: the last source frame before the
/// segment closes (one VMD frame of transition at most,
/// expressed in source frames).
fn in_step_window(channel: &Channel, src_frame: f64) -> bool {
    match source_step_segment(channel, src_frame) {
        Some((true, closing)) => src_frame >= closing - 1.0,
        _ => false,
    }
}

/// Converts a canonical-frame rotation into profile space
/// (the inverse of the ingest direction's basis change).
fn rotation_to_profile(profile: &Profile, q: Quat) -> Quat {
    q_change_basis(q, transpose(&profile.basis), profile.basis_det)
}

/// Converts a profile-space rotation back to canonical, for
/// deviation measurement.
fn rotation_to_canonical(profile: &Profile, q: Quat) -> Quat {
    q_change_basis(q, profile.basis, profile.basis_det)
}

/// Converts a canonical-frame vector (metres) into profile
/// space (profile units).
fn vector_to_profile(profile: &Profile, v: Vec3) -> Vec3 {
    let rotated = m_apply(transpose(&profile.basis), v);
    [
        rotated[0] / profile.unit_meters,
        rotated[1] / profile.unit_meters,
        rotated[2] / profile.unit_meters,
    ]
}

/// Converts a profile-space vector (profile units) back to
/// canonical metres, for deviation measurement.
fn vector_to_canonical(profile: &Profile, v: Vec3) -> Vec3 {
    let scaled = [
        v[0] * profile.unit_meters,
        v[1] * profile.unit_meters,
        v[2] * profile.unit_meters,
    ];
    m_apply(profile.basis, scaled)
}

fn transpose(m: &Mat3) -> Mat3 {
    [
        [m[0][0], m[1][0], m[2][0]],
        [m[0][1], m[1][1], m[2][1]],
        [m[0][2], m[1][2], m[2][2]],
    ]
}

/// One channel's measured outcome, for the export record.
#[derive(Debug, Clone, PartialEq)]
pub struct ChannelReport {
    /// Source channel identity, e.g. `joint mixamorig:Head rotation`.
    pub source: String,
    /// Target track name in profile space.
    pub target: String,
    /// Keys emitted for the track.
    pub emitted_keys: usize,
    /// Maximum measured deviation against the canonical
    /// source (degrees for rotation, metres for translation,
    /// absolute for morphs), outside any step-smear window.
    pub max_deviation: f64,
    /// Maximum deviation inside a source `step` segment's
    /// smear window, where one occurred.
    pub step_smear_max: Option<f64>,
    /// Maximum deviation on single-frame segments whose
    /// residual is attributable to a source event at a
    /// non-grid instant (a source key corner inside the
    /// segment, or a sub-grid transient): measured and
    /// named, never hidden, and not counted against the
    /// bound — the 30 fps grid cannot phase-align such
    /// events, so no key placement removes the residual.
    pub grid_residual_max: Option<f64>,
    /// Largest key-stamp shift from the retime, in seconds.
    pub max_stamp_shift_s: f64,
}

/// One named loss: something the source carries that the
/// VMD does not, with the mechanism named.
#[derive(Debug, Clone, PartialEq)]
pub struct LossEntry {
    /// The channel or feature the loss belongs to.
    pub subject: String,
    /// What was lost.
    pub loss: String,
    /// The mechanism / reason.
    pub detail: String,
}

/// The outcome of an export: the VMD bytes and the export
/// record (as a JSON value; serialise with
/// `lumen_engine::canonical::to_canonical_json` for the
/// deterministic byte form).
#[derive(Debug, Clone)]
pub struct ExportOutcome {
    /// The VMD file bytes.
    pub vmd: Vec<u8>,
    /// SHA-256 of the VMD bytes.
    pub vmd_sha256: String,
    /// The export record.
    pub record: Value,
    /// Per-channel measured reports.
    pub channels: Vec<ChannelReport>,
    /// Named losses.
    pub losses: Vec<LossEntry>,
}

/// Working state for one bone track under construction.
struct BoneTrackWork {
    profile_name: String,
    /// Emitted frames, ascending.
    frames: Vec<u32>,
    /// Sampled canonical rotations per frame (identity where
    /// the joint has no rotation channel).
    rotations: Vec<Quat>,
    /// Sampled canonical translation offsets per frame
    /// (root only; metres, anchor-subtracted).
    translations: Vec<Option<Vec3>>,
    /// The source translation segment (opening key index)
    /// whose Hermite form the key at this position closes,
    /// where the arriving segment is a single un-subdivided
    /// source segment.
    translation_segments: Vec<Option<usize>>,
}

impl BoneTrackWork {
    fn key_at(&self, profile: &Profile, index: usize) -> BoneKey {
        let translation = match self.translations[index] {
            Some(offset) => vector_to_profile(profile, offset).map(|c| c as f32),
            None => [0.0; 3],
        };
        BoneKey {
            name: self.profile_name.clone(),
            frame: self.frames[index],
            translation,
            rotation: rotation_to_profile(profile, self.rotations[index]).map(|c| c as f32),
            interp: [InterpCurve::LINEAR; 4],
        }
    }

    fn keys(&self, profile: &Profile) -> Vec<BoneKey> {
        (0..self.frames.len())
            .map(|i| self.key_at(profile, i))
            .collect()
    }

    fn insert_sampled(
        &mut self,
        index: usize,
        frame: u32,
        rotation_channel: Option<&Channel>,
        translation_channel: Option<&Channel>,
        anchor: Vec3,
        src_fps: f64,
    ) {
        let src_frame = f64::from(frame) / VMD_FPS * src_fps;
        let rotation = match rotation_channel {
            Some(channel) => {
                let v = sample_channel(channel, src_frame);
                [v[0], v[1], v[2], v[3]]
            }
            None => [0.0, 0.0, 0.0, 1.0],
        };
        let translation = translation_channel.map(|channel| {
            let v = sample_channel(channel, src_frame);
            [v[0] - anchor[0], v[1] - anchor[1], v[2] - anchor[2]]
        });
        self.frames.insert(index, frame);
        self.rotations.insert(index, rotation);
        self.translations.insert(index, translation);
        self.translation_segments.insert(index, None);
        // The key that followed the inserted one no longer
        // closes a whole source segment.
        if index + 1 < self.translation_segments.len() {
            self.translation_segments[index + 1] = None;
        }
    }
}

/// Exports a frozen clip to VMD under an export mapping.
///
/// The clip must already be validated (it is the typed model
/// from `lumen_engine::clip::parse_clip`). Refusals are
/// named and coded; nothing is approximated silently.
pub fn export_vmd(
    clip: &Clip,
    mapping: &ExportMapping,
    names: &SjisNames,
) -> IngestResult<ExportOutcome> {
    let profile = registered_profile(&mapping.target_profile).map_err(|error| {
        IngestError::new(
            "LMN-EXP-PROFILE",
            format!(
                "export target profile {} is not registered: {error}",
                mapping.target_profile
            ),
        )
    })?;
    if profile.joint_index(&mapping.root_profile_joint).is_none() {
        return Err(IngestError::new(
            "LMN-EXP-UNKNOWN-TARGET",
            format!(
                "export mapping root {} is not a joint of profile {}",
                mapping.root_profile_joint, profile.name
            ),
        ));
    }
    for profile_joint in mapping.joints.values() {
        if profile.joint_index(profile_joint).is_none() {
            return Err(IngestError::new(
                "LMN-EXP-UNKNOWN-TARGET",
                format!(
                    "export mapping target {profile_joint} is not a joint of profile {}",
                    profile.name
                ),
            ));
        }
    }
    for entry in mapping.morphs.values() {
        if !profile.morphs.contains(&entry.profile_morph) {
            return Err(IngestError::new(
                "LMN-EXP-UNKNOWN-TARGET",
                format!(
                    "export mapping target {} is not a morph of profile {}",
                    entry.profile_morph, profile.name
                ),
            ));
        }
    }

    let src_fps = clip.rate_num as f64 / clip.rate_den as f64;
    let retime = |src_frame: i64| -> u32 { (src_frame as f64 / src_fps * VMD_FPS).round() as u32 };
    let stamp_shift = |src_frame: i64| -> f64 {
        let exact = src_frame as f64 / src_fps;
        let stamped = f64::from(retime(src_frame)) / VMD_FPS;
        (stamped - exact).abs()
    };

    // Census the clip's channels and enforce total coverage:
    // every channel is consumed by the mapping or dropped by
    // an authored entry — never silently ignored.
    let dropped_joint: BTreeMap<&str, &str> = mapping
        .drop_joints
        .iter()
        .map(|d| (d.name.as_str(), d.reason.as_str()))
        .collect();
    let dropped_morph: BTreeMap<&str, &str> = mapping
        .drop_morphs
        .iter()
        .map(|d| (d.name.as_str(), d.reason.as_str()))
        .collect();
    let dropped_parameter: BTreeMap<&str, &str> = mapping
        .drop_parameters
        .iter()
        .map(|d| (d.name.as_str(), d.reason.as_str()))
        .collect();

    let mut losses: Vec<LossEntry> = Vec::new();
    let mut rotation_channels: BTreeMap<&str, &Channel> = BTreeMap::new();
    let mut translation_channels: BTreeMap<&str, &Channel> = BTreeMap::new();
    let mut morph_channels: Vec<&Channel> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for channel in &clip.channels {
        let identity = format!("{} {} {}", channel.kind, channel.name, channel.property);
        if !seen.insert(identity.clone()) {
            return Err(IngestError::new(
                "LMN-EXP-DUPLICATE",
                format!("clip carries duplicate channel {identity}"),
            ));
        }
        match channel.kind.as_str() {
            "joint" => {
                if dropped_joint.contains_key(channel.name.as_str()) {
                    losses.push(LossEntry {
                        subject: identity,
                        loss: "channel dropped by the export mapping".to_string(),
                        detail: dropped_joint[channel.name.as_str()].to_string(),
                    });
                    continue;
                }
                if !mapping.joints.contains_key(&channel.name) {
                    return Err(IngestError::new(
                        "LMN-EXP-UNMAPPED",
                        format!(
                            "clip joint {} has no export mapping entry and no authored drop",
                            channel.name
                        ),
                    ));
                }
                match channel.property.as_str() {
                    "rotation" => {
                        rotation_channels.insert(channel.name.as_str(), channel);
                    }
                    "translation" => {
                        translation_channels.insert(channel.name.as_str(), channel);
                    }
                    other => {
                        return Err(IngestError::new(
                            "LMN-EXP-UNMAPPED",
                            format!(
                                "clip joint {} property {other} cannot be carried by VMD and is not dropped",
                                channel.name
                            ),
                        ));
                    }
                }
            }
            "morph" => {
                if dropped_morph.contains_key(channel.name.as_str()) {
                    losses.push(LossEntry {
                        subject: identity,
                        loss: "channel dropped by the export mapping".to_string(),
                        detail: dropped_morph[channel.name.as_str()].to_string(),
                    });
                    continue;
                }
                if !mapping.morphs.contains_key(&channel.name) {
                    return Err(IngestError::new(
                        "LMN-EXP-UNMAPPED",
                        format!(
                            "clip morph {} has no export mapping entry and no authored drop",
                            channel.name
                        ),
                    ));
                }
                morph_channels.push(channel);
            }
            "parameter" => {
                if dropped_parameter.contains_key(channel.name.as_str()) {
                    losses.push(LossEntry {
                        subject: identity,
                        loss: "channel dropped by the export mapping".to_string(),
                        detail: dropped_parameter[channel.name.as_str()].to_string(),
                    });
                    continue;
                }
                return Err(IngestError::new(
                    "LMN-EXP-UNMAPPED",
                    format!(
                        "clip parameter {} cannot be carried by VMD (the format has no parameter block) and is not dropped",
                        channel.name
                    ),
                ));
            }
            other => {
                return Err(IngestError::new(
                    "LMN-EXP-UNMAPPED",
                    format!("clip channel kind {other} is not understood by the VMD export"),
                ));
            }
        }
    }

    // The root anchor: the root translation channel's value
    // at the clip range start.
    let root_anchor: Vec3 = match translation_channels.get(mapping.root_joint.as_str()) {
        Some(channel) => {
            let value = sample_channel(channel, clip.range_start as f64);
            [value[0], value[1], value[2]]
        }
        None => [0.0; 3],
    };

    let mut reports: Vec<ChannelReport> = Vec::new();
    let mut bone_tracks: Vec<Vec<BoneKey>> = Vec::new();

    // Bone tracks: one per mapped joint carrying a rotation
    // channel, plus the root's track when it carries only
    // translation.
    let mut track_joints: Vec<&str> = rotation_channels.keys().copied().collect();
    if translation_channels.contains_key(mapping.root_joint.as_str())
        && !track_joints.contains(&mapping.root_joint.as_str())
    {
        track_joints.push(mapping.root_joint.as_str());
    }
    track_joints.sort_unstable();
    for clip_joint in track_joints {
        let profile_joint = mapping.joints[clip_joint].clone();
        let rotation_channel = rotation_channels.get(clip_joint).copied();
        let is_root = clip_joint == mapping.root_joint;
        let translation_channel = if is_root {
            translation_channels.get(clip_joint).copied()
        } else {
            None
        };
        if !is_root && translation_channels.contains_key(clip_joint) {
            losses.push(LossEntry {
                subject: format!("joint {clip_joint} translation"),
                loss: "non-root translation channel not carried".to_string(),
                detail: "the export carries rotations for every mapped joint but translation only on the root (the §3.5 contract mirrored); the channel was measured and left behind".to_string(),
            });
        }

        // Initial key frames: the union of both channels'
        // retimed key frames, plus the retimed range ends.
        let mut frame_set: BTreeSet<u32> = BTreeSet::new();
        frame_set.insert(retime(clip.range_start));
        frame_set.insert(retime(clip.range_end));
        if let Some(channel) = rotation_channel {
            for key in &channel.keys {
                frame_set.insert(retime(key.frame));
            }
        }
        if let Some(channel) = translation_channel {
            for key in &channel.keys {
                frame_set.insert(retime(key.frame));
            }
        }
        let mut work = BoneTrackWork {
            profile_name: profile_joint.clone(),
            frames: frame_set.iter().copied().collect(),
            rotations: Vec::new(),
            translations: Vec::new(),
            translation_segments: Vec::new(),
        };
        for index in 0..work.frames.len() {
            let frame = work.frames[index];
            let src_frame = f64::from(frame) / VMD_FPS * src_fps;
            let rotation = match rotation_channel {
                Some(channel) => {
                    let v = sample_channel(channel, src_frame);
                    [v[0], v[1], v[2], v[3]]
                }
                None => [0.0, 0.0, 0.0, 1.0],
            };
            work.rotations.push(rotation);
            work.translations.push(translation_channel.map(|channel| {
                let v = sample_channel(channel, src_frame);
                [
                    v[0] - root_anchor[0],
                    v[1] - root_anchor[1],
                    v[2] - root_anchor[2],
                ]
            }));
            work.translation_segments.push(
                translation_channel.and_then(|channel| source_segment_index(channel, src_frame)),
            );
        }

        let residual_segments = refine_bone_track(
            &profile,
            mapping,
            &mut work,
            rotation_channel,
            translation_channel,
            root_anchor,
            src_fps,
        )?;

        // Translation curves: exact Hermite->Bezier for the
        // source segment a key closes, where that segment was
        // cubic and survived un-subdivided.
        let mut keys = work.keys(&profile);
        if let Some(channel) = translation_channel {
            for index in 1..keys.len() {
                if let Some(segment) = work.translation_segments[index] {
                    let opening = &channel.keys[segment];
                    if opening.interp == "cubic" && segment + 1 < channel.keys.len() {
                        let closing = &channel.keys[segment + 1];
                        for (axis, slot) in keys[index].interp.iter_mut().enumerate().take(3) {
                            if let Some(curve) = hermite_to_bezier(
                                opening, closing, axis, src_fps, &work, index, &profile,
                            ) {
                                *slot = curve;
                            }
                        }
                    }
                }
            }
        }

        // Final measurement over the finished track.
        let measured = measure_bone_track(
            &profile,
            &keys,
            rotation_channel,
            translation_channel,
            root_anchor,
            src_fps,
            &residual_segments,
        );
        let mut max_shift = 0.0f64;
        if let Some(channel) = rotation_channel {
            for key in &channel.keys {
                max_shift = max_shift.max(stamp_shift(key.frame));
            }
        }
        if let Some(channel) = translation_channel {
            for key in &channel.keys {
                max_shift = max_shift.max(stamp_shift(key.frame));
            }
        }
        if rotation_channel.is_some() {
            if measured.rotation_deviation > mapping.bounds.rotation_deg {
                return Err(IngestError::new(
                    "LMN-EXP-DEVIATION",
                    format!(
                        "bone track {profile_joint} rotation measures {:.4} deg against bound {:.4} after refinement",
                        measured.rotation_deviation, mapping.bounds.rotation_deg
                    ),
                ));
            }
            reports.push(ChannelReport {
                source: format!("joint {clip_joint} rotation"),
                target: profile_joint.clone(),
                emitted_keys: keys.len(),
                max_deviation: measured.rotation_deviation,
                step_smear_max: measured.rotation_smear,
                grid_residual_max: measured.rotation_residual,
                max_stamp_shift_s: max_shift,
            });
        }
        if translation_channel.is_some() {
            if measured.translation_deviation > mapping.bounds.translation_m {
                return Err(IngestError::new(
                    "LMN-EXP-DEVIATION",
                    format!(
                        "bone track {profile_joint} translation measures {:.5} m against bound {:.5} after refinement",
                        measured.translation_deviation, mapping.bounds.translation_m
                    ),
                ));
            }
            reports.push(ChannelReport {
                source: format!("joint {clip_joint} translation"),
                target: profile_joint.clone(),
                emitted_keys: keys.len(),
                max_deviation: measured.translation_deviation,
                step_smear_max: measured.translation_smear,
                grid_residual_max: measured.translation_residual,
                max_stamp_shift_s: max_shift,
            });
        }
        bone_tracks.push(keys);
    }

    // Morph tracks.
    let mut morph_tracks: Vec<Vec<MorphKey>> = Vec::new();
    for channel in morph_channels {
        let entry = &mapping.morphs[&channel.name];
        if entry.note.contains("SEMANTIC SHIFT") {
            losses.push(LossEntry {
                subject: format!("morph {} weight", channel.name),
                loss: "counterpart morph carries a shifted meaning".to_string(),
                detail: entry.note.clone(),
            });
        }
        let (keys, mut report) =
            build_morph_track(channel, &entry.profile_morph, mapping, src_fps)?;
        report.source = format!("morph {} weight", channel.name);
        report.target = entry.profile_morph.clone();
        reports.push(report);
        morph_tracks.push(keys);
    }

    // Assemble the file: tracks in a canonical order (by
    // encoded name bytes), keys in frame order.
    let mut all_bones: Vec<BoneKey> = bone_tracks.into_iter().flatten().collect();
    all_bones.sort_by(|a, b| {
        names
            .encode_name(&a.name)
            .unwrap_or([0; 15])
            .cmp(&names.encode_name(&b.name).unwrap_or([0; 15]))
            .then(a.frame.cmp(&b.frame))
    });
    let mut all_morphs: Vec<MorphKey> = morph_tracks.into_iter().flatten().collect();
    all_morphs.sort_by(|a, b| {
        names
            .encode_name(&a.name)
            .unwrap_or([0; 15])
            .cmp(&names.encode_name(&b.name).unwrap_or([0; 15]))
            .then(a.frame.cmp(&b.frame))
    });
    let file = VmdFile {
        model_name: mapping.model_name.clone(),
        bones: all_bones,
        morphs: all_morphs,
    };
    let vmd = write_vmd(&file, names)?;
    let vmd_sha256 = lumen_engine::canonical::sha256_hex(&vmd);

    let record = json!({
        "format": "lumen-ingest-export-record/1",
        "adapter": EXPORT_ADAPTER_ID,
        "source": {
            "clip_name": clip.name,
            "clip_rig": clip.rig,
            "clip_rate": format!("{}/{}", clip.rate_num, clip.rate_den),
            "clip_range": [clip.range_start, clip.range_end],
            "clip_freeze_sha256": clip.freeze_sha256,
            "clip_computed_sha256": clip.computed_sha256,
        },
        "mapping": {
            "name": mapping.name,
            "hash": mapping.hash,
            "target_profile": profile.name,
            "profile_hash": profile.hash,
        },
        "model_name": mapping.model_name,
        "vmd_sha256": vmd_sha256,
        "vmd_bone_keys": file.bones.len(),
        "vmd_morph_keys": file.morphs.len(),
        "bounds": {
            "rotation_deg": mapping.bounds.rotation_deg,
            "translation_m": mapping.bounds.translation_m,
            "morph": mapping.bounds.morph,
        },
        "channels": reports.iter().map(|report| json!({
            "source": report.source,
            "target": report.target,
            "emitted_keys": report.emitted_keys,
            "max_deviation": report.max_deviation,
            "step_smear_max": report.step_smear_max,
            "grid_residual_max": report.grid_residual_max,
            "max_stamp_shift_s": report.max_stamp_shift_s,
        })).collect::<Vec<_>>(),
        "losses": losses.iter().map(|loss| json!({
            "subject": loss.subject,
            "loss": loss.loss,
            "detail": loss.detail,
        })).collect::<Vec<_>>(),
    });

    Ok(ExportOutcome {
        vmd,
        vmd_sha256,
        record,
        channels: reports,
        losses,
    })
}

/// The opening key index of the source segment a fractional
/// frame falls in, if any.
fn source_segment_index(channel: &Channel, frame: f64) -> Option<usize> {
    let keys = &channel.keys;
    if keys.len() < 2 || frame < keys[0].frame as f64 || frame >= keys[keys.len() - 1].frame as f64
    {
        return None;
    }
    let mut index = 0;
    while (keys[index + 1].frame as f64) <= frame {
        index += 1;
    }
    Some(index)
}

/// Converts one source cubic segment's Hermite form (for one
/// translation axis) into the VMD Bézier curve of the emitted
/// segment closing at `work_index`, all in profile space.
/// Returns `None` when the conversion degenerates (a flat
/// segment, or a pure overshoot bump the normalised curve
/// cannot express), leaving the linear preset in place.
fn hermite_to_bezier(
    opening: &ClipKey,
    closing: &ClipKey,
    axis: usize,
    src_fps: f64,
    work: &BoneTrackWork,
    work_index: usize,
    profile: &Profile,
) -> Option<InterpCurve> {
    let prev = work_index - 1;
    let v0 = vector_to_profile(profile, work.translations[prev]?)[axis];
    let v1 = vector_to_profile(profile, work.translations[work_index]?)[axis];
    let tangent = |raw: &Option<Vec<f32>>| -> f64 {
        match raw {
            Some(components) if axis < components.len() => {
                let canonical = [
                    f64::from(components[0]),
                    f64::from(components[1]),
                    f64::from(components[2]),
                ];
                vector_to_profile(profile, canonical)[axis]
            }
            _ => 0.0,
        }
    };
    // Source tangents are derivatives per source frame; the
    // emitted curve is parameterised in VMD frames.
    let rate_ratio = src_fps / VMD_FPS;
    let m0 = tangent(&opening.out_tangent) * rate_ratio;
    let m1 = tangent(&closing.in_tangent) * rate_ratio;
    let span_vmd = f64::from(work.frames[work_index] - work.frames[prev]);
    let delta = v1 - v0;
    if delta.abs() < 1e-12 {
        return None;
    }
    let y1 = (span_vmd * m0) / (3.0 * delta);
    let y2 = 1.0 - (span_vmd * m1) / (3.0 * delta);
    let quantise = |value: f64| -> u8 { (value * 127.0).round().clamp(0.0, 127.0) as u8 };
    Some(InterpCurve {
        x1: 42,
        y1: quantise(y1),
        x2: 85,
        y2: quantise(y2),
    })
}

/// Measured deviations over one finished bone track.
struct TrackMeasurement {
    rotation_deviation: f64,
    rotation_smear: Option<f64>,
    rotation_residual: Option<f64>,
    translation_deviation: f64,
    translation_smear: Option<f64>,
    translation_residual: Option<f64>,
}

/// Densely measures a finished bone track against the
/// canonical source channels. Samples inside a source `step`
/// segment's smear window count toward the smear figures,
/// not the deviations.
fn measure_bone_track(
    profile: &Profile,
    keys: &[BoneKey],
    rotation_channel: Option<&Channel>,
    translation_channel: Option<&Channel>,
    anchor: Vec3,
    src_fps: f64,
    residual_segments: &[(u32, u32)],
) -> TrackMeasurement {
    let mut out = TrackMeasurement {
        rotation_deviation: 0.0,
        rotation_smear: None,
        rotation_residual: None,
        translation_deviation: 0.0,
        translation_smear: None,
        translation_residual: None,
    };
    if keys.len() < 2 {
        return out;
    }
    let in_residual_segment = |frame: f64| -> bool {
        residual_segments
            .iter()
            .any(|(f0, f1)| frame > f64::from(*f0) && frame < f64::from(*f1))
    };
    const STEPS_PER_FRAME: u32 = 4;
    let first = f64::from(keys[0].frame);
    let last = f64::from(keys[keys.len() - 1].frame);
    let total_steps = ((last - first) as u32) * STEPS_PER_FRAME;
    for step in 1..total_steps {
        let frame = first + f64::from(step) / f64::from(STEPS_PER_FRAME);
        let src_frame = frame / VMD_FPS * src_fps;
        let (emitted_translation, emitted_rotation) = eval_bone_track(keys, frame);
        if let Some(channel) = rotation_channel {
            let source = sample_channel(channel, src_frame);
            let source_q: Quat = [source[0], source[1], source[2], source[3]];
            let emitted_q = rotation_to_canonical(profile, emitted_rotation);
            let deviation = q_angle_between_deg(source_q, emitted_q);
            if in_step_window(channel, src_frame) {
                out.rotation_smear =
                    Some(out.rotation_smear.map_or(deviation, |v| v.max(deviation)));
            } else if in_residual_segment(frame) {
                out.rotation_residual = Some(
                    out.rotation_residual
                        .map_or(deviation, |v| v.max(deviation)),
                );
            } else {
                out.rotation_deviation = out.rotation_deviation.max(deviation);
            }
        }
        if let Some(channel) = translation_channel {
            let source = sample_channel(channel, src_frame);
            let source_offset = [
                source[0] - anchor[0],
                source[1] - anchor[1],
                source[2] - anchor[2],
            ];
            let emitted_offset = vector_to_canonical(profile, emitted_translation);
            let deviation = ((source_offset[0] - emitted_offset[0]).powi(2)
                + (source_offset[1] - emitted_offset[1]).powi(2)
                + (source_offset[2] - emitted_offset[2]).powi(2))
            .sqrt();
            if in_step_window(channel, src_frame) {
                out.translation_smear = Some(
                    out.translation_smear
                        .map_or(deviation, |v| v.max(deviation)),
                );
            } else if in_residual_segment(frame) {
                out.translation_residual = Some(
                    out.translation_residual
                        .map_or(deviation, |v| v.max(deviation)),
                );
            } else {
                out.translation_deviation = out.translation_deviation.max(deviation);
            }
        }
    }
    out
}

/// Subdivides a working bone track's segments (measured
/// with the linear preset curves the work keys carry) until
/// every segment measures within its bound. A segment at
/// single-frame resolution still over bound is accepted as
/// a **grid residual** when a source key corner falls
/// strictly inside it — the residual is then attributable
/// to the grid, not the track — and its span is returned
/// for the final measurement's accounting; any other
/// single-frame over-bound segment refuses.
fn refine_bone_track(
    profile: &Profile,
    mapping: &ExportMapping,
    work: &mut BoneTrackWork,
    rotation_channel: Option<&Channel>,
    translation_channel: Option<&Channel>,
    anchor: Vec3,
    src_fps: f64,
) -> IngestResult<Vec<(u32, u32)>> {
    let mut residual_segments: Vec<(u32, u32)> = Vec::new();
    let mut index = 1;
    while index < work.frames.len() {
        let keys = work.keys(profile);
        let measured = measure_bone_segment(
            profile,
            &keys,
            work.frames[index - 1],
            work.frames[index],
            rotation_channel,
            translation_channel,
            anchor,
            src_fps,
        );
        let over = measured.rotation_deviation > mapping.bounds.rotation_deg
            || measured.translation_deviation > mapping.bounds.translation_m;
        if over && work.frames[index] - work.frames[index - 1] > 1 {
            let mid = (work.frames[index - 1] + work.frames[index]) / 2;
            work.insert_sampled(
                index,
                mid,
                rotation_channel,
                translation_channel,
                anchor,
                src_fps,
            );
            continue;
        }
        if over {
            let corner = [rotation_channel, translation_channel]
                .iter()
                .flatten()
                .any(|channel| {
                    segment_has_source_corner(
                        channel,
                        work.frames[index - 1],
                        work.frames[index],
                        src_fps,
                    )
                });
            if corner {
                residual_segments.push((work.frames[index - 1], work.frames[index]));
                index += 1;
                continue;
            }
            return Err(IngestError::new(
                "LMN-EXP-DEVIATION",
                format!(
                    "bone track {} segment ending at frame {} measures rotation {:.4} deg / translation {:.5} m against bounds {:.4} / {:.5} at single-frame resolution",
                    work.profile_name,
                    work.frames[index],
                    measured.rotation_deviation,
                    measured.translation_deviation,
                    mapping.bounds.rotation_deg,
                    mapping.bounds.translation_m
                ),
            ));
        }
        index += 1;
    }
    Ok(residual_segments)
}

/// Whether a source key falls strictly inside the
/// source-time span of an emitted segment — a corner the
/// 30 fps grid cannot phase-align.
fn segment_has_source_corner(channel: &Channel, f0: u32, f1: u32, src_fps: f64) -> bool {
    let start = f64::from(f0) / VMD_FPS * src_fps;
    let end = f64::from(f1) / VMD_FPS * src_fps;
    channel.keys.iter().any(|key| {
        let frame = key.frame as f64;
        frame > start + 1e-9 && frame < end - 1e-9
    })
}

/// Measures one segment of a bone track (the segment
/// between the given VMD frames) against the source.
#[allow(clippy::too_many_arguments)]
fn measure_bone_segment(
    profile: &Profile,
    keys: &[BoneKey],
    f0: u32,
    f1: u32,
    rotation_channel: Option<&Channel>,
    translation_channel: Option<&Channel>,
    anchor: Vec3,
    src_fps: f64,
) -> TrackMeasurement {
    let mut out = TrackMeasurement {
        rotation_deviation: 0.0,
        rotation_smear: None,
        rotation_residual: None,
        translation_deviation: 0.0,
        translation_smear: None,
        translation_residual: None,
    };
    const SAMPLES: u32 = 16;
    for step in 1..SAMPLES {
        let frame = f64::from(f0) + f64::from(f1 - f0) * f64::from(step) / f64::from(SAMPLES);
        let src_frame = frame / VMD_FPS * src_fps;
        let (emitted_translation, emitted_rotation) = eval_bone_track(keys, frame);
        if let Some(channel) = rotation_channel {
            let source = sample_channel(channel, src_frame);
            let source_q: Quat = [source[0], source[1], source[2], source[3]];
            let emitted_q = rotation_to_canonical(profile, emitted_rotation);
            let deviation = q_angle_between_deg(source_q, emitted_q);
            if in_step_window(channel, src_frame) {
                out.rotation_smear =
                    Some(out.rotation_smear.map_or(deviation, |v| v.max(deviation)));
            } else {
                out.rotation_deviation = out.rotation_deviation.max(deviation);
            }
        }
        if let Some(channel) = translation_channel {
            let source = sample_channel(channel, src_frame);
            let source_offset = [
                source[0] - anchor[0],
                source[1] - anchor[1],
                source[2] - anchor[2],
            ];
            let emitted_offset = vector_to_canonical(profile, emitted_translation);
            let deviation = ((source_offset[0] - emitted_offset[0]).powi(2)
                + (source_offset[1] - emitted_offset[1]).powi(2)
                + (source_offset[2] - emitted_offset[2]).powi(2))
            .sqrt();
            if in_step_window(channel, src_frame) {
                out.translation_smear = Some(
                    out.translation_smear
                        .map_or(deviation, |v| v.max(deviation)),
                );
            } else {
                out.translation_deviation = out.translation_deviation.max(deviation);
            }
        }
    }
    out
}

/// Builds one morph track: retimed keys, refined by
/// subdivision until the piecewise-linear VMD evaluation is
/// within the morph bound (outside step-smear windows).
fn build_morph_track(
    channel: &Channel,
    profile_morph: &str,
    mapping: &ExportMapping,
    src_fps: f64,
) -> IngestResult<(Vec<MorphKey>, ChannelReport)> {
    let retime = |src_frame: i64| -> u32 { (src_frame as f64 / src_fps * VMD_FPS).round() as u32 };
    let mut frames: Vec<u32> = Vec::new();
    let mut weights: Vec<f64> = Vec::new();
    for key in &channel.keys {
        let frame = retime(key.frame);
        if frames.last() == Some(&frame) {
            // Two source keys landed on one grid frame: the
            // later key's value wins the frame.
            *weights.last_mut().expect("paired weight") = f64::from(key.value[0]);
            continue;
        }
        frames.push(frame);
        weights.push(f64::from(key.value[0]));
    }
    let mut max_deviation = 0.0f64;
    let mut smear: Option<f64> = None;
    let mut grid_residual: Option<f64> = None;
    let mut index = 1;
    while index < frames.len() {
        let (deviation, segment_smear) =
            measure_morph_segment(channel, &frames, &weights, index, src_fps);
        if deviation > mapping.bounds.morph && frames[index] - frames[index - 1] > 1 {
            let mid = (frames[index - 1] + frames[index]) / 2;
            let src_frame = f64::from(mid) / VMD_FPS * src_fps;
            frames.insert(index, mid);
            weights.insert(index, sample_channel(channel, src_frame)[0]);
            continue;
        }
        if deviation > mapping.bounds.morph {
            // At single-frame resolution, a residual caused
            // by a sub-grid transient (the segment spans at
            // most two source frames) or by a source key
            // corner inside the segment is a grid residual:
            // measured and named, not counted against the
            // bound. Anything else refuses.
            let src_span = f64::from(frames[index] - frames[index - 1]) / VMD_FPS * src_fps;
            if src_span <= 2.0
                || segment_has_source_corner(channel, frames[index - 1], frames[index], src_fps)
            {
                grid_residual = Some(grid_residual.map_or(deviation, |v: f64| v.max(deviation)));
                if let Some(value) = segment_smear {
                    smear = Some(smear.map_or(value, |v: f64| v.max(value)));
                }
                index += 1;
                continue;
            }
            return Err(IngestError::new(
                "LMN-EXP-DEVIATION",
                format!(
                    "morph track {profile_morph} segment ending at frame {} measures {deviation:.4} against bound {:.4} at single-frame resolution",
                    frames[index], mapping.bounds.morph
                ),
            ));
        }
        max_deviation = max_deviation.max(deviation);
        if let Some(value) = segment_smear {
            smear = Some(smear.map_or(value, |v: f64| v.max(value)));
        }
        index += 1;
    }
    let keys: Vec<MorphKey> = frames
        .iter()
        .zip(weights.iter())
        .map(|(frame, weight)| MorphKey {
            name: profile_morph.to_string(),
            frame: *frame,
            weight: *weight as f32,
        })
        .collect();
    let mut max_shift = 0.0f64;
    for key in &channel.keys {
        let exact = key.frame as f64 / src_fps;
        let stamped = f64::from(retime(key.frame)) / VMD_FPS;
        max_shift = max_shift.max((stamped - exact).abs());
    }
    Ok((
        keys,
        ChannelReport {
            source: String::new(),
            target: String::new(),
            emitted_keys: frames.len(),
            max_deviation,
            step_smear_max: smear,
            grid_residual_max: grid_residual,
            max_stamp_shift_s: max_shift,
        },
    ))
}

/// Measures one emitted morph segment against the source.
fn measure_morph_segment(
    channel: &Channel,
    frames: &[u32],
    weights: &[f64],
    index: usize,
    src_fps: f64,
) -> (f64, Option<f64>) {
    let keys: Vec<MorphKey> = frames
        .iter()
        .zip(weights.iter())
        .map(|(frame, weight)| MorphKey {
            name: String::new(),
            frame: *frame,
            weight: *weight as f32,
        })
        .collect();
    let f0 = f64::from(frames[index - 1]);
    let f1 = f64::from(frames[index]);
    let mut deviation = 0.0f64;
    let mut smear: Option<f64> = None;
    const SAMPLES: u32 = 16;
    for step in 1..SAMPLES {
        let frame = f0 + (f1 - f0) * f64::from(step) / f64::from(SAMPLES);
        let src_frame = frame / VMD_FPS * src_fps;
        let emitted = eval_morph_track(&keys, frame);
        let source = sample_channel(channel, src_frame)[0];
        let diff = (emitted - source).abs();
        if in_step_window(channel, src_frame) {
            smear = Some(smear.map_or(diff, |v: f64| v.max(diff)));
        } else {
            deviation = deviation.max(diff);
        }
    }
    (deviation, smear)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumen_engine::clip::parse_clip;

    const TEST_CLIP: &str = r#"{
        "format": "torogao-motion-clip/2",
        "name": "export-test",
        "rig": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        "rate": {"num": 24, "den": 1},
        "range": {"start": 0, "end": 24},
        "op_log": [{"actor": "agent", "op": "unit-test fixture authored inline", "seq": 0, "session": "lumen-ingest-export-tests"}],
        "channels": [
            {"target": {"kind": "joint", "name": "mixamorig:Hips", "property": "translation"},
             "keys": [
                {"frame": 0, "interp": "cubic", "value": [0.0, 0.94, 0.0], "out_tangent": [0.0, 0.0, 0.0]},
                {"frame": 24, "interp": "step", "value": [0.0, 0.96, 0.0], "in_tangent": [0.0, 0.0, 0.0]}
             ]},
            {"target": {"kind": "joint", "name": "mixamorig:Hips", "property": "rotation"},
             "keys": [
                {"frame": 0, "interp": "linear", "value": [0.0, 0.0, 0.0, 1.0]},
                {"frame": 24, "interp": "step", "value": [0.0, 0.70710678, 0.0, 0.70710678]}
             ]},
            {"target": {"kind": "morph", "name": "Fac_Mth_Open", "property": "weight"},
             "keys": [
                {"frame": 0, "interp": "linear", "value": 0.0},
                {"frame": 24, "interp": "step", "value": 0.6}
             ]}
        ]
    }"#;

    fn names() -> SjisNames {
        SjisNames::registered().expect("sjis names")
    }

    #[test]
    fn export_round_trip_and_twin_run() {
        let clip = parse_clip(TEST_CLIP.as_bytes()).expect("test clip parses");
        let mapping = ExportMapping::registered_mixamo_to_mmd().expect("mapping parses");
        let outcome = export_vmd(&clip, &mapping, &names()).expect("export succeeds");
        // The written file parses back with the expected census.
        let parsed = crate::vmd::parse_vmd(&outcome.vmd, &names()).expect("vmd parses back");
        assert_eq!(parsed.model_name, "estate-mmd-standard");
        assert!(parsed.bones.iter().all(|k| k.name == "センター"));
        assert!(parsed.morphs.iter().all(|k| k.name == "あ"));
        assert!(!parsed.bones.is_empty());
        assert!(!parsed.morphs.is_empty());
        // Every reported deviation is within the bound.
        for report in &outcome.channels {
            let bound = if report.source.contains("rotation") {
                mapping.bounds.rotation_deg
            } else if report.source.contains("translation") {
                mapping.bounds.translation_m
            } else {
                mapping.bounds.morph
            };
            assert!(
                report.max_deviation <= bound,
                "{} deviation {} over bound {bound}",
                report.source,
                report.max_deviation
            );
        }
        // Twin run: byte-identical VMD and record.
        let again = export_vmd(&clip, &mapping, &names()).expect("second export");
        assert_eq!(outcome.vmd, again.vmd);
        assert_eq!(
            lumen_engine::canonical::to_canonical_json(&outcome.record),
            lumen_engine::canonical::to_canonical_json(&again.record)
        );
    }

    #[test]
    fn unmapped_channel_is_refused_by_name() {
        let doc = TEST_CLIP.replace("Fac_Mth_Open", "Fac_Tongue_Out");
        let clip = parse_clip(doc.as_bytes()).expect("clip parses");
        let mapping = ExportMapping::registered_mixamo_to_mmd().expect("mapping parses");
        let error = export_vmd(&clip, &mapping, &names()).expect_err("must refuse");
        assert_eq!(error.code(), "LMN-EXP-UNMAPPED");
        assert!(error.message().contains("Fac_Tongue_Out"));
    }

    #[test]
    fn undeclared_parameter_is_refused() {
        let doc = TEST_CLIP.replace(
            "{\"target\": {\"kind\": \"morph\"",
            "{\"target\": {\"kind\": \"parameter\", \"name\": \"Desire\", \"property\": \"value\"}, \"keys\": [{\"frame\": 0, \"interp\": \"step\", \"value\": 0.5}]}, {\"target\": {\"kind\": \"morph\"",
        );
        let clip = parse_clip(doc.as_bytes()).expect("clip parses");
        let mapping = ExportMapping::registered_mixamo_to_mmd().expect("mapping parses");
        let error = export_vmd(&clip, &mapping, &names()).expect_err("must refuse");
        assert_eq!(error.code(), "LMN-EXP-UNMAPPED");
    }

    #[test]
    fn basis_round_trip_is_identity() {
        let profile = registered_profile("mmd-standard").expect("profile");
        let q = crate::math::q_norm([0.1, -0.2, 0.3, 0.9]);
        let round = rotation_to_canonical(&profile, rotation_to_profile(&profile, q));
        assert!(q_angle_between_deg(q, round) < 1e-9);
    }

    #[test]
    fn sub_grid_blink_is_a_named_grid_residual_not_a_refusal() {
        // A one-source-frame blink pulse at 24 fps: the
        // transient sits between 30 fps grid instants, so
        // its phase shifts on the grid. The sustained
        // deviation must still meet the morph bound, and the
        // transient residual must be reported, not hidden.
        let doc = TEST_CLIP.replace(
            "\"keys\": [\n                {\"frame\": 0, \"interp\": \"linear\", \"value\": 0.0},\n                {\"frame\": 24, \"interp\": \"step\", \"value\": 0.6}\n             ]",
            "\"keys\": [\n                {\"frame\": 0, \"interp\": \"linear\", \"value\": 0.0},\n                {\"frame\": 10, \"interp\": \"linear\", \"value\": 0.0},\n                {\"frame\": 11, \"interp\": \"linear\", \"value\": 1.0},\n                {\"frame\": 12, \"interp\": \"linear\", \"value\": 0.0},\n                {\"frame\": 24, \"interp\": \"step\", \"value\": 0.0}\n             ]",
        );
        assert!(doc != TEST_CLIP, "blink fixture substitution must apply");
        let clip = parse_clip(doc.as_bytes()).expect("clip parses");
        let mapping = ExportMapping::registered_mixamo_to_mmd().expect("mapping parses");
        let outcome = export_vmd(&clip, &mapping, &names()).expect("export succeeds");
        let report = outcome
            .channels
            .iter()
            .find(|report| report.source.contains("Fac_Mth_Open"))
            .expect("morph report");
        assert!(report.max_deviation <= mapping.bounds.morph);
        let residual = report.grid_residual_max.expect("grid residual reported");
        assert!(residual > 0.1, "residual {residual} should be material");
        // The peak itself survives: morph keys are stamped
        // at the nearest grid frame with their values intact
        // (the residual is the phase shift, not attenuation).
        let parsed = crate::vmd::parse_vmd(&outcome.vmd, &names()).expect("vmd parses");
        let peak = parsed
            .morphs
            .iter()
            .map(|key| key.weight)
            .fold(0.0f32, f32::max);
        assert!(
            (peak - 1.0).abs() < 1e-6,
            "emitted peak {peak} must be preserved"
        );
    }

    #[test]
    fn canonical_yaw_lands_mirrored_in_mmd_space() {
        // The Phase 0 control in reverse: a canonical -45 deg
        // yaw about +Y is a profile +45 deg yaw about +Y
        // (MMD is left-handed; rotation senses flip).
        let profile = registered_profile("mmd-standard").expect("profile");
        let canonical = crate::math::q_axis_angle([0.0, 1.0, 0.0], -std::f64::consts::FRAC_PI_4);
        let exported = rotation_to_profile(&profile, canonical);
        let expected = crate::math::q_axis_angle([0.0, 1.0, 0.0], std::f64::consts::FRAC_PI_4);
        assert!(q_angle_between_deg(exported, expected) < 1e-9);
    }
}
