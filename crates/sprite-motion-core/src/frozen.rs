//! The frozen spec: `sprite-motion/1`, the quantised, hash-stamped
//! clip form that ships (adaptation design §§2–3, estate doctrine
//! D-1397).
//!
//! A candidate clip (see `pose`) carries `f64` channels: editable,
//! disposable, never shipped. Freezing is an explicit act that
//! quantises the candidate into this module's integer model — angles
//! to milliradians, root offsets to milli-units of rig height —
//! validates every invariant, and stamps the spec hash. The frozen
//! spec is the only form rendering and export may consume.
//!
//! Quantum choice (Lane L1, recorded in the programme record): the
//! estate's existing frozen format, `torogao-motion-clip/2`, defines
//! no integer quantum — its freeze is a canonical-form + SHA-256
//! discipline over `f64` key values, with freeze-time renormalisation
//! of quaternion keys. That discipline is reused here (canonical
//! bytes, a freeze block whose hash does not cover itself, refusal by
//! name, the frozen form re-validated on read). The quantum itself is
//! set here: one milliradian bounds per-channel angle error to
//! 0.0005 rad, which moves a joint by at most ~0.17 units on the
//! canonical 1200-unit rig — inside the foot-planting bound the
//! dynamics lane must hold — while a centiradian grain (3.4 units)
//! would breach it. Root milli-units bound the whole-figure
//! translation to 0.0005 of rig height; foot contact re-anchors
//! against the floor line in the frozen domain, so a uniform
//! translation is not a per-foot drift.
//!
//! There is no silent clamp anywhere in this module: every input the
//! frozen model cannot represent exactly-within-quantum is refused
//! by name.

use crate::geom::{Point, wrap};
use crate::json::{self, Value};
use crate::pose::{Clip, Pose, solve};
use crate::rig::RigData;
use crate::sha256;
use crate::{CoreError, CoreResult};

/// One milliradian: the frozen angle unit (1/1000 radian).
pub type MilliRad = i32;

/// One milli-unit: the frozen root unit (1/1000 of rig height), also
/// used for unit-interval amounts such as the stride channel.
pub type MilliUnit = i32;

/// Quantisation denominator for angles and unit amounts.
pub const MILLIS_PER: f64 = 1000.0;

/// Largest milliradian magnitude on the wrapped circle:
/// `round(pi * 1000)`.
pub const ANGLE_MILLI_MAX: i32 = 3142;

/// Root bound at freeze: root channels are fractions of rig height
/// and must lie in `[-ROOT_BOUND, ROOT_BOUND]`.
pub const ROOT_BOUND: f64 = 4.0;

/// Frame cap at freeze, carried from the reference refusal set.
pub const FRAMES_MAX: usize = 3600;

/// Frame-rate bound at freeze, in milli-fps: `(0, 240]` fps.
pub const FPS_MILLI_MAX: i32 = 240_000;

/// Tolerance for the cel channel's id grid: a candidate cel value
/// must lie within this distance of an exact `id / 32` grid point.
pub const CEL_GRID_TOLERANCE: f64 = 1e-9;

/// Which rig topology a frozen clip addresses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RigKind {
    /// The 19-joint humanoid rig.
    Human19,
    /// The 23-joint animal rig (human chain plus tail).
    Animal23,
}

impl RigKind {
    /// The `kind` tag in the frozen document.
    #[must_use]
    pub fn tag(self) -> &'static str {
        match self {
            RigKind::Human19 => "human19",
            RigKind::Animal23 => "animal23",
        }
    }

    /// Parse a `kind` tag.
    fn from_tag(tag: &str) -> CoreResult<Self> {
        match tag {
            "human19" => Ok(RigKind::Human19),
            "animal23" => Ok(RigKind::Animal23),
            other => Err(freeze_refusal(format!("unknown rig kind `{other}`"))),
        }
    }
}

/// Where a frozen clip's motion came from. Carried in the frozen
/// document so any shipped sprite walks back to its source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipSource {
    /// Hand-authored or generated in the estate (no intake source).
    Authored,
    /// An estate preset, by id.
    Preset(String),
    /// Tracked from a live camera take.
    TrackedCamera,
    /// Tracked from a reference video.
    TrackedVideo,
    /// Recorded from live playback.
    RecordedPlayback,
}

impl ClipSource {
    /// The `source` tag in the frozen document.
    #[must_use]
    pub fn tag(&self) -> String {
        match self {
            ClipSource::Authored => "authored".to_string(),
            ClipSource::Preset(id) => format!("preset:{id}"),
            ClipSource::TrackedCamera => "tracked-camera".to_string(),
            ClipSource::TrackedVideo => "tracked-video".to_string(),
            ClipSource::RecordedPlayback => "recorded-playback".to_string(),
        }
    }

    /// Map a candidate clip's provenance tag (`pose::Clip::source`)
    /// into the frozen source model. Unknown tags are refused: the
    /// freeze never guesses provenance.
    fn from_candidate(tag: Option<&str>) -> CoreResult<Self> {
        match tag {
            None => Ok(ClipSource::Authored),
            Some("camera") => Ok(ClipSource::TrackedCamera),
            Some("video") => Ok(ClipSource::TrackedVideo),
            Some("recorded") => Ok(ClipSource::RecordedPlayback),
            Some(other) => match other.strip_prefix("preset:") {
                Some(id) if !id.is_empty() => Ok(ClipSource::Preset(id.to_string())),
                _ => Err(freeze_refusal(format!("unknown clip source `{other}`"))),
            },
        }
    }

