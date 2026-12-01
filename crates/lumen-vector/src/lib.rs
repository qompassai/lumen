//! lumen-vector — the estate-native vector level route
//! (OpenToonz adaptation walk Item 2, Owner ruling
//! 2026-12-01: the vector medium commissioned as an
//! *additional* route, gap-built estate-native — not PLI/TLV
//! adoption, and not a replacement for the raster/paint, rig,
//! or sprite-to-3D routes).
//!
//! A vector level is one drawing stored as editable splines
//! bound to palette style IDs, with line geometry and color
//! kept apart (ink/paint separation from birth), serialized
//! in a deterministic canonical form, and rasterized by a
//! deterministic renderer at any target resolution.
//!
//! Independence (Owner ruling 2026-12-01): this crate is a
//! self-contained shared-core crate. It depends on neither
//! engine; lumen and torogao each bundle and consume it on
//! their own, so each app stands alone when published.

#![forbid(unsafe_code)]

pub mod canonical;
pub mod level;
pub mod render;

pub use level::{Stroke, StrokeKind, Style, VectorError, VectorLevel, VectorResult};
pub use render::{RenderedFrame, render};
