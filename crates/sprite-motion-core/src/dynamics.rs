//! Motion feel: exact damped springs per channel, prediction lead,
//! wrist/head drag, and foot-contact planting. (SPEC-RE §4.3–4.4.)
//!
//! `Dynamics::measure` ingests solver poses on the measurement clock;
//! `Dynamics::render` advances the springs on the render clock. The
//! two clocks are separate by design: contact hysteresis lives on the
//! measurement clock so rendering faster can never turn one noisy
//! landmark into several frames of confirmed contact.

use crate::geom::{Point, angle, clamp, distance, wrap};
use crate::pose::{Pose, rest, solve};
use crate::rig::RigData;
use crate::tracking::Key;

/// Motion-feel settings: `weight` in `[0, 1]` scales the whole feel
/// layer (0 = the solver pose passes through untouched); `plant`
/// enables foot planting.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Feel {
    pub weight: f64,
    pub plant: bool,
}

/// The default feel: weight 0.6, planting on.
pub const DEFAULT_FEEL: Feel = Feel {
    weight: 0.6,
    plant: true,
};

fn delta(target: f64, current: f64, i: usize) -> f64 {
    if i < 2 {
        target - current
    } else {
        wrap(target - current)
    }
}

/// The rig facts the planting solve needs, captured at measure time
/// (the reference closes over the rig object; a snapshot is the
/// estate's value-semantics equivalent).
#[derive(Debug, Clone)]
struct RigSnapshot {
    joints: Vec<Point>,
    offsets: Vec<f64>,
    height: f64,
    ankle_shift: f64,
}

impl RigSnapshot {
    fn of(rig: &RigData) -> Self {
        RigSnapshot {
            joints: rig.joints.clone(),
            offsets: rig.offsets.clone(),
            height: rig.height,
            ankle_shift: rig.ankle_shift,
        }
    }
}

/// Per-foot contact state with hysteresis on the measurement clock.
#[derive(Debug, Clone)]
struct Contact {
    prev: Option<Point>,
    since: Option<f64>,
    reference: Option<Point>,
    anchor: Option<Point>,
    bend: f64,
    weight: f64,
    locked: bool,
}

impl Default for Contact {
    fn default() -> Self {
        Contact {
            prev: None,
            since: None,
            reference: None,
            anchor: None,
            bend: 1.0,
            weight: 0.0,
            locked: false,
        }
    }
}

impl Contact {
    /// Measure one foot sample. Contact locks after the foot stays
    /// low (lift < 0.019 of scale) and slow (speed < 0.21) for at
    /// least 55 ms; it releases on invisibility, lift > 0.037,
    /// speed > 0.5, or drift > 0.042 of scale from the lock point.
    fn measure(
        &mut self,
        foot: Key,
        floor: Option<f64>,
        scale: f64,
        dt: f64,
        time: f64,
        visible: bool,
    ) {
        let foot_p = Point::new(foot.x, foot.y);
        let speed = match self.prev {
            Some(prev) => distance(foot_p, prev) / scale / dt,
            None => f64::INFINITY,
        };
        self.prev = if visible { Some(foot_p) } else { None };
        let lift = match floor {
            None => f64::INFINITY,
            Some(floor) => (floor - foot.y) / scale,
        };
        let drifted = match self.reference {
            Some(reference) => distance(foot_p, reference) > 0.042 * scale,
            None => false,
        };
        if !visible || lift > 0.037 || speed > 0.5 || drifted {
            self.locked = false;
            self.since = None;
            self.reference = None;
        } else if !self.locked {
            if lift < 0.019 && speed < 0.21 {
                if self.since.is_none() {
                    self.since = Some(time);
                }
                if time - self.since.unwrap_or(time) >= 55.0 {
                    self.locked = true;
                    self.reference = Some(foot_p);
                    self.anchor = None;
                }
            } else {
                self.since = None;
            }
        }
    }

    /// Advance the plant weight on the render clock: +13/s while
    /// locked, −26/s otherwise, clamped to `[0, 1]`. A zero weight
    /// clears the anchor.
    fn advance(&mut self, dt: f64, enabled: bool) {
        if !enabled {
            self.weight = 0.0;
            self.anchor = None;
            return;
        }
        self.weight = clamp(
            self.weight + dt * if self.locked { 13.0 } else { -26.0 },
            0.0,
            1.0,
        );
        if self.weight == 0.0 {
            self.anchor = None;
        }
    }

