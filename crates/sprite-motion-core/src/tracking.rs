//! Pose-tracking integration: frozen landmark samples in, filtered
//! poses out. (SPEC-RE §§2–4.)
//!
//! Doctrine fit: this module consumes *frozen* landmark data (recorded
//! samples), never a live camera or model. A pose model enters the
//! estate only through the estate's own gated intake; this lane carries
//! no model. The solver's output is ordinary pose data that freezes
//! into clips.

use crate::dynamics::{DEFAULT_FEEL, Dynamics};
use crate::geom::{Point, angle, clamp, distance, wrap};
use crate::pose::{Clip, PARENTS, Pose, rest, solve};
use crate::rig::RigData;
use crate::{CoreError, CoreResult};

/// A landmark in normalised image coordinates with a visibility score.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Landmark {
    pub x: f64,
    pub y: f64,
    pub visibility: Option<f64>,
}

/// A solver point: a position in picture-height units plus a score.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Key {
    pub x: f64,
    pub y: f64,
    pub score: f64,
}

impl Key {
    fn point(&self) -> Point {
        Point::new(self.x, self.y)
    }
}

/// One tracked sample: the 19 solver points, the raw 33 landmarks (in
/// picture-height units), and the head tilt when measurable.
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    pub points: Vec<Key>,
    pub landmarks: Vec<Key>,
    pub tilt: Option<f64>,
}

/// Limb bones driven directly by the solver, in solve order.
pub const BONES: [usize; 12] = [4, 5, 6, 8, 9, 10, 12, 13, 14, 16, 17, 18];

/// Convert 33 normalised landmarks into a solver sample. Coordinates
/// are solved in units of picture height (`x' = x * aspect`) to avoid
/// aspect skew. `mirror` flips x before conversion and swaps the side
/// pairing, for selfie-camera intake.
///
/// # Panics
/// Panics when `marks` does not hold exactly 33 landmarks. Callers
/// with untrusted input validate the count first —
/// [`track_frames`] does, and refuses by name instead.
#[must_use]
#[allow(clippy::cast_precision_loss)] // landmark means divide small counts; the counts are exact in f64
pub fn read_pose(marks: &[Landmark], aspect: f64, mirror: bool) -> Sample {
    assert_eq!(marks.len(), 33, "read_pose requires the 33-landmark set");
    let landmarks: Vec<Key> = marks
        .iter()
        .map(|l| Key {
            x: (if mirror { 1.0 - l.x } else { l.x }) * aspect,
            y: l.y,
            score: l.visibility.unwrap_or(1.0),
        })
        .collect();
    let side = |index: usize| -> Key {
        if mirror {
            landmarks[index]
        } else if index % 2 == 1 {
            landmarks[index + 1]
        } else {
            landmarks[index - 1]
        }
    };
    let mean = |items: &[Key]| -> Key {
        let n = items.len() as f64;
        Key {
            x: items.iter().map(|q| q.x).sum::<f64>() / n,
            y: items.iter().map(|q| q.y).sum::<f64>() / n,
            score: items.iter().map(|q| q.score).sum::<f64>() / n,
        }
    };
    let center = |a: Key, b: Key| -> Key {
        let m = mean(&[a, b]);
        Key {
            score: a.score.min(b.score),
            ..m
        }
    };
    // The eye indices are consecutive per side, unlike the body pairs.
    let left_eye = if mirror {
        mean(&landmarks[1..4])
    } else {
        mean(&landmarks[4..7])
    };
    let right_eye = if mirror {
        mean(&landmarks[4..7])
    } else {
        mean(&landmarks[1..4])
    };
    let face = mean(&[
        landmarks[0],
        left_eye,
        right_eye,
        side(7),
        side(8),
        side(9),
        side(10),
    ]);
    let tilt = if distance(left_eye.point(), right_eye.point()) > 0.008
        && left_eye.score.min(right_eye.score) > 0.4
    {
        Some(clamp(
            wrap(angle(left_eye.point(), right_eye.point()) * 2.0) / 2.0,
            -1.0,
            1.0,
        ))
    } else {
        None
    };
    let hand = |i: usize| mean(&[side(i), side(i + 2), side(i + 4)]);
    // The ankle is double-weighted: it is the stable end of the leg.
    let foot = |i: usize| mean(&[side(i), side(i), side(i + 2)]);
    let points = vec![
        center(side(23), side(24)),
        center(side(11), side(12)),
        face,
        side(11),
        side(13),
        side(15),
        hand(17),
        side(12),
        side(14),
        side(16),
        hand(18),
        side(23),
        side(25),
        foot(27),
        side(31),
        side(24),
        side(26),
        foot(28),
        side(32),
    ];
    Sample {
        points,
        landmarks,
        tilt,
    }
}

