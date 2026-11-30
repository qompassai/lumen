//! The retarget pipeline: profile-space source motion ->
//! frozen `torogao-motion-clip/2` document + ingest record.
//!
//! Mechanism (INGEST-PLAN.md §3.4–3.5):
//!
//! 1. **Refusal gates first.** Profile/mapping/motion
//!    agreement is checked before any math: a mapping
//!    authored for another profile, a motion joint the
//!    profile does not know, or a joint with no mapping
//!    entry and no drop entry all refuse by name.
//! 2. **World-space rest-delta transfer.** Source world
//!    transforms come from forward kinematics over the
//!    profile hierarchy (drop-listed joints are frozen at
//!    rest: their motion does not reach the target, and the
//!    freeze is recorded). Each joint's world rotational
//!    delta from its own rest is re-expressed in the
//!    canonical frame through the profile's basis (the
//!    det-weighted conjugation in `math::q_change_basis`,
//!    which carries left-handed sources correctly) and
//!    applied to the target joint's rest world rotation.
//!    Target locals fall out of the target hierarchy.
//! 3. **Root translation** transfers as a world displacement
//!    from rest, through the basis, scaled by the leg-length
//!    ratio the mapping document declares. Non-root
//!    translation keys are not carried (the clip model's
//!    retarget contract is rotations + root translation);
//!    their deviation from rest is measured and recorded as
//!    a loss, never silently dropped.
//! 4. **Resampling is a pure function** of (source motion,
//!    mapping, bounds, rate): dense keys on the integer
//!    frame grid, with the max deviation between the
//!    pre-resample curve and the frozen curve measured per
//!    channel at the source key times and the frame
//!    midpoints. A channel over its bound refuses the whole
//!    ingest (`LMN-ING-DEVIATION`).
//!
//! Twin runs of the same inputs produce byte-identical clip
//! bytes and identical records: the record carries content
//! hashes only, no timestamps.

use serde_json::{Value, json};

use lumen_engine::clip;
use lumen_engine::rig::Rig;

use crate::mapping::Mapping;
use crate::math::{
    Quat, Vec3, q_angle_between_deg, q_change_basis, q_conj, q_mul, q_norm, q_rotate, q_slerp,
    v_add, v_len, v_lerp, v_scale, v_sub,
};
use crate::motion::SourceMotion;
use crate::profile::Profile;
use crate::{ADAPTER_ID, IngestError, IngestResult};

/// Per-channel resample deviation bounds. A channel whose
/// measured deviation exceeds its bound refuses the ingest.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DeviationBounds {
    /// Max translation deviation, metres.
    pub translation_m: f64,
    /// Max rotation deviation, degrees.
    pub rotation_deg: f64,
    /// Max morph weight deviation, absolute.
    pub morph: f64,
}

impl Default for DeviationBounds {
    fn default() -> Self {
        DeviationBounds {
            translation_m: 0.002,
            rotation_deg: 0.25,
            morph: 0.01,
        }
    }
}

/// One ingest request.
#[derive(Debug, Clone, PartialEq)]
pub struct IngestRequest {
    /// The frozen clip's name.
    pub clip_name: String,
    /// Clip frame-rate numerator.
    pub rate_num: u64,
    /// Clip frame-rate denominator.
    pub rate_den: u64,
    /// Deviation bounds.
    pub bounds: DeviationBounds,
}

/// One channel's measured resample deviation.
#[derive(Debug, Clone, PartialEq)]
pub struct ChannelDeviation {
    /// Channel identity: `joint:<node>:rotation`,
    /// `joint:<node>:translation`, or `morph:<id>:weight`.
    pub channel: String,
    /// What was measured: `rotation_deg`, `translation_m`,
    /// or `morph`.
    pub kind: &'static str,
    /// The measured maximum deviation.
    pub max: f64,
    /// The bound it was measured against.
    pub bound: f64,
}

/// The ingest record (Decision-7 shape, adopted here as the
/// core's own output contract): pins (source hash, mapping
/// hash, adapter identity), the named loss census, and the
/// per-channel deviation table.
#[derive(Debug, Clone, PartialEq)]
pub struct IngestRecord {
    /// Source profile name.
    pub profile: String,
    /// Source profile hash.
    pub profile_hash: String,
    /// Source motion hash.
    pub motion_hash: String,
    /// Mapping name.
    pub mapping_name: String,
    /// Mapping document hash.
    pub mapping_hash: String,
    /// Target rig name.
    pub target_rig: String,
    /// Target rig document hash.
    pub target_rig_hash: String,
    /// The frozen clip's freeze hash.
    pub clip_freeze_sha256: String,
    /// The root-translation scale that was applied
    /// (target leg / source leg).
    pub root_scale: f64,
    /// Last frame of the frozen clip.
    pub frames: i64,
    /// Joints dropped by the mapping, with the key count the
    /// motion carried for them (their motion was frozen at
    /// rest, not transferred).
    pub dropped_joints: Vec<(String, String, usize)>,
    /// Morphs dropped by the mapping.
    pub dropped_morphs: Vec<(String, String)>,
    /// Per-channel measured deviations.
    pub deviations: Vec<ChannelDeviation>,
    /// Named losses (classes, with measurements).
    pub losses: Vec<String>,
}

