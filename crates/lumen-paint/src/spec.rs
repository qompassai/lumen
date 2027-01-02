//! The stroke spec and the paint error type. Validation is
//! fail-closed: a spec that violates SPEC.md refuses whole.

use serde::{Deserialize, Serialize};

use crate::brush::Brush;
use crate::path::PathPiece;
use crate::pressure::PressureModel;

/// Hard cap on generated steps per stroke (grill record's cap).
pub const MAX_STEPS: u64 = 10_000_000;

#[derive(Debug, Clone, PartialEq)]
pub enum PaintError {
    /// A float field was NaN or infinite.
    NonFinite(String),
    /// A numeric field fell outside its named range.
    OutOfRange(String),
    /// A custom pressure table entry fell outside [0, 2].
    PressureCurveOutOfRange(f64),
    /// Spacing so small the stroke would exceed the step cap.
    StepCapExceeded(u64),
    /// Hatch spacing too small to advance the sweep.
    HatchSpacingTooSmall(f64),
    /// Hatch sweep would exceed the scanline cap.
    HatchLineCapExceeded,
    /// The document's format tag is not `lumen-paint/1`.
    BadFormat(String),
    /// Serialisation or parse failure.
    Json(String),
}

impl std::fmt::Display for PaintError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PaintError::NonFinite(field) => write!(f, "PAINT-NONFINITE: {field}"),
            PaintError::OutOfRange(msg) => write!(f, "PAINT-RANGE: {msg}"),
            PaintError::PressureCurveOutOfRange(v) => {
                write!(f, "PAINT-PRESSURE-CURVE: value {v} outside [0, 2]")
            }
            PaintError::StepCapExceeded(n) => {
                write!(f, "PAINT-STEP-CAP: {n} steps exceeds cap {MAX_STEPS}")
            }
            PaintError::HatchSpacingTooSmall(d) => {
                write!(f, "PAINT-HATCH-SPACING: spacing {d} too small to advance")
            }
            PaintError::HatchLineCapExceeded => {
                write!(f, "PAINT-HATCH-CAP: scanline cap exceeded")
            }
            PaintError::BadFormat(tag) => write!(f, "PAINT-FORMAT: unexpected format {tag}"),
            PaintError::Json(msg) => write!(f, "PAINT-JSON: {msg}"),
        }
    }
}

impl std::error::Error for PaintError {}

/// One stroke op: frozen spec = pieces + brush record + pressure
/// model + seed + colour, plus the per-path pressure envelope.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StrokeSpec {
    pub seed: u64,
    pub colour: [u8; 4],
    pub brush: Brush,
    pub pressure: PressureModel,
    pub pieces: Vec<PathPiece>,
    /// Per-path pressure envelope: sorted `[t, value]` points over
    /// t in [0, 1]; empty means a flat 1.0.
    #[serde(default)]
    pub envelope: Vec<[f64; 2]>,
}

impl StrokeSpec {
    pub fn new(seed: u64, colour: [u8; 4], brush: Brush, pieces: Vec<PathPiece>) -> Self {
        StrokeSpec {
            pressure: PressureModel::bump_from_seed(seed),
            seed,
            colour,
            brush,
            pieces,
            envelope: Vec::new(),
        }
    }

    pub fn validate(&self) -> Result<(), PaintError> {
        self.brush.validate()?;
        self.pressure.validate()?;
        for piece in &self.pieces {
            piece.validate()?;
        }
        let mut prev_t = f64::NEG_INFINITY;
        for pt in &self.envelope {
            if !pt[0].is_finite() || !pt[1].is_finite() {
                return Err(PaintError::NonFinite("envelope point".into()));
            }
            if !(0.0..=1.0).contains(&pt[0]) {
                return Err(PaintError::OutOfRange(
                    "envelope t must be in [0, 1]".into(),
                ));
            }
            if !(0.0..=2.0).contains(&pt[1]) {
                return Err(PaintError::OutOfRange(
                    "envelope value must be in [0, 2]".into(),
                ));
            }
            if pt[0] < prev_t {
                return Err(PaintError::OutOfRange(
                    "envelope points must be sorted by t".into(),
                ));
            }
            prev_t = pt[0];
        }
        // The step cap is checked at spec level so a hostile spacing
        // refuses before any raster work happens.
        self.step_count()?;
        Ok(())
    }

    pub fn total_length(&self) -> f64 {
        self.pieces.iter().map(|p| p.length()).sum()
    }

    /// Step distance in px at density 1.
    pub fn step_distance(&self) -> f64 {
        self.brush.spacing * self.brush.tip_diameter()
    }

    /// Number of walked steps (excluding end-cap steps), refusing
    /// past the cap by name.
    pub fn step_count(&self) -> Result<u64, PaintError> {
        let dist = self.step_distance();
        let mut total: u64 = 0;
        for piece in &self.pieces {
            let len = piece.length();
            if len > 0.0 {
                if dist <= 0.0 {
                    return Err(PaintError::StepCapExceeded(u64::MAX));
                }
                let n = (len / dist).round() as u64;
                total = total.saturating_add(n.max(1));
                if total > MAX_STEPS {
                    return Err(PaintError::StepCapExceeded(total));
                }
            }
        }
        Ok(total)
    }

    /// Envelope multiplier at stroke fraction `t`.
    pub fn envelope_at(&self, t: f64) -> f64 {
        if self.envelope.is_empty() {
            return 1.0;
        }
        let t = t.clamp(0.0, 1.0);
        let env = &self.envelope;
        if t <= env[0][0] {
            return env[0][1];
        }
        if t >= env[env.len() - 1][0] {
            return env[env.len() - 1][1];
        }
        for w in env.windows(2) {
            if t >= w[0][0] && t <= w[1][0] {
                let span = w[1][0] - w[0][0];
                if span <= 0.0 {
                    return w[1][1];
                }
                let f = (t - w[0][0]) / span;
                return w[0][1] * (1.0 - f) + w[1][1] * f;
            }
        }
        1.0
    }

    /// The spec scaled by a density factor: coordinates scale, and
    /// the brush weight scales with them so the pattern is a pure
    /// geometric scaling (SPEC.md density rule).
    pub fn scaled(&self, k: f64) -> Self {
        let mut brush = self.brush.clone();
        brush.weight *= k;
        StrokeSpec {
            seed: self.seed,
            colour: self.colour,
            brush,
            pressure: self.pressure.clone(),
            pieces: self.pieces.iter().map(|p| p.scaled(k)).collect(),
            envelope: self.envelope.clone(),
        }
    }
}