/// The number of landmarks in one tracked frame (the pose
/// topology [`read_pose`] consumes).
pub const LANDMARKS_PER_FRAME: usize = 33;

/// Track a whole landmark sequence into a candidate clip: the
/// offline form of the live loop. Each frame is read through
/// [`read_pose`] (non-mirrored), applied to a fresh
/// [`MotionSolver`], and rendered through the solver's dynamics at
/// `t + 1000 / fps` — the same one-frame lookahead the live loop
/// uses — so the offline and live paths cannot drift apart. The
/// clip is ordinary candidate motion carrying the freeze's
/// recorded-sequence provenance tag (`video`); it ships only by
/// freezing.
///
/// Fixtures only: the frames are recorded landmark data. No pose
/// model is downloaded or loaded anywhere in this lane; the
/// detection route is ruled at L5.
///
/// Refusals are by name, never a panic or a silent drop:
/// - an empty sequence;
/// - a frame whose landmark count is not [`LANDMARKS_PER_FRAME`]
///   ([`read_pose`] asserts the count, so it is validated first);
/// - a non-finite landmark coordinate or visibility;
/// - an `fps` outside (0, 240], or a non-positive/non-finite
///   `aspect`.
///
/// # Errors
/// Returns [`CoreError::Shape`] naming the first violation found.
#[allow(clippy::too_many_arguments)] // one flat option set, mirroring MotionSolver::apply's own shape
pub fn track_frames(
    rig: &RigData,
    frames: &[Vec<Landmark>],
    fps: f64,
    name: &str,
    aspect: f64,
    smooth: f64,
    threshold: f64,
) -> CoreResult<Clip> {
    if frames.is_empty() {
        return Err(CoreError::Shape(
            "track_frames: the landmark sequence is empty".to_string(),
        ));
    }
    if !fps.is_finite() || fps <= 0.0 || fps > 240.0 {
        return Err(CoreError::Shape(format!(
            "track_frames: fps {fps} lies outside (0, 240]"
        )));
    }
    if !aspect.is_finite() || aspect <= 0.0 {
        return Err(CoreError::Shape(format!(
            "track_frames: aspect {aspect} is not a positive finite number"
        )));
    }
    for (index, frame) in frames.iter().enumerate() {
        if frame.len() != LANDMARKS_PER_FRAME {
            return Err(CoreError::Shape(format!(
                "track_frames: frame {index} carries {} landmarks, expected {LANDMARKS_PER_FRAME}",
                frame.len()
            )));
        }
        for (landmark, mark) in frame.iter().enumerate() {
            if !mark.x.is_finite() || !mark.y.is_finite() {
                return Err(CoreError::Shape(format!(
                    "track_frames: frame {index} landmark {landmark} is not finite"
                )));
            }
            if let Some(visibility) = mark.visibility
                && !visibility.is_finite()
            {
                return Err(CoreError::Shape(format!(
                    "track_frames: frame {index} landmark {landmark} has non-finite visibility"
                )));
            }
        }
    }
    let mut solver = MotionSolver::default();
    let step_ms = 1000.0 / fps;
    let mut poses: Vec<Pose> = Vec::with_capacity(frames.len());
    for (index, frame) in frames.iter().enumerate() {
        #[allow(clippy::cast_precision_loss)] // frame counts are far inside f64's exact range
        let t = index as f64 * step_ms;
        let sample = read_pose(frame, aspect, false);
        solver.apply(&sample, rig, smooth, threshold, t);
        poses.push(solver.dynamics.render(t + step_ms, DEFAULT_FEEL, false));
    }
    let last = poses.len() - 1;
    Ok(Clip {
        source: Some("video".to_string()),
        name: name.to_string(),
        fps,
        frames: poses,
        start: 0,
        end: last,
        blend: 0,
    })
}

