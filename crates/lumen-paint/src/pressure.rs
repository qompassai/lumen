//! Pressure models. This module is the ONE home of the pressure
//! formula (SPEC.md): the shader texts in `assets/` carry the same
//! constants, and a test asserts they agree.

use serde::{Deserialize, Serialize};

use crate::prng::{SALT_EXPONENT, SALT_PEAK, hash01};
use crate::spec::PaintError;

/// Asymmetric bump half-width factor before the peak, applied to the
/// common base half-width (half the stroke length); the smaller
/// after-peak factor makes the trailing edge steeper. Mirrored in
/// `assets/glsl/pressure.glsl` and `assets/wgsl/pressure.wgsl`.
pub const BUMP_HW_BEFORE: f64 = 1.2;
/// Asymmetric bump half-width after the peak.
pub const BUMP_HW_AFTER: f64 = 0.8;

/// Entries in a sampled custom pressure table.
pub const CUSTOM_TABLE_LEN: usize = 257;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "model", rename_all = "lowercase")]
pub enum PressureModel {
    Bump {
        peak: f64,
        exponent: f64,
        min: f64,
        max: f64,
    },
    Custom {
        table: Vec<f64>,
    },
    Linear {
        min: f64,
        max: f64,
    },
}

impl PressureModel {
    /// The bump authoring rule from a seed (SPEC.md): peak and
    /// exponent are seed-randomised, min/max are the estate defaults.
    pub fn bump_from_seed(seed: u64) -> Self {
        PressureModel::Bump {
            peak: 0.2 + 0.6 * hash01(seed, 0, SALT_PEAK),
            exponent: 2.0 * (3.0 + 0.5 * hash01(seed, 0, SALT_EXPONENT)),
            min: 0.25,
            max: 1.0,
        }
    }

    pub fn validate(&self) -> Result<(), PaintError> {
        match self {
            PressureModel::Bump {
                peak,
                exponent,
                min,
                max,
            } => {
                for (f, v) in [
                    ("peak", *peak),
                    ("exponent", *exponent),
                    ("min", *min),
                    ("max", *max),
                ] {
                    if !v.is_finite() {
                        return Err(PaintError::NonFinite(f.to_string()));
                    }
                }
                if !(0.0..=1.0).contains(peak) {
                    return Err(PaintError::OutOfRange("bump peak must be in [0, 1]".into()));
                }
                if *exponent <= 0.0 {
                    return Err(PaintError::OutOfRange("bump exponent must be > 0".into()));
                }
                if !(0.0..=2.0).contains(min) || !(0.0..=2.0).contains(max) {
                    return Err(PaintError::OutOfRange(
                        "bump min/max must be in [0, 2]".into(),
                    ));
                }
            }
            PressureModel::Custom { table } => {
                if table.len() != CUSTOM_TABLE_LEN {
                    return Err(PaintError::OutOfRange(format!(
                        "custom pressure table must have {CUSTOM_TABLE_LEN} entries, got {}",
                        table.len()
                    )));
                }
                for v in table {
                    if !v.is_finite() {
                        return Err(PaintError::NonFinite("custom table".into()));
                    }
                    if !(0.0..=2.0).contains(v) {
                        return Err(PaintError::PressureCurveOutOfRange(*v));
                    }
                }
            }
            PressureModel::Linear { min, max } => {
                if !min.is_finite() || !max.is_finite() {
                    return Err(PaintError::NonFinite("linear min/max".into()));
                }
                if !(0.0..=2.0).contains(min) || !(0.0..=2.0).contains(max) {
                    return Err(PaintError::OutOfRange(
                        "linear min/max must be in [0, 2]".into(),
                    ));
                }
            }
        }
        Ok(())
    }

    /// Pressure at arc-length distance `d` along a stroke of total
    /// length `total`. A zero-length stroke yields the value at t = 0.
    pub fn value_at(&self, d: f64, total: f64) -> f64 {
        match self {
            PressureModel::Bump {
                peak,
                exponent,
                min,
                max,
            } => bump_value(d, total, *peak, *exponent, *min, *max),
            PressureModel::Custom { table } => {
                let t = if total > 0.0 {
                    (d / total).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let x = t * (CUSTOM_TABLE_LEN - 1) as f64;
                let i = (x.floor() as usize).min(CUSTOM_TABLE_LEN - 2);
                let f = x - i as f64;
                table[i] * (1.0 - f) + table[i + 1] * f
            }
            PressureModel::Linear { min, max } => {
                let t = if total > 0.0 {
                    (d / total).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                min + (max - min) * t
            }
        }
    }
}

/// The bump formula — the single home (SPEC.md). `peak` is a fraction
/// of `total`. There is one base half-width, half the stroke length;
/// the half-width before the peak is [`BUMP_HW_BEFORE`] x that base
/// and after the peak [`BUMP_HW_AFTER`] x it, so the trailing side is
/// always steeper, at any peak position.
pub fn bump_value(d: f64, total: f64, peak: f64, exponent: f64, min: f64, max: f64) -> f64 {
    if total <= 0.0 {
        return max;
    }
    let pd = peak * total;
    let base = total * 0.5;
    let x = if d < pd {
        (d - pd) / (base * BUMP_HW_BEFORE)
    } else {
        (d - pd) / (base * BUMP_HW_AFTER)
    };
    min + (max - min) / (1.0 + x.abs().powf(exponent))
}
