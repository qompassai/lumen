//! Meister registration battery: half validation, half adversarial.

use sprite_motion_core::registration::{ContentLabel, Registration, hash_hex};

fn entry() -> Registration {
    Registration::new(
        "keeper",
        hash_hex(b"rig-canonical"),
        vec![hash_hex(b"art-a")],
        vec![hash_hex(b"clip-a")],
        ContentLabel::Sfw,
        "candidate: authored; freeze quantum milli; spec hash pinned",
    )
    .expect("valid entry")
}

#[test]
fn manifest_round_trips_through_json() {
    let reg = entry();
    let text = reg.to_json();
    assert!(text.contains("\"kind\":\"sprite-motion\""), "{text}");
    assert_eq!(Registration::from_json(&text).expect("parse"), reg);
}

#[test]
fn hash_hex_is_sha256_lowercase() {
    // SHA-256 of the empty input, a known constant.
    assert_eq!(
        hash_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
}

#[test]
fn wrong_kind_is_refused() {
    let text = entry().to_json().replace("sprite-motion", "other-kind");
    assert!(Registration::from_json(&text).is_err());
}

#[test]
fn uppercase_or_short_hashes_are_refused() {
    let upper = hash_hex(b"x").to_uppercase();
    assert!(
        Registration::new(
            "k",
            upper,
            vec![hash_hex(b"a")],
            vec![],
            ContentLabel::Sfw,
            "p"
        )
        .is_err()
    );
    assert!(
        Registration::new(
            "k",
            "abcd",
            vec![hash_hex(b"a")],
            vec![],
            ContentLabel::Sfw,
            "p"
        )
        .is_err()
    );
}

#[test]
fn empty_registration_is_refused() {
    assert!(
        Registration::new(
            "k",
            hash_hex(b"rig"),
            vec![],
            vec![],
            ContentLabel::Nsfw,
            "nothing",
        )
        .is_err()
    );
    assert!(
        Registration::new(
            " ",
            hash_hex(b"rig"),
            vec![hash_hex(b"a")],
            vec![],
            ContentLabel::Nsfw,
            "blank id",
        )
        .is_err()
    );
}
