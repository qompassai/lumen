//! The deterministic blending layer over frozen specs
//! (D-1397, DESIGN §4/§6 Phase 1). Clips are named channel
//! keyframe tracks; NLA-style tracks place clips with a start
//! time, a weight curve, and a blend mode, as DATA. Compile is
//! a pure function spec -> frozen blended output (canonical
//! bytes + hash): double-compile is byte-identical.
//!
//! Time is integer microseconds and values are integer milli-
//! units in the spec, so the frozen output carries no float
//! formatting luck. Sampling is at a fixed step.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::ik::{ChainConstraint, TwoBoneConstraint, TwoBoneSolution, solve_chain, solve_two_bone};

/// Fixed sample step of the frozen output: 10 ms (100 Hz).
pub const SAMPLE_US: i64 = 10_000;
/// Continuity gate: the largest lawful per-sample step of any
/// channel across a transition boundary, in milli-units. A
/// blend whose sampled output steps harder than this at a
/// boundary has a transition pop.
pub const CONTINUITY_MAX_STEP_MILLI: i64 = 500;
/// Hard bound on spec duration: 600 s.
pub const MAX_DURATION_US: i64 = 600_000_000;

/// One keyframe: time (us) and value (milli-units).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Key {
    pub t_us: i64,
    pub v_milli: i64,
}

/// A keyframed curve (a clip channel track, or a weight curve).
pub type Curve = Vec<Key>;

/// Sample a curve at `t_us` by linear interpolation between
/// keys; outside the key range the end values hold. Pure
/// integer/rational math — identical on every run.
pub fn sample_curve(curve: &[Key], t_us: i64) -> i64 {
    if curve.is_empty() {
        return 0;
    }
    if t_us <= curve[0].t_us {
        return curve[0].v_milli;
    }
    let last = curve[curve.len() - 1];
    if t_us >= last.t_us {
        return last.v_milli;
    }
    for w in curve.windows(2) {
        let (a, b) = (w[0], w[1]);
        if t_us >= a.t_us && t_us <= b.t_us {
            let span = b.t_us - a.t_us;
            if span == 0 {
                return b.v_milli;
            }
            let num = (b.v_milli - a.v_milli) as i128 * (t_us - a.t_us) as i128;
            return a.v_milli + (num / span as i128) as i64;
        }
    }
    last.v_milli
}

/// A clip: named channel keyframe tracks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Clip {
    pub name: String,
    /// channel name -> keyframe track (BTreeMap: canonical order).
    pub channels: BTreeMap<String, Curve>,
}

/// Blend modes of the Phase 1 set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BlendMode {
    Normal,
    Additive,
}

/// A transition window: a crossfade interval at the track's
/// start, shaped by a weight curve over the window (values
/// 0..=1000 milli = fade factor).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transition {
    pub window_us: i64,
    pub curve: Curve,
}

/// An NLA-style track: a clip placement as data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    pub clip: String,
    pub start_us: i64,
    pub weight: Curve,
    pub mode: BlendMode,
    #[serde(default)]
    pub transition: Option<Transition>,
}

/// IK constraints carried by the blend spec; the compiler
/// solves them and freezes the solutions into the output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum IkConstraint {
    TwoBone {
        name: String,
        constraint: TwoBoneConstraint,
    },
    Chain {
        name: String,
        constraint: ChainConstraint,
    },
}

/// The blend spec document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlendSpec {
    pub format: String,
    pub duration_us: i64,
    pub clips: Vec<Clip>,
    pub tracks: Vec<Track>,
    #[serde(default)]
    pub ik: Vec<IkConstraint>,
}

pub const BLEND_FORMAT: &str = "lumen-blend-spec/1";

/// One frozen IK solution in the compiled output.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FrozenIk {
    pub name: String,
    pub kind: &'static str,
    /// Two-bone: [mid, end]; chain: all joint positions.
    pub joints: Vec<[f64; 3]>,
    pub residual_milli: i64,
}

