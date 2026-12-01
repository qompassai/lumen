//! Phase C cure controls (Mocap Transposition Programme):
//! the direction rotation mode + IK contact lock.
//!
//! Gates: direction mode runs on the real CMU walk fixture
//! and names itself in the record; its output differs from
//! world-delta mode's (the mode is not a relabel); the lock
//! reports its chains/intervals; direction+lock is twin-run
//! byte-identical; the three named refusals fire
//! (lock-on-delta, direction-without-convention,
//! lock-without-chains). Corpus on primo, as the Phase 2
//! suite: LUMEN_INGEST_CMU_DIR or the intake home.

use lumen_engine::rig::Rig;
use lumen_ingest::asfamc::{
    ingest_asfamc, mapping_document, parse_amc, parse_asf, profile_document,
};
use lumen_ingest::mapping::{self, Mapping};
use lumen_ingest::profile::Profile;
use lumen_ingest::retarget::{DeviationBounds, IngestOutput, IngestRequest, RotationMode, ingest};

fn corpus_file(subject: &str, file: &str) -> Vec<u8> {
    let dir = std::env::var("LUMEN_INGEST_CMU_DIR").unwrap_or_else(|_| {
        "/home/phaedrus/.local/share/pax/ingest-corpus-cmu-20261130/data/all_asfamc/subjects"
            .to_string()
    });
    let path = format!("{dir}/{subject}/{file}");
    std::fs::read(&path).unwrap_or_else(|e| panic!("corpus file {path} unreadable ({e})"))
}

fn rig() -> (Rig, serde_json::Value) {
    let value = mapping::reference_rig_value();
    let rig = Rig::from_value(&value).expect("reference rig parses");
    (rig, value)
}

fn request(mode: RotationMode, lock: bool) -> IngestRequest {
    IngestRequest {
        clip_name: "cure-walk".to_string(),
        rate_num: 120,
        rate_den: 1,
        bounds: DeviationBounds::default(),
        rotation_mode: mode,
        contact_lock: lock,
    }
}

fn walk(mode: RotationMode, lock: bool) -> lumen_ingest::IngestResult<IngestOutput> {
    let (rig, rig_doc) = rig();
    let asf = corpus_file("02", "02.asf");
    let amc = corpus_file("02", "02_01.amc");
    let (out, _record, _profile, _mapping) =
        ingest_asfamc(&asf, &amc, "02", &rig, &rig_doc, &request(mode, lock))?;
    Ok(out)
}

#[test]
fn direction_mode_runs_names_itself_and_differs_from_delta() {
    let delta = walk(RotationMode::WorldDelta, false).expect("delta walk");
    let dir = walk(RotationMode::Direction, false).expect("direction walk");
    assert_eq!(delta.record.rotation_mode, "world-delta");
    assert_eq!(dir.record.rotation_mode, "direction");
    assert!(dir.record.lock.is_none(), "no lock was requested");
    assert_ne!(
        delta.clip_bytes, dir.clip_bytes,
        "direction mode must not be a relabel of delta output"
    );
    assert_ne!(
        delta.record.clip_freeze_sha256, dir.record.clip_freeze_sha256,
        "the cured mode's freeze must differ from the delta freeze"
    );
}

#[test]
fn direction_lock_reports_chains_and_is_twin_identical() {
    let a = walk(RotationMode::Direction, true).expect("locked walk a");
    let b = walk(RotationMode::Direction, true).expect("locked walk b");
    assert_eq!(a.clip_bytes, b.clip_bytes, "twin-run clip bytes differ");
    assert_eq!(
        a.record.to_value(),
        b.record.to_value(),
        "twin-run records differ"
    );
    let lock = a.record.lock.expect("lock report present");
    assert_eq!(lock.chains.len(), 2, "both legs lock: {:?}", lock.chains);
}

