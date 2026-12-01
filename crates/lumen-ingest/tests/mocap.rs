//! Phase B controls for the video-mocap source adapter
//! (Mocap Transposition Programme, Phase B).
//!
//! The fixture is a real pipeline draft — the Ayaka smoke
//! capture of the mocap lane's record, trimmed to its first
//! 6 frames (keys are per-frame dense, so trimming frames
//! does not change the draft's shape) — ingested end-to-end
//! onto the crate's reference rig through the registered
//! `mocap-canonical` profile and mapping.
//!
//! Negative controls, per the verifier clause: a draft
//! stamped with a foreign rig hash refuses by name, and the
//! planted control — one driven joint's channel renamed to
//! a nonsense joint — refuses by name
//! (`LMN-ING-UNKNOWN-JOINT`).

use serde_json::{Value, json};

use lumen_ingest::mapping::{self, Mapping};
use lumen_ingest::mocap::{CANONICAL_RIG_HASH, ingest_mocap, to_source_motion};
use lumen_ingest::profile::{Profile, registered_profile};
use lumen_ingest::retarget::{DeviationBounds, IngestRequest, RotationMode};

const DRAFT: &[u8] = include_bytes!("fixtures/ayaka3s-trim6.clip.json");

fn profile() -> Profile {
    registered_profile("mocap-canonical").expect("mocap-canonical profile parses")
}

fn request(name: &str) -> IngestRequest {
    IngestRequest {
        clip_name: name.to_string(),
        rate_num: 30,
        rate_den: 1,
        bounds: DeviationBounds::default(),
        rotation_mode: RotationMode::WorldDelta,
        contact_lock: false,
    }
}

fn draft_value() -> Value {
    serde_json::from_slice(DRAFT).expect("fixture parses")
}

#[test]
fn mocap_profile_declares_the_driven_core_and_auxiliaries() {
    let profile = profile();
    // The 20 driven joints of the mocap pipeline.
    for name in [
        "mixamorig:Hips",
        "mixamorig:Spine",
        "mixamorig:Spine1",
        "mixamorig:Spine2",
        "mixamorig:Neck",
        "mixamorig:Head",
        "mixamorig:LeftShoulder",
        "mixamorig:LeftArm",
        "mixamorig:LeftForeArm",
        "mixamorig:LeftHand",
        "mixamorig:LeftUpLeg",
        "mixamorig:LeftLeg",
        "mixamorig:LeftFoot",
        "mixamorig:RightShoulder",
        "mixamorig:RightArm",
        "mixamorig:RightForeArm",
        "mixamorig:RightHand",
        "mixamorig:RightUpLeg",
        "mixamorig:RightLeg",
        "mixamorig:RightFoot",
    ] {
        assert!(
            profile.joint_index(name).is_some(),
            "profile is missing driven joint {name}"
        );
    }
    // Finger chains and the face auxiliaries are declared.
    assert!(profile.joint_index("mixamorig:LeftHandIndex2").is_some());
    assert!(profile.joint_index("mixamorig:RightHandPinky3").is_some());
    assert_eq!(profile.morphs.len(), 15);
    assert!(profile.morphs.iter().all(|m| m.starts_with("mocapface.")));
    assert_eq!(profile.unit_meters, 1.0);
}

#[test]
fn real_draft_converts_with_named_auxiliary_census() {
    let profile = profile();
    let (motion, losses) = to_source_motion(DRAFT, &profile).expect("draft converts");
    assert_eq!(motion.profile, "mocap-canonical");
    assert!((motion.frame_time - 1.0 / 30.0).abs() < 1e-12);
    // 20 driven + 15 finger channels present in this draft.
    assert_eq!(motion.joints.len(), 35);
    // Face auxiliaries carried as morph channels, not dropped.
    assert_eq!(motion.morphs.len(), 15);
    assert!(
        motion
            .morphs
            .iter()
            .all(|m| m.morph.starts_with("mocapface."))
    );
    // Hips carries both rotation and translation keys.
    let hips = motion
        .joints
        .iter()
        .find(|j| j.joint == "mixamorig:Hips")
        .expect("hips channel");
    assert_eq!(hips.keys.len(), 6);
    assert!(hips.keys.iter().all(|k| k.rotation.is_some()));
    assert!(hips.keys.iter().all(|k| k.translation.is_some()));
    // The loss census names both auxiliary classes.
    assert!(
        losses.iter().any(|l| l.contains("finger-flexion")),
        "losses: {losses:?}"
    );
    assert!(
        losses.iter().any(|l| l.contains("mocapface")),
        "losses: {losses:?}"
    );
}