/// One-Euro filter over one channel (SPEC-RE §4.2). The cutoff rises
/// with estimated velocity and with residual travel past a noise floor;
/// the resulting step is clamped to `limit * dt` once, after smoothing.
/// A one-frame angular reversal larger than 1.4 rad is held as a
/// suspected landmark swap until the next sample corroborates it
/// (within 0.85 rad of the pending value).
#[derive(Debug, Clone)]
pub struct OneEuro {
    value: Option<f64>,
    raw: f64,
    pending: Option<f64>,
    velocity: f64,
    time: f64,
}

impl Default for OneEuro {
    fn default() -> Self {
        OneEuro {
            value: None,
            raw: 0.0,
            pending: None,
            velocity: 0.0,
            time: 0.0,
        }
    }
}

impl OneEuro {
    /// Filter one sample. `t` is milliseconds; `strength` is the
    /// smoothing amount in `[0, 1]` (0 = pass-through, still
    /// step-limited); `angular` selects wrap-aware deltas and the
    /// angular noise/cutoff constants; `limit` is the speed limit in
    /// units per second.
    pub fn filter(&mut self, v: f64, t: f64, strength: f64, angular: bool, limit: f64) -> f64 {
        if self.value.is_none() {
            self.raw = v;
            self.value = Some(v);
            self.time = t;
            return v;
        }
        let value = self.value.unwrap_or(0.0);
        let dt = clamp((t - self.time) / 1000.0, 1.0 / 240.0, 0.1);
        let alpha = |hz: f64| 1.0 / (1.0 + 1.0 / (2.0 * std::f64::consts::PI * hz * dt));
        let delta = |a: f64, b: f64| if angular { wrap(a - b) } else { a - b };
        if angular && strength > 0.0 && delta(v, self.raw).abs() > 1.4 {
            match self.pending {
                Some(p) if delta(v, p).abs() <= 0.85 => {}
                _ => {
                    self.pending = Some(v);
                    self.time = t;
                    return value;
                }
            }
        }
        self.pending = None;
        let change = delta(v, value);
        let speed = clamp(delta(v, self.raw) / dt, -limit, limit);
        self.velocity += alpha(3.5) * (speed - self.velocity);
        let noise = if angular { 0.032 } else { 0.006 };
        let travel = (change.abs() - noise).max(0.0);
        let cutoff = 0.85
            + 14.0 * (1.0 - strength).powi(3)
            + (1.3 - strength * 0.7)
                * ((if angular { 2.9 } else { 14.0 }) * self.velocity.abs()
                    + (if angular { 30.0 } else { 100.0 }) * travel);
        let step = if strength == 0.0 {
            change
        } else {
            change * alpha(cutoff)
        };
        let new_value = value + clamp(step, -limit * dt, limit * dt);
        self.value = Some(new_value);
        self.raw = v;
        self.time = t;
        new_value
    }
}

/// Inclination of a pair, independent of which side faces the camera.
fn slope(a: Key, b: Key) -> f64 {
    wrap(2.0 * angle(a.point(), b.point())) / 2.0
}

/// Calibration stance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CalibrationMode {
    T,
    A,
}

/// The motion solver: holds the filtered pose, the calibration, and
/// the dynamics layer. Feed it samples; read poses from
/// [`MotionSolver::apply`] (filtered) and [`Dynamics::render`]
/// (felt) exactly as the live loop does.
#[derive(Debug, Clone)]
pub struct MotionSolver {
    pub dynamics: Dynamics,
    pub shoulders: f64,
    pub hips: f64,
    pub foot_angle: Vec<Option<f64>>,
    pub pose: Pose,
    pub seen: f64,
    pub origin: Option<Point>,
    pub scale: f64,
    pub floor: Option<f64>,
    pub lengths: Vec<f64>,
    pub filters: Vec<OneEuro>,
    pub calibration: Option<CalibrationMode>,
    pub lean: f64,
    pub tilt: f64,
}

impl Default for MotionSolver {
    fn default() -> Self {
        MotionSolver {
            dynamics: Dynamics::default(),
            shoulders: 0.0,
            hips: 0.0,
            foot_angle: vec![None; 19],
            pose: rest(),
            seen: 0.0,
            origin: None,
            scale: 1.0,
            floor: None,
            lengths: Vec::new(),
            filters: (0..21).map(|_| OneEuro::default()).collect(),
            calibration: None,
            lean: 0.0,
            tilt: 0.0,
        }
    }
}

