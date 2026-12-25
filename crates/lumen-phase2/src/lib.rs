//! lumen Phase 2 editor core (Qompass tree).
//!
//! Behaviour spec: DESIGN §3 (one capability core, faces over
//! one command stack), §6 Phase 2 (by-hand authoring editor).
//! The editor document lives over the Phase 1 capability core:
//! its blend layer IS a Phase 1 `BlendSpec`, compiled by the
//! Phase 1 compiler. Every mutation is a named command on the
//! one stack; undo/redo are snapshot-based over the document
//! (bounded), and the whole editor state (document + undo/redo
//! stacks + op-log) serialises to one state file, so a second
//! process invocation resumes and undoes the first's work.
//!
//! Faces: library (code), `lumen-phase2-cli`, `lumen-phase2-tui`,
//! `lumen-phase2-gui` (viewport-MODEL level: gizmo/bone model
//! as data — the rasterised viewport is NOT claimed and returns
//! to the ledger by name), `lumen-phase2-mcp` (tools over the
//! same stack; tool census == command census).

pub mod editor;
pub mod script;

pub use editor::{CAPABILITIES, Editor, EditorCommand, EditorDoc};
