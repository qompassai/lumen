//! Sprite-motion host wiring (G-38): lumen's live workflow over its
//! in-tree folded crates, exercised end to end at library level.
//!
//! Validation: the upstream-authored Run preset (the OpenSprite
//! material of record: 14 frames, 23 channels, 24 fps) runs through
//! `run_sprite_motion` — preset load, freeze + admit through the
//! lumen adapter, fractional sampling through the core sampler,
//! meister registration — and the sampled pose equals the core
//! sampler's own output for the same clip; a clips JSON document
//! under the project root runs the same workflow.
//! Adversarial: unknown preset, both/neither clip source set,
//! progress outside [0, 1], a frame outside the clip, a malformed
//! rig hash, and a clips path escaping the project root all refuse.

use std::path::PathBuf;

use lumen::sprite_motion::{SpriteMotionRunRequest, run_sprite_motion};
use sprite_motion_core::pose;

/// SHA-256 of the empty string — a well-formed rig hash fixture.
const EMPTY_SHA: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
/// SHA-256 of `abc` (FIPS 180-4 example vector) — an art hash fixture.
const ABC_SHA: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn run_request() -> SpriteMotionRunRequest {
    SpriteMotionRunRequest {
        character_id: "ruby".to_string(),
        preset: Some("Run".to_string()),
        clips_path: None,
        frame: 13,
        progress: 0.5,
        rig_hash: EMPTY_SHA.to_string(),
        art_hashes: vec![ABC_SHA.to_string()],
        provenance: "g38 host wiring gate: Run preset of record".to_string(),
    }
}

// ---------- validation ----------

#[test]
fn run_preset_workflow_end_to_end() {
    let req = run_request();
    let out = run_sprite_motion(&root(), &req).expect("workflow must run");
    assert_eq!(out.character_id, "ruby");
    assert_eq!(out.clip_name, "Run");
    assert_eq!(out.frames, 14);
    assert_eq!(out.fps, 24.0);
    assert_eq!(out.channels, 23);
    assert_eq!(out.pose.len(), 23);
    assert_eq!(out.spec_hash.len(), 64);
    // The sampled pose is the core sampler's output for the same
    // clip — the workflow produces motion through the crates.
    let clip = pose::examples()
        .into_iter()
        .find(|c| c.name == "Run")
        .expect("Run preset exists");
    let want = pose::between(&clip, 13, 0.5, true);
    assert_eq!(
        out.pose, want,
        "sampled pose must come from the core sampler"
    );
    // The registration is the meister manifest shape, SFW-labelled,
    // carrying the admitted clip's spec hash.
    let reg = &out.registration;
    assert_eq!(reg["kind"], "sprite-motion");
    assert_eq!(reg["character_id"], "ruby");
    assert_eq!(reg["rig_hash"], EMPTY_SHA);
    assert_eq!(reg["art_hashes"][0], ABC_SHA);
    assert_eq!(reg["frozen_clip_hashes"][0], out.spec_hash);
    assert_eq!(reg["content_label"], "sfw");
}

#[test]
fn clips_document_workflow_end_to_end() {
    // Dump the Run preset to a clips document inside a scratch
    // project root, then run the workflow from the document.
    let dir = std::env::temp_dir().join(format!("lumen-sprite-motion-doc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let clip = pose::examples()
        .into_iter()
        .find(|c| c.name == "Run")
        .expect("Run preset exists");
    let text = sprite_motion_core::freeze::freeze_clips(std::slice::from_ref(&clip));
    std::fs::write(dir.join("run.json"), &text).unwrap();

    let mut req = run_request();
    req.preset = None;
    req.clips_path = Some("run.json".to_string());
    req.frame = 0;
    req.progress = 0.25;
    let out = run_sprite_motion(&dir, &req).expect("document workflow must run");
    assert_eq!(out.clip_name, "Run");
    let want = pose::between(&clip, 0, 0.25, true);
    assert_eq!(out.pose, want);
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------- adversarial ----------

#[test]
fn unknown_preset_refuses() {
    let mut req = run_request();
    req.preset = Some("Backflip".to_string());
    let err = run_sprite_motion(&root(), &req).unwrap_err();
    assert!(
        err.to_string().contains("unknown sprite-motion preset"),
        "{err}"
    );
}

#[test]
fn both_or_neither_source_refuses() {
    let mut req = run_request();
    req.clips_path = Some("run.json".to_string());
    assert!(
        run_sprite_motion(&root(), &req).is_err(),
        "both set must refuse"
    );
    let mut req = run_request();
    req.preset = None;
    assert!(
        run_sprite_motion(&root(), &req).is_err(),
        "neither set must refuse"
    );
}

#[test]
fn progress_out_of_range_refuses() {
    for bad in [-0.1, 1.1, f64::NAN] {
        let mut req = run_request();
        req.progress = bad;
        assert!(
            run_sprite_motion(&root(), &req).is_err(),
            "progress {bad} must refuse"
        );
    }
}

#[test]
fn frame_out_of_range_refuses() {
    let mut req = run_request();
    req.frame = 14; // Run holds frames 0..=13
    assert!(run_sprite_motion(&root(), &req).is_err());
}

#[test]
fn malformed_rig_hash_refuses() {
    let mut req = run_request();
    req.rig_hash = "not-a-hash".to_string();
    let err = run_sprite_motion(&root(), &req).unwrap_err();
    assert!(err.to_string().contains("rig_hash"), "{err}");
}

#[test]
fn escaping_clips_path_refuses() {
    let mut req = run_request();
    req.preset = None;
    req.clips_path = Some("../outside.json".to_string());
    assert!(run_sprite_motion(&root(), &req).is_err());
}
