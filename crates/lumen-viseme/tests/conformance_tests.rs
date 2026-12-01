//! Cross-engine conformance for the viseme contracts.
//!
//! The fixture is a neutral Rhubarb-shaped cue file (no
//! engine content: timestamps and shape letters only),
//! carried byte-identically in this crate and in
//! torogao's `torogao-viseme`. Both crates bake it with
//! the CLI's convention — the source hash is the SHA-256
//! of the fixture bytes — and both assert the same
//! expected track hash. A change to the cue format, the
//! mapping table, or the bake law in either tree that
//! alters the output fails that tree's suite: the
//! contracts have one meaning in fact, not two copies
//! that merely agree today.

use lumen_viseme::{VisemeMap, bake, parse_cues_json, sha256_hex};

/// The shared fixture, byte-identical in both crates.
const FIXTURE: &[u8] = include_bytes!("fixtures/proof-shaped-cues.json");

/// Hex SHA-256 of the fixture bytes.
const FIXTURE_SHA256: &str = "6c7c0cafccd2b9b2863f2ad4009a3b53e81d633537681f51e3512f61c116d05f";

/// Hex SHA-256 of the baked track both engines produce
/// from the fixture. Recorded from the lift's
/// cross-engine run (OpenToonz walk Item 11, 2026-12-01).
const EXPECTED_TRACK_SHA256: &str =
    "3a42104015f7f71e6d05c12364b5c46e91620463de1be5d62549a0769e2e7e23";

#[test]
fn fixture_hash_is_the_recorded_one() {
    assert_eq!(sha256_hex(FIXTURE), FIXTURE_SHA256);
}

#[test]
fn bake_matches_the_cross_engine_hash() {
    let cues = parse_cues_json(FIXTURE).expect("fixture parses");
    let map = VisemeMap::load().expect("map loads");
    let track = bake(&cues, &map, &sha256_hex(FIXTURE), None).expect("bake");
    assert_eq!(track.frames, 334);
    assert_eq!(
        sha256_hex(track.to_json().as_bytes()),
        EXPECTED_TRACK_SHA256
    );
}

#[test]
fn double_run_is_byte_identical() {
    let cues = parse_cues_json(FIXTURE).expect("fixture parses");
    let map = VisemeMap::load().expect("map loads");
    let first = bake(&cues, &map, &sha256_hex(FIXTURE), None).expect("bake");
    let second = bake(&cues, &map, &sha256_hex(FIXTURE), None).expect("bake");
    assert_eq!(first.to_json(), second.to_json());
}

#[test]
fn unknown_shape_fails_loudly() {
    // Planted control: a cue shape outside A-H + X is a
    // typed refusal, never a substitution.
    let bytes = br#"{"mouthCues":[{"start":0.0,"end":0.5,"value":"Q"}]}"#;
    let err = parse_cues_json(bytes).expect_err("Q is not a shape");
    assert_eq!(err.code(), "TV-CUE-UNMAPPED-SHAPE");
}
