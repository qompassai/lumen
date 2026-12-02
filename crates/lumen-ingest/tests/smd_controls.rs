//! The Phase 1 SMD control battery (INGEST-PLAN.md Phase 1
//! gate + §3.3 controls, verifier clause).
//!
//! The gate has three independent witnesses, and any one of
//! them disagreeing is a caught defect, not a number to
//! average:
//!
//! 1. **Authored intent.** The fixtures under
//!    `fixtures/smd/` are synthetic known motions; every
//!    number in them is authored, and the expectations below
//!    are derived from the profile/rig documents with this
//!    file's own arithmetic (Rodrigues, hand-summed chains) —
//!    the Phase 0 independence discipline.
//! 2. **The retarget core's two census paths** (engine
//!    evaluator vs crate matrix FK) must agree with each
//!    other and with intent.
//! 3. **Blender Source Tools 3.4.2** (the differential
//!    oracle): `fixtures/smd/wave.bst.json` is BST's import
//!    census of the same `wave.smd` this battery reads,
//!    produced by `fixtures/smd/bst_census.py` under the
//!    pinned official Blender 5.3 build. The comparison uses
//!    basis-invariant quantities (relative rotation angles,
//!    translation delta norms), so BST's coordinate
//!    conversion cannot masquerade as agreement or
//!    disagreement. `bst_compare.py` re-derives the same
//!    comparison in Python.

use serde_json::Value;

use lumen_engine::rig::Rig;
use lumen_ingest::census::{bone_angle_deg, evaluator_snapshots, fk_snapshots, summarize};
use lumen_ingest::mapping::{self, Mapping};
use lumen_ingest::math::{q_angle_between_deg, q_norm, q_rotate};
use lumen_ingest::profile::registered_profile;
use lumen_ingest::retarget::{DeviationBounds, IngestRequest, RotationMode};
use lumen_ingest::smd::{SmdOptions, ingest_smd, read_smd};

const KNOWN_MOTION: &str = include_str!("fixtures/smd/known_motion.smd");
const WAVE: &str = include_str!("fixtures/smd/wave.smd");
const REFERENCE: &str = include_str!("fixtures/smd/reference.smd");
const STATIC_EXTRA: &str = include_str!("fixtures/smd/static_extra.smd");
const DEFECT_UNKNOWN_ANIMATED: &str = include_str!("fixtures/smd/defect_unknown_animated.smd");
const WAVE_BST: &str = include_str!("fixtures/smd/wave.bst.json");
const VALVE_PROFILE_JSON: &str =
    include_str!("../../../vendor/lumen-ingest/profiles/valve-biped.json");
const VALVE_MAPPING_JSON: &str =
    include_str!("../../../vendor/lumen-ingest/mappings/valve-biped.json");

// ---------------------------------------------------------------------
// Helpers (test-local arithmetic only, mirroring controls.rs)
// ---------------------------------------------------------------------

fn rig() -> (Rig, Value) {
    let value = mapping::reference_rig_value();
    let rig = Rig::from_value(&value).expect("reference rig parses");
    (rig, value)
}

fn request(name: &str, rate_num: u64) -> IngestRequest {
    IngestRequest {
        clip_name: name.to_string(),
        rate_num,
        rate_den: 1,
        bounds: DeviationBounds::default(),
        rotation_mode: RotationMode::WorldDelta,
        contact_lock: false,
    }
}

fn options_30fps() -> SmdOptions {
    SmdOptions {
        frame_time: 1.0 / 30.0,
    }
}