/// The lock's engagement gate runs on an estate rig
/// document + character mapping (the battery's own
/// configuration, staged by the transposition programme on
/// primo). Both legs lock, contact intervals are found on
/// both feet, and some samples are actually locked. (The
/// crate reference rig names its nodes bone-centrically —
/// its foot node sits at the toe point — so engagement is
/// asserted where the semantics are the shipped ones.)
#[test]
fn direction_lock_engages_on_estate_rig() {
    let root = std::env::var("LUMEN_INGEST_TRANSPOSE_DIR").unwrap_or_else(|_| {
        "/home/phaedrus/.local/share/pax/mocap-transposition-20261130".to_string()
    });
    let rig_doc: serde_json::Value = serde_json::from_slice(
        &std::fs::read(format!("{root}/rigs/prima-rig.json")).expect("prima rig doc"),
    )
    .expect("prima rig doc parses");
    let rig = Rig::from_value(&rig_doc).expect("prima rig parses");
    let map_doc: serde_json::Value = serde_json::from_slice(
        &std::fs::read(format!("{root}/phasec/mappings/asf02-prima.json"))
            .expect("prima mapping doc"),
    )
    .expect("prima mapping doc parses");
    let mapping = Mapping::from_value(&map_doc).expect("prima mapping parses");
    let asf = corpus_file("02", "02.asf");
    let amc = corpus_file("02", "02_01.amc");
    let skel = parse_asf(&asf).expect("asf parses");
    let profile = Profile::from_value(&profile_document(&skel, "02")).expect("profile parses");
    let mut motion = parse_amc(&amc, &skel).expect("amc parses");
    motion.profile = profile.name.clone();
    let req = request(RotationMode::Direction, true);
    let a = ingest(&profile, &mapping, &rig, &rig_doc, &motion, &req).expect("locked walk a");
    let b = ingest(&profile, &mapping, &rig, &rig_doc, &motion, &req).expect("locked walk b");
    assert_eq!(a.clip_bytes, b.clip_bytes, "twin-run clip bytes differ");
    let lock = a.record.lock.expect("lock report present");
    assert_eq!(lock.chains.len(), 2, "both legs lock: {:?}", lock.chains);
    assert!(
        lock.intervals >= 2,
        "walk contacts found on the toe tracks: {lock:?}"
    );
    assert!(lock.frames_locked > 0, "some samples are locked: {lock:?}");
}

#[test]
fn lock_refuses_world_delta_by_name() {
    let err = walk(RotationMode::WorldDelta, true).expect_err("lock on delta must refuse");
    assert_eq!(err.code(), "LMN-ING-LOCK-MODE", "{}", err.message());
}

#[test]
fn direction_refuses_unstamped_profile_by_name() {
    let (rig, rig_doc) = rig();
    let asf = corpus_file("02", "02.asf");
    let amc = corpus_file("02", "02_01.amc");
    let skel = parse_asf(&asf).expect("asf parses");
    let mut doc = profile_document(&skel, "02");
    doc.as_object_mut()
        .expect("profile doc is an object")
        .remove("segment_convention");
    let profile = Profile::from_value(&doc).expect("unstamped profile still parses");
    assert!(profile.segment_convention.is_none());
    let mapping = Mapping::from_value(&mapping_document(&skel, "02")).expect("mapping parses");
    let mut motion = parse_amc(&amc, &skel).expect("amc parses");
    motion.profile = profile.name.clone();
    let err = ingest(
        &profile,
        &mapping,
        &rig,
        &rig_doc,
        &motion,
        &request(RotationMode::Direction, false),
    )
    .expect_err("direction mode must refuse an unstamped profile");
    assert_eq!(
        err.code(),
        "LMN-ING-DIRECTION-CONVENTION",
        "{}",
        err.message()
    );
}

#[test]
fn lock_refuses_when_no_leg_chains_by_name() {
    // A rig whose feet hang directly off the root: no
    // hip->knee->ankle chain exists for the lock to find.
    let (_base_rig, mut rig_doc) = rig();
    let root_id = rig_doc["nodes"]
        .as_array()
        .expect("rig nodes")
        .iter()
        .find(|n| n["parent"].is_null())
        .expect("a root node")["id"]
        .as_str()
        .expect("root id")
        .to_string();
    for node in rig_doc["nodes"].as_array_mut().expect("rig nodes") {
        if node["id"] == "foot.L" || node["id"] == "foot.R" {
            node["parent"] = serde_json::json!(root_id);
        }
    }
    let rig = Rig::from_value(&rig_doc).expect("modified rig parses");
    let asf = corpus_file("02", "02.asf");
    let amc = corpus_file("02", "02_01.amc");
    let skel = parse_asf(&asf).expect("asf parses");
    let profile = Profile::from_value(&profile_document(&skel, "02")).expect("profile parses");
    let mapping = Mapping::from_value(&mapping_document(&skel, "02")).expect("mapping parses");
    let mut motion = parse_amc(&amc, &skel).expect("amc parses");
    motion.profile = profile.name.clone();
    let err = ingest(
        &profile,
        &mapping,
        &rig,
        &rig_doc,
        &motion,
        &request(RotationMode::Direction, true),
    )
    .expect_err("lock must refuse when no leg chain exists");
    assert_eq!(err.code(), "LMN-ING-LOCK-NO-CHAINS", "{}", err.message());
}
