//! `grammar` — the typed motion grammar and census
//! (`motion-grammar/1`): channel classification, clip census
//! and the spring-response comparison reading, as one
//! self-contained mechanism in the shared core.
//!
//! Filed by ASTRA 6.3 audit proposal AN2: a typed motion
//! grammar and census skill for held poses, steps, continuous
//! curves, expression vectors, whole-model swaps and runtime
//! springs, over the corpus evidence classes WS1–WS4. The
//! grammar rows this module emits are what the secondary-
//! motion ladder consumes; the census is the coverage
//! inventory the audit found missing ("no unified held /
//! discrete / continuous / spring coverage inventory").
//!
//! ## Grammar classes
//!
//! Channel-level (one sampled series, read as-is):
//! - `held_pose` — the series does not move (within
//!   [`HELD_TOL`]) over its span. A held channel is a pose,
//!   not missing motion; the census counts it as held, it
//!   never interpolates it into movement.
//! - `step` — the series is piecewise constant: discrete
//!   ticks between levels, runs of constant samples. Ticks
//!   and levels are counted exactly; no interpolation is
//!   performed or implied — a step channel's value between
//!   ticks is its run value by construction of the class.
//! - `continuous` — the series varies within runs; it is a
//!   curve.
//! - `unclassified` — examined and refused a class, with a
//!   named reason (too short, non-finite sample, drift
//!   within runs). Unclassified is a denominator row, never
//!   a silent drop and never forced into a class.
//!
//! Clip-level constructs:
//! - expression vectors — a named set of channels forming
//!   one morph/weight vector (WS4's blendshape population);
//!   censused as sets, with their channels classified by the
//!   same channel rules.
//! - whole-model swaps — discrete events replacing the
//!   whole model/pose set (WS2); events, not curves.
//! - runtime springs — authored spring parameter sets
//!   (WS3's DynamicBone population, the D7 MagicaCloth
//!   population). A spring row carries its two admission
//!   evidences as INDEPENDENT fields: single-particle fit
//!   results and chain-admission results. No constructor,
//!   conversion or census path in this module derives one
//!   from the other: WS3's record is six-of-six single-
//!   particle fits beside zero-of-six chain admissions, and
//!   the grammar preserves that distinction exactly
//!   ("no spring-chain admission by single-particle proxy").
//!
//! ## The comparison reading (Owner ruling 2026-12-16, D3)
//!
//! Spring response is measured under the reading of record
//! established by the lag-reading study
//! (`secondary-motion-lag-reading-20261216`, PRESENT
//! `bc471295…`): the lag of a driver-coupled chain is read
//! on the per-node ABSOLUTE series (φ_i vs the node's own
//! animated θ_i) with the position-form Q-SECO
//! ([`seco_position`], the landed gate definition, promoted
//! here to the core's single canonical copy) and gate-
//! identical aggregation (per-clip median over nodes).
//! Activity stays on the deviation δ = φ − θ. Every lag
//! claim carries the study's witnesses:
//! - W1 corr floor: a median corr below 0.5 marks the lag
//!   NOT READABLE rather than failed;
//! - W2 period-alias witness: on tone-like drivers a
//!   sine-fit phase at the dominant frequency accompanies
//!   the corr reading and fixes the period alias;
//! - W3 per-node profile: every node's reading is reported,
//!   not only the median;
//! - W4 regime declaration: driver band against Ω/ω and
//!   against the plumb crossover Ω² = g/L_eff, with the
//!   fitted-amplitude ratio, accompanies any lag claim.
//!
//! ## Determinism and bounds
//!
//! Every function here is a pure function of its inputs
//! (f64, canonical ordering, no state outside the call);
//! twin evaluation is byte-identical, tested. All inputs
//! are bounded (MAX_* below); out-of-bound inputs refuse
//! with a named TG-SECM code, in the `secondary` module's
//! error idiom.

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use super::secondary::{SecError, SecResult};

/// Document format tag for the census document.
pub const GRAMMAR_FORMAT: &str = "motion-grammar/1";

/// Census document is not JSON / not the grammar format.
pub const TG_SECM_GRAMMAR_MALFORMED: &str = "TG-SECM-020";
/// Census document structure is wrong (missing/extra field,
/// wrong type, unknown class or fit-state token).
pub const TG_SECM_GRAMMAR_STRUCTURE: &str = "TG-SECM-021";
/// A value is out of its declared range (bound exceeded,
/// negative count, non-finite quantity).
pub const TG_SECM_GRAMMAR_RANGE: &str = "TG-SECM-022";
/// A spring row's admission accounting is inconsistent
/// (admitted > evaluated, or evaluated > sets).
pub const TG_SECM_GRAMMAR_ADMISSION: &str = "TG-SECM-023";

/// A channel is held when every sample sits within this
/// absolute deviation of the channel median. Declared
/// constant of the grammar: extraction-exact held curves
/// sit at 0; the tolerance absorbs representation noise
/// only, never authored motion.
pub const HELD_TOL: f64 = 1e-6;
/// Within-run drift above [`HELD_TOL`] but at or below this
/// bound leaves a piecewise-shaped channel unclassified
/// (reason `drift_within_runs`) instead of forcing it into
/// `continuous`: the grammar names its ambiguity.
pub const STEP_DRIFT_TOL: f64 = 1e-3;
/// Minimum samples for a channel to be classifiable.
pub const MIN_CHANNEL_SAMPLES: usize = 4;
/// W1 corr floor of the reading of record.
pub const CORR_FLOOR: f64 = 0.5;

const MAX_CHANNELS: usize = 100_000;
/// Total-sample cap across one census document. Sized from
/// the measured corpus slice the census serves: the 69-clip
/// gate slice carries 5,988,897 samples over 42,441
/// channels; the cap sits ~2.8x above that measurement and
/// still refuses pathological inputs. (Raised from
/// 4,000,000 at the AN2 gate run, 2026-12-16, when the
/// measured slice exceeded the first estimate; the bound is
/// a capacity limit, not a classification tolerance, and
/// appears in no census document.)
const MAX_SAMPLES: usize = 16_777_216;
const MAX_NAME_BYTES: usize = 128;
const MAX_SWAPS: usize = 100_000;
const MAX_SPRING_ROWS: usize = 4_096;
const MAX_REGIONS: usize = 1_024;