impl IngestRecord {
    /// The record as a JSON document (format
    /// `lumen-ingest-record/1`).
    pub fn to_value(&self) -> Value {
        json!({
            "format": "lumen-ingest-record/1",
            "adapter": ADAPTER_ID,
            "source": {
                "profile": self.profile,
                "profile_hash": self.profile_hash,
                "motion_hash": self.motion_hash,
            },
            "mapping": {"name": self.mapping_name, "hash": self.mapping_hash},
            "target": {"rig": self.target_rig, "rig_hash": self.target_rig_hash},
            "clip_freeze_sha256": self.clip_freeze_sha256,
            "root_scale": self.root_scale,
            "frames": self.frames,
            "dropped_joints": self.dropped_joints.iter().map(|(n, r, k)| {
                json!({"name": n, "reason": r, "motion_keys_ignored": k})
            }).collect::<Vec<_>>(),
            "dropped_morphs": self.dropped_morphs.iter().map(|(n, r)| {
                json!({"name": n, "reason": r})
            }).collect::<Vec<_>>(),
            "deviations": self.deviations.iter().map(|d| {
                json!({"channel": d.channel, "kind": d.kind, "max": d.max, "bound": d.bound})
            }).collect::<Vec<_>>(),
            "losses": self.losses,
        })
    }
}

/// A completed ingest: the frozen clip document, its
/// canonical bytes, and the record.
#[derive(Debug, Clone, PartialEq)]
pub struct IngestOutput {
    /// The frozen clip document.
    pub clip_document: Value,
    /// The clip's canonical bytes (what a loader reads).
    pub clip_bytes: Vec<u8>,
    /// The ingest record.
    pub record: IngestRecord,
}