    /// Parse a frozen document's `source` tag.
    fn from_tag(tag: &str) -> CoreResult<Self> {
        match tag {
            "authored" => Ok(ClipSource::Authored),
            "tracked-camera" => Ok(ClipSource::TrackedCamera),
            "tracked-video" => Ok(ClipSource::TrackedVideo),
            "recorded-playback" => Ok(ClipSource::RecordedPlayback),
            other => match other.strip_prefix("preset:") {
                Some(id) if !id.is_empty() => Ok(ClipSource::Preset(id.to_string())),
                _ => Err(freeze_refusal(format!("unknown clip source `{other}`"))),
            },
        }
    }

    /// The candidate-form tag this source thaws back to.
    #[must_use]
    fn candidate_tag(&self) -> Option<String> {
        match self {
            ClipSource::Authored => None,
            ClipSource::Preset(id) => Some(format!("preset:{id}")),
            ClipSource::TrackedCamera => Some("camera".to_string()),
            ClipSource::TrackedVideo => Some("video".to_string()),
            ClipSource::RecordedPlayback => Some("recorded".to_string()),
        }
    }
}

/// The extension channels of a frozen pose, beyond the 21 base
/// channels. The candidate layouts are cumulative — a 23-channel
/// pose carries a prop slot *and* its stride amount, and a
/// 24-channel cel pose retains the underlying motion channels
/// (prop slot and stride amount included) beneath its cel id — so
/// the variants are cumulative too: each carries every slot its
/// layout defines, and freezing loses nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PoseExt {
    /// No extension (21 channels).
    None,
    /// Prop angle (22 channels), milliradians.
    Prop(MilliRad),
    /// Prop slot plus stride-view amount (23 channels): angle in
    /// milliradians, amount in milli-units of `[0, 1]`.
    Stride { prop: MilliRad, stride: MilliUnit },
    /// Prop slot, stride amount, and cel id (24 channels). The cel
    /// id is stepped, never interpolated.
    Cel {
        prop: MilliRad,
        stride: MilliUnit,
        cel: u16,
    },
    /// Animal tail links (25 channels), milliradians.
    AnimalTail([MilliRad; 4]),
}

impl PoseExt {
    /// The `ext` tag in the frozen document: the layout's highest
    /// extension (the lower slots ride in the frame array itself).
    #[must_use]
    pub fn tag(self) -> &'static str {
        match self {
            PoseExt::None => "none",
            PoseExt::Prop(_) => "prop",
            PoseExt::Stride { .. } => "stride",
            PoseExt::Cel { .. } => "cel",
            PoseExt::AnimalTail(_) => "animal-tail",
        }
    }

    /// Total channel count of a pose carrying this extension, in
    /// the candidate layout (extension slots keep their candidate
    /// positions, zero-filled where the layout reserves them).
    fn channel_count(self) -> usize {
        match self {
            PoseExt::None => 21,
            PoseExt::Prop(_) => 22,
            PoseExt::Stride { .. } => 23,
            PoseExt::Cel { .. } => 24,
            PoseExt::AnimalTail(_) => 25,
        }
    }
}

/// One frozen pose: integer channels only. `joints` are the 17 joint
/// orientation channels (candidate channels 2..=18), each an absolute
/// orientation relative to bind, in milliradians on the wrapped
/// circle. `root` is in milli-units of rig height.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrozenPose {
    pub root: [MilliUnit; 2],
    pub joints: [MilliRad; 17],
    pub torso: MilliRad,
    pub phase: MilliRad,
    pub ext: PoseExt,
}

/// A frozen clip: the `sprite-motion/1` spec. The only clip form
/// that ships.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrozenClip {
    pub name: String,
    pub source: ClipSource,
    pub kind: RigKind,
    /// Frame rate in milli-fps (`fps * 1000`).
    pub fps_milli: i32,
    pub frames: Vec<FrozenPose>,
    pub start: usize,
    pub end: usize,
    pub blend: usize,
}

/// Build a named freeze refusal.
fn freeze_refusal(message: String) -> CoreError {
    CoreError::Freeze(message)
}

/// Convert an integral `f64` the caller has already range-checked
/// into `i64`. The value is integral and far inside the `i64`
/// range by the caller's checks, so the conversion is exact.
#[allow(clippy::cast_possible_truncation)]
fn i64_from_checked_f64(value: f64) -> i64 {
    value as i64
}

/// Quantise an angle to milliradians on the wrapped circle.
/// Callers have already refused non-finite input. The wrapped,
/// rounded value lies in `[-ANGLE_MILLI_MAX, ANGLE_MILLI_MAX]` by
/// construction, so the conversion cannot truncate.
#[allow(clippy::cast_possible_truncation)]
fn quantise_angle(value: f64) -> MilliRad {
    let milli = (wrap(value) * MILLIS_PER).round();
    debug_assert!(milli.abs() <= f64::from(ANGLE_MILLI_MAX));
    milli as MilliRad
}