impl MotionSolver {
    /// Calibrate from a (possibly averaged) sample. With a `mode`, the
    /// full calibration is stored (scale from torso + legs + head span,
    /// shoulder/hip rolls, foot angles, lean, tilt); without one, only
    /// origin, lengths, and a torso-derived scale are stored.
    pub fn calibrate(&mut self, s: &Sample, mode: Option<CalibrationMode>) {
        let q = &s.points;
        self.origin = Some(q[0].point());
        self.calibration = mode;
        self.lengths = q
            .iter()
            .enumerate()
            .map(|(i, a)| distance(a.point(), q[PARENTS[i]].point()))
            .collect();
        let torso = self.lengths[1];
        let legs =
            (self.lengths[12] + self.lengths[13] + self.lengths[16] + self.lengths[17]) / 2.0;
        self.scale = if mode.is_some() {
            (torso + legs + distance(q[1].point(), q[2].point()) * 1.6).max(0.08)
        } else {
            (torso / 0.29).max(0.08)
        };
        self.floor = if q[13].score.min(q[17].score) > 0.45 {
            Some(q[13].y.max(q[17].y))
        } else {
            None
        };
        self.dynamics = Dynamics::default();
        self.shoulders = if mode.is_some() {
            slope(q[3], q[7])
        } else {
            0.0
        };
        self.hips = if mode.is_some() {
            slope(q[11], q[15])
        } else {
            0.0
        };
        self.foot_angle = vec![None; 19];
        for i in [14usize, 18] {
            let grounded = match self.floor {
                Some(floor) => (floor - q[i - 1].y).abs() < 0.028 * self.scale,
                None => false,
            };
            if (mode.is_some() || grounded) && q[i].score >= 0.5 && self.lengths[i] > 0.008 {
                self.foot_angle[i] = Some(angle(q[i - 1].point(), q[i].point()));
            }
        }
        self.lean = if mode.is_some() {
            clamp(
                wrap(angle(q[0].point(), q[1].point()) + std::f64::consts::FRAC_PI_2),
                -0.22,
                0.22,
            )
        } else {
            0.0
        };
        self.tilt = if mode.is_some() {
            s.tilt.unwrap_or(0.0)
        } else {
            0.0
        };
        self.filters = (0..21).map(|_| OneEuro::default()).collect();
    }

