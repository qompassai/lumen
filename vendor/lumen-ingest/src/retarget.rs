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
//!    profile hierarchy, sampling EVERY joint's channel:
//!    the source FK is a measurement of the source motion,
//!    so a drop-listed joint's rotation still composes into
//!    its descendants' world transforms (its motion folds
//!    into the mapped descendants that the canonical chain
//!    drives); the drop list governs which TARGET joints
//!    are driven, never the source's own kinematics, and
//!    the drops are recorded in the loss census. (Cured
//!    2026-11-30, W1 remainders lane: the earlier freeze of
//!    drop-listed joints at rest in the source FK deleted
//!    the articulated upperback/lowerneck motion from every
//!    ASF upper-body delta and segment direction — the
//!    dominant term in the dance arm-direction error then
//!    attributed to twist degradation.) Each joint's world rotational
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
//! 5. **Rotation modes.** The shipped mode is the
//!    world-delta transfer of step 2 (`RotationMode::
//!    WorldDelta`). The Phase C cure adds `RotationMode::
//!    Direction`: each mapped joint's world rotation is
//!    solved so the segment it steers points along the
//!    source segment's world direction (carried through
//!    the profile basis), with twist taken from the
//!    source's world delta about that segment — the
//!    measured cure for the delta mode's limb-direction
//!    error on differently-framed rigs (Phase C section
//!    C.2: legs ~33 deg, arms ~57 deg, reach 427-663 mm).
//!    Direction mode reads segment directions under the
//!    profile's declared `segment_convention` and refuses
//!    a profile that declares none. An optional **IK
//!    contact lock** (direction mode only) then pins each
//!    leg's ankle, via a two-bone solve, to the position
//!    direction transfer gave it when a contact interval
//!    opened — intervals detected under the measuring
//!    instrument's constants on both the world-delta ankle
//!    track (the stance of record) and the direction
//!    mode's own — so the proportion skate the direction
//!    mode introduces through a stance is removed without
//!    spending the reach it bought; the lock's chains,
//!    intervals, and clamp residuals are reported in the
//!    ingest record.
//!
//! Twin runs of the same inputs produce byte-identical clip
//! bytes and identical records: the record carries content
//! hashes only, no timestamps.

use serde_json::{Value, json};

use lumen_engine::clip;
use lumen_engine::rig::Rig;

use crate::mapping::Mapping;
use crate::math::{
    Quat, Vec3, m_apply, q_align, q_angle_between_deg, q_axis_angle, q_change_basis, q_conj, q_mul,
    q_norm, q_rotate, q_slerp, v_add, v_cross, v_dot, v_len, v_lerp, v_norm, v_perp_ref, v_scale,
    v_sub,
};
use crate::motion::SourceMotion;
use crate::profile::{Profile, SegmentConvention};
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

/// How joint rotations transfer from source to target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RotationMode {
    /// World-space rest-delta transfer (the shipped Phase 0
    /// mechanism): each joint's world rotational delta from
    /// its own rest is applied to the target joint's rest
    /// world rotation. Faithful to root path and contacts;
    /// limb directions are approximate where source and
    /// target bone local frames differ (Phase C section
    /// C.2 measured legs ~33 deg, arms ~57 deg from ASF
    /// sources onto Mixamo-framed rigs).
    WorldDelta,
    /// Direction transfer (Phase C cure): each mapped
    /// joint's world rotation is solved so the segment it
    /// steers points along the source segment's world
    /// direction, with twist taken from the source's world
    /// delta about that segment. Requires the profile to
    /// declare its segment convention; refuses by name
    /// where it does not.
    Direction,
}

impl RotationMode {
    /// The mode's name in records and driver flags.
    pub fn name(&self) -> &'static str {
        match self {
            RotationMode::WorldDelta => "world-delta",
            RotationMode::Direction => "direction",
        }
    }
}