/// Quantise a root channel to milli-units. Callers have already
/// refused non-finite input and anything outside
/// `[-ROOT_BOUND, ROOT_BOUND]`, so the rounded value lies in
/// `[-4000, 4000]` and the conversion cannot truncate.
#[allow(clippy::cast_possible_truncation)]
fn quantise_root(value: f64) -> MilliUnit {
    (value * MILLIS_PER).round() as MilliUnit
}

/// Quantise a unit-interval amount to milli-units. Callers have
/// already refused anything outside `[0, 1]`, so the rounded value
/// lies in `[0, 1000]` and the conversion cannot truncate.
#[allow(clippy::cast_possible_truncation)]
fn quantise_unit(value: f64) -> MilliUnit {
    (value * MILLIS_PER).round() as MilliUnit
}

/// Quantise one candidate frame into a frozen pose of the layout
/// implied by its channel count.
fn freeze_frame(frame: &Pose, index: usize) -> CoreResult<FrozenPose> {
    for (channel, &value) in frame.iter().enumerate() {
        if !value.is_finite() {
            return Err(freeze_refusal(format!(
                "channel {channel} of frame {index} is not finite"
            )));
        }
    }
    let root_value = |channel: usize| -> CoreResult<MilliUnit> {
        let value = frame[channel];
        if value.abs() > ROOT_BOUND {
            return Err(freeze_refusal(format!(
                "root channel {channel} of frame {index} lies outside \
                 [-{ROOT_BOUND}, {ROOT_BOUND}] of rig height"
            )));
        }
        Ok(quantise_root(value))
    };
    let mut joints = [0; 17];
    for (slot, channel) in (2..=18).enumerate() {
        joints[slot] = quantise_angle(frame[channel]);
    }
    let stride_of = |frame: &Pose| -> CoreResult<MilliUnit> {
        let stride = frame[22];
        if !(0.0..=1.0).contains(&stride) {
            return Err(freeze_refusal(format!(
                "stride channel of frame {index} lies outside [0, 1]"
            )));
        }
        Ok(quantise_unit(stride))
    };
    let ext = match frame.len() {
        21 => PoseExt::None,
        22 => PoseExt::Prop(quantise_angle(frame[21])),
        23 => PoseExt::Stride {
            prop: quantise_angle(frame[21]),
            stride: stride_of(frame)?,
        },
        24 => {
            let scaled = frame[23] * 32.0;
            let id = scaled.round();
            if (scaled - id).abs() > CEL_GRID_TOLERANCE {
                return Err(freeze_refusal(format!(
                    "cel channel of frame {index} is off the id grid"
                )));
            }
            if !(0.0..=f64::from(u16::MAX)).contains(&id) {
                return Err(freeze_refusal(format!(
                    "cel id of frame {index} lies outside the u16 range"
                )));
            }
            let cel = u16::try_from(i64_from_checked_f64(id)).map_err(|_| {
                freeze_refusal(format!(
                    "cel id of frame {index} lies outside the u16 range"
                ))
            })?;
            PoseExt::Cel {
                prop: quantise_angle(frame[21]),
                stride: stride_of(frame)?,
                cel,
            }
        }
        25 => PoseExt::AnimalTail([
            quantise_angle(frame[21]),
            quantise_angle(frame[22]),
            quantise_angle(frame[23]),
            quantise_angle(frame[24]),
        ]),
        other => {
            return Err(freeze_refusal(format!("unsupported channel count {other}")));
        }
    };
    Ok(FrozenPose {
        root: [root_value(0)?, root_value(1)?],
        joints,
        torso: quantise_angle(frame[19]),
        phase: quantise_angle(frame[20]),
        ext,
    })
}

/// Freeze a candidate clip into the `sprite-motion/1` spec.
///
/// Refuses by name, with no silent clamp, on: no frames; more than
/// [`FRAMES_MAX`] frames; mixed or unsupported channel counts; a
/// frame rate outside `(0, 240]` fps or below one milli-fps once
/// quantised; a trim window outside the frames; a blend longer than
/// half the window; an unknown provenance tag; any non-finite
/// channel; a root channel outside [`ROOT_BOUND`]; a stride channel
/// outside `[0, 1]`; and a cel channel off the id grid. On success
/// every channel of every frame is within half a quantum of the
/// candidate (asserted internally).
///
/// # Errors
///
/// Returns `CoreError::Freeze` with a named refusal for every
/// condition listed above.
pub fn freeze_clip(clip: &Clip) -> CoreResult<FrozenClip> {
    if clip.frames.is_empty() {
        return Err(freeze_refusal("clip has no frames".to_string()));
    }
    if clip.frames.len() > FRAMES_MAX {
        return Err(freeze_refusal(format!(
            "clip exceeds the {FRAMES_MAX}-frame cap"
        )));
    }
    let channels = clip.frames[0].len();
    if !(21..=25).contains(&channels) {
        return Err(freeze_refusal(format!(
            "unsupported channel count {channels}"
        )));
    }
    if clip.frames.iter().any(|frame| frame.len() != channels) {
        return Err(freeze_refusal(
            "frames disagree on channel count".to_string(),
        ));
    }
    if !clip.fps.is_finite() || clip.fps <= 0.0 || clip.fps > 240.0 {
        return Err(freeze_refusal("fps lies outside (0, 240]".to_string()));
    }
    let fps_milli_f = (clip.fps * MILLIS_PER).round();
    if fps_milli_f < 1.0 {
        return Err(freeze_refusal(
            "fps quantises below one milli-fps".to_string(),
        ));
    }
    let fps_milli = i32::try_from(i64_from_checked_f64(fps_milli_f))
        .map_err(|_| freeze_refusal("fps_milli lies outside the i32 range".to_string()))?;
    if clip.start > clip.end || clip.end >= clip.frames.len() {
        return Err(freeze_refusal(
            "trim window lies outside the frames".to_string(),
        ));
    }
    let window = clip.end - clip.start + 1;
    if clip.blend > window / 2 {
        return Err(freeze_refusal(
            "blend exceeds half the trim window".to_string(),
        ));
    }
    let source = ClipSource::from_candidate(clip.source.as_deref())?;
    let kind = if channels == 25 {
        RigKind::Animal23
    } else {
        RigKind::Human19
    };
    let mut frames = Vec::with_capacity(clip.frames.len());
    for (index, frame) in clip.frames.iter().enumerate() {
        frames.push(freeze_frame(frame, index)?);
    }
    let frozen = FrozenClip {
        name: clip.name.clone(),
        source,
        kind,
        fps_milli,
        frames,
        start: clip.start,
        end: clip.end,
        blend: clip.blend,
    };
    assert_freeze_within_quantum(clip, &frozen);
    Ok(frozen)
}