fn fail<T>(code: &'static str, message: impl Into<String>) -> SecResult<T> {
    Err(SecError::new(code, message.into()))
}

fn num(x: f64) -> Value {
    Value::Number(serde_json::Number::from_f64(x).expect("grammar quantities are finite"))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

// ----------------------------------------------------------------
// Channel classification.
// ----------------------------------------------------------------

/// One sampled channel: a name, an optional region label
/// (the WS4 held-fraction populations are per region), and
/// its samples at the clip's declared frame rate. Samples
/// are read as-is; classification never resamples.
#[derive(Debug, Clone, PartialEq)]
pub struct ChannelSeries {
    pub name: String,
    pub region: Option<String>,
    pub values: Vec<f64>,
}

/// The grammar class of one channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelClass {
    HeldPose,
    Step,
    Continuous,
    Unclassified,
}

impl ChannelClass {
    pub fn token(self) -> &'static str {
        match self {
            ChannelClass::HeldPose => "held_pose",
            ChannelClass::Step => "step",
            ChannelClass::Continuous => "continuous",
            ChannelClass::Unclassified => "unclassified",
        }
    }
}

/// One channel's classification: the class, the classifier's
/// declared confidence, the measured margin that decided it,
/// the exact tick/level counts for a step, and the named
/// reason when unclassified.
#[derive(Debug, Clone, PartialEq)]
pub struct ChannelVerdict {
    pub class: ChannelClass,
    pub confidence: f64,
    /// The deciding measurement: max deviation from the
    /// median (held), max within-run deviation (step), peak-
    /// to-peak range (continuous), 0 when unclassified.
    pub margin: f64,
    /// Step only: number of tick boundaries (runs − 1).
    pub ticks: u32,
    /// Step only: number of distinct run levels.
    pub levels: u32,
    /// Unclassified only: the named reason.
    pub reason: Option<&'static str>,
}

fn median_of(values: &[f64]) -> f64 {
    let mut v = values.to_vec();
    v.sort_by(|a, b| a.partial_cmp(b).expect("finite samples"));
    let n = v.len();
    if n % 2 == 1 {
        v[n / 2]
    } else {
        0.5 * (v[n / 2 - 1] + v[n / 2])
    }
}

/// Classify one channel's samples under the grammar's
/// declared rules. Pure, deterministic, no interpolation:
/// runs are runs of the samples as given.
pub fn classify_channel(values: &[f64]) -> ChannelVerdict {
    let unclassified = |reason: &'static str| ChannelVerdict {
        class: ChannelClass::Unclassified,
        confidence: 0.0,
        margin: 0.0,
        ticks: 0,
        levels: 0,
        reason: Some(reason),
    };
    if values.len() < MIN_CHANNEL_SAMPLES {
        return unclassified("too_short");
    }
    if values.iter().any(|v| !v.is_finite()) {
        return unclassified("non_finite_sample");
    }
    let med = median_of(values);
    let dev = values
        .iter()
        .map(|v| (v - med).abs())
        .fold(0.0f64, f64::max);
    if dev <= HELD_TOL {
        return ChannelVerdict {
            class: ChannelClass::HeldPose,
            confidence: if dev == 0.0 { 1.0 } else { 0.95 },
            margin: dev,
            ticks: 0,
            levels: 1,
            reason: None,
        };
    }
    // Segmentation by ticks: a tick is a successive-sample
    // jump larger than HELD_TOL; segments are the runs
    // between ticks. Within-segment drift is the max
    // departure from the segment's first sample: a true
    // step's segments are flat, a sloped tread drifts a
    // little, a ramp drifts without bound.
    let mut seg_first: Vec<f64> = vec![values[0]];
    let mut max_within = 0.0f64;
    let mut seg_start = values[0];
    let mut seg_len: usize = 1;
    let mut any_run: bool = false;
    let mut ticks: u32 = 0;
    for i in 1..values.len() {
        if (values[i] - values[i - 1]).abs() > HELD_TOL {
            ticks += 1;
            seg_start = values[i];
            seg_first.push(values[i]);
            seg_len = 1;
        } else {
            seg_len += 1;
            if seg_len >= 2 {
                any_run = true;
            }
            let d = (values[i] - seg_start).abs();
            if d > max_within {
                max_within = d;
            }
        }
    }
    if ticks >= 1 && max_within <= HELD_TOL && any_run {
        let mut levels = seg_first.clone();
        levels.sort_by(|a, b| a.partial_cmp(b).expect("finite"));
        levels.dedup_by(|a, b| (*a - *b).abs() <= HELD_TOL);
        return ChannelVerdict {
            class: ChannelClass::Step,
            confidence: 0.95,
            margin: max_within,
            ticks,
            levels: levels.len() as u32,
            reason: None,
        };
    }
    if ticks >= 1 && max_within <= STEP_DRIFT_TOL && any_run {
        return unclassified("drift_within_runs");
    }
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for &v in values {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    let ptp = hi - lo;
    ChannelVerdict {
        class: ChannelClass::Continuous,
        confidence: if ptp >= 100.0 * HELD_TOL { 0.95 } else { 0.8 },
        margin: ptp,
        ticks: 0,
        levels: 0,
        reason: None,
    }
}

// ----------------------------------------------------------------
// Clip-level constructs.
// ----------------------------------------------------------------

/// A named set of channels forming one expression vector
/// (a morph/weight vector over one clip). Its channels are
/// classified by the same channel rules; the set is the
/// unit the census counts.
#[derive(Debug, Clone, PartialEq)]
pub struct ExpressionSet {
    pub name: String,
    pub channels: Vec<ChannelSeries>,
}

