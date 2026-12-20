//! Golden-manifest fixture (G-38): pin `Registration::to_value`'s
//! exact shape so a field drift (renamed, dropped, or reordered
//! field) fails here, at commit time, instead of at meister
//! rebuild time.
//!
//! The golden file `tests/fixtures/registration-golden.json` is
//! the canonical manifest: it is checked into BOTH this repo and
//! the meister repo (each org's own tree carries its own copy —
//! engine separation doctrine; no cross-repo dependency). The
//! meister-side test registers this exact manifest and asserts
//! the store returns it unchanged; this test asserts the current
//! `Registration` still serializes to it byte for byte.

use sprite_motion_core::registration::{ContentLabel, Registration};

/// SHA-256 of the empty string.
const EMPTY_SHA: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
/// SHA-256 of `abc` (FIPS 180-4 example vector).
const ABC_SHA: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
const PROVENANCE: &str = "freeze chain: candidate run clip; quantum 1/1024; spec hash fixture";

fn golden() -> String {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/registration-golden.json"
    ))
    .expect("golden manifest fixture must exist");
    text.trim().to_string()
}

fn canonical_registration() -> Registration {
    Registration::new(
        "ruby",
        EMPTY_SHA,
        vec![ABC_SHA.to_string()],
        vec![EMPTY_SHA.to_string()],
        ContentLabel::Sfw,
        PROVENANCE,
    )
    .expect("canonical registration must build")
}

#[test]
fn registration_serializes_to_the_golden_manifest() {
    let reg = canonical_registration();
    assert_eq!(
        reg.to_json(),
        golden(),
        "Registration::to_value drifted from the golden manifest fixture"
    );
}

#[test]
fn golden_manifest_parses_back_to_the_canonical_registration() {
    let parsed = Registration::from_json(&golden()).expect("golden manifest must parse");
    assert_eq!(parsed, canonical_registration());
}