/// Internal invariant: freezing moved no channel by more than half
/// a quantum (angles compared on the wrapped circle). A violation
/// is a bug in this module, not bad input, so it asserts.
fn assert_freeze_within_quantum(clip: &Clip, frozen: &FrozenClip) {
    let half = 0.5 / MILLIS_PER + 1e-9;
    for (candidate, pose) in clip.frames.iter().zip(frozen.frames.iter()) {
        let thawed = thaw_pose(pose);
        assert_eq!(thawed.len(), candidate.len());
        for (channel, (&before, &after)) in candidate.iter().zip(thawed.iter()).enumerate() {
            let plain = channel < 2
                || (channel == 22 && (candidate.len() == 23 || candidate.len() == 24))
                || (candidate.len() == 24 && channel == 23);
            let drift = if plain {
                (after - before).abs()
            } else {
                wrap(after - before).abs()
            };
            assert!(
                drift <= half,
                "freeze moved channel {channel} by {drift}, beyond half a quantum"
            );
        }
    }
}

/// Dequantise one frozen pose into candidate channel form, in the
/// candidate layout for its extension (extension slots in their
/// candidate positions, values as frozen).
fn thaw_pose(pose: &FrozenPose) -> Pose {
    let angle = |milli: MilliRad| f64::from(milli) / MILLIS_PER;
    let mut out: Pose = Vec::with_capacity(pose.ext.channel_count());
    out.push(f64::from(pose.root[0]) / MILLIS_PER);
    out.push(f64::from(pose.root[1]) / MILLIS_PER);
    out.extend(pose.joints.iter().map(|&milli| angle(milli)));
    out.push(angle(pose.torso));
    out.push(angle(pose.phase));
    match pose.ext {
        PoseExt::None => {}
        PoseExt::Prop(milli) => out.push(angle(milli)),
        PoseExt::Stride { prop, stride } => {
            out.push(angle(prop));
            out.push(f64::from(stride) / MILLIS_PER);
        }
        PoseExt::Cel { prop, stride, cel } => {
            out.push(angle(prop));
            out.push(f64::from(stride) / MILLIS_PER);
            out.push(f64::from(cel) / 32.0);
        }
        PoseExt::AnimalTail(tail) => out.extend(tail.iter().map(|&milli| angle(milli))),
    }
    out
}

/// Thaw a frozen clip back into candidate form. The result is
/// within half a quantum of the clip that was frozen, channel by
/// channel; it is a working copy, not a shipped artefact.
#[must_use]
pub fn thaw_to_candidate(clip: &FrozenClip) -> Clip {
    Clip {
        source: clip.source.candidate_tag(),
        name: clip.name.clone(),
        fps: f64::from(clip.fps_milli) / MILLIS_PER,
        frames: clip.frames.iter().map(thaw_pose).collect(),
        start: clip.start,
        end: clip.end,
        blend: clip.blend,
    }
}

/// The plant band of the frozen re-anchor: an ankle counts as
/// planted while its solved height stays within this fraction of
/// rig height of its ground line. The same 0.019 the measurement-
/// clock contact lock uses (`dynamics::Contact`), so a foot the
/// runtime would call planted is a foot the re-anchor pins.
const PLANT_BAND: f64 = 0.019;

/// The largest root correction the re-anchor may apply to one
/// frame, in milli-units of rig height: the ±2.5% pelvis bound the
/// dynamics render itself clamps its own correction to. A plant
/// run whose ankle travels further than this is refused by name,
/// never silently clamped.
const REANCHOR_MAX_MILLI: i32 = 25;