/// One whole-model swap event: at `at_frame` of `clip`, the
/// whole model/pose set `from` is replaced by `to`. A swap
/// is a discrete event; it carries no curve semantics.
#[derive(Debug, Clone, PartialEq)]
pub struct SwapEvent {
    pub clip: String,
    pub at_frame: u32,
    pub from: String,
    pub to: String,
}

/// One row of runtime-spring census: a population of
/// authored spring sets from one source, with converted
/// parameter ranges where a conversion ran, and the two
/// admission evidences as independent counts.
///
/// `single_particle_*` and `chain_*` are separate fields by
/// construction. This type offers no operation that copies
/// or derives one from the other, and the census document
/// has no field that could express such a derivation (a
/// document carrying one refuses field-strict, TG-SECM-021).
#[derive(Debug, Clone, PartialEq)]
pub struct SpringSetRow {
    /// Source population token: `magica`, `dynamicbone`,
    /// `direct`, or `banked` (a row carried from a sealed
    /// record's accounting, with `provenance` naming it).
    pub source: String,
    /// Denominator: authored sets in this row.
    pub sets: u32,
    /// Distinct parameter groups across the sets.
    pub parameter_groups: u32,
    pub omega_min: Option<f64>,
    pub omega_max: Option<f64>,
    pub zeta_min: Option<f64>,
    pub zeta_max: Option<f64>,
    /// Single-particle fits evaluated / admitted.
    pub single_particle_evaluated: u32,
    pub single_particle_admitted: u32,
    /// Chain evaluations run / chain admissions granted.
    pub chain_evaluated: u32,
    pub chain_admitted: u32,
    /// Where this row's numbers come from (a record, a
    /// conversion run, a fixture). Never empty.
    pub provenance: String,
}

impl SpringSetRow {
    /// The admission accounting invariant: admitted ≤
    /// evaluated ≤ sets, independently for each fit kind.
    pub fn validate(&self) -> SecResult<()> {
        if self.provenance.is_empty() || self.provenance.len() > MAX_NAME_BYTES * 4 {
            return fail(
                TG_SECM_GRAMMAR_STRUCTURE,
                "spring row provenance missing or oversized",
            );
        }
        if self.source.is_empty() || self.source.len() > MAX_NAME_BYTES {
            return fail(
                TG_SECM_GRAMMAR_STRUCTURE,
                "spring row source missing or oversized",
            );
        }
        for (name, v) in [
            ("omega_min", self.omega_min),
            ("omega_max", self.omega_max),
            ("zeta_min", self.zeta_min),
            ("zeta_max", self.zeta_max),
        ] {
            if let Some(x) = v
                && (!x.is_finite() || x < 0.0)
            {
                return fail(
                    TG_SECM_GRAMMAR_RANGE,
                    format!("spring row {name} out of range"),
                );
            }
        }
        if self.single_particle_admitted > self.single_particle_evaluated
            || self.single_particle_evaluated > self.sets
            || self.chain_admitted > self.chain_evaluated
            || self.chain_evaluated > self.sets
        {
            return fail(
                TG_SECM_GRAMMAR_ADMISSION,
                "spring row admission accounting inconsistent (admitted > evaluated or evaluated > sets)",
            );
        }
        Ok(())
    }
}

/// Per-region census row: the WS4 shape (held fractions are
/// reported per region over the region's own denominator).
#[derive(Debug, Clone, PartialEq)]
pub struct RegionRow {
    pub region: String,
    pub examined: u32,
    pub held: u32,
    pub step: u32,
    pub continuous: u32,
    pub unclassified: u32,
}

/// The grammar census document (`motion-grammar/1`): every
/// count carries its denominator in the same document —
/// channels examined = held + step + continuous +
/// unclassified, per region and in total.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GrammarCensus {
    pub clips_examined: u32,
    pub channels_examined: u32,
    pub held: u32,
    pub step: u32,
    pub continuous: u32,
    pub unclassified: u32,
    /// Sum of step tick boundaries over all step channels.
    pub ticks_total: u64,
    pub regions: Vec<RegionRow>,
    pub expression_sets: u32,
    pub expression_channels: u32,
    pub expression_held: u32,
    /// Distinct channel names across expression sets.
    pub expression_names: u32,
    pub swap_events: u32,
    /// Distinct clips carrying at least one swap.
    pub swap_clips: u32,
    pub springs: Vec<SpringSetRow>,
}

/// Accumulates a census from clips, expression sets, swap
/// events and spring rows. Bounded; refuses past the
/// module's MAX_* bounds with TG-SECM-022.
#[derive(Debug, Default)]
pub struct CensusBuilder {
    census: GrammarCensus,
    expression_name_set: Vec<String>,
    swap_clip_set: Vec<String>,
    total_samples: usize,
}

impl CensusBuilder {
    pub fn new() -> CensusBuilder {
        CensusBuilder::default()
    }

    fn check_name(what: &str, name: &str) -> SecResult<()> {
        if name.is_empty() || name.len() > MAX_NAME_BYTES {
            return fail(
                TG_SECM_GRAMMAR_STRUCTURE,
                format!("{what} name missing or oversized"),
            );
        }
        Ok(())
    }

    fn tally(&mut self, region: &Option<String>, verdict: &ChannelVerdict) {
        match verdict.class {
            ChannelClass::HeldPose => self.census.held += 1,
            ChannelClass::Step => {
                self.census.step += 1;
                self.census.ticks_total += u64::from(verdict.ticks);
            }
            ChannelClass::Continuous => self.census.continuous += 1,
            ChannelClass::Unclassified => self.census.unclassified += 1,
        }
        if let Some(r) = region {
            let row = match self.census.regions.iter_mut().find(|x| &x.region == r) {
                Some(row) => row,
                None => {
                    self.census.regions.push(RegionRow {
                        region: r.clone(),
                        examined: 0,
                        held: 0,
                        step: 0,
                        continuous: 0,
                        unclassified: 0,
                    });
                    self.census.regions.last_mut().expect("just pushed")
                }
            };
            row.examined += 1;
            match verdict.class {
                ChannelClass::HeldPose => row.held += 1,
                ChannelClass::Step => row.step += 1,
                ChannelClass::Continuous => row.continuous += 1,
                ChannelClass::Unclassified => row.unclassified += 1,
            }
        }
    }

