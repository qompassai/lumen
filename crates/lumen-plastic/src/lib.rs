//! lumen-plastic — the Plastic route of the shared animation
//! core: a bone-skinned 2D mesh deformer over paint/raster
//! documents (OpenToonz adaptation walk Item 8, §2.8; Owner
//! rulings 2026-12-01 05:58 and 06:11 PT).
//!
//! The route is *additional*, not a replacement: canonical 3D
//! rigs and the sprite-to-3D factory remain the estate's quality
//! routes for character performance. This route serves the
//! medium they are the wrong tool for — a single drawing or
//! paint document given cheap, direct secondary life: breathing,
//! cloth and hair sway, facial-feature nudges, seamless cut-out
//! joints, flat illustration performance. Its limits are part of
//! the contract: a flat 2D warp, weak for true rotation, volume,
//! and large-amplitude performance.
//!
//! Shape of the crate:
//!
//! - [`model`] — the `lumen-plastic/1` document: source binding
//!   (by content hash), triangulated mesh, bones with angle
//!   limits, per-vertex skin weights and rigidity, animation
//!   tracks, and the canonical freeze.
//! - [`deform`] — the evaluator: deterministic linear blend
//!   skinning with reported angle-limit clamps.
//!
//! Dual usability (Owner doctrine, 2026-12-01): every value in
//! the document is authorable as exact data through this crate,
//! and every value is reachable by hand through the
//! `lumen-plastic-editor` command surface, which mutates the
//! document only through named commands. Neither surface is a
//! stub for the other; the editor's trial proves the two paths
//! freeze byte-identically.
//!
//! Independence: this crate is self-contained shared core. It
//! depends on neither engine; lumen and torogao each bundle and
//! consume it on their own.

#![forbid(unsafe_code)]

pub mod canonical;
pub mod deform;
pub mod model;

pub use deform::{BoneWorld, Evaluation, LimitEvent};
pub use model::{
    AngleKey, Animation, Bone, BoneTrack, Freeze, Mesh, PLASTIC_FORMAT, PlasticError,
    PlasticResult, Puppet, RootKey, SourceBinding, VertexWeights, WeightEntry, grid_mesh,
};