/// Runs one ingest. See the module docs for the mechanism
/// and the refusal order.
pub fn ingest(
    profile: &Profile,
    mapping: &Mapping,
    rig: &Rig,
    rig_document: &Value,
    motion: &SourceMotion,
    request: &IngestRequest,
) -> IngestResult<IngestOutput> {
    // ---- refusal gates -------------------------------------
    if motion.profile != profile.name {
        return Err(IngestError::new(
            "LMN-ING-PROFILE-MISMATCH",
            format!(
                "motion is expressed against profile {:?}, not {:?}",
                motion.profile, profile.name
            ),
        ));
    }
    mapping.validate(profile, rig)?;
    if request.rate_num == 0 || request.rate_den == 0 {
        return Err(IngestError::new(
            "LMN-ING-RATE",
            "clip rate numerator and denominator must be positive",
        ));
    }
    if !(motion.frame_time.is_finite() && motion.frame_time > 0.0) {
        return Err(IngestError::new(
            "LMN-ING-MOTION",
            format!(
                "frame_time {} is not a positive finite number",
                motion.frame_time
            ),
        ));
    }
    for node in &rig.nodes {
        if node.scale != [1.0, 1.0, 1.0] {
            return Err(IngestError::new(
                "LMN-ING-RIG-SCALE",
                format!(
                    "rig node {:?} carries rest scale {:?}; Phase 0 retargeting \
                     composes rotations only and refuses non-unit rest scale \
                     rather than approximate through it",
                    node.id, node.scale
                ),
            ));
        }
    }
    // Motion census: every channel joint must be known to
    // the profile; key frames must strictly increase.
    for channel in &motion.joints {
        if profile.joint_index(&channel.joint).is_none() {
            return Err(IngestError::new(
                "LMN-ING-UNKNOWN-JOINT",
                format!(
                    "motion carries a channel for {:?}, which is not a joint of profile {}",
                    channel.joint, profile.name
                ),
            ));
        }
        for pair in channel.keys.windows(2) {
            if pair[1].frame <= pair[0].frame {
                return Err(IngestError::new(
                    "LMN-ING-MOTION",
                    format!(
                        "joint {:?} keys are not strictly increasing ({} then {})",
                        channel.joint, pair[0].frame, pair[1].frame
                    ),
                ));
            }
        }
        if let Some(first) = channel.keys.first()
            && first.frame < 0
        {
            return Err(IngestError::new(
                "LMN-ING-MOTION",
                format!(
                    "joint {:?} keys start at negative frame {}",
                    channel.joint, first.frame
                ),
            ));
        }
    }
    for channel in &motion.morphs {
        if !profile.morphs.iter().any(|m| m == &channel.morph)
            && mapping.morph_target_for(&channel.morph).is_none()
            && mapping.morph_drop_for(&channel.morph).is_none()
        {
            return Err(IngestError::new(
                "LMN-ING-UNKNOWN-JOINT",
                format!(
                    "motion carries a morph channel for {:?}, which profile {} \
                     does not declare and the mapping does not mention",
                    channel.morph, profile.name
                ),
            ));
        }
        for pair in channel.keys.windows(2) {
            if pair[1].0 <= pair[0].0 {
                return Err(IngestError::new(
                    "LMN-ING-MOTION",
                    format!("morph {:?} keys are not strictly increasing", channel.morph),
                ));
            }
        }
    }

    // ---- rest geometry -------------------------------------
    let parents = profile.parents();
    let src_rest = fk(&profile_rest_locals(profile), &parents);
    let rig_rest = rig_rest_world(rig);
    let src_leg = leg_length(
        &src_rest.0,
        profile,
        &mapping.leg_length.source_hip,
        &mapping.leg_length.source_ankle,
    )?;
    let tgt_leg = {
        let hip = rig
            .node_index(&mapping.leg_length.target_hip)
            .expect("validated");
        let ankle = rig
            .node_index(&mapping.leg_length.target_ankle)
            .expect("validated");
        v_len(v_sub(rig_rest.0[hip], rig_rest.0[ankle]))
    };
    if src_leg <= 0.0 || tgt_leg <= 0.0 {
        return Err(IngestError::new(
            "LMN-ING-LEG",
            "leg-length joints coincide at rest; the root scale is undefined",
        ));
    }
    let root_scale = tgt_leg / src_leg;

    // The effective root: the mapped joint that lands on
    // the rig's root node. It need not be the profile's
    // structural root — MMD's 全ての親/グルーブ masters are
    // drop-listed and センター is the effective root. Every
    // ancestor of the effective root must be drop-listed
    // (frozen at rest in source FK); a mapped ancestor
    // would tear the chain, and mapping validation refuses
    // that shape before this point.
    let root_target = rig
        .nodes
        .iter()
        .position(|n| n.parent.is_none())
        .expect("a rig has a root node");
    let root_joint = mapping
        .joints
        .iter()
        .find(|(_, target)| rig.node_index(target) == Some(root_target))
        .and_then(|(source, _)| profile.joint_index(source))
        .ok_or_else(|| {
            IngestError::new(
                "LMN-ING-ROOT",
                format!(
                    "no profile joint maps onto the rig root {:?}; root \
                     translation has nowhere to land",
                    rig.nodes[root_target].id
                ),
            )
        })?;

    // ---- sample times --------------------------------------
    let mut times: Vec<f64> = Vec::new();
    for channel in &motion.joints {
        if mapping.target_for(&channel.joint).is_some() {
            for key in &channel.keys {
                times.push(key.frame as f64 * motion.frame_time);
            }
        }
    }
    if times.is_empty() {
        times.push(0.0);
    }
    times.sort_by(|a, b| a.partial_cmp(b).expect("finite times"));
    times.dedup_by(|a, b| (*a - *b).abs() < 1e-12);

    // ---- retarget at sample times --------------------------
    // Target local rotation curves per rig node, plus the
    // root translation curve.
    let mut rot_curves: Vec<(usize, Vec<(f64, Quat)>)> = Vec::new();
    let mut root_curve: Vec<(f64, Vec3)> = Vec::new();
    let mut losses: Vec<String> = Vec::new();
    let mut dropped_joints: Vec<(String, String, usize)> = Vec::new();
    for channel in &motion.joints {
        if let Some(drop) = mapping.drop_for(&channel.joint) {
            dropped_joints.push((
                channel.joint.clone(),
                drop.reason.clone(),
                channel.keys.len(),
            ));
        }
    }
    // Non-root translation loss census.
    for channel in &motion.joints {
        let idx = profile.joint_index(&channel.joint).expect("checked");
        if idx != root_joint && mapping.target_for(&channel.joint).is_some() {
            let rest = profile.joints[idx].rest_offset;
            let mut max_dev = 0.0f64;
            for key in &channel.keys {
                if let Some(t) = key.translation {
                    max_dev = max_dev.max(v_len(v_sub(t, rest)) * profile.unit_meters);
                }
            }
            if max_dev > 1e-6 {
                losses.push(format!(
                    "non-root translation on {} deviates from rest by up to {max_dev:.6} m; \
                     Phase 0 retargeting carries rotations + root translation only, \
                     so this translation was not carried",
                    channel.joint
                ));
            }
        }
    }

    let mapped_targets: Vec<(usize, usize)> = mapping
        .joints
        .iter()
        .filter_map(|(source, target)| {
            Some((profile.joint_index(source)?, rig.node_index(target)?))
        })
        .collect();

    for &time in &times {
        let locals = sample_source_locals(profile, motion, mapping, time);
        let src_world = fk(&locals, &parents);
        // World rotational deltas, canonicalised.
        let mut target_world_q: Vec<Quat> = rig_rest.1.clone();
        for &(src_idx, tgt_idx) in &mapped_targets {
            let delta = q_mul(src_world.1[src_idx], q_conj(src_rest.1[src_idx]));
            let delta_c = q_change_basis(delta, profile.basis, profile.basis_det);
            target_world_q[tgt_idx] = q_mul(delta_c, rig_rest.1[tgt_idx]);
        }
        // Ride unmapped nodes through their parents so mapped
        // descendants get true locals.
        for (i, node) in rig.nodes.iter().enumerate() {
            if let Some(p) = node.parent {
                let is_mapped = mapped_targets.iter().any(|&(_, t)| t == i);
                if !is_mapped {
                    target_world_q[i] = q_mul(target_world_q[p], widen_q(node.rotation));
                }
            }
        }
        for &(_, tgt_idx) in &mapped_targets {
            let local = match rig.nodes[tgt_idx].parent {
                None => target_world_q[tgt_idx],
                Some(p) => q_mul(q_conj(target_world_q[p]), target_world_q[tgt_idx]),
            };
            match rot_curves.iter_mut().find(|(n, _)| *n == tgt_idx) {
                Some((_, curve)) => curve.push((time, q_norm(local))),
                None => rot_curves.push((tgt_idx, vec![(time, q_norm(local))])),
            }
        }
        // Root translation.
        let src_disp = v_sub(src_world.0[root_joint], src_rest.0[root_joint]);
        let canon_disp = crate::math::m_apply(profile.basis, src_disp);
        let root_pos = v_add(rig_rest.0[root_target], v_scale(canon_disp, root_scale));
        root_curve.push((time, root_pos));
    }

    // ---- resample onto the integer grid --------------------
    let fps = request.rate_num as f64 / request.rate_den as f64;
    let last_time = times.last().copied().unwrap_or(0.0);
    let end_frame = {
        let exact = last_time * fps;
        let rounded = exact.round();
        if (exact - rounded).abs() < 1e-9 {
            rounded as i64
        } else {
            exact.ceil() as i64
        }
    };
    let mut deviations: Vec<ChannelDeviation> = Vec::new();
    let mut channels_json: Vec<Value> = Vec::new();

    let root_has_motion = motion
        .joints
        .iter()
        .any(|c| c.joint == profile.joints[root_joint].name && !c.keys.is_empty());
    if root_has_motion {
        let (keys, dev) = resample_vec3(&root_curve, fps, end_frame);
        deviations.push(ChannelDeviation {
            channel: format!("joint:{}:translation", rig.nodes[root_target].id),
            kind: "translation_m",
            max: dev,
            bound: request.bounds.translation_m,
        });
        if dev > request.bounds.translation_m {
            return Err(deviation_error(&deviations[deviations.len() - 1]));
        }
        channels_json.push(channel_json(
            "joint",
            &rig.nodes[root_target].id,
            "translation",
            keys.into_values(),
        ));
    }
    for (node_idx, curve) in &rot_curves {
        // Only emit channels for joints the motion actually
        // keyed (a mapped joint absent from the motion rides
        // its rest pose without a channel).
        let source_name = &mapping
            .joints
            .iter()
            .find(|(_, t)| rig.node_index(t) == Some(*node_idx))
            .map(|(s, _)| s.clone())
            .expect("curve nodes come from the mapping");
        let keyed = motion
            .joints
            .iter()
            .any(|c| &c.joint == source_name && c.keys.iter().any(|k| k.rotation.is_some()));
        if !keyed {
            continue;
        }
        let (keys, dev) = resample_quat(curve, fps, end_frame);
        let entry = ChannelDeviation {
            channel: format!("joint:{}:rotation", rig.nodes[*node_idx].id),
            kind: "rotation_deg",
            max: dev,
            bound: request.bounds.rotation_deg,
        };
        if dev > request.bounds.rotation_deg {
            return Err(deviation_error(&entry));
        }
        deviations.push(entry);
        channels_json.push(channel_json(
            "joint",
            &rig.nodes[*node_idx].id,
            "rotation",
            keys.into_values(),
        ));
    }
    // Morphs.
    let mut dropped_morphs: Vec<(String, String)> = Vec::new();
    for channel in &motion.morphs {
        if let Some(drop) = mapping.morph_drop_for(&channel.morph) {
            dropped_morphs.push((channel.morph.clone(), drop.reason.clone()));
            continue;
        }
        let target = mapping
            .morph_target_for(&channel.morph)
            .expect("morph coverage validated")
            .to_string();
        let curve: Vec<(f64, f64)> = channel
            .keys
            .iter()
            .map(|(f, w)| (*f as f64 * motion.frame_time, *w))
            .collect();
        let (keys, dev) = resample_scalar(&curve, fps, end_frame);
        let entry = ChannelDeviation {
            channel: format!("morph:{target}:weight"),
            kind: "morph",
            max: dev,
            bound: request.bounds.morph,
        };
        if dev > request.bounds.morph {
            return Err(deviation_error(&entry));
        }
        deviations.push(entry);
        channels_json.push(morph_channel_json(&target, keys));
    }

    if channels_json.is_empty() {
        return Err(IngestError::new(
            "LMN-ING-EMPTY",
            "the motion carries no mappable keyed content; refusing to freeze an empty clip",
        ));
    }

    // ---- emit + freeze -------------------------------------
    let rig_hash = lumen_engine::canonical::sha256_hex(
        lumen_engine::canonical::to_canonical_json(rig_document).as_bytes(),
    );
    let doc = json!({
        "format": "torogao-motion-clip/2",
        "name": request.clip_name,
        "rig": rig_hash,
        "rate": {"num": request.rate_num, "den": request.rate_den},
        "range": {"start": 0, "end": end_frame},
        "loop": null,
        "channels": channels_json,
        "op_log": [{
            "seq": 0,
            "actor": "converter",
            "session": ADAPTER_ID,
            "op": "ingest",
        }],
    });
    // Freeze, against a parser-precision defect in this
    // workspace's serde_json build (no `float_roundtrip`
    // feature anywhere in the workspace): its float parser
    // is not correctly rounded on 18-significant-digit
    // strings, landing 1 ulp off on a small, value-dependent
    // share of inputs (reproduced in the Phase 0 record).
    // Serializing a frozen Value and reparsing it can
    // therefore change values and break the freeze hash —
    // for ANY producer whose values are not parse-stable by
    // luck. The sound emission: serialize the working
    // document once, reparse those exact bytes (serde's
    // parse is a deterministic function of the string, so
    // every future reader derives the identical document),
    // compute the freeze hash over the reparsed document,
    // and insert the freeze block TEXTUALLY into the
    // original bytes, so the value strings a reader parses
    // are exactly the strings the hash was computed from.
    let working_bytes = lumen_engine::canonical::to_canonical_json(&doc);
    let reparsed: Value = serde_json::from_slice(working_bytes.as_bytes()).map_err(|e| {
        IngestError::new(
            "LMN-ING-CLIP",
            format!("emitted document does not reparse: {e}"),
        )
    })?;
    clip::validate_document(&reparsed)
        .map_err(|e| IngestError::new("LMN-ING-CLIP", format!("emitted document invalid: {e}")))?;
    let freeze_block = json!({
        "band": "ingest-phase0",
        "compiler": "lumen-ingest 1.0.0",
        "sha256": clip::freeze_hash(&reparsed),
    });
    let mut frozen = reparsed.clone();
    frozen
        .as_object_mut()
        .expect("the clip document is an object")
        .insert("freeze".to_string(), freeze_block.clone());
    // The frozen rules (hash reproduces, resolution
    // complete) checked against the exact Value a reader
    // will derive from the emitted bytes.
    clip::validate_document(&frozen)
        .map_err(|e| IngestError::new("LMN-ING-CLIP", format!("frozen document invalid: {e}")))?;
    let mut clip_bytes = working_bytes.into_bytes();
    let closing = clip_bytes.pop();
    debug_assert_eq!(closing, Some(b'}'));
    clip_bytes.extend_from_slice(
        format!(
            ",\"freeze\":{}}}",
            lumen_engine::canonical::to_canonical_json(&freeze_block)
        )
        .as_bytes(),
    );
    let parsed = clip::parse_clip(&clip_bytes).map_err(|e| {
        IngestError::new("LMN-ING-CLIP", format!("emitted clip does not parse: {e}"))
    })?;
    let record = IngestRecord {
        profile: profile.name.clone(),
        profile_hash: profile.hash.clone(),
        motion_hash: motion.hash(),
        mapping_name: mapping.name.clone(),
        mapping_hash: mapping.hash.clone(),
        target_rig: rig.name.clone(),
        target_rig_hash: rig_hash,
        clip_freeze_sha256: parsed.computed_sha256.clone(),
        root_scale,
        frames: end_frame,
        dropped_joints,
        dropped_morphs,
        deviations,
        losses,
    };
    Ok(IngestOutput {
        clip_document: frozen,
        clip_bytes,
        record,
    })
}