/// The measured outcome of [`reanchor_feet`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReanchorReport {
    /// Frames in the clip.
    pub frames_total: usize,
    /// Frames belonging to a plant run (a support ankle planted).
    pub frames_planted: usize,
    /// Frames whose root actually moved.
    pub frames_adjusted: usize,
    /// Largest per-frame root correction applied, in milli-units.
    pub max_correction_milli: i32,
    /// Largest planted support-ankle offset from its ground line
    /// before re-anchoring, in rig units.
    pub max_offset_before: f64,
    /// Largest distance from a plant run's anchor to its support
    /// ankle after re-anchoring, in rig units. Bounded by half the
    /// root quantum (0.5 milli-units of rig height) plus float
    /// residue: the anchor itself is a solved position, and the
    /// correction is the rounded milli-unit delta to it.
    pub max_drift_after: f64,
}

/// Re-anchor planted feet in the frozen domain (Lane L3).
///
/// Candidate-domain planting (`dynamics`) is a runtime feel: it
/// holds a foot while the performance streams past. A frozen clip
/// has no stream — its foot drift is baked into the root channel.
/// This pass removes that drift where the clip itself says the
/// foot was down: frames are solved in clip space (thawed poses,
/// no bind offsets — the convention `dynamics` measures in), each
/// ankle's ground line is its bind line (`rig.joints[i].y +
/// rig.ankle_shift`, the line the dynamics render grounds on), and
/// an ankle is planted while its solved height stays within
/// [`PLANT_BAND`] of that line. A maximal run of frames sharing
/// one planted support ankle (the planted ankle nearest its line)
/// is anchored at the support ankle's solved height on the run's
/// first frame; every frame in the run has its root y shifted by
/// the rounded milli-unit delta that returns the support ankle to
/// the anchor. Unplanted frames and the non-support ankle are
/// never touched, and no channel but root y changes.
///
/// Refusals are by name, never a clamp or a panic:
/// - an animal-kind clip (animal planting is Lane L7's work);
/// - a rig that is not the 19-joint humanoid, or whose height is
///   not positive and finite;
/// - an empty clip;
/// - a plant run needing a correction past ±25 milli-units
///   ([`REANCHOR_MAX_MILLI`]);
/// - a corrected root outside the frozen root bound.
///
/// # Errors
/// Returns [`CoreError::Freeze`] naming the violation.
pub fn reanchor_feet(clip: &mut FrozenClip, rig: &RigData) -> CoreResult<ReanchorReport> {
    if clip.kind == RigKind::Animal23 {
        return Err(freeze_refusal(
            "reanchor_feet: animal clips plant through the L7 animal lane, not the humanoid re-anchor"
                .to_string(),
        ));
    }
    if rig.animal || rig.joints.len() != 19 {
        return Err(freeze_refusal(format!(
            "reanchor_feet: the rig carries {} joints (animal: {}); the re-anchor is defined over the 19-joint humanoid rig",
            rig.joints.len(),
            rig.animal
        )));
    }
    if !rig.height.is_finite() || rig.height <= 0.0 {
        return Err(freeze_refusal(format!(
            "reanchor_feet: rig height {} is not positive and finite",
            rig.height
        )));
    }
    if clip.frames.is_empty() {
        return Err(freeze_refusal(
            "reanchor_feet: the clip carries no frames".to_string(),
        ));
    }
    let height = rig.height;
    let total = clip.frames.len();
    let solved: Vec<Vec<Point>> = clip
        .frames
        .iter()
        .map(|pose| solve(&rig.joints, &thaw_pose(pose), height))
        .collect();
    let plan = reanchor_plan(clip, rig, &solved)?;
    let mut frames_adjusted = 0_usize;
    let mut max_correction_milli = 0_i32;
    for (index, pose) in clip.frames.iter_mut().enumerate() {
        let correction = plan.corrections[index];
        if correction != 0 {
            pose.root[1] += correction;
            frames_adjusted += 1;
            max_correction_milli = max_correction_milli.max(correction.abs());
        }
    }
    // Measure what the pass bought: re-solve and take the worst
    // remaining distance from any plant run's anchor.
    let mut max_drift_after = 0.0_f64;
    for (index, pose) in clip.frames.iter().enumerate() {
        if let (Some(joint), Some(anchor)) = (plan.support[index], plan.anchors[index]) {
            let points = solve(&rig.joints, &thaw_pose(pose), height);
            max_drift_after = max_drift_after.max((points[joint].y - anchor).abs());
        }
    }
    Ok(ReanchorReport {
        frames_total: total,
        frames_planted: plan.frames_planted,
        frames_adjusted,
        max_correction_milli,
        max_offset_before: plan.max_offset_before,
        max_drift_after,
    })
}

/// The re-anchor's plan, computed in full before any frame is
/// touched — so a refusal leaves the clip exactly as it was.
struct ReanchorPlan {
    /// Per frame: the support ankle (13 or 17) when planted.
    support: Vec<Option<usize>>,
    /// Per frame: its plant run's anchor height, when planted.
    anchors: Vec<Option<f64>>,
    /// Per frame: the root correction to apply, in milli-units.
    corrections: Vec<i32>,
    frames_planted: usize,
    max_offset_before: f64,
}