/// What the IK contact lock did, reported in the record.
#[derive(Debug, Clone, PartialEq)]
pub struct LockReport {
    /// Target ankle node ids of the locked leg chains.
    pub chains: Vec<String>,
    /// Contact intervals detected on the source ankle
    /// tracks, summed over chains.
    pub intervals: usize,
    /// Sample frames in which at least one chain was
    /// locked (weight > 0, ramps included).
    pub frames_locked: usize,
    /// Worst two-bone reach clamp over locked frames, in
    /// millimetres (0 = every locked ankle was reachable).
    pub max_clamp_mm: f64,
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
    /// Rotation transfer mode.
    pub rotation_mode: RotationMode,
    /// IK contact lock (direction mode only): restore each
    /// leg's ankle to its world-delta-mode path during
    /// source contact intervals by a two-bone solve on the
    /// hip/knee world rotations.
    pub contact_lock: bool,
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
    /// The rotation transfer mode that produced the clip
    /// (`world-delta` or `direction`).
    pub rotation_mode: String,
    /// The contact lock's report, where the lock ran.
    pub lock: Option<LockReport>,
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
            "rotation_mode": self.rotation_mode,
            "lock": self.lock.as_ref().map(|l| {
                json!({
                    "chains": l.chains,
                    "intervals": l.intervals,
                    "frames_locked": l.frames_locked,
                    "max_clamp_mm": l.max_clamp_mm,
                })
            }),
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

    // ---- rotation-mode setup --------------------------------
    let direction = request.rotation_mode == RotationMode::Direction;
    if request.contact_lock && !direction {
        return Err(IngestError::new(
            "LMN-ING-LOCK-MODE",
            "the IK contact lock restores the foot path that direction \
             transfer spends; it is defined on the direction rotation \
             mode and refuses to run on world-delta output",
        ));
    }
    if direction && profile.segment_convention.is_none() {
        return Err(IngestError::new(
            "LMN-ING-DIRECTION-CONVENTION",
            format!(
                "profile {:?} declares no segment_convention; direction \
                 transfer reads source segment directions under the \
                 profile's declared convention (distal or proximal) and \
                 refuses to guess it",
                profile.name
            ),
        ));
    }
    let dir_joints: Vec<Option<DirJoint>> = if direction {
        build_dir_joints(
            profile,
            &parents,
            &src_rest.0,
            rig,
            &mapped_targets,
            &rig_rest.0,
        )
    } else {
        Vec::new()
    };
    let lock_chains: Vec<LockChain> = if request.contact_lock {
        let chains = derive_lock_chains(rig, &mapped_targets, root_target, &rig_rest.0);
        if chains.is_empty() {
            return Err(IngestError::new(
                "LMN-ING-LOCK-NO-CHAINS",
                "contact lock requested but no leg chain (a mapped \
                 hip -> knee -> ankle chain under the rig root) exists \
                 in the mapping/rig pair; refusing to no-op silently",
            ));
        }
        chains
    } else {
        Vec::new()
    };