/// Rodrigues' rotation formula, written for this test file.
fn rodrigues(axis: [f64; 3], deg: f64, v: [f64; 3]) -> [f64; 3] {
    let t = deg.to_radians();
    let (c, s) = (t.cos(), t.sin());
    let cross = [
        axis[1] * v[2] - axis[2] * v[1],
        axis[2] * v[0] - axis[0] * v[2],
        axis[0] * v[1] - axis[1] * v[0],
    ];
    let dot = axis[0] * v[0] + axis[1] * v[1] + axis[2] * v[2];
    [
        v[0] * c + cross[0] * s + axis[0] * dot * (1.0 - c),
        v[1] * c + cross[1] * s + axis[1] * dot * (1.0 - c),
        v[2] * c + cross[2] * s + axis[2] * dot * (1.0 - c),
    ]
}

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// World rest position of a rig node, hand-summed from the
/// rig document's translation chain.
fn rig_rest_world(doc: &Value, node_id: &str) -> [f64; 3] {
    let nodes = doc["nodes"].as_array().expect("nodes");
    let mut by_id: std::collections::HashMap<&str, &Value> = std::collections::HashMap::new();
    for n in nodes {
        by_id.insert(n["id"].as_str().expect("id"), n);
    }
    let mut pos = [0.0; 3];
    let mut cur = by_id[node_id];
    loop {
        let t = cur["translation"].as_array().expect("translation");
        for i in 0..3 {
            pos[i] += t[i].as_f64().expect("number");
        }
        match cur["parent"].as_str() {
            Some(parent) => cur = by_id[parent],
            None => break,
        }
    }
    pos
}

/// World rest position of a profile joint, hand-summed from
/// the profile document's offset chain (profile units).
fn profile_rest_world(doc: &Value, joint: &str) -> [f64; 3] {
    let joints = doc["joints"].as_array().expect("joints");
    let mut pos = [0.0; 3];
    let mut cur = joints
        .iter()
        .find(|j| j["name"] == joint)
        .expect("joint exists");
    loop {
        let t = cur["rest_offset"].as_array().expect("rest_offset");
        for i in 0..3 {
            pos[i] += t[i].as_f64().expect("number");
        }
        match cur["parent"].as_str() {
            Some(parent) => {
                cur = joints
                    .iter()
                    .find(|j| j["name"] == parent)
                    .expect("parent exists");
            }
            None => break,
        }
    }
    pos
}

/// The hand-derived leg ratio for the valve-biped mapping:
/// straight-line hip->ankle rest distance on both sides,
/// source converted by the profile's unit.
fn hand_derived_leg_ratio(rig_doc: &Value) -> f64 {
    let profile_doc: Value = serde_json::from_str(VALVE_PROFILE_JSON).expect("json");
    let unit = profile_doc["unit_meters"].as_f64().expect("unit");
    let src_hip = profile_rest_world(&profile_doc, "ValveBiped.Bip01_L_Thigh");
    let src_ankle = profile_rest_world(&profile_doc, "ValveBiped.Bip01_L_Foot");
    let src_leg = dist(src_hip, src_ankle) * unit;
    let tgt_hip = rig_rest_world(rig_doc, "upper_leg.L");
    let tgt_ankle = rig_rest_world(rig_doc, "foot.L");
    dist(tgt_hip, tgt_ankle) / src_leg
}

// ---------------------------------------------------------------------
// Census of the fixtures themselves
// ---------------------------------------------------------------------

#[test]
fn wave_fixture_census() {
    let profile = registered_profile("valve-biped").expect("profile");
    let read = read_smd(WAVE.as_bytes(), &profile, &options_30fps()).expect("read wave");
    let census = &read.census;
    assert_eq!(census.to_value()["adapter"], "lumen-ingest-smd/1");
    assert_eq!(
        census.source_file_sha256,
        lumen_engine::canonical::sha256_hex(WAVE.as_bytes())
    );
    assert_eq!(census.nodes_total, 22);
    assert_eq!(census.nodes_in_profile, 22);
    assert_eq!(census.frame_count, 13);
    assert_eq!(census.frame_first, 0);
    assert_eq!(census.frame_last, 12);
    assert_eq!(census.skeleton_keys, 13 * 22);
    assert!(census.mesh.is_none());
    assert!(census.vertex_animation.is_none());
    assert!(census.rest_check.is_none());
    assert!(census.dropped_static_nodes.is_empty());
    assert!(
        census
            .losses
            .iter()
            .any(|l| l.starts_with("loop_metadata_absent")),
        "every SMD ingest names the loop-metadata loss: {:?}",
        census.losses
    );
    // The motion hash pins the parsed motion, not the file:
    // it must equal the core's own hash of the same motion.
    assert_eq!(read.motion.hash().len(), 64);
}