fn deviation_error(entry: &ChannelDeviation) -> IngestError {
    IngestError::new(
        "LMN-ING-DEVIATION",
        format!(
            "channel {} resample deviation {:.6} exceeds its bound {:.6}; \
             refusing to ship a quiet approximation",
            entry.channel, entry.max, entry.bound
        ),
    )
}

fn widen_q(q: [f32; 4]) -> Quat {
    [
        f64::from(q[0]),
        f64::from(q[1]),
        f64::from(q[2]),
        f64::from(q[3]),
    ]
}

fn widen_v(v: [f32; 3]) -> Vec3 {
    [f64::from(v[0]), f64::from(v[1]), f64::from(v[2])]
}

/// Rest locals of the profile, in metres.
fn profile_rest_locals(profile: &Profile) -> Vec<(Vec3, Quat)> {
    profile
        .joints
        .iter()
        .map(|j| (v_scale(j.rest_offset, profile.unit_meters), j.rest_rotation))
        .collect()
}

/// Forward kinematics: locals -> world (position, rotation)
/// per joint. Parents precede children in the input order.
fn fk(locals: &[(Vec3, Quat)], parents: &[Option<usize>]) -> (Vec<Vec3>, Vec<Quat>) {
    let mut pos: Vec<Vec3> = Vec::with_capacity(locals.len());
    let mut rot: Vec<Quat> = Vec::with_capacity(locals.len());
    for (i, (t, q)) in locals.iter().enumerate() {
        match parents[i] {
            None => {
                pos.push(*t);
                rot.push(q_norm(*q));
            }
            Some(p) => {
                pos.push(v_add(pos[p], q_rotate(rot[p], *t)));
                rot.push(q_norm(q_mul(rot[p], *q)));
            }
        }
    }
    (pos, rot)
}