fn reanchor_plan(
    clip: &FrozenClip,
    rig: &RigData,
    solved: &[Vec<Point>],
) -> CoreResult<ReanchorPlan> {
    let height = rig.height;
    let total = clip.frames.len();
    let ground = |joint: usize| rig.joints[joint].y + rig.ankle_shift;
    let band = PLANT_BAND * height;
    // Per frame: the support ankle (13 or 17) when planted — the
    // planted ankle nearest its ground line.
    let mut support: Vec<Option<usize>> = vec![None; total];
    let mut max_offset_before = 0.0_f64;
    for (frame, points) in solved.iter().enumerate() {
        let mut best: Option<(usize, f64)> = None;
        for joint in [13_usize, 17] {
            let offset = ground(joint) - points[joint].y;
            if offset.abs() <= band && best.is_none_or(|(_, o)| offset.abs() < o.abs()) {
                best = Some((joint, offset));
            }
        }
        if let Some((joint, offset)) = best {
            support[frame] = Some(joint);
            max_offset_before = max_offset_before.max(offset.abs());
        }
    }
    // Plant runs: maximal spans sharing one support ankle. The
    // anchor is the support ankle's solved height at the run's
    // first frame.
    #[allow(clippy::cast_possible_truncation)] // ROOT_BOUND is a small whole number by definition
    let root_bound_milli = (ROOT_BOUND * MILLIS_PER) as i64;
    let mut corrections: Vec<i32> = vec![0; total];
    let mut anchors: Vec<Option<f64>> = vec![None; total];
    let mut frames_planted = 0_usize;
    let mut frame = 0_usize;
    while frame < total {
        let Some(joint) = support[frame] else {
            frame += 1;
            continue;
        };
        let anchor = solved[frame][joint].y;
        let mut run = frame;
        while run < total && support[run] == Some(joint) {
            anchors[run] = Some(anchor);
            frames_planted += 1;
            let delta_milli = ((anchor - solved[run][joint].y) / height * MILLIS_PER).round();
            if delta_milli.abs() > f64::from(REANCHOR_MAX_MILLI) {
                return Err(freeze_refusal(format!(
                    "reanchor_feet: frame {run} needs a {delta_milli:.0} milli-unit root correction, past the ±{REANCHOR_MAX_MILLI} pelvis bound"
                )));
            }
            #[allow(clippy::cast_possible_truncation)] // bounded by the refusal above
            let delta_milli = delta_milli as i32;
            let corrected = i64::from(clip.frames[run].root[1]) + i64::from(delta_milli);
            if corrected.abs() > root_bound_milli {
                return Err(freeze_refusal(format!(
                    "reanchor_feet: frame {run}'s corrected root {corrected} milli-units lies outside the frozen root bound"
                )));
            }
            corrections[run] = delta_milli;
            run += 1;
        }
        frame = run;
    }
    Ok(ReanchorPlan {
        support,
        anchors,
        corrections,
        frames_planted,
        max_offset_before,
    })
}

/// The canonical value of a frozen pose: one integer array in
/// candidate channel order.
fn pose_value(pose: &FrozenPose) -> Value {
    let ints: Vec<i32> = thaw_pose_integers(pose);
    Value::Arr(ints.into_iter().map(|v| Value::Num(f64::from(v))).collect())
}

/// The integer channel vector of a frozen pose, in candidate
/// channel order (extension slots in their candidate positions).
fn thaw_pose_integers(pose: &FrozenPose) -> Vec<i32> {
    let mut out: Vec<i32> = Vec::with_capacity(pose.ext.channel_count());
    out.push(pose.root[0]);
    out.push(pose.root[1]);
    out.extend(pose.joints.iter());
    out.push(pose.torso);
    out.push(pose.phase);
    match pose.ext {
        PoseExt::None => {}
        PoseExt::Prop(milli) => out.push(milli),
        PoseExt::Stride { prop, stride } => {
            out.push(prop);
            out.push(stride);
        }
        PoseExt::Cel { prop, stride, cel } => {
            out.push(prop);
            out.push(stride);
            out.push(i32::from(cel));
        }
        PoseExt::AnimalTail(tail) => out.extend(tail.iter()),
    }
    out
}

/// A window count as a JSON number. Counts are bounded by
/// [`FRAMES_MAX`] (3600), far inside `f64`'s exact-integer range,
/// so the conversion is exact.
#[allow(clippy::cast_precision_loss)]
fn count_value(count: usize) -> Value {
    Value::Num(count as f64)
}

/// The canonical `sprite-motion/1` value of a frozen clip, without
/// the freeze block. Keys are sorted; this value's compact bytes
/// are what the spec hash covers.
#[must_use]
pub fn frozen_value(clip: &FrozenClip) -> Value {
    let mut pairs: Vec<(String, Value)> = vec![
        ("blend".to_string(), count_value(clip.blend)),
        ("end".to_string(), count_value(clip.end)),
        (
            "ext".to_string(),
            Value::Str(
                clip.frames
                    .first()
                    .map_or("none", |pose| pose.ext.tag())
                    .to_string(),
            ),
        ),
        (
            "format".to_string(),
            Value::Str("sprite-motion/1".to_string()),
        ),
        (
            "fps_milli".to_string(),
            Value::Num(f64::from(clip.fps_milli)),
        ),
        (
            "frames".to_string(),
            Value::Arr(clip.frames.iter().map(pose_value).collect()),
        ),
        ("kind".to_string(), Value::Str(clip.kind.tag().to_string())),
        ("name".to_string(), Value::Str(clip.name.clone())),
        (
            "quantum".to_string(),
            Value::Obj(vec![
                ("angle".to_string(), Value::Str("milliradian".to_string())),
                ("root".to_string(), Value::Str("milliunit".to_string())),
            ]),
        ),
        ("source".to_string(), Value::Str(clip.source.tag())),
        ("start".to_string(), count_value(clip.start)),
    ];
    pairs.sort_by(|a, b| a.0.cmp(&b.0));
    Value::Obj(pairs)
}

