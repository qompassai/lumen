//! Parameters, easing, and the typed error vocabulary for
//! the inbetween generator.
//!
//! Every parameter is exact data. A run's parameters are
//! echoed verbatim into its `lumen-inbetween-run/1` record,
//! so a generated level can always be traced back to the
//! numbers that produced it.

use std::fmt;

/// The format stamp of the run record this crate emits.
pub const RUN_RECORD_FORMAT: &str = "lumen-inbetween-run/1";
/// Upper bound on a resample anchor count (bounded work).
pub const RESAMPLE_POINTS_MAX: usize = 4096;

/// A typed refusal. `code` is the stable `IBT-*` vocabulary;
/// `message` names the offending parameter or stroke.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InbetweenError {
    /// Stable error code (`IBT-*`).
    pub code: &'static str,
    /// Human-readable detail.
    pub message: String,
}

impl fmt::Display for InbetweenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for InbetweenError {}

/// Result alias for inbetween operations.
pub type InbetweenResult<T> = Result<T, InbetweenError>;

pub(crate) fn err(code: &'static str, message: impl Into<String>) -> InbetweenError {
    InbetweenError {
        code,
        message: message.into(),
    }
}

/// The easing curve applied to `t` before interpolation.
/// The curve is data: its name is recorded in the run record
/// and its formula is fixed here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Easing {
    /// `e = t`.
    Linear,
    /// `e = t^3`.
    EaseIn,
    /// `e = 1 - (1 - t)^3`.
    EaseOut,
    /// `e = 4t^3` below `0.5`, else `1 - (-2t + 2)^3 / 2`.
    EaseInOut,
}

impl Easing {
    /// Applies the curve. Every curve here fixes `0` and `1`.
    pub fn apply(self, t: f64) -> f64 {
        match self {
            Easing::Linear => t,
            Easing::EaseIn => t * t * t,
            Easing::EaseOut => {
                let u = 1.0 - t;
                1.0 - u * u * u
            }
            Easing::EaseInOut => {
                if t < 0.5 {
                    4.0 * t * t * t
                } else {
                    let u = -2.0 * t + 2.0;
                    1.0 - u * u * u / 2.0
                }
            }
        }
    }

    /// The recorded name of the curve.
    pub fn name(self) -> &'static str {
        match self {
            Easing::Linear => "linear",
            Easing::EaseIn => "ease-in",
            Easing::EaseOut => "ease-out",
            Easing::EaseInOut => "ease-in-out",
        }
    }
}

/// What happens to a stroke that has no match on the other
/// side. The choice is a named parameter, and every unmatched
/// stroke is named in the correspondence report whichever
/// handling is chosen — nothing is silently dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnmatchedHandling {
    /// The stroke is carried into every in-between verbatim
    /// (A-side strokes at their A position, B-side strokes
    /// appended in B order).
    Hold,
    /// The stroke is carried with a derived palette style
    /// whose alpha is scaled by `(1 - e)` for an A-side
    /// stroke, `e` for a B-side stroke, where `e` is the
    /// eased parameter. The derived style is added to the
    /// output palette under a deterministic id.
    Fade,
    /// The stroke is omitted from the output and named in
    /// the report (exclude-with-report).
    Exclude,
}

impl UnmatchedHandling {
    /// The recorded name of the handling.
    pub fn name(self) -> &'static str {
        match self {
            UnmatchedHandling::Hold => "hold",
            UnmatchedHandling::Fade => "fade",
            UnmatchedHandling::Exclude => "exclude",
        }
    }
}

/// The full parameter set of a correspondence + generation
/// run. All fields are exact data.
#[derive(Debug, Clone, PartialEq)]
pub struct InbetweenParams {
    /// Maximum correspondence cost (mean sampled point
    /// distance, in canvas units) for two strokes to match.
    /// A pair whose cost exceeds this is not a match.
    pub match_threshold: f64,
    /// Handling for strokes with no match.
    pub unmatched: UnmatchedHandling,
    /// When `Some(n)`, matched pairs whose segment counts
    /// differ are interpolated by resampling both strokes to
    /// `n` anchors first. When `None`, such pairs are
    /// reported unmatched with reason `segment-count-mismatch`
    /// rather than interpolated approximately.
    pub resample_points: Option<usize>,
    /// The easing curve applied to each `t`.
    pub easing: Easing,
}

impl Default for InbetweenParams {
    fn default() -> Self {
        InbetweenParams {
            match_threshold: 40.0,
            unmatched: UnmatchedHandling::Exclude,
            resample_points: None,
            easing: Easing::Linear,
        }
    }
}

impl InbetweenParams {
    /// Validates the parameter set; the first defect found is
    /// the reported one (fixed check order, deterministic).
    pub fn validate(&self) -> InbetweenResult<()> {
        if !self.match_threshold.is_finite() || self.match_threshold < 0.0 {
            return Err(err(
                "IBT-101",
                format!(
                    "match_threshold = {} is not a finite non-negative number",
                    self.match_threshold
                ),
            ));
        }
        if let Some(n) = self.resample_points
            && !(2..=RESAMPLE_POINTS_MAX).contains(&n)
        {
            return Err(err(
                "IBT-101",
                format!("resample_points = {n} is outside 2..={RESAMPLE_POINTS_MAX}"),
            ));
        }
        Ok(())
    }
}