    /// Classify and count one clip's channels. Returns the
    /// per-channel verdicts (the caller may retain them as
    /// the clip's grammar rows).
    pub fn add_clip(&mut self, channels: &[ChannelSeries]) -> SecResult<Vec<ChannelVerdict>> {
        if self.census.clips_examined as usize >= MAX_CHANNELS {
            return fail(TG_SECM_GRAMMAR_RANGE, "clip bound exceeded");
        }
        let mut verdicts = Vec::with_capacity(channels.len());
        for ch in channels {
            CensusBuilder::check_name("channel", &ch.name)?;
            if let Some(r) = &ch.region {
                CensusBuilder::check_name("region", r)?;
            }
            if self.census.channels_examined as usize >= MAX_CHANNELS {
                return fail(TG_SECM_GRAMMAR_RANGE, "channel bound exceeded");
            }
            self.total_samples = self.total_samples.saturating_add(ch.values.len());
            if self.total_samples > MAX_SAMPLES {
                return fail(TG_SECM_GRAMMAR_RANGE, "sample bound exceeded");
            }
            let verdict = classify_channel(&ch.values);
            self.tally(&ch.region, &verdict);
            self.census.channels_examined += 1;
            verdicts.push(verdict);
        }
        self.census.clips_examined += 1;
        Ok(verdicts)
    }

    /// Classify and count one expression set's channels.
    pub fn add_expression_set(&mut self, set: &ExpressionSet) -> SecResult<Vec<ChannelVerdict>> {
        CensusBuilder::check_name("expression set", &set.name)?;
        if set.channels.len() > MAX_CHANNELS {
            return fail(TG_SECM_GRAMMAR_RANGE, "expression channel bound exceeded");
        }
        let mut verdicts = Vec::with_capacity(set.channels.len());
        for ch in &set.channels {
            CensusBuilder::check_name("channel", &ch.name)?;
            self.total_samples = self.total_samples.saturating_add(ch.values.len());
            if self.total_samples > MAX_SAMPLES {
                return fail(TG_SECM_GRAMMAR_RANGE, "sample bound exceeded");
            }
            let verdict = classify_channel(&ch.values);
            self.census.expression_channels += 1;
            if verdict.class == ChannelClass::HeldPose {
                self.census.expression_held += 1;
            }
            if !self.expression_name_set.iter().any(|n| n == &ch.name) {
                self.expression_name_set.push(ch.name.clone());
            }
            verdicts.push(verdict);
        }
        self.census.expression_sets += 1;
        self.census.expression_names = self.expression_name_set.len() as u32;
        Ok(verdicts)
    }

    /// Count one whole-model swap event.
    pub fn add_swap(&mut self, ev: &SwapEvent) -> SecResult<()> {
        CensusBuilder::check_name("swap clip", &ev.clip)?;
        CensusBuilder::check_name("swap from", &ev.from)?;
        CensusBuilder::check_name("swap to", &ev.to)?;
        if self.census.swap_events as usize >= MAX_SWAPS {
            return fail(TG_SECM_GRAMMAR_RANGE, "swap bound exceeded");
        }
        self.census.swap_events += 1;
        if !self.swap_clip_set.iter().any(|c| c == &ev.clip) {
            self.swap_clip_set.push(ev.clip.clone());
            self.census.swap_clips += 1;
        }
        Ok(())
    }

    /// Add one runtime-spring row (validated; the two
    /// admission evidences stay exactly as supplied).
    pub fn add_spring_row(&mut self, row: SpringSetRow) -> SecResult<()> {
        row.validate()?;
        if self.census.springs.len() >= MAX_SPRING_ROWS {
            return fail(TG_SECM_GRAMMAR_RANGE, "spring row bound exceeded");
        }
        self.census.springs.push(row);
        Ok(())
    }

    pub fn finish(mut self) -> GrammarCensus {
        self.census.regions.sort_by(|a, b| a.region.cmp(&b.region));
        self.census
    }
}

// ----------------------------------------------------------------
// Census document: canonical form, freeze hash, strict parse.
// ----------------------------------------------------------------

fn spring_row_to_value(r: &SpringSetRow) -> Value {
    let mut m = Map::new();
    m.insert("source".into(), Value::String(r.source.clone()));
    m.insert("sets".into(), Value::from(r.sets));
    m.insert("parameter_groups".into(), Value::from(r.parameter_groups));
    let opt = |x: Option<f64>| match x {
        Some(v) => num(v),
        None => Value::Null,
    };
    m.insert("omega_min".into(), opt(r.omega_min));
    m.insert("omega_max".into(), opt(r.omega_max));
    m.insert("zeta_min".into(), opt(r.zeta_min));
    m.insert("zeta_max".into(), opt(r.zeta_max));
    m.insert(
        "single_particle_evaluated".into(),
        Value::from(r.single_particle_evaluated),
    );
    m.insert(
        "single_particle_admitted".into(),
        Value::from(r.single_particle_admitted),
    );
    m.insert("chain_evaluated".into(), Value::from(r.chain_evaluated));
    m.insert("chain_admitted".into(), Value::from(r.chain_admitted));
    m.insert("provenance".into(), Value::String(r.provenance.clone()));
    Value::Object(m)
}