/// The spec hash of a frozen clip: lowercase hex SHA-256 of the
/// canonical bytes of [`frozen_value`].
#[must_use]
pub fn frozen_hash(clip: &FrozenClip) -> String {
    let bytes = json::write_compact(&frozen_value(clip));
    sha256::hex(&sha256::sha256(bytes.as_bytes()))
}

/// The full frozen document value: [`frozen_value`] plus the
/// freeze block. Following the `torogao-motion-clip/2` discipline,
/// the freeze block's hash covers the canonical form without the
/// freeze block itself.
#[must_use]
pub fn frozen_document_value(clip: &FrozenClip) -> Value {
    let Value::Obj(mut pairs) = frozen_value(clip) else {
        unreachable!("frozen_value always builds an object");
    };
    pairs.push((
        "freeze".to_string(),
        Value::Obj(vec![("sha256".to_string(), Value::Str(frozen_hash(clip)))]),
    ));
    pairs.sort_by(|a, b| a.0.cmp(&b.0));
    Value::Obj(pairs)
}

/// The frozen document as canonical compact bytes. Identical
/// frozen clips produce identical bytes on every run and platform.
#[must_use]
pub fn freeze_document(clip: &FrozenClip) -> String {
    json::write_compact(&frozen_document_value(clip))
}

/// Read an integer field of a frozen document value: a JSON number
/// with an integral value inside the `i32` range. The comparisons
/// are exactness checks — a frozen integer must be integral, not
/// approximately so — and the final conversion is bounded by the
/// range check above it.
#[allow(clippy::float_cmp, clippy::cast_possible_truncation)]
fn int_field(value: &Value, field: &str) -> CoreResult<i32> {
    let number = value
        .as_f64()
        .ok_or_else(|| freeze_refusal(format!("{field} must be a number")))?;
    if number != number.trunc() || number.abs() > f64::from(i32::MAX) {
        return Err(freeze_refusal(format!(
            "{field} must be an integer inside the i32 range"
        )));
    }
    Ok(number as i32)
}

/// Parse one frozen pose from its integer channel array, under the
/// clip's declared extension.
fn pose_from_ints(ints: &[i32], ext: PoseExt, index: usize) -> CoreResult<FrozenPose> {
    if ints.len() != ext.channel_count() {
        return Err(freeze_refusal(format!(
            "frame {index} has {} channels, expected {} for ext `{}`",
            ints.len(),
            ext.channel_count(),
            ext.tag()
        )));
    }
    let angle = |slot: usize| -> CoreResult<MilliRad> {
        let milli = ints[slot];
        if milli.abs() > ANGLE_MILLI_MAX {
            return Err(freeze_refusal(format!(
                "angle channel {slot} of frame {index} lies outside the \
                 milliradian circle"
            )));
        }
        Ok(milli)
    };
    let root = |slot: usize| -> CoreResult<MilliUnit> {
        let milli = ints[slot];
        if milli.abs() > 4000 {
            return Err(freeze_refusal(format!(
                "root channel {slot} of frame {index} lies outside the \
                 frozen root bound"
            )));
        }
        Ok(milli)
    };
    let mut joints = [0; 17];
    for (slot, channel) in (2..=18).enumerate() {
        joints[slot] = angle(channel)?;
    }
    let stride_int = |slot: usize| -> CoreResult<MilliUnit> {
        let milli = ints[slot];
        if !(0..=1000).contains(&milli) {
            return Err(freeze_refusal(format!(
                "stride channel of frame {index} lies outside [0, 1000] milli-units"
            )));
        }
        Ok(milli)
    };
    let ext_value = match ext {
        PoseExt::None => PoseExt::None,
        PoseExt::Prop(_) => PoseExt::Prop(angle(21)?),
        PoseExt::Stride { .. } => PoseExt::Stride {
            prop: angle(21)?,
            stride: stride_int(22)?,
        },
        PoseExt::Cel { .. } => {
            let id = ints[23];
            let cel = u16::try_from(id).map_err(|_| {
                freeze_refusal(format!(
                    "cel id of frame {index} lies outside the u16 range"
                ))
            })?;
            PoseExt::Cel {
                prop: angle(21)?,
                stride: stride_int(22)?,
                cel,
            }
        }
        PoseExt::AnimalTail(_) => {
            PoseExt::AnimalTail([angle(21)?, angle(22)?, angle(23)?, angle(24)?])
        }
    };
    Ok(FrozenPose {
        root: [root(0)?, root(1)?],
        joints,
        torso: angle(19)?,
        phase: angle(20)?,
        ext: ext_value,
    })
}

