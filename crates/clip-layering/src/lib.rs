//! `clip_layering` — the layering surface for extracted clips.
//!
//! The census population of record (RE3 Unity clip census, as
//! extracted by the fluidity lanes) is per-clip channel arrays:
//! scalar animation curves with no node topology. The landed
//! secondary-motion solver (`motion_scene_core::secondary_chain3d`)
//! consumes a strand pose stream. This crate is the join between
//! them, built to the design filed in the commissioning lane
//! (`quality-gap1-layering-20261216/DESIGN.md`):
//!
//! - a clip's principal scalar channels (the measurement set of
//!   record: range >= 25% of the clip's p95 channel scale) are
//!   each layered independently — the channel's own series drives
//!   an 8-node hanging chain through the `chain3d` solver under a
//!   declared parameter set, and the tip node's solved absolute
//!   angle re-performs the channel's motion, written back onto
//!   the channel itself as dense keys on the clip's own grid;
//! - quaternion channels and non-principal channels are never
//!   touched: their key arrays are copied as raw payload bytes;
//! - the layered clip is emitted in the same census `.npz`
//!   format, byte-deterministic in (input, params), carrying a
//!   provenance block in its `_meta` — a frozen, hashable
//!   artefact under the D-1397 discipline.
//!
//! Everything here is a pure function of its inputs: no wall
//! clock, no RNG, no environment reads. Refusals (unparseable
//! store, solver error) are named errors, never panics and never
//! silent passes.

pub mod layer;
pub mod npz;
pub mod params;
pub mod series;

use std::fmt;

/// A named refusal. `code` is the stable machine-readable class
/// (TG-LAYER-* for this surface's own refusals; a solver refusal
/// carries the solver's own code through).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerError {
    pub code: &'static str,
    pub message: String,
}

impl LayerError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        LayerError {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for LayerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for LayerError {}

pub type LayerResult<T> = Result<T, LayerError>;