/// The frozen blended output: canonical, hashed, replayable.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FrozenBlend {
    pub format: &'static str,
    pub duration_us: i64,
    pub sample_us: i64,
    /// channel -> sampled values (milli-units), in sample order.
    pub channels: BTreeMap<String, Vec<i64>>,
    pub ik: Vec<FrozenIk>,
    /// Largest per-sample step at any transition boundary.
    pub boundary_max_step_milli: i64,
}

impl FrozenBlend {
    pub fn canonical_bytes(&self) -> Vec<u8> {
        serde_json::to_string(self)
            .expect("FrozenBlend serialises")
            .into_bytes()
    }
    pub fn hash(&self) -> String {
        let mut h = Sha256::new();
        h.update(self.canonical_bytes());
        format!("{:x}", h.finalize())
    }
}

/// Blend validation refusal, by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlendRefusal {
    pub code: &'static str,
    pub message: String,
}
impl std::fmt::Display for BlendRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}
impl std::error::Error for BlendRefusal {}

fn bref(code: &'static str, message: String) -> BlendRefusal {
    BlendRefusal { code, message }
}

impl BlendSpec {
    pub fn parse(text: &str) -> Result<BlendSpec, BlendRefusal> {
        let spec: BlendSpec = serde_json::from_str(text)
            .map_err(|e| bref("BlendParse", format!("blend spec does not parse: {e}")))?;
        spec.validate()?;
        Ok(spec)
    }

    pub fn validate(&self) -> Result<(), BlendRefusal> {
        if self.format != BLEND_FORMAT {
            return Err(bref(
                "BlendBadFormat",
                format!("format {:?} is not {BLEND_FORMAT:?}", self.format),
            ));
        }
        if self.duration_us <= 0 || self.duration_us > MAX_DURATION_US {
            return Err(bref(
                "BlendDurationOutOfRange",
                format!(
                    "duration_us {} outside 1..={MAX_DURATION_US}",
                    self.duration_us
                ),
            ));
        }
        let names: std::collections::BTreeSet<&str> =
            self.clips.iter().map(|c| c.name.as_str()).collect();
        if names.len() != self.clips.len() {
            return Err(bref(
                "BlendDuplicateClip",
                "clip names must be unique".to_string(),
            ));
        }
        for c in &self.clips {
            for (ch, curve) in &c.channels {
                check_curve(curve).map_err(|m| {
                    bref(
                        "BlendCurveUnsorted",
                        format!("clip {:?} channel {ch:?}: {m}", c.name),
                    )
                })?;
            }
        }
        for t in &self.tracks {
            if !names.contains(t.clip.as_str()) {
                return Err(bref(
                    "BlendUnknownClip",
                    format!("track names unknown clip {:?}", t.clip),
                ));
            }
            if t.start_us < 0 || t.start_us > self.duration_us {
                return Err(bref(
                    "BlendTrackStartOutOfRange",
                    format!(
                        "track for {:?} starts at {} outside the spec duration",
                        t.clip, t.start_us
                    ),
                ));
            }
            check_curve(&t.weight).map_err(|m| {
                bref(
                    "BlendCurveUnsorted",
                    format!("track {:?} weight: {m}", t.clip),
                )
            })?;
            for k in &t.weight {
                if !(0..=1000).contains(&k.v_milli) {
                    return Err(bref(
                        "BlendWeightOutOfRange",
                        format!(
                            "track {:?} weight {} outside 0..=1000 milli",
                            t.clip, k.v_milli
                        ),
                    ));
                }
            }
            if let Some(tr) = &t.transition {
                if tr.window_us <= 0 {
                    return Err(bref(
                        "BlendTransitionWindowInvalid",
                        format!(
                            "track {:?} transition window {} must be > 0",
                            t.clip, tr.window_us
                        ),
                    ));
                }
                check_curve(&tr.curve).map_err(|m| {
                    bref(
                        "BlendCurveUnsorted",
                        format!("track {:?} transition curve: {m}", t.clip),
                    )
                })?;
            }
        }
        Ok(())
    }

