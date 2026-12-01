//! lumen-style — shared style tables for 2D production
//! (OpenToonz adaptation walk Item 9, Owner ruling
//! 2026-12-01: the style-table indirection commissioned
//! with the torogao-paint adapter).
//!
//! All colour in a governed 2D production is by reference:
//! named **styles** live in tables — a **studio** table
//! shared across a production's scenes and assets, and
//! per-**scene** tables that shadow it — and 2D elements
//! store style IDs, not baked colour values. Editing one
//! style recolors every element that references it. Styles
//! may carry animation curves, so a grade over time is data
//! evaluated by resolution, not a repaint.
//!
//! Dual usability (Owner doctrine 2026-12-01): a table is
//! plain data with a field-strict schema — fully authorable
//! as data at exact precision through this crate's parser
//! and builder — and the same IDs and values are what the
//! hand surfaces show: torogao-paint documents reference
//! shared styles through the paint adapter, whose palette
//! surface presents exactly these styles for hand editing.
//! There is one vocabulary of parameters, not two.
//!
//! Independence (Owner ruling 2026-12-01): this crate is a
//! self-contained shared-core crate. It depends on neither
//! engine; lumen and torogao each bundle and consume it on
//! their own, so each app stands alone when published. The
//! one dependency is `lumen-vector`, the landed 2D element
//! format this crate governs; the dependency runs one way.

#![forbid(unsafe_code)]

pub mod canonical;
pub mod govern;
pub mod table;

pub use govern::{govern_level, governed_ids, reference_count};
pub use table::{
    Census, CurveKey, FrozenTable, ResolvedStyle, Resolver, Scope, StyleDef, StyleError, StyleKind,
    StyleResult, StyleTable, table_to_value,
};