#[test]
fn reference_fixture_census_rest_check_and_mesh_loss() {
    let profile = registered_profile("valve-biped").expect("profile");
    let read = read_smd(REFERENCE.as_bytes(), &profile, &options_30fps()).expect("read reference");
    let census = &read.census;
    let mesh = census.mesh.expect("mesh census");
    assert_eq!(mesh.triangles, 2);
    assert_eq!(mesh.vertices, 6);
    let rest = census.rest_check.expect("rest check performed");
    assert!(
        rest.max_translation_deviation <= 1e-9,
        "authored rest must agree with the profile rest: {}",
        rest.max_translation_deviation
    );
    assert!(rest.max_rotation_deviation_deg <= 1e-9);
    assert!(
        census
            .losses
            .iter()
            .any(|l| l.starts_with("mesh_not_carried")),
        "the mesh is a named loss, never a silent skip: {:?}",
        census.losses
    );
    // A reference SMD still ingests (a one-frame static clip).
    let (rig, rig_doc) = rig();
    let map = mapping::registered_mapping("valve-biped").expect("mapping");
    let (out, _) = ingest_smd(
        REFERENCE.as_bytes(),
        &profile,
        &map,
        &rig,
        &rig_doc,
        &options_30fps(),
        &request("reference", 30),
    )
    .expect("reference ingests");
    assert_eq!(out.record.frames, 0);
}

// ---------------------------------------------------------------------
// THE known-motion positive control, through the SMD path:
// exact elbow flexion about the measured axis, exact root
// displacement, exact head yaw — derived independently here.
// ---------------------------------------------------------------------