/// Rest world (position, rotation) per rig node.
fn rig_rest_world(rig: &Rig) -> (Vec<Vec3>, Vec<Quat>) {
    let locals: Vec<(Vec3, Quat)> = rig
        .nodes
        .iter()
        .map(|n| (widen_v(n.translation), widen_q(n.rotation)))
        .collect();
    let parents: Vec<Option<usize>> = rig.nodes.iter().map(|n| n.parent).collect();
    fk(&locals, &parents)
}

fn leg_length(world_pos: &[Vec3], profile: &Profile, hip: &str, ankle: &str) -> IngestResult<f64> {
    let h = profile.joint_index(hip).expect("validated");
    let a = profile.joint_index(ankle).expect("validated");
    Ok(v_len(v_sub(world_pos[h], world_pos[a])))
}

/// Samples every profile joint's local TRS at `time`
/// (seconds). Mapped joints interpolate their channels;
/// dropped joints and unkeyed joints ride rest — the drop
/// freeze that makes a drop honest.
fn sample_source_locals(
    profile: &Profile,
    motion: &SourceMotion,
    mapping: &Mapping,
    time: f64,
) -> Vec<(Vec3, Quat)> {
    let mut out = Vec::with_capacity(profile.joints.len());
    for joint in &profile.joints {
        let mut t = joint.rest_offset;
        let mut q = joint.rest_rotation;
        if mapping.target_for(&joint.name).is_some()
            && let Some(channel) = motion.joints.iter().find(|c| c.joint == joint.name)
        {
            t = sample_translation(channel, time, motion.frame_time, joint.rest_offset);
            q = sample_rotation(channel, time, motion.frame_time, joint.rest_rotation);
        }
        out.push((v_scale(t, profile.unit_meters), q));
    }
    out
}

