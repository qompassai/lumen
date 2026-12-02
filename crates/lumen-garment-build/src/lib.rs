//! lumen-garment-build — the G-W1 clothing-foundry builder,
//! lumen side (generic seeds only; cast content never enters
//! this crate, per the foundry design's Bloch split).
//!
//! Consumes a `resolved-garment/1` document (never a raw
//! template), a `body-parameters/1` document, a body surface
//! GLB, and an optional `garment-anchors/1` adapter document;
//! produces a fitted skinned garment GLB, a `garment-draft/1`
//! drafting document, and a `garment-fit-report/1`.
//! Pipeline: DRAFT → LOFT → TRANSFER → CENSUS → REPORT
//! (design §2). Any refusal aborts with no partial GLB.
//!
//! Implementation provenance (honest label): the drafting,
//! canonical-JSON, and input-verification modules are a
//! close port of the torogao side's `torogao-garment-build`
//! crate — the algorithm of record — re-expressed against
//! lumen-garment for dialect B and against this crate's own
//! mesh machinery (`mesh` module: GLB access, S0-style
//! census, W-5 correspondence, weight transfer, GLB sink),
//! which is implemented here because torogao-meshfit does
//! not exist on the lumen side. Cross-implementation
//! agreement with the torogao builder is gate T-G6:
//! byte-identical F1 outputs. Two emitted identity strings
//! (`asset.generator` and the fit report's `builder`) name
//! the shared builder format and version and are emitted
//! verbatim by both implementations so that agreement is
//! measurable on the whole artefact.
//!
//! Cure port (2026-12-02): the E2E-16R3 joint-class cure and
//! the E2E-17 `section_chains` cure are ported here from the
//! shared builder law's crate of record — `garment-build`,
//! homed in boudoir (NTRanch/boudoir, `crates/garment-build`)
//! by the Owner's ruling of 2026-12-02. Parity is gated
//! against that crate's recorded behaviour (Alma bust section
//! 0.9401 m, residual 0.0042, draft freeze `bfd48ed5…`; F1
//! outputs in T-G6 agreement). Torogao's in-tree
//! `torogao-garment-build` remains the pre-cure sibling; this
//! crate does not depend on it, nor on boudoir — the shared
//! law travels as this crate's own bundled copy, per the
//! lumen/torogao independence rule.

pub mod body;
pub mod build;
pub mod canonical;
pub mod draft;
pub mod error;
pub mod inputs;
pub mod mesh;

pub use error::{GwbError, GwbResult};