impl GrammarCensus {
    /// Canonical JSON value (fixed field set and order,
    /// regions sorted by name — the builder's finish order).
    pub fn to_value(&self) -> Value {
        let mut m = Map::new();
        m.insert("format".into(), Value::String(GRAMMAR_FORMAT.into()));
        m.insert("clips_examined".into(), Value::from(self.clips_examined));
        m.insert(
            "channels_examined".into(),
            Value::from(self.channels_examined),
        );
        m.insert("held".into(), Value::from(self.held));
        m.insert("step".into(), Value::from(self.step));
        m.insert("continuous".into(), Value::from(self.continuous));
        m.insert("unclassified".into(), Value::from(self.unclassified));
        m.insert("ticks_total".into(), Value::from(self.ticks_total));
        m.insert(
            "regions".into(),
            Value::Array(
                self.regions
                    .iter()
                    .map(|r| {
                        let mut rm = Map::new();
                        rm.insert("region".into(), Value::String(r.region.clone()));
                        rm.insert("examined".into(), Value::from(r.examined));
                        rm.insert("held".into(), Value::from(r.held));
                        rm.insert("step".into(), Value::from(r.step));
                        rm.insert("continuous".into(), Value::from(r.continuous));
                        rm.insert("unclassified".into(), Value::from(r.unclassified));
                        Value::Object(rm)
                    })
                    .collect(),
            ),
        );
        let mut e = Map::new();
        e.insert("sets".into(), Value::from(self.expression_sets));
        e.insert("channels".into(), Value::from(self.expression_channels));
        e.insert("held".into(), Value::from(self.expression_held));
        e.insert("names".into(), Value::from(self.expression_names));
        m.insert("expression".into(), Value::Object(e));
        let mut s = Map::new();
        s.insert("events".into(), Value::from(self.swap_events));
        s.insert("clips".into(), Value::from(self.swap_clips));
        m.insert("swaps".into(), Value::Object(s));
        m.insert(
            "springs".into(),
            Value::Array(self.springs.iter().map(spring_row_to_value).collect()),
        );
        Value::Object(m)
    }

    /// Canonical serialisation: the byte form that is hashed
    /// and that round-trips byte-identically.
    pub fn canonical_bytes(&self) -> Vec<u8> {
        serde_json::to_string(&self.to_value())
            .expect("census values are always serialisable")
            .into_bytes()
    }

    /// Freeze-hash identity (SHA-256 of the canonical bytes).
    pub fn sha256_hex(&self) -> String {
        sha256_hex(&self.canonical_bytes())
    }

    /// Parse a canonical census document (field-strict) and
    /// validate its accounting invariants.
    pub fn from_bytes(bytes: &[u8]) -> SecResult<GrammarCensus> {
        let doc: Value = serde_json::from_slice(bytes).map_err(|e| {
            SecError::new(
                TG_SECM_GRAMMAR_MALFORMED,
                format!("census is not JSON: {e}"),
            )
        })?;
        census_from_value(&doc)
    }
}

fn obj<'a>(v: &'a Value, what: &str) -> SecResult<&'a Map<String, Value>> {
    v.as_object().ok_or_else(|| {
        SecError::new(
            TG_SECM_GRAMMAR_STRUCTURE,
            format!("{what} is not an object"),
        )
    })
}

fn exact_keys(m: &Map<String, Value>, keys: &[&str], what: &str) -> SecResult<()> {
    if m.len() != keys.len() || keys.iter().any(|k| !m.contains_key(*k)) {
        return fail(
            TG_SECM_GRAMMAR_STRUCTURE,
            format!("{what} field set mismatch (fields are strict; no derived or extra fields)"),
        );
    }
    Ok(())
}

fn req_u32(m: &Map<String, Value>, key: &str, what: &str) -> SecResult<u32> {
    let v = m
        .get(key)
        .ok_or_else(|| SecError::new(TG_SECM_GRAMMAR_STRUCTURE, format!("{what}.{key} missing")))?;
    let n = v.as_u64().ok_or_else(|| {
        SecError::new(
            TG_SECM_GRAMMAR_STRUCTURE,
            format!("{what}.{key} is not a count"),
        )
    })?;
    u32::try_from(n)
        .map_err(|_| SecError::new(TG_SECM_GRAMMAR_RANGE, format!("{what}.{key} out of range")))
}

fn req_u64(m: &Map<String, Value>, key: &str, what: &str) -> SecResult<u64> {
    let v = m
        .get(key)
        .ok_or_else(|| SecError::new(TG_SECM_GRAMMAR_STRUCTURE, format!("{what}.{key} missing")))?;
    v.as_u64().ok_or_else(|| {
        SecError::new(
            TG_SECM_GRAMMAR_STRUCTURE,
            format!("{what}.{key} is not a count"),
        )
    })
}

fn req_str(m: &Map<String, Value>, key: &str, what: &str) -> SecResult<String> {
    let v = m
        .get(key)
        .ok_or_else(|| SecError::new(TG_SECM_GRAMMAR_STRUCTURE, format!("{what}.{key} missing")))?;
    v.as_str().map(str::to_string).ok_or_else(|| {
        SecError::new(
            TG_SECM_GRAMMAR_STRUCTURE,
            format!("{what}.{key} is not a string"),
        )
    })
}

fn req_opt_f64(m: &Map<String, Value>, key: &str, what: &str) -> SecResult<Option<f64>> {
    let v = m
        .get(key)
        .ok_or_else(|| SecError::new(TG_SECM_GRAMMAR_STRUCTURE, format!("{what}.{key} missing")))?;
    if v.is_null() {
        return Ok(None);
    }
    v.as_f64().map(Some).ok_or_else(|| {
        SecError::new(
            TG_SECM_GRAMMAR_STRUCTURE,
            format!("{what}.{key} is not a number or null"),
        )
    })
}

