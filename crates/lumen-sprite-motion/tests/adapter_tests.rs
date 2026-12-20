//! Lumen adapter battery: half validation, half adversarial.

use lumen_sprite_motion::{LumenProject, check_label_for_lumen};
use sprite_motion_core::frozen::freeze_clip;
use sprite_motion_core::pose;
use sprite_motion_core::registration::{ContentLabel, hash_hex};

#[test]
fn freeze_and_admit_records_the_spec_hash() {
    let clips = pose::examples();
    let mut project = LumenProject::new();
    let hash = project
        .freeze_and_admit("keeper", &clips[0])
        .expect("preset clip freezes and admits");
    assert_eq!(hash.len(), 64);
    assert_eq!(project.assets().len(), 1);
    assert_eq!(project.assets()[0].spec_hash, hash);
}

#[test]
fn registration_is_sfw_and_carries_the_admitted_clips() {
    let clips = pose::examples();
    let mut project = LumenProject::new();
    let hash = project
        .freeze_and_admit("keeper", &clips[0])
        .expect("admit");
    let reg = project
        .registration(
            "keeper",
            &hash_hex(b"rig"),
            vec![hash_hex(b"art")],
            "test freeze chain",
        )
        .expect("registration builds");
    assert_eq!(reg.content_label, ContentLabel::Sfw);
    assert_eq!(reg.frozen_clip_hashes, vec![hash]);
    let parsed = sprite_motion_core::registration::Registration::from_json(&reg.to_json())
        .expect("round trip");
    assert_eq!(parsed, reg);
}

#[test]
fn duplicate_admission_is_refused() {
    let clips = pose::examples();
    let frozen = freeze_clip(&clips[0]).expect("freeze");
    let mut project = LumenProject::new();
    project.admit("keeper", &frozen).expect("first admit");
    assert!(project.admit("keeper", &frozen).is_err());
}

#[test]
fn nsfw_label_is_refused_at_the_lumen_boundary() {
    assert!(check_label_for_lumen(ContentLabel::Nsfw).is_err());
    assert!(check_label_for_lumen(ContentLabel::Sfw).is_ok());
}

#[test]
fn empty_character_id_is_refused() {
    let clips = pose::examples();
    let frozen = freeze_clip(&clips[0]).expect("freeze");
    let mut project = LumenProject::new();
    assert!(project.admit("  ", &frozen).is_err());
}
