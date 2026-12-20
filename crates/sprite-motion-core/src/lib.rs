//! sprite-motion-core: framework-free core for 2D sprite motion.
//!
//! Clean-room estate implementation of the mechanisms specified in the
//! programme's SPEC-RE.md and SPEC-EXPORT.md (hatch
//! `~/workspace/opensprite-adaptation-20261218/`). The core owns the rig
//! model, calibration, motion filtering, the clip model, frame editing,
//! animal rigs, and deterministic sprite-sheet + atlas export. It has no
//! dependency on any browser, camera, or pose-model runtime: tracked
//! motion enters only as frozen pose data and leaves only as frozen,
//! deterministic clip data (estate doctrine D-1397).
//!
//! Determinism is a design requirement: no wall-clock reads, no
//! randomness, and no hash-iteration-order dependence anywhere in this
//! crate. Group/mesh ordering is by first-occurrence scan order, exactly
//! as the reference implementation's insertion-ordered maps produce.
#![forbid(unsafe_code)]

pub mod animal;
pub mod commands;
pub mod dynamics;
pub mod edit;
pub mod export;
pub mod freeze;
pub mod frozen;
pub mod geom;
pub mod guide;
pub mod image;
pub mod json;
pub mod partrig;
pub mod pose;
pub mod registration;
pub mod render;
pub mod rig;
pub mod sha256;
pub mod tracking;

/// Errors raised on external input (files, JSON documents, images).
/// Internal invariants use `assert!` per Tiger Style; anything a caller
/// can cause through outside data is a typed error here.
#[derive(Debug)]
pub enum CoreError {
    /// Malformed JSON input; carries the byte offset of the failure.
    Json { offset: usize, message: String },
    /// A JSON value had the wrong shape for the document being read.
    Shape(String),
    /// PNG input outside the supported subset (see the `image` module).
    Png(String),
    /// A motion-guide document failed validation.
    Guide(String),
    /// An export input violated a named bound.
    Export(String),
    /// A candidate clip was refused at freeze, or a frozen
    /// document failed the frozen form's own validation.
    Freeze(String),
    /// A clip-editing command was refused by name, or a stack /
    /// session operation had nothing to act on.
    Edit(String),
}

impl std::fmt::Display for CoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CoreError::Json { offset, message } => {
                write!(f, "json error at byte {offset}: {message}")
            }
            CoreError::Shape(m) => write!(f, "shape error: {m}"),
            CoreError::Png(m) => write!(f, "png error: {m}"),
            CoreError::Guide(m) => write!(f, "guide error: {m}"),
            CoreError::Export(m) => write!(f, "export error: {m}"),
            CoreError::Freeze(m) => write!(f, "freeze error: {m}"),
            CoreError::Edit(m) => write!(f, "edit error: {m}"),
        }
    }
}

impl std::error::Error for CoreError {}

/// Result alias for fallible core operations on external input.
pub type CoreResult<T> = Result<T, CoreError>;