fn spring_row_from_value(v: &Value) -> SecResult<SpringSetRow> {
    let m = obj(v, "spring row")?;
    exact_keys(
        m,
        &[
            "source",
            "sets",
            "parameter_groups",
            "omega_min",
            "omega_max",
            "zeta_min",
            "zeta_max",
            "single_particle_evaluated",
            "single_particle_admitted",
            "chain_evaluated",
            "chain_admitted",
            "provenance",
        ],
        "spring row",
    )?;
    let row = SpringSetRow {
        source: req_str(m, "source", "spring row")?,
        sets: req_u32(m, "sets", "spring row")?,
        parameter_groups: req_u32(m, "parameter_groups", "spring row")?,
        omega_min: req_opt_f64(m, "omega_min", "spring row")?,
        omega_max: req_opt_f64(m, "omega_max", "spring row")?,
        zeta_min: req_opt_f64(m, "zeta_min", "spring row")?,
        zeta_max: req_opt_f64(m, "zeta_max", "spring row")?,
        single_particle_evaluated: req_u32(m, "single_particle_evaluated", "spring row")?,
        single_particle_admitted: req_u32(m, "single_particle_admitted", "spring row")?,
        chain_evaluated: req_u32(m, "chain_evaluated", "spring row")?,
        chain_admitted: req_u32(m, "chain_admitted", "spring row")?,
        provenance: req_str(m, "provenance", "spring row")?,
    };
    row.validate()?;
    Ok(row)
}

fn census_from_value(doc: &Value) -> SecResult<GrammarCensus> {
    let m = obj(doc, "census")?;
    exact_keys(
        m,
        &[
            "format",
            "clips_examined",
            "channels_examined",
            "held",
            "step",
            "continuous",
            "unclassified",
            "ticks_total",
            "regions",
            "expression",
            "swaps",
            "springs",
        ],
        "census",
    )?;
    if req_str(m, "format", "census")? != GRAMMAR_FORMAT {
        return fail(TG_SECM_GRAMMAR_MALFORMED, "census format tag mismatch");
    }
    let mut census = GrammarCensus {
        clips_examined: req_u32(m, "clips_examined", "census")?,
        channels_examined: req_u32(m, "channels_examined", "census")?,
        held: req_u32(m, "held", "census")?,
        step: req_u32(m, "step", "census")?,
        continuous: req_u32(m, "continuous", "census")?,
        unclassified: req_u32(m, "unclassified", "census")?,
        ticks_total: req_u64(m, "ticks_total", "census")?,
        ..GrammarCensus::default()
    };
    if census.channels_examined
        != census.held + census.step + census.continuous + census.unclassified
    {
        return fail(
            TG_SECM_GRAMMAR_STRUCTURE,
            "census channel accounting does not reconcile",
        );
    }
    let regions = m.get("regions").and_then(Value::as_array).ok_or_else(|| {
        SecError::new(TG_SECM_GRAMMAR_STRUCTURE, "census.regions is not an array")
    })?;
    if regions.len() > MAX_REGIONS {
        return fail(TG_SECM_GRAMMAR_RANGE, "region bound exceeded");
    }
    let mut region_examined: u64 = 0;
    for rv in regions {
        let rm = obj(rv, "region row")?;
        exact_keys(
            rm,
            &[
                "region",
                "examined",
                "held",
                "step",
                "continuous",
                "unclassified",
            ],
            "region row",
        )?;
        let row = RegionRow {
            region: req_str(rm, "region", "region row")?,
            examined: req_u32(rm, "examined", "region row")?,
            held: req_u32(rm, "held", "region row")?,
            step: req_u32(rm, "step", "region row")?,
            continuous: req_u32(rm, "continuous", "region row")?,
            unclassified: req_u32(rm, "unclassified", "region row")?,
        };
        if row.examined != row.held + row.step + row.continuous + row.unclassified {
            return fail(
                TG_SECM_GRAMMAR_STRUCTURE,
                "region row accounting does not reconcile",
            );
        }
        region_examined += u64::from(row.examined);
        census.regions.push(row);
    }
    if region_examined > u64::from(census.channels_examined) {
        return fail(
            TG_SECM_GRAMMAR_STRUCTURE,
            "region rows exceed the channel denominator",
        );
    }
    let e = obj(
        m.get("expression")
            .ok_or_else(|| SecError::new(TG_SECM_GRAMMAR_STRUCTURE, "census.expression missing"))?,
        "expression",
    )?;
    exact_keys(e, &["sets", "channels", "held", "names"], "expression")?;
    census.expression_sets = req_u32(e, "sets", "expression")?;
    census.expression_channels = req_u32(e, "channels", "expression")?;
    census.expression_held = req_u32(e, "held", "expression")?;
    census.expression_names = req_u32(e, "names", "expression")?;
    if census.expression_held > census.expression_channels {
        return fail(
            TG_SECM_GRAMMAR_STRUCTURE,
            "expression held exceeds its channel denominator",
        );
    }
    let s = obj(
        m.get("swaps")
            .ok_or_else(|| SecError::new(TG_SECM_GRAMMAR_STRUCTURE, "census.swaps missing"))?,
        "swaps",
    )?;
    exact_keys(s, &["events", "clips"], "swaps")?;
    census.swap_events = req_u32(s, "events", "swaps")?;
    census.swap_clips = req_u32(s, "clips", "swaps")?;
    if census.swap_clips > census.swap_events {
        return fail(TG_SECM_GRAMMAR_STRUCTURE, "swap clips exceed swap events");
    }
    let springs = m.get("springs").and_then(Value::as_array).ok_or_else(|| {
        SecError::new(TG_SECM_GRAMMAR_STRUCTURE, "census.springs is not an array")
    })?;
    if springs.len() > MAX_SPRING_ROWS {
        return fail(TG_SECM_GRAMMAR_RANGE, "spring row bound exceeded");
    }
    for sv in springs {
        census.springs.push(spring_row_from_value(sv)?);
    }
    Ok(census)
}

// ----------------------------------------------------------------
// The comparison reading (reading of record, D3).
// ----------------------------------------------------------------

fn gradient(x: &[f64], h: f64) -> Vec<f64> {
    let n = x.len();
    let mut out = vec![0.0; n];
    if n < 2 {
        return out;
    }
    out[0] = (x[1] - x[0]) / h;
    out[n - 1] = (x[n - 1] - x[n - 2]) / h;
    for i in 1..n - 1 {
        out[i] = (x[i + 1] - x[i - 1]) / (2.0 * h);
    }
    out
}

