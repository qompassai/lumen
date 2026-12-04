//! Graduated canon-pipe tools for the Qompass lane.
//!
//! PIPES.md §0 named three graduation candidates — capabilities
//! that "meet the shape of the estate's server-graduation rule
//! (state + enforcement)" but stayed scripts until enforcement
//! was demonstrated. The Owner's need-evidence caveat (2026-12-04)
//! suspended demonstrated-need gating inside the unrun canon
//! pipeline, and the ruling of 2026-12-04 13:58 PT flipped the
//! trio to build, ledger first:
//!
//! - [`ledger`] — the genesis defaults ledger: what the Qompass
//!   defaults profile's values ARE, where each came from, and
//!   what changed it, with a decide()-class reader (downstream
//!   pipes refuse against unruled state) and a census-style
//!   provenance cross-check against the tree's own sources.
//! - [`census`] — the canon census (`lumen-canon-census 1.0`):
//!   a Rust port of `scripts/pipes/canon_census.py` with byte
//!   parity against the script of record over the shipped
//!   fixtures; the script remains in tree as the parity oracle.
//! - [`chains`] — the keeper-chain registry
//!   (`lumen-keeper-chain 1.0`): registration, listing, and
//!   validation of art-bible §1.1 keeper chains, extending the
//!   completeness check in `scripts/pipes/asset_record_check.py`
//!   into registry state (keeper state is enforcement state at
//!   handoff).
//!
//! Lane law (PIPES.md §1) binds every module: only `sfw`-labelled
//! material is processed; refusals are typed and pre-mutation;
//! every output carries the lane stamp. Verb shapes mirror the
//! ardor tools' attested decide/apply split (shape precedent
//! only — this crate has no ardor dependency; lumen stands
//! alone).

pub mod canonical;
pub mod census;
pub mod chains;
pub mod ledger;
pub mod refusal;
pub mod run_record;

pub use refusal::PipeRefusal;
