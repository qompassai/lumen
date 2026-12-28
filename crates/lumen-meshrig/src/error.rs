//! Named refusals for the mesh-rig crate. Every failure is a named
//! variant with a path-qualified message; nothing in this crate
//! panics on untrusted input.

use std::fmt;

/// A refusal raised while parsing, validating, converting or
/// evaluating a mesh rig.
#[derive(Debug, Clone, PartialEq)]
pub enum RigError {
    /// The input was not well-formed JSON, or a field had the wrong
    /// JSON type. Carries serde's message.
    Json(String),
    /// `version` was not the supported rig format version (1).
    UnsupportedVersion(u64),
    /// A numeric field was NaN or infinite at `path`.
    NonFinite { path: String },
    /// A field that must be positive (radius, cell size, length)
    /// was zero or negative at `path`.
    NonPositive { path: String },
    /// A `[start, end]` band whose start was not below its end.
    BadBand { path: String },
    /// The rig did not carry exactly two eyes / two cheeks.
    EyeCount { what: &'static str, got: usize },
    /// Some but not all of an eye's generated lid-sample group
    /// (`x0`/`x1`/`top`/`bot`) were present.
    PartialLidSamples { eye: usize },
    /// A lid sample curve did not have exactly 24 entries.
    LidSampleLen {
        eye: usize,
        field: &'static str,
        got: usize,
    },
    /// A polygon had too few points, or an eye opening polygon had
    /// zero width so lid curves cannot be sampled.
    DegeneratePolygon { path: String },
    /// A strand / accessory name was empty or outside
    /// `[A-Za-z0-9_-]`.
    BadName { path: String, name: String },
    /// An accessory `split` outside the open interval (0, 1).
    SplitOutOfRange { accessory: String, split: f64 },
    /// An accessory search box was inverted or outside the image.
    BadBox { accessory: String },
    /// A view padding outside its documented range.
    BadView { field: &'static str, value: f64 },
    /// An estate parameter id this format does not know.
    UnknownParameter(String),
    /// An estate parameter value outside its declared range;
    /// converting it would lose information, so it is refused.
    ParamOutOfRange {
        id: String,
        value: f64,
        min: f64,
        max: f64,
    },
}

impl fmt::Display for RigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RigError::Json(m) => write!(f, "rig.json: {m}"),
            RigError::UnsupportedVersion(v) => {
                write!(
                    f,
                    "rig.version: unsupported rig format version {v} (expected 1)"
                )
            }
            RigError::NonFinite { path } => write!(f, "{path}: value must be finite"),
            RigError::NonPositive { path } => write!(f, "{path}: value must be positive"),
            RigError::BadBand { path } => {
                write!(f, "{path}: band start must be below band end")
            }
            RigError::EyeCount { what, got } => {
                write!(f, "{what}: exactly two entries required, got {got}")
            }
            RigError::PartialLidSamples { eye } => write!(
                f,
                "eyes[{eye}]: lid sample group x0/x1/top/bot must be all present or all omitted"
            ),
            RigError::LidSampleLen { eye, field, got } => write!(
                f,
                "eyes[{eye}].{field}: lid curves carry exactly 24 samples, got {got}"
            ),
            RigError::DegeneratePolygon { path } => {
                write!(
                    f,
                    "{path}: polygon is degenerate (too few points or zero extent)"
                )
            }
            RigError::BadName { path, name } => {
                write!(f, "{path}: name {name:?} is empty or outside [A-Za-z0-9_-]")
            }
            RigError::SplitOutOfRange { accessory, split } => write!(
                f,
                "accessories[{accessory}].split: {split} is outside the open interval (0, 1)"
            ),
            RigError::BadBox { accessory } => write!(
                f,
                "accessories[{accessory}].box: box is inverted or outside the image"
            ),
            RigError::BadView { field, value } => {
                write!(f, "view.{field}: {value} is outside its documented range")
            }
            RigError::UnknownParameter(id) => {
                write!(f, "parameters: unknown estate parameter id {id:?}")
            }
            RigError::ParamOutOfRange {
                id,
                value,
                min,
                max,
            } => write!(
                f,
                "parameters.{id}: value {value} is outside the declared range [{min}, {max}]"
            ),
        }
    }
}

impl std::error::Error for RigError {}

impl From<serde_json::Error> for RigError {
    fn from(e: serde_json::Error) -> Self {
        RigError::Json(e.to_string())
    }
}
