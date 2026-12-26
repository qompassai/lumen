//! lumen Phase 2 editor core (Qompass tree).
//!
//! Behaviour spec: DESIGN §3 (one capability core, faces over
//! one command stack), §6 Phase 2 (by-hand authoring editor).
//! The editor document lives over the Phase 1 capability core:
//! its blend layer IS a Phase 1 `BlendSpec`, compiled by the
//! Phase 1 compiler. Every mutation is a named command on the
//! one stack; undo/redo are delta records over the fields a
//! command touches (bounded, cure C-1a) with an incremental
//! per-section digest for document identity (cure C-1b), and
//! the whole editor state (document + delta stacks + op-log)
//! serialises to one state file, so a second process
//! invocation resumes and undoes the first's work.
//!
//! Faces: library (code), `lumen-phase2-cli`, `lumen-phase2-tui`,
//! `lumen-phase2-gui` (viewport-MODEL level: gizmo/bone model
//! as data — the rasterised viewport is NOT claimed and returns
//! to the ledger by name), `lumen-phase2-mcp` retired
//! 2026-12-25: the root `lumen` server serves this stack
//! through its `editor_call` tool (the fold-in, ponytail
//! audit L-G1/L-P3) — tools over the same stack, there;
//! tool census == command census.

pub mod corpus;
pub mod editor;
pub mod script;

pub use editor::{CAPABILITIES, Editor, EditorCommand, EditorDoc};