/// Parse and validate a frozen clip from a document value (with or
/// without the freeze block). When the freeze block is present its
/// hash must reproduce from the canonical form; a mismatch is
/// refused. Every structural and range rule of the frozen form is
/// re-validated here: the frozen form must pass its own validation.
///
/// # Errors
///
/// Returns `CoreError::Freeze` naming the first violated rule, or
/// the freeze-hash mismatch when a stamped document was altered.
pub fn frozen_from_value(value: &Value) -> CoreResult<FrozenClip> {
    let shape = |field: &str| freeze_refusal(format!("frozen document: {field}"));
    let format = value
        .get("format")
        .and_then(Value::as_str)
        .ok_or_else(|| shape("format must be the string sprite-motion/1"))?;
    if format != "sprite-motion/1" {
        return Err(freeze_refusal(format!(
            "unsupported format `{format}`, expected sprite-motion/1"
        )));
    }
    let kind = RigKind::from_tag(
        value
            .get("kind")
            .and_then(Value::as_str)
            .ok_or_else(|| shape("kind must be a string"))?,
    )?;
    let ext = match value.get("ext").and_then(Value::as_str) {
        Some("none") => PoseExt::None,
        Some("prop") => PoseExt::Prop(0),
        Some("stride") => PoseExt::Stride { prop: 0, stride: 0 },
        Some("cel") => PoseExt::Cel {
            prop: 0,
            stride: 0,
            cel: 0,
        },
        Some("animal-tail") => PoseExt::AnimalTail([0; 4]),
        _ => return Err(shape("ext must name a known extension")),
    };
    if (kind == RigKind::Animal23) != matches!(ext, PoseExt::AnimalTail(_)) {
        return Err(freeze_refusal(
            "kind and ext disagree on the animal layout".to_string(),
        ));
    }
    let name = value
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| shape("name must be a string"))?
        .to_string();
    let source = ClipSource::from_tag(
        value
            .get("source")
            .and_then(Value::as_str)
            .ok_or_else(|| shape("source must be a string"))?,
    )?;
    let fps_milli = int_field(
        value
            .get("fps_milli")
            .ok_or_else(|| shape("fps_milli missing"))?,
        "fps_milli",
    )?;
    if !(1..=FPS_MILLI_MAX).contains(&fps_milli) {
        return Err(freeze_refusal(
            "fps_milli lies outside [1, 240000]".to_string(),
        ));
    }
    let frames = frozen_frames(value, ext)?;
    let (start, end, blend) = frozen_window(value, frames.len())?;
    let clip = FrozenClip {
        name,
        source,
        kind,
        fps_milli,
        frames,
        start,
        end,
        blend,
    };
    if let Some(freeze) = value.get("freeze") {
        let recorded = freeze
            .get("sha256")
            .and_then(Value::as_str)
            .ok_or_else(|| shape("freeze.sha256 must be a string"))?;
        let computed = frozen_hash(&clip);
        if recorded != computed {
            return Err(freeze_refusal(format!(
                "freeze hash mismatch: recorded {recorded}, computed {computed}"
            )));
        }
    }
    Ok(clip)
}

/// Parse the `frames` array of a frozen document into validated
/// frozen poses under the document's declared extension.
fn frozen_frames(value: &Value, ext: PoseExt) -> CoreResult<Vec<FrozenPose>> {
    let frames_value = value
        .get("frames")
        .and_then(Value::as_arr)
        .ok_or_else(|| freeze_refusal("frozen document: frames must be an array".to_string()))?;
    if frames_value.is_empty() {
        return Err(freeze_refusal("clip has no frames".to_string()));
    }
    if frames_value.len() > FRAMES_MAX {
        return Err(freeze_refusal(format!(
            "clip exceeds the {FRAMES_MAX}-frame cap"
        )));
    }
    let mut frames = Vec::with_capacity(frames_value.len());
    for (index, frame_value) in frames_value.iter().enumerate() {
        let channels = frame_value.as_arr().ok_or_else(|| {
            freeze_refusal("frozen document: each frame must be an array of integers".to_string())
        })?;
        let mut ints = Vec::with_capacity(channels.len());
        for channel in channels {
            ints.push(int_field(channel, "frame channel")?);
        }
        frames.push(pose_from_ints(&ints, ext, index)?);
    }
    Ok(frames)
}

/// Parse and validate the trim window (`start`, `end`, `blend`) of
/// a frozen document against its frame count.
fn frozen_window(value: &Value, frame_count: usize) -> CoreResult<(usize, usize, usize)> {
    let count = |key: &str| -> CoreResult<usize> {
        let raw = int_field(
            value.get(key).ok_or_else(|| {
                freeze_refusal("frozen document: window field missing".to_string())
            })?,
            key,
        )?;
        usize::try_from(raw).map_err(|_| freeze_refusal(format!("{key} must be non-negative")))
    };
    let start = count("start")?;
    let end = count("end")?;
    let blend = count("blend")?;
    if start > end || end >= frame_count {
        return Err(freeze_refusal(
            "trim window lies outside the frames".to_string(),
        ));
    }
    let window = end - start + 1;
    if blend > window / 2 {
        return Err(freeze_refusal(
            "blend exceeds half the trim window".to_string(),
        ));
    }
    Ok((start, end, blend))
}

/// Parse a frozen document (JSON text) into a validated frozen
/// clip. See [`frozen_from_value`] for the rules enforced.
///
/// # Errors
///
/// Returns `CoreError::Json` for malformed JSON and
/// `CoreError::Freeze` for a document that fails validation.
pub fn parse_frozen(text: &str) -> CoreResult<FrozenClip> {
    let value = json::parse(text)?;
    frozen_from_value(&value)
}