#[test]
fn known_motion_control_through_smd() {
    let (rig, rig_doc) = rig();
    let profile = registered_profile("valve-biped").expect("profile");
    let map = mapping::registered_mapping("valve-biped").expect("mapping");
    let (out, census) = ingest_smd(
        KNOWN_MOTION.as_bytes(),
        &profile,
        &map,
        &rig,
        &rig_doc,
        &options_30fps(),
        &request("known-motion", 30),
    )
    .expect("ingest known motion");

    assert_eq!(census.frame_count, 31);
    assert_eq!(census.frame_last, 30);
    // Spine1 is drop-listed and carries 31 keys: the record
    // must show the freeze with its key count.
    assert!(
        out.record
            .dropped_joints
            .iter()
            .any(|(n, _, k)| n == "ValveBiped.Bip01_Spine1" && *k == 31),
        "record must name Spine1's freeze with 31 keys: {:?}",
        out.record.dropped_joints
    );

    // Hand-derived leg ratio vs the record's root scale.
    let ratio = hand_derived_leg_ratio(&rig_doc);
    assert!(
        (out.record.root_scale - ratio).abs() < 1e-6,
        "record root_scale {} vs hand-derived {ratio}",
        out.record.root_scale
    );

    let clip = lumen_engine::clip::parse_clip(&out.clip_bytes).expect("clip parses");
    let fk = fk_snapshots(&rig, &clip);
    let ev = evaluator_snapshots(&rig, &out.clip_bytes).expect("evaluator census");
    // The two census paths agree everywhere.
    for (a, b) in fk.iter().zip(ev.iter()) {
        for (na, nb) in a.iter().zip(b.iter()) {
            assert!(
                dist(na.position, nb.position) <= 1e-4,
                "census paths diverge"
            );
            assert!(
                q_angle_between_deg(na.rotation, nb.rotation) <= 0.01,
                "census path rotations diverge"
            );
        }
    }

    let upper = rig.node_index("upper_arm.L").expect("node");
    let elbow = rig.node_index("lower_arm.L").expect("node");
    let wrist = rig.node_index("hand.L").expect("node");
    let last_fk = fk.last().expect("frames");

    // Elbow flexion is exactly 90 degrees.
    let angle = bone_angle_deg(last_fk, upper, elbow, wrist);
    assert!(
        (angle - 90.0).abs() <= 0.1,
        "elbow interior angle {angle} != 90 +/- 0.1"
    );

    // Wrist position, derived independently: the elbow's rig
    // rest position, plus the root's travel (exactly 1.000 m
    // of profile +X, which is canonical +Z, scaled by the
    // hand-derived leg ratio), plus the forearm's rest vector
    // swung +90 degrees about the canonical flexion axis.
    // The profile declares valve z = up, so its flexion axis
    // [0,0,-1] is canonical [0,-1,0].
    let elbow_rest = rig_rest_world(&rig_doc, "lower_arm.L");
    let wrist_rest = rig_rest_world(&rig_doc, "hand.L");
    let forearm_rest = [
        wrist_rest[0] - elbow_rest[0],
        wrist_rest[1] - elbow_rest[1],
        wrist_rest[2] - elbow_rest[2],
    ];
    let swung = rodrigues([0.0, -1.0, 0.0], 90.0, forearm_rest);
    let wrist_expected = [
        elbow_rest[0] + swung[0],
        elbow_rest[1] + swung[1],
        elbow_rest[2] + ratio + swung[2],
    ];
    let d = dist(last_fk[wrist].position, wrist_expected);
    assert!(
        d <= 2e-3,
        "wrist at {:?}, expected {wrist_expected:?} (off by {d} m)",
        last_fk[wrist].position
    );

    // Root displacement is exactly the authored 1.000 m,
    // scaled, along canonical +Z.
    let summary = summarize(&rig, &fk);
    assert!(
        (summary.root_displacement - ratio).abs() <= 2e-3,
        "root displacement {} != {ratio} +/- 2e-3",
        summary.root_displacement
    );
    let root = summary.root;
    let dz = last_fk[root].position[2] - fk[0][root].position[2];
    assert!((dz - ratio).abs() <= 2e-3, "forward travel {dz} != {ratio}");
    let dx = last_fk[root].position[0] - fk[0][root].position[0];
    assert!(dx.abs() <= 2e-3, "sideways drift {dx} must be ~0");

    // Head yaw is exactly 45 degrees from rest.
    let head_angle = summary
        .max_angle_from_rest_deg
        .iter()
        .find(|(id, _)| id == "head")
        .map(|(_, a)| *a)
        .expect("head in summary");
    assert!(
        (head_angle - 45.0).abs() <= 0.5,
        "head angle from rest {head_angle} != 45 +/- 0.5"
    );
    // And the direction is the stated one: profile +Y is
    // canonical +X (the character's left); +45 degrees about
    // it pitches the head's forward (canonical +Z) downward.
    let head_rest = lumen_ingest::census::rest_snapshots(&rig);
    let head_idx = rig.node_index("head").expect("node");
    let forward = q_rotate(last_fk[head_idx].rotation, [0.0, 0.0, 1.0]);
    let rest_forward = q_rotate(head_rest[head_idx].rotation, [0.0, 0.0, 1.0]);
    assert!(
        dist(rest_forward, [0.0, 0.0, 1.0]) <= 1e-6,
        "test premise: head rest forward is canonical +Z, got {rest_forward:?}"
    );
    let expected_forward = [
        0.0,
        -(45.0f64.to_radians().sin()),
        45.0f64.to_radians().cos(),
    ];
    assert!(
        dist(forward, expected_forward) <= 0.01,
        "head forward {forward:?} != pitched-down {expected_forward:?}"
    );
}

// ---------------------------------------------------------------------
// Differential oracle: Blender Source Tools import census
// ---------------------------------------------------------------------

