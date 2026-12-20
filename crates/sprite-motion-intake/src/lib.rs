//! sprite-motion-intake: intake-side mechanisms for the sprite-motion
//! fleet build.
//!
//! This crate is the fleet home named for OpenSprite census items
//! A12–A14 (video/optical-flow extraction) in the adaptation design
//! (hatch `~/workspace/opensprite-review-20261218/ADAPTATION-DESIGN.md`
//! §1). It produces **candidate** motion only: nothing here is a
//! shippable frozen spec, and no detector or learned model is loaded
//! anywhere in this crate — the flow mechanism is classical template
//! matching, exactly as verified in the programme's RE-2 §6 (hatch
//! `~/workspace/full-re-animation-20261219/OPENSPRITE-RE.md`).
#![forbid(unsafe_code)]

pub mod flow;