    /// Apply one sample at time `t` (ms), returning the filtered pose.
    /// When the neck or pelvis is below `threshold`, or the neck–pelvis
    /// distance collapses, the previous pose is held unchanged (the
    /// occlusion policy) and dynamics are not measured.
    #[allow(clippy::many_single_char_names)] // solver points keep their one-letter names (q, r, p)
    pub fn apply(
        &mut self,
        sample: &Sample,
        rig: &RigData,
        smooth: f64,
        threshold: f64,
        t: f64,
    ) -> Pose {
        let q = &sample.points;
        let r = &rig.joints;
        let base = q[0];
        let neck = q[1];
        if neck.score.min(base.score) < threshold || distance(neck.point(), base.point()) < 0.023 {
            return self.pose.clone();
        }
        if self.origin.is_none() {
            self.calibrate(sample, None);
        }
        let origin = self.origin.unwrap_or(Point::new(0.0, 0.0));
        let mut p = self.pose.clone();
        // Root x.
        let root_x = clamp((base.x - origin.x) / self.scale, -0.29, 0.29);
        p[0] = self.filters[0].filter(root_x, t, smooth, false, 1.7);
        // Torso.
        let torso = clamp(
            wrap(angle(base.point(), neck.point()) + std::f64::consts::FRAC_PI_2) - self.lean,
            -1.3,
            1.3,
        );
        p[19] = self.filters[19].filter(torso, t, smooth, true, 6.0);
        // Shoulder and pelvic roll, relative to the spine.
        for i in [3usize, 11] {
            let a = q[i];
            let b = q[i + 4];
            if a.score.min(b.score) < threshold
                || distance(a.point(), b.point()) < 0.053 * self.scale
            {
                continue;
            }
            let roll = slope(a, b) - if i == 3 { self.shoulders } else { self.hips };
            let bound = if i == 3 { 0.53 } else { 0.42 };
            let offset = clamp(wrap(2.0 * (roll - p[19])) / 2.0, -bound, bound);
            let v = self.filters[i].filter(offset * 0.88, t, smooth, true, 5.0);
            p[i] = v;
            p[i + 4] = v;
        }
        // Head.
        if q[2].score >= threshold {
            let head = wrap(angle(neck.point(), q[2].point()) + std::f64::consts::FRAC_PI_2);
            let target = match sample.tilt {
                None => head,
                Some(tilt) => 0.7 * (tilt - self.tilt) + 0.3 * head,
            };
            p[2] = self.filters[2].filter(clamp(target, -1.0, 1.0), t, smooth, true, 7.0);
        }
        // Limb bones.
        for &i in &BONES {
            let j = PARENTS[i];
            let len = distance(q[i].point(), q[j].point());
            if q[i].score.min(q[j].score) < threshold || len < 0.004 {
                continue;
            }
            // A calibrated bone that has all but disappeared in
            // projection is foreshortened or occluded. Hold it.
            if self.calibration.is_some()
                && (len < self.lengths[i] * 0.17 || len > self.lengths[i] * 2.65)
            {
                continue;
            }
            let turn = wrap(angle(q[j].point(), q[i].point()) - angle(r[j], r[i]));
            let parent = p[j] + rig.offsets[j];
            let target = if i == 14 || i == 18 {
                match self.foot_angle[i] {
                    None => clamp(turn, -0.85, 0.85),
                    Some(fa) => clamp(wrap(angle(q[j].point(), q[i].point()) - fa), -0.85, 0.85),
                }
            } else if i == 6 || i == 10 {
                parent + clamp(wrap(turn - parent), -0.8, 0.8)
            } else {
                turn
            };
            let speed = if i % 4 == 2 { 9.0 } else { 15.0 };
            let v = wrap(target - rig.offsets[i]);
            p[i] = self.filters[i].filter(v, t, smooth, true, speed);
        }
        // Root y: reconstructed through FK so the lower solved ankle
        // meets the floor, corrected by measured ankle travel.
        let mut height = (base.y - origin.y) / self.scale;
        if q[13].score.min(q[17].score) >= threshold {
            let feet = q[13].y.max(q[17].y);
            if self.floor.is_none() {
                self.floor = Some(feet);
            }
            let floor = self.floor.unwrap_or(feet);
            let mut probe = p.clone();
            probe[1] = 0.0;
            let bent: Vec<Point> = {
                let with_offsets: Pose = probe
                    .iter()
                    .enumerate()
                    .map(|(i, v)| v + if i < 19 { rig.offsets[i] } else { 0.0 })
                    .collect();
                solve(r, &with_offsets, rig.height)
            };
            height = (rig.ankle_shift - (bent[13].y - r[13].y).max(bent[17].y - r[17].y))
                / rig.height
                + ((feet - floor + 0.012) / self.scale).min(0.0);
        }
        p[1] = self.filters[1].filter(clamp(height, -0.32, 0.22), t, smooth, false, 2.3);
        p[20] = t * 0.004;
        self.dynamics
            .measure(&p, t, q, rig, self.floor, self.scale, threshold);
        self.seen = t;
        self.pose.clone_from(&p);
        p
    }
}

/// Calibration guidance: what the performer must fix before samples
/// count, evaluated in order. (SPEC-RE §2.1.)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Guidance {
    /// A required landmark is missing or out of frame.
    StepBack,
    /// T-pose: wrists not level with shoulders.
    ArmsLevel,
    /// A-pose: arms not lowered diagonally.
    ArmsDiagonal,
    /// The performer moved against the first retained sample.
    HoldStill,
    /// Nothing to fix.
    Ready,
}

