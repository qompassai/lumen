//! Bone Guide as data + rules: a zero-dependency Rust port of the
//! Bone Guide add-on's chain mechanism (Ingo Clemens / brave rabbit,
//! GPL-3.0-or-later), following the estate's MoCapkite precedent.
//!
//! The mechanism the add-on carries — guide chains with a Bend
//! shape interpolation, segment- and joint-style bone construction,
//! planar re-orientation of existing chains, a symmetry system with
//! persistent chain identity (`bone_guide_id` /
//! `bone_guide_id_sibling`), 18 side-identifier naming presets, and
//! control-widget assignment — is implemented here as pure functions
//! over a versioned text specification:
//!
//! * `boneguide-guide/1` — the input: one guide chain (reference
//!   points, Bend, axes, up), its symmetry/naming/controls settings,
//!   and a snapshot of the bones already in the armature.
//! * `boneguide-rig/1` — the output: the exact bone layout (names,
//!   parents, connection, head/tail, basis, control assignment,
//!   persistent ids) a Blender-side consumer applies to a scene.
//!
//! All coordinates are armature-local. The original's apply paths
//! convert world to armature space at their boundary and are purely
//! local below it; the consumer owns the world transform.
#![forbid(unsafe_code)]

pub mod builder;
pub mod parse;
pub mod rules;
pub mod spec;
pub mod vec;

pub use builder::build;
pub use parse::{ParseError, parse_guide, parse_rig};
pub use rules::{BuildError, Detection, detect_chain};
pub use spec::{GuideSpec, RigSpec};