/// Interpolates a joint channel's translation at `time`
/// (profile units). A key without a translation value rides
/// the rest offset at that key.
fn sample_translation(
    channel: &crate::motion::JointChannel,
    time: f64,
    frame_time: f64,
    rest: Vec3,
) -> Vec3 {
    let keys = &channel.keys;
    if keys.is_empty() {
        return rest;
    }
    let value = |k: &crate::motion::JointKey| k.translation.unwrap_or(rest);
    if time <= keys[0].frame as f64 * frame_time {
        return value(&keys[0]);
    }
    if time >= keys[keys.len() - 1].frame as f64 * frame_time {
        return value(&keys[keys.len() - 1]);
    }
    for pair in keys.windows(2) {
        let t0 = pair[0].frame as f64 * frame_time;
        let t1 = pair[1].frame as f64 * frame_time;
        if time >= t0 && time <= t1 {
            let f = if t1 > t0 {
                (time - t0) / (t1 - t0)
            } else {
                0.0
            };
            return v_lerp(value(&pair[0]), value(&pair[1]), f);
        }
    }
    value(&keys[keys.len() - 1])
}

/// Interpolates a joint channel's rotation at `time`. Euler
/// keys are converted through their declared order at the
/// key, then slerped.
fn sample_rotation(
    channel: &crate::motion::JointChannel,
    time: f64,
    frame_time: f64,
    rest: Quat,
) -> Quat {
    let keys = &channel.keys;
    if keys.is_empty() {
        return rest;
    }
    let value = |k: &crate::motion::JointKey| k.rotation.map_or(rest, |r| r.to_quat());
    if time <= keys[0].frame as f64 * frame_time {
        return value(&keys[0]);
    }
    if time >= keys[keys.len() - 1].frame as f64 * frame_time {
        return value(&keys[keys.len() - 1]);
    }
    for pair in keys.windows(2) {
        let t0 = pair[0].frame as f64 * frame_time;
        let t1 = pair[1].frame as f64 * frame_time;
        if time >= t0 && time <= t1 {
            let f = if t1 > t0 {
                (time - t0) / (t1 - t0)
            } else {
                0.0
            };
            return q_slerp(value(&pair[0]), value(&pair[1]), f);
        }
    }
    value(&keys[keys.len() - 1])
}

