//! lumen-interchange — XDTS and OCA export from the shared
//! core (OpenToonz adaptation walk Item 14, interchange half;
//! Owner ruling 2026-12-01: interchange export commissioned
//! standalone, ahead of any host ruling).
//!
//! Two projections of estate artefacts into the interchange
//! formats of the wider 2D pipeline:
//!
//! - **XDTS** (eXchange Digital Time Sheet, CELSYS / Toei
//!   Animation; spec version 10, 2022-12-06): the exposure
//!   timing of a motion-clip document — its `exposure`
//!   section's tracks and cells — written as a digital
//!   timesheet: tracks become columns, cell assignments and
//!   holds become change points, the clip range becomes the
//!   sheet duration. The schema has no frame-rate field,
//!   so every export carries a rate sidecar
//!   (`lumen-interchange-xdts-sidecar/1`, see
//!   [`xdts_sidecar`]) holding the exact rate, hash-bound
//!   to the export's bytes.
//! - **OCA** (Open Cel Animation, RxLaboratory; spec 1.3.0):
//!   a scene's layers — vector levels and paint layers, with
//!   their blending, opacity, and per-frame exposure — written
//!   as an `.oca` folder: one JSON document plus one media
//!   file per exposed frame (SVG for vector levels, PNG for
//!   paint layers). The scene census is also a public
//!   validation entry point ([`oca::validate_scene`], and
//!   the CLI's `validate-oca` command), so a scene document
//!   can be checked where it is authored, before any export
//!   is attempted.
//!
//! Export only. No importer is built here: the estate formats
//! remain the source of truth, and an export is a projection
//! of them, never a round trip back into the estate. (The
//! `xdts_parse` module is a conformance reader — it reads an
//! XDTS file back to a timing table so the gates can verify
//! the writer against an independent parse; it builds no
//! estate artefact. [`xdts_sidecar::parse_xdts_with_sidecar`]
//! is its pairing-aware form: it verifies a rate sidecar
//! against the document and recovers the rate.)
//!
//! The loss report is the contract's core. Anything the
//! target format cannot express is reported by name and
//! count in a [`LossReport`] — machine-readable, and
//! human-readable without tooling. Silent loss is a defect:
//! a construct with no target equivalent is either reported
//! or the export refuses.
//!
//! Determinism: a fixed source exports to byte-identical
//! files. No timestamps, host names, or environment data are
//! written; identifiers that the target formats require are
//! derived from the source's own content and order.
//!
//! Independence (Owner ruling 2026-12-01): this crate is a
//! self-contained shared-core crate. It depends on neither
//! engine; lumen and torogao each bundle and consume it on
//! their own, so each app stands alone when published.

#![forbid(unsafe_code)]

pub mod oca;
pub mod report;
pub mod svg;
pub mod timesheet;
pub mod xdts;
pub mod xdts_parse;
pub mod xdts_sidecar;

use std::fmt;

/// A typed refusal from the interchange layer: a stable
/// `INT-` code plus a human message. Refusals are
/// fail-closed: a source that cannot be projected honestly
/// is refused, never repaired, clamped, or silently dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterchangeError {
    /// The stable machine-readable code (for example
    /// `INT-EXP-GAP`).
    pub code: &'static str,
    /// The human-readable explanation.
    pub message: String,
}

impl InterchangeError {
    /// Builds a refusal with a stable code and a message.
    pub fn new(code: &'static str, message: impl Into<String>) -> InterchangeError {
        InterchangeError {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for InterchangeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for InterchangeError {}

/// The result type every interchange operation returns.
pub type InterchangeResult<T> = Result<T, InterchangeError>;
