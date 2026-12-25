//! lumen-garment — parametric garment and hair templates
//! for characters (Owner order 2026-12-01: any consistent
//! requirement for characters, like hair and clothes, gets
//! tooling in torogao/lumen with templates for each).
//!
//! Characters carry recurring requirements — hair,
//! garments, undergarments — that used to live as ad-hoc
//! per-character spec fields. This crate is the template
//! system for them: formats `garment-template/1` and
//! `hair-template/1` hold parametric pattern data (panels
//! and hair geometry as measurements *relative to a body*,
//! never meshes), the binding resolves template × body to
//! concrete measurements deterministically, and catalogue
//! tooling (list / get / validate / freeze-census /
//! resolve) manages template collections in the estate's
//! wannier/cookbook shape.
//!
//! Materials and hair colour are **style references**:
//! templates name ids in a `lumen-style-table/1` document
//! (the Item 9 style system) and carry no colours or
//! textures of their own.
//!
//! Dual usability (Owner doctrine 2026-12-01): a template
//! is plain data with a field-strict schema — authorable
//! by hand as a document, and authorable at exact precision
//! through the parsed structure's builder surface
//! ([`Template::authored_value`]) — and both paths produce
//! the identical document and the identical resolution.
//! There is one vocabulary of parameters, not two.
//!
//! Independence (Owner ruling 2026-12-01): this crate is a
//! self-contained shared-core crate. It depends on neither
//! engine; lumen and torogao each bundle and consume it on
//! their own, so each app stands alone when published.
//! Torogao additionally keeps its own reader of the same
//! formats (the estate dual-implementation pattern), with
//! equivalence proven by cross-implementation agreement
//! checks on the seed templates.

#![forbid(unsafe_code)]

pub mod canonical;
pub mod catalogue;
pub mod pattern;
pub mod template;

pub use canonical::{sha256_hex, to_canonical_json};
pub use catalogue::{Catalogue, CatalogueEntry, Census, manifest_value};
pub use pattern::{
    Assignment, BendCheck, ChainSegment, FitReport, PANEL_CLASSES, PatternDoc, PatternPanel,
    Placement, PosedChain, PosedFigure, SewPair, SewReport,
};
pub use template::{
    BODY_QUANTITIES, Body, CIRCUMFERENCE_QUANTITIES, GarmentError, GarmentResult, GarmentTemplate,
    HairTemplate, MaterialSlot, Measurement, Panel, PanelSpan, Parameter, Provenance, PullResponse,
    Scale, Template, resolve,
};
