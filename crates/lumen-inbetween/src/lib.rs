//! lumen-inbetween — deterministic autoinbetweening for the
//! estate-native vector medium (OpenToonz adaptation walk
//! Item 7, Owner ruling 2026-12-01: autoinbetweening
//! commissioned against the vector medium of Item 2).
//!
//! Given two key levels in `lumen-vector-level/1` (the same
//! character or object at two poses), this crate computes a
//! stroke correspondence — by style ID first, then by
//! geometry — and interpolates matched strokes' spline
//! geometry at an exact parameter `t`, with easing carried as
//! data. Fixed keys plus fixed parameters produce
//! byte-identical output levels.
//!
//! # Output discipline (generated-frames law)
//!
//! In-betweens are *generated candidates*. Every output is an
//! ordinary vector level that parses through the format's own
//! gate, and every output of a run is listed in the run's
//! `lumen-inbetween-run/1` record with `generated: true` and
//! `accepted: false`, keyed by document hash, alongside the
//! input hashes, the exact parameters, and the full
//! correspondence report. The generator never marks an output
//! accepted; acceptance is the normal path — a human or a
//! downstream tool taking the level up as a regular level.
//! The vector format is field-strict and carries no in-level
//! metadata field, so provenance lives in the run record (and
//! in the `__inbetween` output-name marker), not in a forked
//! format field.
//!
//! # Dual usability (Owner doctrine, 2026-12-01)
//!
//! Code surface: every parameter — match threshold,
//! unmatched-stroke handling, resample count, easing, and each
//! `t` — is exact, inspectable data, echoed in the run record.
//! Hand surface: until the vector stroke editor (Item 2
//! Phase B) exists, the hand surface is the parameter/record
//! level — a human authors keys as data, chooses parameters,
//! and reads the correspondence report and run record. No
//! editor is claimed here that does not exist.
//!
//! Independence: this crate depends only on `lumen-vector`;
//! it depends on neither engine, and neither engine's core
//! depends on it. Lumen and torogao each bundle it on their
//! own.

#![forbid(unsafe_code)]

pub mod correspond;
pub mod generate;
pub mod params;

pub use correspond::{
    CorrespondenceReport, MatchPath, MatchedPair, Side, UnmatchedReason, UnmatchedStroke,
    correspondence,
};
pub use generate::{GeneratedLevel, RunOutput, inbetween, interpolate_pair, resample_stroke, run};
pub use params::{Easing, InbetweenError, InbetweenParams, InbetweenResult, UnmatchedHandling};