    /// Solve the hip–knee–ankle chain analytically toward the anchor.
    /// The knee side is preserved on near-straight legs, and
    /// unreachable targets fade instead of stretching.
    fn solve(
        &mut self,
        out: &mut Pose,
        points: &[Point],
        rig: &RigSnapshot,
        i: usize,
        ground: f64,
    ) {
        if self.weight == 0.0 {
            return;
        }
        let r = &rig.joints;
        let hip = points[i - 2];
        let knee = points[i - 1];
        let ankle = points[i];
        let a = distance(hip, knee);
        let b = distance(knee, ankle);
        if a.min(b) < 1e-4 {
            return;
        }
        if self.anchor.is_none() {
            self.anchor = Some(Point::new(
                ankle.x,
                clamp(
                    ground,
                    ankle.y - 0.045 * rig.height,
                    ankle.y + 0.045 * rig.height,
                ),
            ));
            let s = wrap(angle(knee, ankle) - angle(hip, knee)).signum();
            self.bend = if s == 0.0 {
                if i == 13 { -1.0 } else { 1.0 }
            } else {
                s
            };
        }
        let t = self.anchor.unwrap_or(ankle);
        let d = distance(hip, t);
        if d < 1e-5 {
            return;
        }
        let k = self.weight * clamp((0.09 - distance(ankle, t) / rig.height) / 0.04, 0.0, 1.0);
        // The drawn shoe already has its own neutral pitch. Blend back
        // to that angle at contact so a foreshortened toe cannot tip
        // it upward.
        out[i + 1] += wrap(-out[i + 1]) * self.weight * 0.97;
        let phi = clamp((d * d - a * a - b * b) / (2.0 * a * b), -1.0, 1.0).acos() * self.bend;
        let thigh = angle(hip, t) - (b * phi.sin()).atan2(a + b * phi.cos());
        for j in [i - 1, i] {
            let goal =
                thigh + if j == i { phi } else { 0.0 } - angle(r[j - 1], r[j]) - rig.offsets[j];
            out[j] += clamp(wrap(goal - out[j]), -0.24, 0.24) * k;
        }
    }
}

/// The dynamics layer: spring state, prediction rates, and contacts.
#[derive(Debug, Clone)]
pub struct Dynamics {
    feet: [Contact; 2],
    goal: Option<Pose>,
    velocity: Pose,
    rate: Pose,
    state: Pose,
    stamp: f64,
    last: f64,
    interval: f64,
    rig: Option<RigSnapshot>,
    rig_id: usize,
    has_rig: bool,
}

impl Default for Dynamics {
    fn default() -> Self {
        Dynamics {
            feet: [Contact::default(), Contact::default()],
            goal: None,
            velocity: rest(),
            rate: rest(),
            state: rest(),
            stamp: 0.0,
            last: 0.0,
            interval: 1.0 / 30.0,
            rig: None,
            rig_id: 0,
            has_rig: false,
        }
    }
}

impl Dynamics {
    /// Ingest one solver pose on the measurement clock. Resets all
    /// state when the stream restarts: first sample, a gap over
    /// 320 ms, non-positive elapsed time, or a different rig. Rig
    /// identity is by object in the reference; here `measure` treats
    /// every call as the same rig — use
    /// [`Dynamics::measure_with_id`] when the rig can change.
    #[allow(clippy::too_many_arguments)]
    pub fn measure(
        &mut self,
        goal: &Pose,
        time: f64,
        points: &[Key],
        rig: &RigData,
        floor: Option<f64>,
        scale: f64,
        threshold: f64,
    ) {
        self.measure_inner(goal, time, points, rig, floor, scale, threshold, None);
    }

