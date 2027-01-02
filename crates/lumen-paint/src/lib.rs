//! lumen-paint: the frozen-spec op-log host for natural-media strokes.
//!
//! Format `lumen-paint/1` (see SPEC.md). A stroke op is a frozen,
//! seeded spec — path pieces + brush record + pressure model + seed +
//! colour — that compiles to a deterministic render; replaying the
//! op-log re-renders byte-identically. Clean-room rebuild of the
//! p5.brush stroke mechanism from the 2026-12-29 grill record only.

pub mod brush;
pub mod hatch;
pub mod oplog;
pub mod path;
pub mod pressure;
pub mod prng;
pub mod render;
pub mod shaders;
pub mod spec;

pub use brush::{Brush, BrushType, RotateMode, standard_brushes};
pub use hatch::{FillRule, HatchOptions, hatch_segments, hatch_to_oplog};
pub use oplog::OpLog;
pub use path::PathPiece;
pub use pressure::PressureModel;
pub use render::Canvas;
pub use spec::{PaintError, StrokeSpec};
