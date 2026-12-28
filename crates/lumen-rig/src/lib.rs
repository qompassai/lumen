//! `lumen-rig` — the iki fold-in for lumen (VTuber grill item 7,
//! Owner ruling 2026-12-28: "adopt into torogao/ lumen/ ardor/
//! meister and any other mcp that makes sense").
//!
//! Three pieces, rebuilt natively in Rust from the iki mechanism
//! (MIT, `zeikar/iki`, read firsthand in the seat: `packages/format`
//! types/validator/parameters/animations, `packages/editor`
//! auto-rigger + layer measurement + atlas, `packages/mcp` tool
//! surface). No TypeScript code is depended on or copied; the
//! mechanism is re-derived in this tree's idiom.
//!
//! 1. [`model`] — the estate-owned rig format `estate-rig/1`: the
//!    `.iki` v1 contract versioned as the estate's own (iki is 0.x
//!    and still settling), with a fail-fast, path-qualified
//!    validator and a deterministic writer.
//! 2. [`measure`] + [`rig`] — the deterministic pixel-measurement
//!    auto-rigger over role-named, full-canvas PNG layers (the
//!    output shape of sumus C1 `layersplit/1`). Pixels only: no ML,
//!    no hosted or paid leg anywhere. Drawn parts route to wai
//!    txt2img / C1 upstream of this crate; this crate builds no
//!    image-generation leg.
//! 3. [`render`] — a deterministic CPU driven render (parameter
//!    store → bindings → deformer hierarchy → part warps →
//!    triangle rasterisation over the embedded atlas, clipping and
//!    occlusion honoured). It exists to serve the pose gates and
//!    the MCP surface; it is NOT a replacement for lumen-live2d,
//!    the tree's production renderer. Physics stepping is not part
//!    of the pose evaluation (poses are static parameter sets).
//!
//! Residual scope, named up front: upstream's rigPlan / patches /
//! customParts / extraParameters / eyeSets / forearm-pose zoo is
//! out of this build (core role set only); atlas pages are packed
//! losslessly (upstream's quantisation is skipped); eyelid crease
//! behaviour is the measured fold only; a matrix deformer under a
//! warp rides the warp's translation at its pivot (upstream also
//! gains the grid's local rotation there); the head span is taken
//! on the face plate's alpha, where upstream spans the layers'
//! opaque union.

pub mod measure;
pub mod model;
pub mod png;
pub mod render;
pub mod rig;

pub use measure::{LayerImage, LayerMeasure, MeasureReport, measure_layers};
pub use model::{Model, parse_model, validate, write_model};
pub use png::RgbaImage;
pub use render::{ProbeReport, RenderedPose, probe, render_pose};
pub use rig::build_rig;
