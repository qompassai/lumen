//! lumen Phase 3 mesh command core (Qompass tree): Step 1 core + Step 2 multiresolution stack.
//!
//! Behaviour spec: Phase 3 SPEC SS2/SS3 (mesh document, stroke
//! data model, seven brushes at every built level, delta undo records,
//! per-section incremental digest). Identity definition is
//! lumen's ruled definition (Owner 2026-12-25 13:31 PT,
//! reaffirmed 14:36 PT): canonical-byte identity + relational
//! reproduction — the document hash is recomposed from
//! per-section digests, never a monolithic per-command hash.
//!
//! Faces: library (code), `lumen-phase3-cli`, `lumen-phase3-tui`,
//! `lumen-phase3-gui` (viewport-MODEL level — the rasterised
//! viewport + pointer stroke path is Step 4, NOT claimed),
//! `lumen-phase3-mcp` (tools over the same stack; tool census
//! == command census).

pub mod fixtures;
pub mod mesh;
pub mod script;
pub mod step3;

pub use mesh::{
    CAPABILITIES, Falloff, MAX_LEVEL, MAX_SAMPLES, MAX_TOUCHED, MAX_UNDO, MeshCommand, MeshDoc,
    MeshEditor, RepairCommand, RetopoCommand, UvCommand,
    Stroke, StrokeSample, Symmetry, Tool, sphere_fixture, stroke_script,
};