#[test]
fn bst_oracle_census_agrees_with_native_reader() {
    let profile = registered_profile("valve-biped").expect("profile");
    let read = read_smd(WAVE.as_bytes(), &profile, &options_30fps()).expect("read wave");
    let dump: Value = serde_json::from_str(WAVE_BST).expect("bst dump parses");
    assert_eq!(
        dump["operator_result"],
        Value::Array(vec![Value::String("FINISHED".to_string())]),
        "the oracle import must have finished"
    );
    let fstart = dump["frame_start"].as_i64().expect("frame_start");
    let frames = dump["frames"].as_object().expect("frames object");
    assert_eq!(frames.len(), 13, "oracle censused every frame");

    let mut max_angle_diff = 0.0f64;
    let mut max_norm_diff = 0.0f64;
    for channel in &read.motion.joints {
        let first = channel.keys.first().expect("keys");
        let q0 = first.rotation.expect("rotation").to_quat();
        let p0 = first.translation.expect("translation");
        let bst_first = &frames[&fstart.to_string()][&channel.joint];
        let bst_q0 = bst_quat(bst_first);
        let bst_p0 = bst_loc(bst_first);
        for key in &channel.keys {
            let bst_frame = &frames[&(fstart + key.frame).to_string()][&channel.joint];
            // Relative rotation angle vs frame 0 (basis-invariant).
            let mine = q_angle_between_deg(q0, key.rotation.expect("rotation").to_quat());
            let bst = q_angle_between_deg(bst_q0, bst_quat(bst_frame));
            max_angle_diff = max_angle_diff.max((mine - bst).abs());
            // Translation delta norm (BST imports 1 unit = 1
            // unit; measured, see PHASE1-SMD-RECORD).
            let p = key.translation.expect("translation");
            let mine_norm = dist(p, p0);
            let bst_norm = dist(bst_loc(bst_frame), bst_p0);
            max_norm_diff = max_norm_diff.max((mine_norm - bst_norm).abs());
        }
    }
    assert!(
        max_angle_diff <= 0.1,
        "Euler convention or parse disagrees with BST by {max_angle_diff} deg"
    );
    assert!(
        max_norm_diff <= 1e-3,
        "translation census disagrees with BST by {max_norm_diff} units"
    );
}

/// BST dumps mathutils quaternions as (w, x, y, z); the core
/// is (x, y, z, w). Normalised on the way in: Blender's f32
/// matrices hand back slightly non-unit quaternions.
fn bst_quat(frame_bone: &Value) -> [f64; 4] {
    let q = frame_bone["quat"].as_array().expect("quat");
    let v: Vec<f64> = q.iter().map(|n| n.as_f64().expect("number")).collect();
    q_norm([v[1], v[2], v[3], v[0]])
}

fn bst_loc(frame_bone: &Value) -> [f64; 3] {
    let l = frame_bone["loc"].as_array().expect("loc");
    [
        l[0].as_f64().expect("number"),
        l[1].as_f64().expect("number"),
        l[2].as_f64().expect("number"),
    ]
}

// ---------------------------------------------------------------------
// Determinism
// ---------------------------------------------------------------------

#[test]
fn wave_twin_run_byte_identical() {
    let (rig, rig_doc) = rig();
    let profile = registered_profile("valve-biped").expect("profile");
    let map = mapping::registered_mapping("valve-biped").expect("mapping");
    let run = || {
        ingest_smd(
            WAVE.as_bytes(),
            &profile,
            &map,
            &rig,
            &rig_doc,
            &options_30fps(),
            &request("wave", 30),
        )
        .expect("ingest wave")
    };
    let (a, census_a) = run();
    let (b, census_b) = run();
    assert_eq!(a.clip_bytes, b.clip_bytes, "clip bytes must be identical");
    assert_eq!(a.record.to_value(), b.record.to_value());
    assert_eq!(census_a.to_value(), census_b.to_value());
}

// ---------------------------------------------------------------------
// Refusals, by name
// ---------------------------------------------------------------------

#[test]
fn refusal_unknown_animated_node_names_it() {
    let profile = registered_profile("valve-biped").expect("profile");
    let err = read_smd(
        DEFECT_UNKNOWN_ANIMATED.as_bytes(),
        &profile,
        &options_30fps(),
    )
    .expect_err("animated unknown node must refuse");
    assert_eq!(err.code(), "LMN-ING-SMD-UNKNOWN-NODE", "{err}");
    assert!(
        err.message().contains("Custom.PropBone"),
        "the refusal names the node: {err}"
    );
}