/// Evaluate the guidance rules for one sample. `aspect` is the frame
/// width/height; `first` is the first retained sample's points, when
/// the stillness check applies.
#[must_use]
pub fn guidance(
    points: Option<&[Key]>,
    mode: CalibrationMode,
    threshold: f64,
    aspect: f64,
    first: Option<&[Key]>,
) -> Guidance {
    let Some(q) = points else {
        return Guidance::StepBack;
    };
    for &i in &[0usize, 1, 2, 3, 4, 5, 7, 8, 9, 11, 12, 13, 15, 16, 17] {
        let p = q[i];
        if p.score < threshold || p.y > 1.0 || p.y < 0.0 || p.x < 0.0 || p.x > aspect {
            return Guidance::StepBack;
        }
    }
    for &i in &[5usize, 9] {
        let a = q[i - 2];
        let b = q[i];
        let dy = (b.y - a.y) / distance(a.point(), b.point()).max(0.001);
        let bad = match mode {
            CalibrationMode::T => dy.abs() > 0.31,
            CalibrationMode::A => !(0.38..=0.92).contains(&dy),
        };
        if bad || (b.x - a.x).abs() < 0.05 || (b.x - a.x) * (if i == 5 { -1.0 } else { 1.0 }) < 0.0
        {
            return match mode {
                CalibrationMode::T => Guidance::ArmsLevel,
                CalibrationMode::A => Guidance::ArmsDiagonal,
            };
        }
    }
    if let Some(first) = first {
        for &i in &[0usize, 1, 4, 5, 8, 9, 13, 17] {
            if distance(q[i].point(), first[i].point()) > 0.045 {
                return Guidance::HoldStill;
            }
        }
    }
    Guidance::Ready
}

/// The calibration sample collector: a FIFO of the most recent 24
/// guidance-passing samples. Collection is complete when the retained
/// span covers at least 650 ms with at least 6 samples.
#[derive(Debug, Clone)]
pub struct CalibrationCollector {
    mode: CalibrationMode,
    samples: Vec<Sample>,
    last_stamp: Option<f64>,
    start: f64,
}

impl CalibrationCollector {
    #[must_use]
    pub fn new(mode: CalibrationMode) -> Self {
        CalibrationCollector {
            mode,
            samples: Vec::new(),
            last_stamp: None,
            start: 0.0,
        }
    }

    /// Switch stance; clears any retained samples.
    pub fn select(&mut self, mode: CalibrationMode) {
        self.mode = mode;
        self.samples.clear();
        self.start = 0.0;
        self.last_stamp = None;
    }

    /// Offer one sample (with its frame stamp, ms). Samples are only
    /// retained while guidance passes; a failing sample clears the
    /// collection. A repeated stamp is ignored.
    pub fn offer(&mut self, sample: &Sample, stamp: f64, threshold: f64, aspect: f64) {
        let first = self.samples.first().map(|s| s.points.as_slice());
        if guidance(Some(&sample.points), self.mode, threshold, aspect, first) != Guidance::Ready {
            self.samples.clear();
            self.start = 0.0;
            return;
        }
        if self.last_stamp == Some(stamp) {
            return;
        }
        self.last_stamp = Some(stamp);
        if self.start == 0.0 {
            self.start = stamp;
        }
        self.samples.push(sample.clone());
        if self.samples.len() > 24 {
            self.samples.remove(0);
        }
    }

    /// Collection progress in `[0, 1]`.
    #[must_use]
    #[allow(clippy::cast_precision_loss)] // sample counts are far inside f64's exact range
    pub fn progress(&self) -> f64 {
        if self.start == 0.0 {
            return 0.0;
        }
        let last = self.last_stamp.unwrap_or(self.start);
        clamp(
            ((last - self.start) / 650.0).min(self.samples.len() as f64 / 6.0),
            0.0,
            1.0,
        )
    }

    /// Finish: average the retained samples into one calibration
    /// sample and calibrate `solver` with the collector's mode.
    /// Returns false when nothing was retained.
    #[allow(clippy::cast_precision_loss)] // sample counts are far inside f64's exact range
    pub fn finish(&self, solver: &mut MotionSolver) -> bool {
        if self.samples.is_empty() {
            return false;
        }
        let n = self.samples.len() as f64;
        let points: Vec<Key> = (0..19)
            .map(|i| Key {
                x: self.samples.iter().map(|s| s.points[i].x).sum::<f64>() / n,
                y: self.samples.iter().map(|s| s.points[i].y).sum::<f64>() / n,
                score: self.samples.iter().map(|s| s.points[i].score).sum::<f64>() / n,
            })
            .collect();
        let tilt = self
            .samples
            .iter()
            .map(|s| s.tilt.unwrap_or(0.0))
            .sum::<f64>()
            / n;
        solver.calibrate(
            &Sample {
                points,
                landmarks: Vec::new(),
                tilt: Some(tilt),
            },
            Some(self.mode),
        );
        true
    }
}
