//! `motion-scene-core` — the deterministic state layer
//! (`torogao-motion-state/1`) and scene composition over it
//! (`torogao-motion-scene/1`), as one self-contained mechanism
//! that each engine bundles on its own side. Neither engine is
//! a dependency of the other.
//!
//! MECHANISM ONLY: the crate carries no clips, sets, scenes, or
//! engine code. An engine supplies its motion-clip stack through
//! [`clip_seam::ClipEngine`].

pub mod clip_seam;
pub mod grammar;
pub mod motion_scene;
pub mod motion_state;
pub mod secondary;
pub mod secondary_chain3d;
pub mod secondary_convert;
pub mod secondary_solve;