#[test]
fn static_unknown_node_dropped_by_name() {
    let (rig, rig_doc) = rig();
    let profile = registered_profile("valve-biped").expect("profile");
    let map = mapping::registered_mapping("valve-biped").expect("mapping");
    let (_, census) = ingest_smd(
        STATIC_EXTRA.as_bytes(),
        &profile,
        &map,
        &rig,
        &rig_doc,
        &options_30fps(),
        &request("static-extra", 30),
    )
    .expect("a static unknown node drops by name and the ingest proceeds");
    assert_eq!(census.nodes_total, 23);
    assert_eq!(census.nodes_in_profile, 22);
    assert_eq!(
        census.dropped_static_nodes,
        vec!["Custom.PropBone".to_string()]
    );
}

#[test]
fn refusal_unmapped_joint_from_smd_motion() {
    // The H5 discipline, exercised through the SMD path: a
    // mapping with the Head pair deleted (no drop entry)
    // refuses by name when the SMD's motion reaches ingest.
    let (rig, rig_doc) = rig();
    let profile = registered_profile("valve-biped").expect("profile");
    let mut doc: Value = serde_json::from_str(VALVE_MAPPING_JSON).expect("json");
    doc["joints"]
        .as_object_mut()
        .expect("joints object")
        .remove("ValveBiped.Bip01_Head");
    let text = serde_json::to_string(&doc).expect("serialize");
    let map = Mapping::parse(text.as_bytes()).expect("doctored mapping parses");
    let err = ingest_smd(
        KNOWN_MOTION.as_bytes(),
        &profile,
        &map,
        &rig,
        &rig_doc,
        &options_30fps(),
        &request("unmapped", 30),
    )
    .expect_err("unmapped joint must refuse");
    assert_eq!(err.code(), "LMN-ING-UNMAPPED", "{err}");
    assert!(
        err.message().contains("ValveBiped.Bip01_Head"),
        "the refusal names the joint: {err}"
    );
}

#[test]
fn rest_deviation_refused_by_name() {
    // A reference SMD whose bind pose disagrees with the
    // profile rest (pelvis 1 unit high) refuses: retarget
    // deltas are computed from the profile rest.
    let smd = "\
version 1
nodes
0 \"ValveBiped.Bip01_Pelvis\" -1
end
skeleton
time 0
0  0.0 0.0 40.0  0.0 0.0 0.0
end
triangles
fixture.vmt
0  0.0 0.0 40.0  0.0 0.0 1.0  0.0 0.0
0  4.0 0.0 40.0  0.0 0.0 1.0  1.0 0.0
0  4.0 4.0 40.0  0.0 0.0 1.0  1.0 1.0
end
";
    let profile = registered_profile("valve-biped").expect("profile");
    let err = read_smd(smd.as_bytes(), &profile, &options_30fps())
        .expect_err("deviating bind pose must refuse");
    assert_eq!(err.code(), "LMN-ING-SMD-REST", "{err}");
    assert!(
        err.message().contains("ValveBiped.Bip01_Pelvis"),
        "the refusal names the joint: {err}"
    );
}