fn mean_std(x: &[f64]) -> (f64, f64) {
    let mean = x.iter().sum::<f64>() / x.len() as f64;
    let var = x.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / x.len() as f64;
    (mean, var.sqrt())
}

fn energy(x: &[f64], fs: f64) -> f64 {
    gradient(x, 1.0 / fs).iter().map(|v| v * v).sum()
}

/// Q-SECO position form for one driver/secondary pair:
/// (activity share of the pair, peak signed corr, lag s).
/// This is the landed gate definition, promoted to the
/// core's single canonical copy; the gate examples keep
/// their own copies for gate reproducibility and new work
/// uses this one.
pub fn seco_position(driver: &[f64], secondary: &[f64], fs: f64) -> Option<(f64, f64, f64)> {
    let d_energy = energy(driver, fs);
    let s_energy = energy(secondary, fs);
    if d_energy + s_energy <= 0.0 {
        return None;
    }
    let znorm = |x: &[f64]| -> Vec<f64> {
        let (m, s) = mean_std(x);
        x.iter().map(|v| (v - m) / (s + 1e-12)).collect()
    };
    let dn = znorm(driver);
    let sn = znorm(secondary);
    let maxlag = (0.5 * fs) as i32;
    let (mut best, mut best_lag) = (f64::NEG_INFINITY, 0i32);
    for lag in -maxlag..=maxlag {
        let (a, b): (&[f64], &[f64]) = if lag >= 0 {
            let l = lag as usize;
            if l >= dn.len() {
                continue;
            }
            (&dn[..dn.len() - l], &sn[l..])
        } else {
            let l = (-lag) as usize;
            if l >= dn.len() {
                continue;
            }
            (&dn[l..], &sn[..sn.len() - l])
        };
        if a.len() < 16 {
            continue;
        }
        let c = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum::<f64>() / a.len() as f64;
        if c > best {
            best = c;
            best_lag = lag;
        }
    }
    Some((
        s_energy / (d_energy + s_energy),
        best,
        f64::from(best_lag) / fs,
    ))
}

/// Least-squares fit y ~ a·sin(ωt) + b·cos(ωt) + c over
/// samples [skip..], sample i at global time
/// (t0_frames + i)/fs. Returns (phase lag in seconds of the
/// fitted component behind a pure sin(ωt) driver, fitted
/// amplitude, residual RMS / signal RMS). The W2 witness:
/// a phase measurement that uses no cross-correlation.
pub fn sine_fit_phase(
    y: &[f64],
    omega: f64,
    fs: f64,
    skip: usize,
    t0_frames: usize,
) -> (f64, f64, f64) {
    let n = y.len();
    let (mut ss2, mut sc2, mut scc, mut ss, mut sc, mut s1) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    let (mut ys, mut yc, mut y1, mut ysq) = (0.0, 0.0, 0.0, 0.0);
    for (i, &yi) in y.iter().enumerate().skip(skip) {
        let t = (t0_frames + i) as f64 / fs;
        let (s, c) = ((omega * t).sin(), (omega * t).cos());
        ss2 += s * s;
        sc2 += c * c;
        scc += s * c;
        ss += s;
        sc += c;
        s1 += 1.0;
        ys += yi * s;
        yc += yi * c;
        y1 += yi;
        ysq += yi * yi;
    }
    let det = ss2 * (sc2 * s1 - sc * sc) - scc * (scc * s1 - sc * ss) + ss * (scc * sc - sc2 * ss);
    let da = ys * (sc2 * s1 - sc * sc) - scc * (yc * s1 - sc * y1) + ss * (yc * sc - sc2 * y1);
    let db = ss2 * (yc * s1 - sc * y1) - ys * (scc * s1 - sc * ss) + ss * (scc * y1 - yc * ss);
    let dc = ss2 * (sc2 * y1 - yc * sc) - scc * (scc * y1 - yc * ss) + ys * (scc * sc - sc2 * ss);
    let (a, b, c0) = (da / det, db / det, dc / det);
    let amp = (a * a + b * b).sqrt();
    let psi = (-b).atan2(a);
    let lag = psi / omega;
    let mut resid = 0.0;
    for (i, &yi) in y.iter().enumerate().skip(skip) {
        let t = (t0_frames + i) as f64 / fs;
        let fit = a * (omega * t).sin() + b * (omega * t).cos() + c0;
        resid += (yi - fit) * (yi - fit);
    }
    let cnt = (n - skip) as f64;
    let rel = (resid / cnt).sqrt() / ((ysq / cnt).sqrt() + 1e-300);
    (lag, amp, rel)
}

/// Dominant frequency of a series by autocorrelation: the
/// lag of the strongest autocorrelation peak over lags
/// [2, n/2], as a frequency. The estimator the W2 witness
/// uses when the caller does not declare the drive
/// frequency; deterministic. Returns None when the series
/// is too short or has no positive peak.
pub fn dominant_frequency(x: &[f64], fs: f64) -> Option<f64> {
    let n = x.len();
    if n < 32 {
        return None;
    }
    let (m, _) = mean_std(x);
    let xc: Vec<f64> = x.iter().map(|v| v - m).collect();
    let max_lag = n / 2;
    let (mut best, mut best_lag) = (f64::NEG_INFINITY, 0usize);
    for lag in 2..=max_lag {
        let mut acc = 0.0;
        for i in 0..n - lag {
            acc += xc[i] * xc[i + lag];
        }
        let c = acc / (n - lag) as f64;
        if c > best {
            best = c;
            best_lag = lag;
        }
    }
    if best <= 0.0 || best_lag == 0 {
        return None;
    }
    Some(fs / best_lag as f64)
}

fn percentile(vals: &[f64], p: f64) -> f64 {
    let mut v = vals.to_vec();
    v.sort_by(|a, b| a.partial_cmp(b).expect("finite readings"));
    if v.len() == 1 {
        return v[0];
    }
    let rank = p / 100.0 * (v.len() - 1) as f64;
    let lo = rank.floor() as usize;
    let hi = (lo + 1).min(v.len() - 1);
    let frac = rank - lo as f64;
    v[lo] + (v[hi] - v[lo]) * frac
}