/// Quantizes to the clip format's own precision. The typed
/// model stores f32 components, so f32 is all the precision
/// a frozen clip can hold; carrying longer f64 tails would
/// claim precision the format discards at load. Emitted
/// keys carry exactly the precision the format holds, and
/// deviation is measured on the quantized keys — what
/// ships is what was measured. (Parse stability of the
/// emitted bytes is a separate concern, handled by the
/// freeze emission path in `ingest`.)
fn q32(x: f64) -> f64 {
    f64::from(x as f32)
}

/// Resamples a quaternion curve onto the frame grid. Returns
/// the key values (sign-continuous) and the max deviation in
/// degrees, probed at the source sample times and the frame
/// midpoints.
fn resample_quat(curve: &[(f64, Quat)], fps: f64, end_frame: i64) -> (Vec<(i64, Quat)>, f64) {
    let mut keys: Vec<(i64, Quat)> = Vec::new();
    for f in 0..=end_frame {
        let t = f as f64 / fps;
        let mut q = sample_quat_curve(curve, t);
        if let Some((_, prev)) = keys.last() {
            let dot = q[0] * prev[0] + q[1] * prev[1] + q[2] * prev[2] + q[3] * prev[3];
            if dot < 0.0 {
                q = [-q[0], -q[1], -q[2], -q[3]];
            }
        }
        keys.push((f, [q32(q[0]), q32(q[1]), q32(q[2]), q32(q[3])]));
    }
    let resampled: Vec<(f64, Quat)> = keys.iter().map(|(f, q)| (*f as f64 / fps, *q)).collect();
    let mut max_dev = 0.0f64;
    for probe in probe_times(curve, fps, end_frame) {
        let want = sample_quat_curve(curve, probe);
        let got = sample_quat_curve(&resampled, probe);
        max_dev = max_dev.max(q_angle_between_deg(want, got));
    }
    (keys, max_dev)
}

/// Resamples a vec3 curve onto the frame grid; deviation in
/// metres.
fn resample_vec3(curve: &[(f64, Vec3)], fps: f64, end_frame: i64) -> (Vec<(i64, Vec3)>, f64) {
    let mut keys: Vec<(i64, Vec3)> = Vec::new();
    for f in 0..=end_frame {
        let v = sample_vec3_curve(curve, f as f64 / fps);
        keys.push((f, [q32(v[0]), q32(v[1]), q32(v[2])]));
    }
    let resampled: Vec<(f64, Vec3)> = keys.iter().map(|(f, v)| (*f as f64 / fps, *v)).collect();
    let mut max_dev = 0.0f64;
    for probe in probe_times(curve, fps, end_frame) {
        let want = sample_vec3_curve(curve, probe);
        let got = sample_vec3_curve(&resampled, probe);
        max_dev = max_dev.max(v_len(v_sub(want, got)));
    }
    (keys, max_dev)
}