    /// [`Dynamics::measure`] with an explicit rig identity token: the
    /// stream resets when the token changes between calls.
    #[allow(clippy::too_many_arguments)]
    pub fn measure_with_id(
        &mut self,
        goal: &Pose,
        time: f64,
        points: &[Key],
        rig: &RigData,
        floor: Option<f64>,
        scale: f64,
        threshold: f64,
        rig_id: usize,
    ) {
        self.measure_inner(
            goal,
            time,
            points,
            rig,
            floor,
            scale,
            threshold,
            Some(rig_id),
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn measure_inner(
        &mut self,
        goal: &Pose,
        time: f64,
        points: &[Key],
        rig: &RigData,
        floor: Option<f64>,
        scale: f64,
        threshold: f64,
        rig_id: Option<usize>,
    ) {
        let elapsed = (time - self.stamp) / 1000.0;
        let rig_changed = match rig_id {
            Some(id) => self.has_rig && self.rig_id != id,
            None => false,
        };
        if self.goal.is_none() || elapsed > 0.32 || elapsed <= 0.0 || rig_changed {
            self.state = goal.clone();
            self.velocity = rest();
            self.rate = rest();
            self.feet = [Contact::default(), Contact::default()];
            self.last = time;
            if let Some(id) = rig_id {
                self.rig_id = id;
            }
            self.has_rig = true;
        } else {
            self.interval = clamp(elapsed, 1.0 / 120.0, 1.0 / 10.0);
            let prev_goal = self.goal.clone().unwrap_or_default();
            for i in 0..20 {
                let v = delta(goal[i], prev_goal[i], i) / elapsed;
                let bound = if i < 2 { 1.5 } else { 10.0 };
                // A rejected landmark or a direction change cancels prediction.
                self.rate[i] = if v.abs() < 1e-6 {
                    0.0
                } else {
                    clamp(
                        if self.rate[i] * v > 0.0 {
                            0.3 * self.rate[i] + 0.7 * v
                        } else {
                            v
                        },
                        -bound,
                        bound,
                    )
                };
            }
        }
        self.rig = Some(RigSnapshot::of(rig));
        self.goal = Some(goal.clone());
        self.stamp = time;
        for (side, foot) in self.feet.iter_mut().enumerate() {
            let i = 13 + side * 4;
            let visible = points[i]
                .score
                .min(points[i - 1].score)
                .min(points[i - 2].score)
                >= threshold;
            foot.measure(points[i], floor, scale, self.interval, time, visible);
        }
    }

    /// Advance the springs to render time `now` (ms) and return the
    /// felt pose. The pelvis and upper limbs lead; head, forearms,
    /// and hands settle progressively later (per-class damping ratio
    /// ζ and natural frequency ω). A short prediction lead covers a
    /// portion of the measurement latency and expires when input stops
    /// arriving; with `live` false the lead is zero (recorded
    /// playback). Before the first measure, returns a rest pose.
    pub fn render(&mut self, now: f64, feel: Feel, live: bool) -> Pose {
        let goal = match &self.goal {
            Some(goal) => goal.clone(),
            None => return rest(),
        };
        let age = ((now - self.stamp) / 1000.0).max(0.0);
        let dt = clamp((now - self.last) / 1000.0, 0.0, 0.12);
        self.last = now;
        let amount = feel.weight;
        let fresh = clamp(2.0 - age / self.interval, 0.0, 1.0);
        let lead = if live {
            (age + 0.012).min(0.042) * fresh
        } else {
            0.0
        };
        for i in 0..20 {
            let tip = [6usize, 10, 14, 18].contains(&i);
            let distal = [2usize, 5, 9].contains(&i);
            let z = 0.98
                - amount
                    * if tip {
                        0.38
                    } else if distal {
                        0.29
                    } else {
                        0.14
                    };
            let omega = 2.0
                * std::f64::consts::PI
                * if tip {
                    20.0 - amount * 14.0
                } else if distal {
                    22.0 - amount * 13.0
                } else {
                    24.0 - amount * 10.0
                };
            let max_lead = if i < 2 {
                0.021
            } else if tip {
                0.1
            } else {
                0.16
            };
            // Wrist inertia opposes a forearm swing. When the motion
            // stops, spring velocity carries the hands through the
            // last few degrees.
            let drag_angle = if i == 6 || i == 10 {
                clamp(-self.rate[i - 1] * 0.026, -0.19, 0.19)
            } else if i == 2 {
                clamp(-self.rate[19] * 0.028, -0.1, 0.1)
            } else {
                0.0
            };
            let target = goal[i]
                + clamp(lead * self.rate[i], -max_lead, max_lead)
                + amount * fresh * drag_angle;
            let x = -delta(target, self.state[i], i);
            let v = self.velocity[i];
            let drag = z * omega;
            let b = omega * (1.0 - z * z).sqrt();
            let decay = (-drag * dt).exp();
            let c = (b * dt).cos();
            let s = (b * dt).sin() / b;
            let next = target + decay * (x * c + (v + drag * x) * s);
            self.velocity[i] = decay * (v * c - (drag * v + omega * omega * x) * s);
            self.state[i] = if amount != 0.0 { next } else { target };
            if amount == 0.0 {
                self.velocity[i] = 0.0;
            }
        }
        let mut out = self.state.clone();
        out[20] = goal[20] + age.min(0.12) * 4.0;
        for foot in &mut self.feet {
            foot.advance(dt, feel.plant);
        }
        if self.feet.iter().any(|foot| foot.weight > 0.0)
            && let Some(rig) = &self.rig
        {
            let rig = rig.clone();
            let with_offsets: Pose = out
                .iter()
                .enumerate()
                .map(|(i, v)| v + if i < 19 { rig.offsets[i] } else { 0.0 })
                .collect();
            let mut q = solve(&rig.joints, &with_offsets, rig.height);
            // Let the pelvis absorb a small difference in stance
            // height before solving the legs. This also damps
            // floor penetration on landing.
            let ground = |i: usize| rig.joints[i].y + rig.ankle_shift;
            let support = self.feet.iter().map(|f| f.weight).fold(0.0f64, f64::max);
            let mut correction = f64::INFINITY;
            for i in [13usize, 17] {
                if self.feet[(i - 13) / 4].weight > 0.0 {
                    correction = correction.min(ground(i) - q[i].y);
                }
            }
            let shift = clamp(correction / rig.height, -0.025, 0.025) * support;
            out[1] += shift;
            for point in &mut q {
                point.y += shift * rig.height;
            }
            for (side, foot) in self.feet.iter_mut().enumerate() {
                let i = 13 + side * 4;
                foot.solve(&mut out, &q, &rig, i, ground(i));
            }
        }
        out
    }
}