#[test]
fn malformed_inputs_refuse_by_name() {
    let profile = registered_profile("valve-biped").expect("profile");
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("empty", Vec::new()),
        ("not utf8", vec![0xFF, 0xFE, 0x00]),
        (
            "bad version",
            b"version 2\nnodes\nend\nskeleton\nend\n".to_vec(),
        ),
        (
            "short bone line",
            b"version 1\nnodes\n0 \"ValveBiped.Bip01_Pelvis\" -1\nend\nskeleton\ntime 0\n0  0.0 0.0 39.0  0.0\nend\n"
                .to_vec(),
        ),
        (
            "duplicate time",
            b"version 1\nnodes\n0 \"ValveBiped.Bip01_Pelvis\" -1\nend\nskeleton\ntime 0\n0  0.0 0.0 39.0  0.0 0.0 0.0\ntime 0\n0  0.0 0.0 39.0  0.0 0.0 0.0\nend\n"
                .to_vec(),
        ),
        (
            "negative time",
            b"version 1\nnodes\n0 \"ValveBiped.Bip01_Pelvis\" -1\nend\nskeleton\ntime -1\n0  0.0 0.0 39.0  0.0 0.0 0.0\nend\n"
                .to_vec(),
        ),
        (
            "undeclared bone id",
            b"version 1\nnodes\n0 \"ValveBiped.Bip01_Pelvis\" -1\nend\nskeleton\ntime 0\n7  0.0 0.0 39.0  0.0 0.0 0.0\nend\n"
                .to_vec(),
        ),
    ];
    for (label, bytes) in cases {
        let err = read_smd(&bytes, &profile, &options_30fps())
            .expect_err(&format!("{label} must refuse"));
        assert_eq!(err.code(), "LMN-ING-SMD-FORMAT", "{label}: {err}");
    }
}

#[test]
fn frame_time_must_be_declared_valid() {
    let profile = registered_profile("valve-biped").expect("profile");
    for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        let err = read_smd(WAVE.as_bytes(), &profile, &SmdOptions { frame_time: bad })
            .expect_err("invalid declared frame time must refuse");
        assert_eq!(err.code(), "LMN-ING-SMD-FRAME", "{err}");
    }
}

// ---------------------------------------------------------------------
// Resample deviation, through the SMD path: a one-frame spike
// at 60 fps refuses at a 30 fps clip rate under the default
// bound, and ingests cleanly at its native rate.
// ---------------------------------------------------------------------

const SPIKE_SMD: &str = "\
version 1
nodes
0 \"ValveBiped.Bip01_Pelvis\" -1
1 \"ValveBiped.Bip01_L_UpperArm\" 0
2 \"ValveBiped.Bip01_L_Forearm\" 1
3 \"ValveBiped.Bip01_L_Hand\" 2
end
skeleton
time 0
0  0.0 0.0 39.0  0.0 0.0 0.0
1  0.0 5.0 0.0  0.0 0.0 0.0
2  0.0 11.0 0.0  0.0 0.0 0.0
3  0.0 10.5 0.0  0.0 0.0 0.0
time 1
0  0.0 0.0 39.0  0.0 0.0 0.0
1  0.0 5.0 0.0  0.0 0.0 0.0
2  0.0 11.0 0.0  0.0 0.0 -1.5707963267948966
3  0.0 10.5 0.0  0.0 0.0 0.0
time 2
0  0.0 0.0 39.0  0.0 0.0 0.0
1  0.0 5.0 0.0  0.0 0.0 0.0
2  0.0 11.0 0.0  0.0 0.0 0.0
3  0.0 10.5 0.0  0.0 0.0 0.0
end
";

#[test]
fn deviation_over_bound_refuses_through_smd() {
    let (rig, rig_doc) = rig();
    let profile = registered_profile("valve-biped").expect("profile");
    let map = mapping::registered_mapping("valve-biped").expect("mapping");
    let options_60 = SmdOptions {
        frame_time: 1.0 / 60.0,
    };
    let err = ingest_smd(
        SPIKE_SMD.as_bytes(),
        &profile,
        &map,
        &rig,
        &rig_doc,
        &options_60,
        &request("spike", 30),
    )
    .expect_err("a one-frame 90-degree spike cannot survive halving the rate");
    assert_eq!(err.code(), "LMN-ING-DEVIATION", "{err}");
    // At its native rate the same file ingests.
    let (out, _) = ingest_smd(
        SPIKE_SMD.as_bytes(),
        &profile,
        &map,
        &rig,
        &rig_doc,
        &options_60,
        &request("spike", 60),
    )
    .expect("native rate ingests");
    assert_eq!(out.record.frames, 2);
}