    /// Compile: the pure function spec -> frozen blended output.
    pub fn compile(&self) -> Result<FrozenBlend, BlendRefusal> {
        self.validate()?;
        let clips: BTreeMap<&str, &Clip> =
            self.clips.iter().map(|c| (c.name.as_str(), c)).collect();
        let steps = (self.duration_us / SAMPLE_US) as usize + 1;
        let mut channels: BTreeMap<String, Vec<i64>> = BTreeMap::new();
        // Boundaries: sample indices just after each track start.
        let mut boundary_idx: Vec<usize> = Vec::new();
        for t in &self.tracks {
            let idx = (t.start_us / SAMPLE_US) as usize;
            if idx > 0 && idx < steps {
                boundary_idx.push(idx);
            }
        }
        for (si, t) in self.tracks.iter().enumerate() {
            let _ = si;
            let clip = clips[t.clip.as_str()];
            for (ch, curve) in &clip.channels {
                let acc = channels.entry(ch.clone()).or_insert_with(|| vec![0; steps]);
                for (i, slot) in acc.iter_mut().enumerate() {
                    let time = i as i64 * SAMPLE_US;
                    let local = time - t.start_us;
                    if local < 0 {
                        continue;
                    }
                    let mut w = sample_curve(&t.weight, local);
                    if let Some(tr) = &t.transition {
                        if local < tr.window_us {
                            let fade = sample_curve(&tr.curve, local);
                            w = (w as i128 * fade as i128 / 1000) as i64;
                        }
                    }
                    let v = sample_curve(curve, local);
                    match t.mode {
                        BlendMode::Normal => {
                            // Weighted contribution; tracks compose in
                            // spec order, later normal tracks blend over.
                            *slot += (v as i128 * w as i128 / 1000) as i64;
                        }
                        BlendMode::Additive => {
                            *slot += (v as i128 * w as i128 / 1000) as i64;
                        }
                    }
                }
            }
        }
        // Continuity metric at transition boundaries.
        let mut boundary_max = 0i64;
        for acc in channels.values() {
            for &idx in &boundary_idx {
                if idx >= 1 && idx < acc.len() {
                    boundary_max = boundary_max.max((acc[idx] - acc[idx - 1]).abs());
                }
            }
        }
        // IK solutions, frozen.
        let mut ik_out = Vec::new();
        for c in &self.ik {
            match c {
                IkConstraint::TwoBone { name, constraint } => {
                    let s: TwoBoneSolution = solve_two_bone(constraint);
                    ik_out.push(FrozenIk {
                        name: name.clone(),
                        kind: "two-bone",
                        joints: vec![s.mid, s.end],
                        residual_milli: (s.residual * 1000.0).round() as i64,
                    });
                }
                IkConstraint::Chain { name, constraint } => {
                    let p = solve_chain(constraint);
                    let residual = crate::ik::dist(p[p.len() - 1], constraint.target);
                    ik_out.push(FrozenIk {
                        name: name.clone(),
                        kind: "chain",
                        joints: p,
                        residual_milli: (residual * 1000.0).round() as i64,
                    });
                }
            }
        }
        Ok(FrozenBlend {
            format: "lumen-frozen-blend/1",
            duration_us: self.duration_us,
            sample_us: SAMPLE_US,
            channels,
            ik: ik_out,
            boundary_max_step_milli: boundary_max,
        })
    }
}

fn check_curve(curve: &[Key]) -> Result<(), String> {
    for w in curve.windows(2) {
        if w[1].t_us < w[0].t_us {
            return Err("keys are not in non-decreasing time order".to_string());
        }
    }
    Ok(())
}