/// W4: the regime declaration accompanying a lag claim.
#[derive(Debug, Clone, PartialEq)]
pub struct RegimeDeclaration {
    /// Driver band (Hz), as declared by the caller.
    pub driver_band_hz: [f64; 2],
    /// Ω/ω at the band midpoint against the representative
    /// follower ω: the follower-regime coordinate.
    pub omega_over_omega: f64,
    /// Plumb crossover frequency sqrt(g/L_eff)/(2π) (Hz).
    pub crossover_hz: f64,
    /// Band midpoint below the crossover: the plumb-pinned
    /// regime, where a deviation-series lag is void by
    /// construction and the absolute phase is ≈ 0 with a
    /// crushed fitted amplitude.
    pub below_crossover: bool,
}

/// One node's reading (W3: the per-node profile is part of
/// the report, never only the median).
#[derive(Debug, Clone, PartialEq)]
pub struct NodeReading {
    /// Activity share read on the deviation δ = φ − θ.
    pub activity_delta: f64,
    /// Peak signed corr of the absolute pair (θ_i, φ_i).
    pub corr: f64,
    /// Lag of the absolute pair, seconds.
    pub lag_s: f64,
    /// W1: this node's corr clears the floor.
    pub readable: bool,
    /// W2: sine-fit lag at the dominant frequency, when the
    /// witness applies (tone-like driver); None otherwise.
    pub sine_fit_lag_s: Option<f64>,
    /// W2/W4: fitted follower amplitude over fitted driver
    /// amplitude at the dominant frequency, when computed.
    pub fitted_amp_ratio: Option<f64>,
}

/// Whether a response report's lag is readable at all (W1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LagReadability {
    Readable,
    NotReadable,
}

/// A spring-response measurement under the reading of
/// record: per-node absolute readings, gate-identical
/// median aggregation, and the witness set. This report
/// carries no bar and no pass/fail: bars are set by gate
/// definitions over reports, not by the measurement.
#[derive(Debug, Clone, PartialEq)]
pub struct ResponseReport {
    pub nodes: Vec<NodeReading>,
    pub median_activity: f64,
    pub median_corr: f64,
    pub median_lag_s: f64,
    pub readability: LagReadability,
    pub regime: RegimeDeclaration,
}

/// Measure a chain's response: `theta[i]` is node i's
/// animated angle series, `phi[i]` its evaluated angle
/// series (the gate's extraction), all at `fs`.
/// `omega_rep`/`g_over_l` describe the representative
/// follower for the W4 declaration; `driver_band_hz` is
/// the driver's declared band. Returns None when no node
/// yields a reading (zero-energy pairs throughout).
pub fn measure_response(
    theta: &[Vec<f64>],
    phi: &[Vec<f64>],
    fs: f64,
    omega_rep: f64,
    g_over_l: f64,
    driver_band_hz: [f64; 2],
) -> Option<ResponseReport> {
    if theta.is_empty() || theta.len() != phi.len() {
        return None;
    }
    // W2 setup: the dominant frequency of the root driver
    // (node 0's animated series stands for the pose driver;
    // in rigid-rotation fixtures every θ_i is that series).
    let dom_hz = dominant_frequency(&theta[0], fs);
    let tone_like = dom_hz.map(|f| 1.0 / f < 2.0 * 0.5).unwrap_or(false);
    let mut nodes = Vec::with_capacity(theta.len());
    for (th, ph) in theta.iter().zip(phi.iter()) {
        if th.len() != ph.len() || th.len() < 16 {
            continue;
        }
        let delta: Vec<f64> = ph.iter().zip(th.iter()).map(|(p, t)| p - t).collect();
        let Some(abs) = seco_position(th, ph, fs) else {
            continue;
        };
        let dev = seco_position(th, &delta, fs);
        let (sine_lag, amp_ratio) = if tone_like {
            let om =
                std::f64::consts::TAU * dom_hz.expect("tone-like implies a dominant frequency");
            let (lag_f, amp_f, _) = sine_fit_phase(ph, om, fs, 0, 0);
            let (_, amp_d, _) = sine_fit_phase(th, om, fs, 0, 0);
            (
                Some(lag_f),
                if amp_d > 0.0 {
                    Some(amp_f / amp_d)
                } else {
                    None
                },
            )
        } else {
            (None, None)
        };
        nodes.push(NodeReading {
            activity_delta: dev.map(|d| d.0).unwrap_or(0.0),
            corr: abs.1,
            lag_s: abs.2,
            readable: abs.1 >= CORR_FLOOR,
            sine_fit_lag_s: sine_lag,
            fitted_amp_ratio: amp_ratio,
        });
    }
    if nodes.is_empty() {
        return None;
    }
    let median_activity = percentile(
        &nodes.iter().map(|n| n.activity_delta).collect::<Vec<_>>(),
        50.0,
    );
    let median_corr = percentile(&nodes.iter().map(|n| n.corr).collect::<Vec<_>>(), 50.0);
    let median_lag_s = percentile(&nodes.iter().map(|n| n.lag_s).collect::<Vec<_>>(), 50.0);
    let band_mid = 0.5 * (driver_band_hz[0] + driver_band_hz[1]);
    let crossover_hz = g_over_l.max(0.0).sqrt() / std::f64::consts::TAU;
    Some(ResponseReport {
        nodes,
        median_activity,
        median_corr,
        median_lag_s,
        readability: if median_corr >= CORR_FLOOR {
            LagReadability::Readable
        } else {
            LagReadability::NotReadable
        },
        regime: RegimeDeclaration {
            driver_band_hz,
            omega_over_omega: if omega_rep > 0.0 {
                std::f64::consts::TAU * band_mid / omega_rep
            } else {
                0.0
            },
            crossover_hz,
            below_crossover: band_mid < crossover_hz,
        },
    })
}