/// Resamples a scalar curve onto the frame grid; deviation
/// is absolute.
fn resample_scalar(curve: &[(f64, f64)], fps: f64, end_frame: i64) -> (Vec<(i64, f64)>, f64) {
    let sample = |c: &[(f64, f64)], t: f64| -> f64 {
        if c.is_empty() {
            return 0.0;
        }
        if t <= c[0].0 {
            return c[0].1;
        }
        if t >= c[c.len() - 1].0 {
            return c[c.len() - 1].1;
        }
        for pair in c.windows(2) {
            if t >= pair[0].0 && t <= pair[1].0 {
                let f = if pair[1].0 > pair[0].0 {
                    (t - pair[0].0) / (pair[1].0 - pair[0].0)
                } else {
                    0.0
                };
                return pair[0].1 + f * (pair[1].1 - pair[0].1);
            }
        }
        c[c.len() - 1].1
    };
    let mut keys: Vec<(i64, f64)> = Vec::new();
    for f in 0..=end_frame {
        keys.push((f, q32(sample(curve, f as f64 / fps))));
    }
    let resampled: Vec<(f64, f64)> = keys.iter().map(|(f, v)| (*f as f64 / fps, *v)).collect();
    let mut max_dev = 0.0f64;
    for probe in probe_times(curve, fps, end_frame) {
        max_dev = max_dev.max((sample(curve, probe) - sample(&resampled, probe)).abs());
    }
    (keys, max_dev)
}

/// Probe times for deviation measurement: the source sample
/// times plus the midpoints of the clip's frame intervals.
fn probe_times<T>(curve: &[(f64, T)], fps: f64, end_frame: i64) -> Vec<f64> {
    let mut probes: Vec<f64> = curve.iter().map(|(t, _)| *t).collect();
    for f in 0..end_frame {
        probes.push((f as f64 + 0.5) / fps);
    }
    probes
}

fn sample_quat_curve(curve: &[(f64, Quat)], t: f64) -> Quat {
    if curve.is_empty() {
        return crate::math::QUAT_IDENTITY;
    }
    if t <= curve[0].0 {
        return curve[0].1;
    }
    if t >= curve[curve.len() - 1].0 {
        return curve[curve.len() - 1].1;
    }
    for pair in curve.windows(2) {
        if t >= pair[0].0 && t <= pair[1].0 {
            let f = if pair[1].0 > pair[0].0 {
                (t - pair[0].0) / (pair[1].0 - pair[0].0)
            } else {
                0.0
            };
            return q_slerp(pair[0].1, pair[1].1, f);
        }
    }
    curve[curve.len() - 1].1
}

fn sample_vec3_curve(curve: &[(f64, Vec3)], t: f64) -> Vec3 {
    if curve.is_empty() {
        return [0.0; 3];
    }
    if t <= curve[0].0 {
        return curve[0].1;
    }
    if t >= curve[curve.len() - 1].0 {
        return curve[curve.len() - 1].1;
    }
    for pair in curve.windows(2) {
        if t >= pair[0].0 && t <= pair[1].0 {
            let f = if pair[1].0 > pair[0].0 {
                (t - pair[0].0) / (pair[1].0 - pair[0].0)
            } else {
                0.0
            };
            return v_lerp(pair[0].1, pair[1].1, f);
        }
    }
    curve[curve.len() - 1].1
}

fn channel_json(kind: &str, name: &str, property: &str, keys: Vec<(i64, Vec<f64>)>) -> Value {
    json!({
        "target": {"kind": kind, "name": name, "property": property},
        "keys": keys.iter().enumerate().map(|(i, (frame, value))| {
            let interp = if i + 1 == keys.len() { "step" } else { "linear" };
            json!({"frame": frame, "value": value, "interp": interp})
        }).collect::<Vec<_>>(),
    })
}

fn morph_channel_json(name: &str, keys: Vec<(i64, f64)>) -> Value {
    json!({
        "target": {"kind": "morph", "name": name, "property": "weight"},
        "keys": keys.iter().enumerate().map(|(i, (frame, value))| {
            let interp = if i + 1 == keys.len() { "step" } else { "linear" };
            json!({"frame": frame, "value": value, "interp": interp})
        }).collect::<Vec<_>>(),
    })
}

// The resamplers return typed keys; adapt them to the JSON
// shapes above.
trait ToValues {
    fn into_values(self) -> Vec<(i64, Vec<f64>)>;
}

impl ToValues for Vec<(i64, Quat)> {
    fn into_values(self) -> Vec<(i64, Vec<f64>)> {
        self.into_iter().map(|(f, q)| (f, q.to_vec())).collect()
    }
}

impl ToValues for Vec<(i64, Vec3)> {
    fn into_values(self) -> Vec<(i64, Vec<f64>)> {
        self.into_iter().map(|(f, v)| (f, v.to_vec())).collect()
    }
}