    // ---- per-sample poses -----------------------------------
    let mut frame_poses: Vec<FramePose> = Vec::with_capacity(times.len());
    let mut delta_poses: Vec<FramePose> = Vec::new();
    // Parallel-transport twist state, one slot per mapped
    // target, carried along the sample sequence (W1 cure:
    // the twist reference travels with the segment instead
    // of being re-derived from the rest pose every sample).
    let mut twist_state: Vec<Option<TwistTransport>> =
        (0..mapped_targets.len()).map(|_| None).collect();
    for &time in &times {
        let locals = sample_source_locals(profile, motion, time);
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
        ride_unmapped(rig, &mapped_targets, &mut target_world_q);
        // Root translation.
        let src_disp = v_sub(src_world.0[root_joint], src_rest.0[root_joint]);
        let canon_disp = m_apply(profile.basis, src_disp);
        let root_pos = v_add(rig_rest.0[root_target], v_scale(canon_disp, root_scale));
        if !direction {
            frame_poses.push(FramePose {
                world_q: target_world_q,
                root_pos,
            });
            continue;
        }
        // Direction transfer: solve each mapped joint's world
        // rotation from its segment direction + twist; joints
        // with no derivable segment keep the delta result.
        let mut dir_q: Vec<Quat> = rig_rest.1.clone();
        for (k, &(src_idx, tgt_idx)) in mapped_targets.iter().enumerate() {
            dir_q[tgt_idx] = match &dir_joints[k] {
                Some(dj) => direction_world_q(
                    dj,
                    &src_world.0,
                    &src_world.1[src_idx],
                    &src_rest.1[src_idx],
                    profile,
                    &rig_rest.1[tgt_idx],
                    target_world_q[tgt_idx],
                    &mut twist_state[k],
                ),
                None => target_world_q[tgt_idx],
            };
        }
        ride_unmapped(rig, &mapped_targets, &mut dir_q);
        if request.contact_lock {
            delta_poses.push(FramePose {
                world_q: target_world_q,
                root_pos,
            });
        }
        frame_poses.push(FramePose {
            world_q: dir_q,
            root_pos,
        });
    }
    let lock_report = if request.contact_lock {
        Some(apply_contact_lock(
            rig,
            &lock_chains,
            &mut frame_poses,
            &delta_poses,
            &times,
        ))
    } else {
        None
    };
    for (fi, &time) in times.iter().enumerate() {
        let pose = &frame_poses[fi];
        for &(_, tgt_idx) in &mapped_targets {
            let local = match rig.nodes[tgt_idx].parent {
                None => pose.world_q[tgt_idx],
                Some(p) => q_mul(q_conj(pose.world_q[p]), pose.world_q[tgt_idx]),
            };
            match rot_curves.iter_mut().find(|(n, _)| *n == tgt_idx) {
                Some((_, curve)) => curve.push((time, q_norm(local))),
                None => rot_curves.push((tgt_idx, vec![(time, q_norm(local))])),
            }
        }
        root_curve.push((time, pose.root_pos));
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
        rotation_mode: request.rotation_mode.name().to_string(),
        lock: lock_report,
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

/// One sample's solved pose: world rotations per rig node
/// plus the root node's world position.
struct FramePose {
    world_q: Vec<Quat>,
    root_pos: Vec3,
}

/// Rides unmapped nodes through their parents (rest locals)
/// so mapped descendants get true locals. Parents precede
/// children in the rig's node order.
fn ride_unmapped(rig: &Rig, mapped_targets: &[(usize, usize)], world_q: &mut [Quat]) {
    for (i, node) in rig.nodes.iter().enumerate() {
        if let Some(p) = node.parent {
            let is_mapped = mapped_targets.iter().any(|&(_, t)| t == i);
            if !is_mapped {
                world_q[i] = q_mul(world_q[p], widen_q(node.rotation));
            }
        }
    }
}

/// Whether node `n` has a mapped descendant in the given
/// children/flags graph (either skeleton space).
fn has_mapped_desc(children: &[Vec<usize>], is_mapped: &[bool], n: usize) -> bool {
    children[n]
        .iter()
        .any(|&c| is_mapped[c] || has_mapped_desc(children, is_mapped, c))
}

/// Per-mapped-joint direction-transfer data, precomputed
/// from the rest poses (Phase C cure).
struct DirJoint {
    /// Target rest segment direction (unit, target space):
    /// from the joint to its aim child.
    d0_tgt: Vec3,
    /// Source rest segment direction (unit, carried into
    /// the canonical frame through the profile basis).
    d0_src: Vec3,
    /// Source segment endpoints in profile space: the
    /// segment direction is `pos[seg_b] - pos[seg_a]`,
    /// endpoints chosen under the profile's declared
    /// segment convention.
    seg_a: usize,
    seg_b: usize,
}

/// Builds the direction data for every mapped pair. A pair
/// gets `None` — and keeps the world-delta result — where
/// no segment is derivable (no aim child on the target, no
/// parent/child segment on the source, or a degenerate
/// rest direction). The root always lands here: it has no
/// parent segment under either convention, so root
/// rotation stays the delta transfer's, as in the
/// prototype.
fn build_dir_joints(
    profile: &Profile,
    parents: &[Option<usize>],
    src_rest_pos: &[Vec3],
    rig: &Rig,
    mapped_targets: &[(usize, usize)],
    rig_rest_pos: &[Vec3],
) -> Vec<Option<DirJoint>> {
    let mut rig_children: Vec<Vec<usize>> = vec![Vec::new(); rig.nodes.len()];
    for (i, node) in rig.nodes.iter().enumerate() {
        if let Some(p) = node.parent {
            rig_children[p].push(i);
        }
    }
    let mapped_tgt_flags: Vec<bool> = (0..rig.nodes.len())
        .map(|t| mapped_targets.iter().any(|&(_, x)| x == t))
        .collect();
    let mut prof_children: Vec<Vec<usize>> = vec![Vec::new(); profile.joints.len()];
    for (i, p) in parents.iter().enumerate() {
        if let Some(p) = p {
            prof_children[*p].push(i);
        }
    }
    let mapped_src_flags: Vec<bool> = (0..profile.joints.len())
        .map(|j| mapped_targets.iter().any(|&(src, _)| src == j))
        .collect();
    let convention = profile
        .segment_convention
        .expect("direction mode checked the convention");
    mapped_targets
        .iter()
        .map(|&(src, tgt)| {
            // Aim child (the prototype's rule): the first
            // child that is mapped or carries a mapped
            // descendant, else the first child.
            let aim = {
                let kids = &rig_children[tgt];
                kids.iter()
                    .copied()
                    .find(|&c| {
                        mapped_tgt_flags[c] || has_mapped_desc(&rig_children, &mapped_tgt_flags, c)
                    })
                    .or_else(|| kids.first().copied())
            }?;
            let d0_tgt_raw = v_sub(rig_rest_pos[aim], rig_rest_pos[tgt]);
            if v_len(d0_tgt_raw) < 1e-12 {
                return None;
            }
            let (seg_a, seg_b) = match convention {
                SegmentConvention::Distal => (parents[src]?, src),
                SegmentConvention::Proximal => {
                    let child = proximal_child(
                        profile,
                        parents,
                        &prof_children,
                        &mapped_src_flags,
                        mapped_targets,
                        src,
                        aim,
                    )?;
                    (src, child)
                }
            };
            let d0_src_raw = v_sub(src_rest_pos[seg_b], src_rest_pos[seg_a]);
            if v_len(d0_src_raw) < 1e-12 {
                return None;
            }
            let d0_src = v_norm(m_apply(profile.basis, d0_src_raw));
            if v_len(d0_src) < 0.5 {
                return None;
            }
            Some(DirJoint {
                d0_tgt: v_norm(d0_tgt_raw),
                d0_src,
                seg_a,
                seg_b,
            })
        })
        .collect()
}

/// The profile child of `s` whose subtree carries the
/// segment to the aim target (proximal convention): the
/// child on the path to the source joint that maps onto
/// the aim target, or — where the aim target is unmapped —
/// the target aim rule mirrored in profile space.
fn proximal_child(
    profile: &Profile,
    parents: &[Option<usize>],
    prof_children: &[Vec<usize>],
    mapped_src_flags: &[bool],
    mapped_targets: &[(usize, usize)],
    s: usize,
    aim_tgt: usize,
) -> Option<usize> {
    if let Some(&(sa, _)) = mapped_targets.iter().find(|&&(_, t)| t == aim_tgt)
        && sa != s
    {
        let mut cur = sa;
        let mut guard = 0;
        while parents[cur] != Some(s) {
            cur = parents[cur]?;
            guard += 1;
            if guard > profile.joints.len() {
                return None;
            }
        }
        return Some(cur);
    }
    let kids = &prof_children[s];
    kids.iter()
        .copied()
        .find(|&c| mapped_src_flags[c] || has_mapped_desc(prof_children, mapped_src_flags, c))
        .or_else(|| kids.first().copied())
}

/// One joint's direction-transferred world rotation for one
/// sample: minimal alignment of the target's rest segment
/// direction onto the source's current segment direction,
/// plus the source delta's twist about that segment. A
/// degenerate current segment keeps the delta result.
#[allow(clippy::too_many_arguments)]
fn direction_world_q(
    dj: &DirJoint,
    src_pos: &[Vec3],
    src_q: &Quat,
    src_rest_q: &Quat,
    profile: &Profile,
    rest_q: &Quat,
    delta_q: Quat,
    twist_pt: &mut Option<TwistTransport>,
) -> Quat {
    let d_raw = v_sub(src_pos[dj.seg_b], src_pos[dj.seg_a]);
    if v_len(d_raw) < 1e-12 {
        return delta_q;
    }
    let d_cur = v_norm(m_apply(profile.basis, d_raw));
    if v_len(d_cur) < 0.5 {
        return delta_q;
    }
    let delta = q_mul(*src_q, q_conj(*src_rest_q));
    let delta_c = q_change_basis(delta, profile.basis, profile.basis_det);
    let phi = twist_angle_pt(delta_c, dj.d0_src, d_cur, twist_pt);
    q_norm(q_mul(
        q_axis_angle(d_cur, phi),
        q_mul(q_align(dj.d0_tgt, d_cur), *rest_q),
    ))
}

/// Parallel-transport twist state for one direction-solved
/// joint, carried along the sample sequence: the previous
/// sample's segment direction and the twist-free reference
/// transported onto it (unit, perpendicular to it).
#[derive(Clone, Copy)]
struct TwistTransport {
    prev_dir: Vec3,
    refv: Vec3,
}

/// The signed twist of a world rotational delta about the
/// current segment axis, measured against a reference that
/// is PARALLEL-TRANSPORTED along the segment direction's
/// frame-to-frame path (the W1 cure). The fixed-reference
/// form this replaces projected the REST reference onto the
/// current plane every sample; at large swing amplitudes
/// that projection swings through the segment axis and the
/// measured twist degrades (arm direction error 22-24 deg
/// on dance vs 7-9 deg on walk). Transporting the reference
/// by the minimal arc between consecutive directions makes
/// a pure swing read ~zero twist at any amplitude, and only
/// true axial rotation registers. First sample: the rest
/// reference is transported by the single minimal arc
/// rest -> current. A degenerate current segment never
/// reaches this function (the caller keeps the delta
/// result and the state is left untouched, so the next
/// valid sample transports from the last valid direction).
/// Degenerate projections give zero twist (the alignment
/// term still applies) rather than a guess.
fn twist_angle_pt(
    delta_c: Quat,
    d_rest: Vec3,
    d_cur: Vec3,
    pt: &mut Option<TwistTransport>,
) -> f64 {
    let p0 = v_perp_ref(d_rest);
    if v_len(p0) < 0.5 {
        return 0.0;
    }
    let p1 = q_rotate(delta_c, p0);
    // Transport the reference onto the current direction:
    // rotate the carried reference by the minimal arc from
    // the previous direction, then re-orthogonalise (drift
    // guard). A collapsed transport falls back to the
    // deterministic perpendicular of the current direction.
    let transported = |from: Vec3, r: Vec3| -> Vec3 {
        let rot = q_rotate(q_align(from, d_cur), r);
        let orth = v_sub(rot, v_scale(d_cur, v_dot(rot, d_cur)));
        if v_len(orth) < 0.5 {
            v_perp_ref(d_cur)
        } else {
            v_norm(orth)
        }
    };
    let refv = match pt {
        Some(s) => {
            let r = transported(s.prev_dir, s.refv);
            s.prev_dir = d_cur;
            s.refv = r;
            r
        }
        None => {
            let r = transported(d_rest, p0);
            *pt = Some(TwistTransport {
                prev_dir: d_cur,
                refv: r,
            });
            r
        }
    };
    let proj = |v: Vec3| -> Option<Vec3> {
        let p = v_sub(v, v_scale(d_cur, v_dot(v, d_cur)));
        if v_len(p) < 1e-9 {
            None
        } else {
            Some(v_norm(p))
        }
    };
    match (proj(refv), proj(p1)) {
        (Some(q0), Some(q1)) => v_dot(v_cross(q0, q1), d_cur).atan2(v_dot(q0, q1).clamp(-1.0, 1.0)),
        _ => 0.0,
    }
}

/// One leg chain for the contact lock: rig node indices of
/// hip/knee/ankle, the source joint driving the ankle, and
/// the target's rest segment lengths.
struct LockChain {
    hip: usize,
    knee: usize,
    ankle: usize,
    l1: f64,
    l2: f64,
    name: String,
}

/// Derives the lockable leg chains structurally: a mapped
/// ankle whose knee and hip are also mapped, whose hip
/// hangs directly under the rig root, and where hip and
/// knee each carry exactly one effective child (mapped or
/// carrying a mapped descendant) — the knee and the ankle
/// respectively. The effective-child test is what keeps
/// arm/neck chains out: their would-be "hip" is a spine
/// node carrying several mapped subtrees, while a leg's
/// hip carries only the leg (unmapped riders — twist
/// helpers, cloth — do not count). On the estate's rigs
/// this finds exactly the two legs.
fn derive_lock_chains(
    rig: &Rig,
    mapped_targets: &[(usize, usize)],
    root_target: usize,
    rig_rest_pos: &[Vec3],
) -> Vec<LockChain> {
    let src_of = |t: usize| {
        mapped_targets
            .iter()
            .find(|&&(_, x)| x == t)
            .map(|&(src, _)| src)
    };
    let mut rig_children: Vec<Vec<usize>> = vec![Vec::new(); rig.nodes.len()];
    for (i, node) in rig.nodes.iter().enumerate() {
        if let Some(p) = node.parent {
            rig_children[p].push(i);
        }
    }
    let mapped_flags: Vec<bool> = (0..rig.nodes.len())
        .map(|t| mapped_targets.iter().any(|&(_, x)| x == t))
        .collect();
    let effective_children = |n: usize| -> Vec<usize> {
        rig_children[n]
            .iter()
            .copied()
            .filter(|&c| mapped_flags[c] || has_mapped_desc(&rig_children, &mapped_flags, c))
            .collect()
    };
    let mut chains = Vec::new();
    for &(_, ankle) in mapped_targets {
        let Some(knee) = rig.nodes[ankle].parent else {
            continue;
        };
        let Some(hip) = rig.nodes[knee].parent else {
            continue;
        };
        if rig.nodes[hip].parent != Some(root_target)
            || src_of(knee).is_none()
            || src_of(hip).is_none()
            || effective_children(hip) != [knee]
            || effective_children(knee) != [ankle]
        {
            continue;
        }
        let l1 = v_len(v_sub(rig_rest_pos[knee], rig_rest_pos[hip]));
        let l2 = v_len(v_sub(rig_rest_pos[ankle], rig_rest_pos[knee]));
        if l1 < 1e-9 || l2 < 1e-9 {
            continue;
        }
        chains.push(LockChain {
            hip,
            knee,
            ankle,
            l1,
            l2,
            name: rig.nodes[ankle].id.clone(),
        });
    }
    chains
}

/// Contact intervals in one ankle track under the
/// measuring instrument's constants (height <= track
/// minimum + 0.02 m, |vertical velocity| <= 0.10 m/s,
/// intervals of >= 2 samples). The track read is the
/// WORLD-DELTA mode's ankle path or the direction mode's
/// own: Phase C proved the delta path contact-faithful,
/// and the source-space foot points satisfy the constants
/// only sparsely (the mocap foot rolls heel-to-toe, so no
/// single source point stays planted) — measured on the
/// walk trial: 1 interval on the source ankle point vs 9
/// on the transferred track.
fn contact_intervals(track: &[Vec3], times: &[f64]) -> Vec<(usize, usize)> {
    let n = track.len();
    if n < 2 {
        return Vec::new();
    }
    let min_y = track.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
    let mut contact = vec![false; n];
    for i in 0..n {
        let vy = if i == 0 {
            (track[1][1] - track[0][1]) / (times[1] - times[0])
        } else if i == n - 1 {
            (track[n - 1][1] - track[n - 2][1]) / (times[n - 1] - times[n - 2])
        } else {
            (track[i + 1][1] - track[i - 1][1]) / (times[i + 1] - times[i - 1])
        };
        contact[i] = track[i][1] <= min_y + 0.02 && vy.abs() <= 0.10;
    }
    let mut intervals = Vec::new();
    let mut i = 0usize;
    while i < n {
        if !contact[i] {
            i += 1;
            continue;
        }
        let mut j = i;
        while j + 1 < n && contact[j + 1] {
            j += 1;
        }
        if j - i + 1 >= 2 {
            intervals.push((i, j));
        }
        i = j + 1;
    }
    intervals
}

/// Lock weights from contact intervals: 1.0 inside an
/// interval, with a single half-weight sample on either
/// side (interval endpoints are fully locked). Each frame also
/// carries its pin target: the direction-mode ankle
/// position at the opening frame of the interval that
/// governs it (the strongest weight wins; ties keep the
/// earlier interval's pin).
fn lock_weights(
    intervals: &[(usize, usize)],
    ankle_track: &[Vec3],
    n: usize,
) -> (Vec<f64>, Vec<Vec3>) {
    let mut weights = vec![0.0f64; n];
    let mut pins = vec![[0.0; 3]; n];
    for &(a, b) in intervals {
        let pin = ankle_track[a];
        let apply = |idx: usize, w: f64, weights: &mut Vec<f64>, pins: &mut Vec<Vec3>| {
            if w > weights[idx] {
                weights[idx] = w;
                pins[idx] = pin;
            }
        };
        for idx in a..=b {
            apply(idx, 1.0, &mut weights, &mut pins);
        }
        // A single half-weight sample on either side: a
        // two-sample ramp lets the measuring instrument's
        // contact window leak one frame into the blend-out
        // and re-read the drift the pin removed (measured
        // on the walk trial: 56.6 mm through the ramp vs
        // 0.0 mm inside the pin).
        if a >= 1 {
            apply(a - 1, 0.5, &mut weights, &mut pins);
        }
        if b + 1 < n {
            apply(b + 1, 0.5, &mut weights, &mut pins);
        }
    }
    (weights, pins)
}

/// World positions of every rig node under the given world
/// rotations and root position (rest translations).
fn world_positions(rig: &Rig, world_q: &[Quat], root_pos: Vec3) -> Vec<Vec3> {
    let mut pos: Vec<Vec3> = Vec::with_capacity(rig.nodes.len());
    for node in &rig.nodes {
        match node.parent {
            None => pos.push(root_pos),
            Some(p) => pos.push(v_add(
                pos[p],
                q_rotate(world_q[p], widen_v(node.translation)),
            )),
        }
    }
    pos
}

/// The IK contact lock: a foot-pin. Contact intervals are
/// detected under the instrument's constants on BOTH the
/// world-delta ankle track (the stance of record — Phase C
/// proved that path contact-faithful) and the direction
/// mode's own ankle track (the windows the battery will
/// itself call contacts on the shipped clip). During an
/// interval the ankle is held at the position direction
/// transfer gave it when the interval opened — on-chord,
/// so the reach the direction mode bought is kept, and
/// still, so the arc drift that differing femur:tibia
/// proportions cause through a stance is removed. The
/// hold is reached by a two-bone solve that rewrites the
/// hip and knee world rotations (the ankle's world
/// rotation — the foot's orientation — is left as
/// direction transfer set it); the knee's pole is the
/// direction-mode knee, so the solve preserves the pose's
/// knee direction while fixing the segment lengths. Reach
/// clamps are measured into the report, never hidden.
fn apply_contact_lock(
    rig: &Rig,
    chains: &[LockChain],
    frame_poses: &mut [FramePose],
    delta_poses: &[FramePose],
    times: &[f64],
) -> LockReport {
    let n = frame_poses.len();
    // Direction- and delta-mode world positions per frame.
    let dir_pos: Vec<Vec<Vec3>> = frame_poses
        .iter()
        .map(|p| world_positions(rig, &p.world_q, p.root_pos))
        .collect();
    let delta_pos: Vec<Vec<Vec3>> = delta_poses
        .iter()
        .map(|p| world_positions(rig, &p.world_q, p.root_pos))
        .collect();
    let mut weights: Vec<Vec<f64>> = Vec::with_capacity(chains.len());
    let mut pins: Vec<Vec<Vec3>> = Vec::with_capacity(chains.len());
    let mut intervals = 0usize;
    for chain in chains {
        let dir_track: Vec<Vec3> = dir_pos.iter().map(|pos| pos[chain.ankle]).collect();
        let delta_track: Vec<Vec3> = delta_pos.iter().map(|pos| pos[chain.ankle]).collect();
        let mut iv = contact_intervals(&delta_track, times);
        iv.extend(contact_intervals(&dir_track, times));
        intervals += iv.len();
        let (w, p) = lock_weights(&iv, &dir_track, n);
        weights.push(w);
        pins.push(p);
    }
    let mut frames_locked = 0usize;
    let mut max_clamp_mm = 0.0f64;
    for (fi, pose) in frame_poses.iter_mut().enumerate() {
        if !chains
            .iter()
            .enumerate()
            .any(|(ci, _)| weights[ci][fi] > 0.0)
        {
            continue;
        }
        frames_locked += 1;
        let dir_pos_f = &dir_pos[fi];
        for (ci, chain) in chains.iter().enumerate() {
            let w = weights[ci][fi];
            if w <= 0.0 {
                continue;
            }
            let h = dir_pos_f[chain.hip];
            let k_dir = dir_pos_f[chain.knee];
            let a_dir = dir_pos_f[chain.ankle];
            let a_tgt = v_lerp(a_dir, pins[ci][fi], w);
            let axis = v_sub(a_tgt, h);
            let d_raw = v_len(axis);
            if d_raw < 1e-9 || v_len(v_sub(k_dir, h)) < 1e-9 {
                continue;
            }
            let d_max = chain.l1 + chain.l2 - 1e-9;
            let d_min = ((chain.l1 - chain.l2).abs() + 1e-9).min(d_max);
            let d = d_raw.clamp(d_min, d_max);
            max_clamp_mm = max_clamp_mm.max((d_raw - d).abs() * 1000.0);
            let u = v_scale(axis, 1.0 / d_raw);
            let a1d = (chain.l1 * chain.l1 - chain.l2 * chain.l2 + d * d) / (2.0 * d);
            let hgt = (chain.l1 * chain.l1 - a1d * a1d).max(0.0).sqrt();
            let pole = v_sub(k_dir, h);
            let perp_raw = v_sub(pole, v_scale(u, v_dot(pole, u)));
            let perp = if v_len(perp_raw) < 1e-9 {
                v_perp_ref(u)
            } else {
                v_norm(perp_raw)
            };
            if v_len(perp) < 0.5 {
                continue;
            }
            let k_new = v_add(h, v_add(v_scale(u, a1d), v_scale(perp, hgt)));
            if v_len(v_sub(k_new, h)) < 1e-9 {
                continue;
            }
            let q_hip = pose.world_q[chain.hip];
            let q_knee = pose.world_q[chain.knee];
            let a1 = q_align(v_norm(v_sub(k_dir, h)), v_norm(v_sub(k_new, h)));
            let a_mid = v_add(k_new, q_rotate(a1, v_sub(a_dir, k_dir)));
            if v_len(v_sub(a_mid, k_new)) < 1e-9 || v_len(v_sub(a_tgt, k_new)) < 1e-9 {
                continue;
            }
            let a2 = q_align(v_norm(v_sub(a_mid, k_new)), v_norm(v_sub(a_tgt, k_new)));
            pose.world_q[chain.hip] = q_norm(q_mul(a1, q_hip));
            pose.world_q[chain.knee] = q_norm(q_mul(a2, q_mul(a1, q_knee)));
        }
    }
    LockReport {
        chains: chains.iter().map(|c| c.name.clone()).collect(),
        intervals,
        frames_locked,
        max_clamp_mm,
    }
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
/// (seconds). Every joint with a channel interpolates it —
/// mapped, drop-listed, or unmapped: the source FK is a
/// measurement of the source motion, and a drop-listed
/// joint's rotation composes into its descendants' world
/// transforms even though no target joint is driven from
/// it directly. Unkeyed joints ride rest.
fn sample_source_locals(profile: &Profile, motion: &SourceMotion, time: f64) -> Vec<(Vec3, Quat)> {
    let mut out = Vec::with_capacity(profile.joints.len());
    for joint in &profile.joints {
        let mut t = joint.rest_offset;
        let mut q = joint.rest_rotation;
        if let Some(channel) = motion.joints.iter().find(|c| c.joint == joint.name) {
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
