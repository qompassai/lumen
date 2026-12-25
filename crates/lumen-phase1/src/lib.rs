//! lumen Phase 1 capability core (Qompass tree).
//!
//! Behaviour spec (shared with the torogao tree's own
//! implementation; no code is shared): DESIGN §2 register law
//! (ratified 2026-12-25), §3 three-surface architecture, §4
//! determinism contracts, §6 Phase 1.
//!
//! Surfaces: this crate's core plus three faces over one
//! command stack — `lumen-phase1-cli` (headless), `lumen-phase1-tui`
//! (terminal face), `lumen-phase1-gui` (the Phase 2 editor
//! foundation seeded as a MINIMAL command-stack shell — a
//! shell, not the full editor). The MCP face is NOT added in
//! this landing: the root lumen MCP server is a separate
//! package; the CLI is the headless face and the MCP gap is
//! recorded in the parity ledger as a Phase 1 residual.

pub mod blend;
pub mod core;
pub mod ik;
pub mod register;
pub mod script;

pub use blend::{BlendSpec, FrozenBlend};
pub use core::{CAPABILITIES, Command, CommandStack, Outcome, decide};
pub use register::{ProductionSpec, Register};
