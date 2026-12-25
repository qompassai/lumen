//! F-1/F-2 gate tests: the planted control reads nonzero, the
//! contact leg is non-vacuous over the corpus, and the frozen
//! corpus files are exactly what the generator produces
//! (freeze provenance) with a manifest that hashes them and a
//! FREEZE record carrying the manifest's hash.
use sha2::{Digest, Sha256};

use lumen_phase2::corpus::{CONTACT_CHANNEL, corpus_spec, contact_error, control_spec, spec_bytes};

fn corpus_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures").join("clip-corpus")
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

#[test]
fn planted_control_contact_slides_nonzero() {
    let (max, _sum, n) = contact_error(&control_spec());
    assert!(n >= 2, "control is sampled at every blend boundary: {n} samples");
    assert!(max > 0, "planted sliding contact must read nonzero, read {max}");
}

#[test]
fn contact_leg_is_not_vacuous() {
    // Contact curves vary per spec and per clip (the F-1
    // defect was a constant normal channel, an identically
    // zero additive channel, and specs varying only in arm.l).
    let c0 = corpus_spec(0).clips[0].channels[CONTACT_CHANNEL].clone();
    let c1 = corpus_spec(1).clips[0].channels[CONTACT_CHANNEL].clone();
    assert_ne!(c0, c1, "walk contact varies per spec");
    assert!(c0.windows(2).any(|w| w[0].v_milli != w[1].v_milli), "walk contact is not constant");
    let wave = corpus_spec(0).clips[1].channels[CONTACT_CHANNEL].clone();
    assert!(wave.iter().any(|k| k.v_milli != 0), "wave contact is not identically zero");
    // The leg measures something: over the corpus the sampled
    // error is nonzero somewhere, at 2 boundaries x 64 specs.
    let mut total_max = 0i64;
    let mut total_n = 0usize;
    for i in 0..64 {
        let (max, _sum, n) = contact_error(&corpus_spec(i));
        total_max = total_max.max(max);
        total_n += n;
    }
    assert_eq!(total_n, 128, "every spec sampled at every blend boundary");
    assert!(total_max > 0, "corpus contact error must be nonzero somewhere");
}

#[test]
fn frozen_corpus_matches_generator_and_manifest() {
    let dir = corpus_dir();
    let manifest = std::fs::read(dir.join("MANIFEST.sha256")).expect("manifest exists");
    let manifest_text = String::from_utf8(manifest.clone()).expect("manifest is text");
    let mut entries: Vec<(&str, &str)> = manifest_text
        .lines()
        .map(|l| {
            let mut it = l.split_whitespace();
            (it.next().expect("hash field"), it.next().expect("name field"))
        })
        .collect();
    entries.sort_by_key(|(_, name)| *name);
    assert_eq!(entries.len(), 64, "manifest lists exactly the 64 frozen specs");
    for (i, (hash, name)) in entries.iter().enumerate() {
        assert_eq!(*name, format!("spec-{i:02}.json"), "manifest entry {i} names its file");
        let bytes = std::fs::read(dir.join(name)).expect("frozen file reads");
        assert_eq!(sha256_hex(&bytes), *hash, "manifest hash matches {name}");
        assert_eq!(bytes, spec_bytes(&corpus_spec(i as i64)), "generator reproduces {name} exactly");
    }
    // FREEZE record carries the freeze hash = sha256(manifest).
    let freeze = std::fs::read_to_string(dir.join("FREEZE.md")).expect("freeze record exists");
    let freeze_hash = sha256_hex(&manifest);
    assert!(
        freeze.contains(&freeze_hash),
        "FREEZE.md carries the freeze hash {freeze_hash}"
    );
}