#[test]
fn real_draft_ingests_end_to_end_onto_the_reference_rig() {
    let profile = profile();
    let mapping = mapping::registered_mapping("mocap-canonical").expect("mapping parses");
    let (rig, rig_doc) = {
        let value = mapping::reference_rig_value();
        (
            lumen_engine::rig::Rig::from_value(&value).expect("reference rig parses"),
            value,
        )
    };
    // The mapping validates against profile + rig (total /
    // exclusive coverage, authored drops only).
    mapping
        .validate(&profile, &rig)
        .expect("mocap mapping validates");
    let (output, record) = ingest_mocap(
        DRAFT,
        &profile,
        &mapping,
        &rig,
        &rig_doc,
        &request("ayaka3s-trim6"),
    )
    .expect("draft ingests");
    assert_eq!(output.record.frames, 5);
    assert_eq!(record["format_adapter"], json!("lumen-ingest-mocap/1"));
    assert_eq!(record["source"]["profile"], json!("mocap-canonical"));
    // Finger joints and face auxiliaries are named drops of
    // the mapping (the reference rig has neither), never
    // silent losses.
    let dropped: Vec<&str> = output
        .record
        .dropped_joints
        .iter()
        .map(|(n, _, _)| n.as_str())
        .collect();
    assert!(dropped.contains(&"mixamorig:LeftHandIndex1"));
    assert_eq!(output.record.dropped_morphs.len(), 15);
}

#[test]
fn twin_run_is_byte_identical() {
    let profile = profile();
    let mapping = mapping::registered_mapping("mocap-canonical").expect("mapping parses");
    let rig_doc = mapping::reference_rig_value();
    let rig = lumen_engine::rig::Rig::from_value(&rig_doc).expect("reference rig parses");
    let run = |mapping: &Mapping| {
        ingest_mocap(
            DRAFT,
            &profile,
            mapping,
            &rig,
            &rig_doc,
            &request("ayaka3s-trim6"),
        )
        .expect("draft ingests")
    };
    let (first, first_record) = run(&mapping);
    let (second, second_record) = run(&mapping);
    assert_eq!(first.clip_bytes, second.clip_bytes);
    assert_eq!(first_record, second_record);
}

#[test]
fn wrong_rig_hash_refuses_by_name() {
    let profile = profile();
    let mut draft = draft_value();
    draft["rig"] = json!("0000000000000000000000000000000000000000000000000000000000000000");
    let bytes = serde_json::to_vec(&draft).expect("serialize");
    let error = to_source_motion(&bytes, &profile).expect_err("foreign rig must refuse");
    assert_eq!(error.code(), "LMN-ING-MOCAP-RIG");
    assert!(
        error.message().contains(CANONICAL_RIG_HASH),
        "refusal names the rig of record: {error}"
    );
}

#[test]
fn planted_nonsense_joint_refuses_by_name() {
    // PLANTED CONTROL: one driven joint's channel renamed
    // to a nonsense joint must refuse, never drop silently.
    let profile = profile();
    let mut draft = draft_value();
    let channels = draft["channels"].as_array_mut().expect("channels");
    let spine = channels
        .iter_mut()
        .find(|c| c["target"]["name"] == json!("mixamorig:Spine"))
        .expect("spine channel in fixture");
    spine["target"]["name"] = json!("mixamorig:SpineNonsense");
    let bytes = serde_json::to_vec(&draft).expect("serialize");
    let error = to_source_motion(&bytes, &profile).expect_err("nonsense joint must refuse");
    assert_eq!(error.code(), "LMN-ING-UNKNOWN-JOINT");
    assert!(
        error.message().contains("SpineNonsense"),
        "refusal names the joint: {error}"
    );
}

#[test]
fn unknown_channel_class_refuses_by_name() {
    let profile = profile();
    let mut draft = draft_value();
    draft["channels"]
        .as_array_mut()
        .expect("channels")
        .push(json!({
            "target": {"kind": "sprite", "name": "halo", "property": "frame"},
            "keys": [{"frame": 0, "interp": "step", "key_type": "keyframe", "value": 1}],
        }));
    let bytes = serde_json::to_vec(&draft).expect("serialize");
    let error = to_source_motion(&bytes, &profile).expect_err("unknown class must refuse");
    assert_eq!(error.code(), "LMN-ING-MOCAP");
    assert!(
        error.message().contains("sprite"),
        "refusal names the class: {error}"
    );
}
