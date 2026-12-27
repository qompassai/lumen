//! Spine pose consumer for lumen: the shared-core Spine
//! runtime mechanism, bundled into this engine.
//!
//! Provenance: `model.rs`, `pose.rs`, and `read_json.rs` are
//! bundled copies of the estate-authored mechanism from the
//! `spine-transcode` crate of record (clean-room; semantics from
//! Esoteric's published format documentation, verified against
//! corpus data by that crate's verdict record). The copies in
//! the torogao and lumen trees are kept byte-identical apart
//! from this crate header. The three mechanism files are
//! therefore NOT rustfmt-normalized to this tree's style
//! edition: byte identity is the maintenance contract, and
//! `cargo fmt` sweeps skip this crate in both trees. — the bundled-copy pattern
//! (combat-data precedent) that lets each engine bundle the
//! shared core and stay usable alone (independence ruling,
//! 2026-12-01).
//!
//! What this consumer does: parse a Spine JSON export into the
//! estate model (`SkeletonData`) with [`read_json::read_json`],
//! then evaluate an animation at a time with
//! [`pose::Evaluator::evaluate`], producing per-bone world
//! transforms. Known limits, inherited from the mechanism's own
//! loss ledger: physics is carried in the model but NOT applied
//! by the evaluator (stateful; bake-time sim only, in the
//! transcoder). Path constraints ARE applied (consumer-coverage
//! flagship slice 2, 2026-12-08).
//!
//! Commissioned by the G-L4 gap fill (2026-12-27): before this
//! crate, the Spine estate model had a consumer in torogao
//! only; lumen's 2D-rig strand had no Spine twin, against the
//! engine separation doctrine's equivalent-tooling rule.

pub mod model;
pub mod pose;
pub mod read_json;

pub use model::SkeletonData;
pub use pose::{Evaluator, PoseFrame};
pub use read_json::read_json;
