//! gltf-import/1 — Stage 1 GLB → `torogao-mmd-ingest/1` record
//! (SPEC §9 Route A, Owner commission D-633).
//!
//! Route A keeps Torogao's model format singular: PMX reaches
//! Torogao as PMX → GLB → Torogao records, with the GLB as the
//! auditable midpoint. This module is the second hop. It reads a
//! pmx-import/1 GLB through the crate's existing GLB reader
//! (`crate::gltf::parse_glb_parts`), extracts the `pmx_provenance`
//! extras and the per-morph `Fac_` mapping, applies the
//! `profile.rs` mapping tables (SPEC §6), and emits the
//! deterministic ingest record Torogao's `mmd_ingest` validator
//! consumes. Physics follows SPEC §6.4 with zero silent drops:
//! every census-counted feature is either mapped or carried in
//! the dropped ledger, and the record's accounting rows prove it.
//!
//! The same module renders `mmd-profile/1.ron` from the profile
//! tables (`--emit-profile` on the CLI), so the Torogao-side data
//! file is machine-derived from the single table source, never
//! hand-duplicated.
//!
//! The `rig` submodule is the G-1 bridge (Owner ruling
//! 2026-12-01): a Stage 1 GLB lowered to the engine session's
//! own `lumen-rig/1` rig document — skin joints as nodes,
//! per-mesh morph targets flattened to unique channels with
//! `Fac_`-prefix face declarations, and one synthesised
//! morph-bound parameter per channel.

pub mod ingest;
pub mod rig;

pub use ingest::{IngestRecord, emit_profile_ron, ingest_glb};
pub use rig::{MORPHS_MAX, RIG_SCHEMA, RigRecord, glb_to_rig, rig_name_for_path};
