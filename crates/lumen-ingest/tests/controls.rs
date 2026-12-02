//! The Phase 0 control battery (INGEST-PLAN.md Phase 0,
//! verifier clause): known-motion positive controls whose
//! world-space outcomes are derived independently in this
//! file, and negative controls that must be CAUGHT — by a
//! named refusal or by a census mismatch — never absorbed
//! as plausible garbage.
//!
//! Independence discipline (the D17/A10.1 lesson): expected
//! values here are computed from the raw profile/rig
//! documents with this file's own arithmetic (Rodrigues'
//! formula, hand-summed offset chains, hand-built rotation
//! matrices), never by calling the crate's FK or retarget
//! helpers. The crate's two census paths (engine evaluator
//! and crate matrix FK) must additionally agree with each
//! other.

use serde_json::Value;

use lumen_engine::rig::Rig;
use lumen_ingest::census::{bone_angle_deg, evaluator_snapshots, fk_snapshots, summarize};
use lumen_ingest::mapping::{self, Mapping};
use lumen_ingest::math::{q_axis_angle, q_rotate};
use lumen_ingest::motion::{JointChannel, JointKey, MorphChannel, RotationKey, SourceMotion};
use lumen_ingest::profile::{Profile, registered_profile};
use lumen_ingest::retarget::{DeviationBounds, IngestRequest, RotationMode, ingest};

const VALVE_PROFILE_JSON: &str =
    include_str!("../../../vendor/lumen-ingest/profiles/valve-biped.json");
const CMU_PROFILE_JSON: &str = include_str!("../../../vendor/lumen-ingest/profiles/cmu-bvh.json");
const VALVE_MAPPING_JSON: &str =
    include_str!("../../../vendor/lumen-ingest/mappings/valve-biped.json");

// ---------------------------------------------------------------------
// Helpers (test-local arithmetic only)
// ---------------------------------------------------------------------

fn rig() -> (Rig, Value) {
    let value = mapping::reference_rig_value();
    let rig = Rig::from_value(&value).expect("reference rig parses");
    (rig, value)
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

fn quat_key(axis: [f64; 3], deg: f64) -> RotationKey {
    // q_axis_angle takes radians; this helper takes degrees
    // because every authored control motion is stated in
    // degrees.
    RotationKey::Quat(q_axis_angle(axis, deg.to_radians()))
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

/// A 3x3 rotation matrix from Rodrigues' formula.
fn rot_matrix(axis: [f64; 3], deg: f64) -> [[f64; 3]; 3] {
    let ex = rodrigues(axis, deg, [1.0, 0.0, 0.0]);
    let ey = rodrigues(axis, deg, [0.0, 1.0, 0.0]);
    let ez = rodrigues(axis, deg, [0.0, 0.0, 1.0]);
    [
        [ex[0], ey[0], ez[0]],
        [ex[1], ey[1], ez[1]],
        [ex[2], ey[2], ez[2]],
    ]
}

fn mat_mul(a: &[[f64; 3]; 3], b: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut out = [[0.0; 3]; 3];
    for r in 0..3 {
        for c in 0..3 {
            out[r][c] = (0..3).map(|k| a[r][k] * b[k][c]).sum();
        }
    }
    out
}

fn mat_vec(m: &[[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// World rest position of a rig node, hand-summed from the
/// rig document's translation chain (all rest rotations in
/// the reference rig are identity).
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
            Some(parent) => {
                cur = by_id[parent];
            }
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

fn valve_elbow_motion() -> SourceMotion {
    SourceMotion {
        profile: "valve-biped".to_string(),
        frame_time: 1.0 / 30.0,
        joints: vec![
            JointChannel {
                joint: "ValveBiped.Bip01_L_Forearm".to_string(),
                keys: vec![
                    JointKey {
                        frame: 0,
                        translation: None,
                        rotation: None,
                    },
                    JointKey {
                        frame: 30,
                        translation: None,
                        rotation: Some(quat_key([0.0, 0.0, -1.0], 90.0)),
                    },
                ],
            },
            // A drop-listed finger, keyed: its motion must be
            // frozen and the freeze recorded, never carried.
            JointChannel {
                joint: "ValveBiped.Bip01_L_Finger0".to_string(),
                keys: vec![
                    JointKey {
                        frame: 0,
                        translation: None,
                        rotation: Some(quat_key([0.0, 0.0, -1.0], 10.0)),
                    },
                    JointKey {
                        frame: 30,
                        translation: None,
                        rotation: Some(quat_key([0.0, 0.0, -1.0], 40.0)),
                    },
                ],
            },
        ],
        morphs: vec![],
    }
}

// ---------------------------------------------------------------------
// Registry sanity
// ---------------------------------------------------------------------

#[test]
fn registry_profiles_and_mappings_validate() {
    let (rig, _) = rig();
    for name in ["valve-biped", "cmu-bvh", "mmd-standard", "mixamo"] {
        let profile = registered_profile(name).unwrap_or_else(|e| panic!("{name}: {e}"));
        let mapping = mapping::registered_mapping(name).unwrap_or_else(|e| panic!("{name}: {e}"));
        mapping
            .validate(&profile, &rig)
            .unwrap_or_else(|e| panic!("{name} mapping: {e}"));
        // Hash pinning is content-derived and stable.
        let again = registered_profile(name).expect("re-parse");
        assert_eq!(profile.hash, again.hash, "{name} profile hash unstable");
        assert_eq!(profile.hash.len(), 64);
    }
}

#[test]
fn profile_frame_contradiction_is_refused() {
    // CMU's derived basis is right-handed; declaring it
    // left-handed contradicts the determinant and must not
    // parse.
    let mut doc: Value = serde_json::from_str(CMU_PROFILE_JSON).expect("json");
    doc["frame"]["handedness"] = Value::String("left".to_string());
    let text = serde_json::to_string(&doc).expect("serialize");
    let err = Profile::parse(text.as_bytes()).expect_err("contradiction must refuse");
    assert_eq!(err.code(), "LMN-ING-FRAME", "{err}");
}

// ---------------------------------------------------------------------
// Positive control 1 — ValveBiped elbow flexion, exact 90°
// ---------------------------------------------------------------------

#[test]
fn valve_elbow_flexion_90deg_census_matches_independent_derivation() {
    let (rig, rig_doc) = rig();
    let profile = registered_profile("valve-biped").expect("profile");
    let map = mapping::registered_mapping("valve-biped").expect("mapping");
    let out = ingest(
        &profile,
        &map,
        &rig,
        &rig_doc,
        &valve_elbow_motion(),
        &request("valve-flex"),
    )
    .expect("ingest");

    // The dropped finger's freeze is on the record.
    assert!(
        out.record
            .dropped_joints
            .iter()
            .any(|(n, _, k)| n == "ValveBiped.Bip01_L_Finger0" && *k == 2),
        "record must name the frozen finger with its key count: {:?}",
        out.record.dropped_joints
    );

    let clip = lumen_engine::clip::parse_clip(&out.clip_bytes).expect("clip parses");
    let fk = fk_snapshots(&rig, &clip);
    let ev = evaluator_snapshots(&rig, &out.clip_bytes).expect("evaluator census");
    let last_fk = fk.last().expect("frames");
    let last_ev = ev.last().expect("frames");

    let upper = rig.node_index("upper_arm.L").expect("node");
    let elbow = rig.node_index("lower_arm.L").expect("node");
    let wrist = rig.node_index("hand.L").expect("node");

    // Independent expectation: the elbow rests at the
    // hand-summed chain position; the forearm (0.25 m along
    // canonical +X at rest) rotates +90° about the canonical
    // flexion axis. The profile declares valve z = up, so
    // its flexion axis [0,0,-1] is canonical [0,-1,0].
    let elbow_rest = rig_rest_world(&rig_doc, "lower_arm.L");
    let swung = rodrigues([0.0, -1.0, 0.0], 90.0, [0.25, 0.0, 0.0]);
    let wrist_expected = [
        elbow_rest[0] + swung[0],
        elbow_rest[1] + swung[1],
        elbow_rest[2] + swung[2],
    ];
    assert!(
        dist(wrist_expected, [0.5, 1.56, 0.25]) < 1e-9,
        "the test's own derivation sanity: {wrist_expected:?}"
    );

    for (label, frame) in [("fk", last_fk), ("evaluator", last_ev)] {
        let angle = bone_angle_deg(frame, upper, elbow, wrist);
        assert!(
            (angle - 90.0).abs() <= 0.1,
            "{label}: elbow interior angle {angle} != 90 +/- 0.1"
        );
        let d = dist(frame[wrist].position, wrist_expected);
        assert!(
            d <= 2e-3,
            "{label}: wrist at {:?}, expected {wrist_expected:?} (off by {d} m)",
            frame[wrist].position
        );
    }
    // The two census paths agree with each other.
    for (a, b) in fk.iter().zip(ev.iter()) {
        for (na, nb) in a.iter().zip(b.iter()) {
            assert!(
                dist(na.position, nb.position) <= 1e-4,
                "census paths diverge"
            );
        }
    }
}

// ---------------------------------------------------------------------
// Positive control 2 — CMU root displacement, exact 1.000 m
// ---------------------------------------------------------------------

#[test]
fn cmu_root_displacement_scales_by_hand_derived_leg_ratio() {
    let (rig, rig_doc) = rig();
    let profile = registered_profile("cmu-bvh").expect("profile");
    let map = mapping::registered_mapping("cmu-bvh").expect("mapping");
    let cmu_doc: Value = serde_json::from_str(CMU_PROFILE_JSON).expect("json");
    let unit = cmu_doc["unit_meters"].as_f64().expect("unit");

    // Author exactly 1.000 m of forward (+Z profile axis)
    // travel over 30 frames at 30 fps.
    let hips_rest = profile_rest_world(&cmu_doc, "Hips");
    let travel_units = 1.0 / unit;
    let motion = SourceMotion {
        profile: "cmu-bvh".to_string(),
        frame_time: 1.0 / 30.0,
        joints: vec![JointChannel {
            joint: "Hips".to_string(),
            keys: vec![
                JointKey {
                    frame: 0,
                    translation: Some(hips_rest),
                    rotation: None,
                },
                JointKey {
                    frame: 30,
                    translation: Some([hips_rest[0], hips_rest[1], hips_rest[2] + travel_units]),
                    rotation: None,
                },
            ],
        }],
        morphs: vec![],
    };
    let out = ingest(
        &profile,
        &map,
        &rig,
        &rig_doc,
        &motion,
        &request("cmu-travel"),
    )
    .expect("ingest");

    // Independent leg ratio: hand-summed offset chains on
    // both sides.
    let src_hip = profile_rest_world(&cmu_doc, "LeftUpLeg");
    let src_ankle = profile_rest_world(&cmu_doc, "LeftFoot");
    let src_leg = dist(src_hip, src_ankle) * unit;
    let tgt_hip = rig_rest_world(&rig_doc, "upper_leg.L");
    let tgt_ankle = rig_rest_world(&rig_doc, "foot.L");
    let tgt_leg = dist(tgt_hip, tgt_ankle);
    let ratio = tgt_leg / src_leg;
    // Tolerance note: the rig's typed model stores f32
    // translations, so the crate's leg length carries
    // f32-storage noise (~2e-8 here) against the test's
    // f64 hand-sum of the document decimals. 1e-6 sits far
    // above that noise and far below any semantic error.
    assert!(
        (out.record.root_scale - ratio).abs() < 1e-6,
        "record root_scale {} vs hand-derived {ratio}",
        out.record.root_scale
    );

    let clip = lumen_engine::clip::parse_clip(&out.clip_bytes).expect("clip parses");
    let fk = fk_snapshots(&rig, &clip);
    let summary = summarize(&rig, &fk);
    let expected = 1.0 * ratio;
    assert!(
        (summary.root_displacement - expected).abs() <= 2e-3,
        "root displacement {} != {expected} +/- 2e-3",
        summary.root_displacement
    );
    // Direction: canonical +Z (CMU's frame is the canonical
    // frame; forward stays forward).
    let root = summary.root;
    let dz = fk.last().expect("frames")[root].position[2] - fk[0][root].position[2];
    assert!(
        (dz - expected).abs() <= 2e-3,
        "forward travel {dz} != {expected}"
    );
}

// ---------------------------------------------------------------------
// Positive control 3 — MMD head yaw across the handedness
// mirror, plus morph carriage and a dropped morph
// ---------------------------------------------------------------------

#[test]
fn mmd_head_yaw_mirrors_across_left_handed_source() {
    let (rig, rig_doc) = rig();
    let profile = registered_profile("mmd-standard").expect("profile");
    let map = mapping::registered_mapping("mmd-standard").expect("mapping");
    let motion = SourceMotion {
        profile: "mmd-standard".to_string(),
        frame_time: 1.0 / 30.0,
        joints: vec![JointChannel {
            joint: "頭".to_string(),
            keys: vec![
                JointKey {
                    frame: 0,
                    translation: None,
                    rotation: None,
                },
                JointKey {
                    frame: 30,
                    translation: None,
                    rotation: Some(quat_key([0.0, 1.0, 0.0], 45.0)),
                },
            ],
        }],
        morphs: vec![
            MorphChannel {
                morph: "あ".to_string(),
                keys: vec![(0, 0.0), (30, 1.0)],
            },
            MorphChannel {
                morph: "う".to_string(),
                keys: vec![(0, 0.5), (30, 0.5)],
            },
        ],
    };
    let out = ingest(&profile, &map, &rig, &rig_doc, &motion, &request("mmd-yaw")).expect("ingest");

    // Signed outcome, stated: MMD is left-handed with x =
    // right; a +45° yaw about profile +Y lands as a -45°
    // rotation about canonical +Y, so the head's forward
    // tips toward canonical -X (the character's right).
    let clip = lumen_engine::clip::parse_clip(&out.clip_bytes).expect("clip parses");
    let fk = fk_snapshots(&rig, &clip);
    let head = rig.node_index("head").expect("node");
    let last = fk.last().expect("frames");
    let forward = q_rotate(last[head].rotation, [0.0, 0.0, 1.0]);
    assert!(
        (forward[0] - (-std::f64::consts::FRAC_1_SQRT_2)).abs() <= 0.01,
        "mirrored yaw: forward.x {} != -0.7071 +/- 0.01",
        forward[0]
    );
    assert!(
        (forward[2] - std::f64::consts::FRAC_1_SQRT_2).abs() <= 0.01,
        "mirrored yaw: forward.z {} != +0.7071 +/- 0.01",
        forward[2]
    );

    // Morph carriage: あ -> Fac_Mth_Aa reaches 1.0; the
    // dropped う is named on the record.
    let morph_channel = clip
        .channels
        .iter()
        .find(|c| c.kind == "morph" && c.name == "Fac_Mth_Aa")
        .expect("Fac_Mth_Aa channel emitted");
    let last_key = morph_channel.keys.last().expect("keys");
    assert!(
        (f64::from(last_key.value[0]) - 1.0).abs() < 1e-6,
        "Fac_Mth_Aa final weight {}",
        last_key.value[0]
    );
    assert!(
        out.record.dropped_morphs.iter().any(|(n, _)| n == "う"),
        "record must name the dropped morph: {:?}",
        out.record.dropped_morphs
    );
    assert!(
        out.record
            .deviations
            .iter()
            .any(|d| d.channel == "morph:Fac_Mth_Aa:weight" && d.max <= d.bound),
        "record must carry the morph channel deviation"
    );
}

// ---------------------------------------------------------------------
// Positive control 4 — declared Euler order honoured (ZXY)
// Negative control 4b — a tampered order is CAUGHT by census
// ---------------------------------------------------------------------

fn cmu_euler_motion(order: lumen_ingest::math::EulerOrder) -> SourceMotion {
    SourceMotion {
        profile: "cmu-bvh".to_string(),
        frame_time: 1.0 / 30.0,
        joints: vec![JointChannel {
            joint: "LeftForeArm".to_string(),
            keys: vec![
                JointKey {
                    frame: 0,
                    translation: None,
                    rotation: Some(RotationKey::Euler {
                        angles: [0.0, 0.0, 0.0],
                        order,
                        degrees: true,
                    }),
                },
                JointKey {
                    frame: 30,
                    translation: None,
                    rotation: Some(RotationKey::Euler {
                        angles: [30.0, 40.0, 50.0],
                        order,
                        degrees: true,
                    }),
                },
            ],
        }],
        morphs: vec![],
    }
}

/// The expected elbow interior angle for the ZXY composite,
/// derived with this file's own matrices: the crate's
/// declared convention composes outermost-first, so the
/// ZXY composite is Rz(50°)·Rx(30°)·Ry(40°).
fn expected_euler_elbow_angle(rig_doc: &Value) -> f64 {
    let rz = rot_matrix([0.0, 0.0, 1.0], 50.0);
    let rx = rot_matrix([1.0, 0.0, 0.0], 30.0);
    let ry = rot_matrix([0.0, 1.0, 0.0], 40.0);
    let m = mat_mul(&rz, &mat_mul(&rx, &ry));
    // Target forearm rest: along +X from the elbow, 0.25 m.
    let elbow = rig_rest_world(rig_doc, "lower_arm.L");
    let upper = rig_rest_world(rig_doc, "upper_arm.L");
    let wrist = {
        let d = mat_vec(&m, [0.25, 0.0, 0.0]);
        [elbow[0] + d[0], elbow[1] + d[1], elbow[2] + d[2]]
    };
    let a = [
        upper[0] - elbow[0],
        upper[1] - elbow[1],
        upper[2] - elbow[2],
    ];
    let b = [
        wrist[0] - elbow[0],
        wrist[1] - elbow[1],
        wrist[2] - elbow[2],
    ];
    let (la, lb) = (dist(a, [0.0; 3]), dist(b, [0.0; 3]));
    let cos = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]) / (la * lb);
    cos.clamp(-1.0, 1.0).acos().to_degrees()
}

#[test]
fn euler_zxy_declaration_reproduces_known_composite() {
    use lumen_ingest::math::EulerOrder;
    let (rig, rig_doc) = rig();
    let profile = registered_profile("cmu-bvh").expect("profile");
    let map = mapping::registered_mapping("cmu-bvh").expect("mapping");
    let out = ingest(
        &profile,
        &map,
        &rig,
        &rig_doc,
        &cmu_euler_motion(EulerOrder::Zxy),
        &request("cmu-euler"),
    )
    .expect("ingest");
    let clip = lumen_engine::clip::parse_clip(&out.clip_bytes).expect("clip parses");
    let fk = fk_snapshots(&rig, &clip);
    let last = fk.last().expect("frames");
    let angle = bone_angle_deg(
        last,
        rig.node_index("upper_arm.L").expect("node"),
        rig.node_index("lower_arm.L").expect("node"),
        rig.node_index("hand.L").expect("node"),
    );
    let expected = expected_euler_elbow_angle(&rig_doc);
    assert!(
        (angle - expected).abs() <= 0.15,
        "ZXY composite: census elbow angle {angle} vs independently derived {expected}"
    );
}

#[test]
fn euler_tampered_order_is_caught_by_census() {
    use lumen_ingest::math::EulerOrder;
    let (rig, rig_doc) = rig();
    let profile = registered_profile("cmu-bvh").expect("profile");
    let map = mapping::registered_mapping("cmu-bvh").expect("mapping");
    // The same angles with the order field tampered to XYZ.
    // The core honours declarations (it cannot know a file
    // lied); the known-motion census is what catches the
    // lie — the measured angle must NOT match the ZXY
    // expectation.
    let out = ingest(
        &profile,
        &map,
        &rig,
        &rig_doc,
        &cmu_euler_motion(EulerOrder::Xyz),
        &request("cmu-euler-tampered"),
    )
    .expect("ingest honours the declared order");
    let clip = lumen_engine::clip::parse_clip(&out.clip_bytes).expect("clip parses");
    let fk = fk_snapshots(&rig, &clip);
    let last = fk.last().expect("frames");
    let angle = bone_angle_deg(
        last,
        rig.node_index("upper_arm.L").expect("node"),
        rig.node_index("lower_arm.L").expect("node"),
        rig.node_index("hand.L").expect("node"),
    );
    let expected = expected_euler_elbow_angle(&rig_doc);
    assert!(
        (angle - expected).abs() > 1.0,
        "tampered order NOT caught: census angle {angle} matches the ZXY \
         expectation {expected} within 1 degree"
    );
}

// ---------------------------------------------------------------------
// Negative control — deliberately mis-mapped joint
// ---------------------------------------------------------------------

#[test]
fn mismapped_elbow_is_caught_by_census() {
    let (rig, rig_doc) = rig();
    let profile = registered_profile("valve-biped").expect("profile");
    // Swap the elbow and knee targets. The document still
    // validates (coverage complete, targets exist) — only
    // measurement can catch it.
    let mut doc: Value = serde_json::from_str(VALVE_MAPPING_JSON).expect("json");
    doc["joints"]["ValveBiped.Bip01_L_Forearm"] = Value::String("lower_leg.L".to_string());
    doc["joints"]["ValveBiped.Bip01_L_Calf"] = Value::String("lower_arm.L".to_string());
    let text = serde_json::to_string(&doc).expect("serialize");
    let map = Mapping::parse(text.as_bytes()).expect("mis-mapped document parses");
    map.validate(&profile, &rig)
        .expect("mis-mapped document still validates — that is the point");

    let out = ingest(
        &profile,
        &map,
        &rig,
        &rig_doc,
        &valve_elbow_motion(),
        &request("valve-mismap"),
    )
    .expect("ingest");
    let clip = lumen_engine::clip::parse_clip(&out.clip_bytes).expect("clip parses");
    let fk = fk_snapshots(&rig, &clip);
    let last = fk.last().expect("frames");
    let elbow_angle = bone_angle_deg(
        last,
        rig.node_index("upper_arm.L").expect("node"),
        rig.node_index("lower_arm.L").expect("node"),
        rig.node_index("hand.L").expect("node"),
    );
    assert!(
        elbow_angle > 179.0,
        "mis-map NOT caught at the elbow: interior angle {elbow_angle} (flexion leaked home)"
    );
    // The catching instrument here is the ROTATION census,
    // not the knee's bone angle: the elbow's flexion axis
    // lands on the knee parallel to the shin bone itself,
    // so the shin does not translate and a positional
    // bone-angle reads a blind 180 degrees. (A control
    // design lesson, recorded in the Phase 0 record: a
    // positional census alone cannot see rotation about a
    // bone's own axis.) The knee node's world rotation
    // deviates from rest by the full 90 degrees, and the
    // elbow node's by nothing.
    let summary = summarize(&rig, &fk);
    let angle_of = |id: &str| {
        summary
            .max_angle_from_rest_deg
            .iter()
            .find(|(n, _)| n == id)
            .map(|(_, a)| *a)
            .expect("node in summary")
    };
    let knee_rotation = angle_of("lower_leg.L");
    let elbow_rotation = angle_of("lower_arm.L");
    assert!(
        (knee_rotation - 90.0).abs() <= 0.5,
        "mis-map NOT caught at the knee: rotation from rest {knee_rotation} != 90 +/- 0.5 \
         (the elbow's flexion landed here)"
    );
    assert!(
        elbow_rotation <= 0.5,
        "mis-map NOT caught at the elbow: rotation from rest {elbow_rotation} != 0 \
         (flexion leaked home)"
    );
}

// ---------------------------------------------------------------------
// Negative control — axis-declaration error in the profile
// ---------------------------------------------------------------------

#[test]
fn axis_declaration_error_is_caught_by_census() {
    let (rig, rig_doc) = rig();
    // Flip two axis words (x: forward->backward, z:
    // up->down). The determinant stays +1, so the document
    // still parses — but the flexion lands mirrored, and
    // the census must show the wrist far from the correct
    // expectation.
    let mut doc: Value = serde_json::from_str(VALVE_PROFILE_JSON).expect("json");
    doc["frame"]["x"] = Value::String("back".to_string());
    doc["frame"]["z"] = Value::String("down".to_string());
    let text = serde_json::to_string(&doc).expect("serialize");
    let profile = Profile::parse(text.as_bytes()).expect("flipped profile still parses");
    let map = mapping::registered_mapping("valve-biped").expect("mapping");
    let out = ingest(
        &profile,
        &map,
        &rig,
        &rig_doc,
        &valve_elbow_motion(),
        &request("valve-axis-flip"),
    )
    .expect("ingest");
    let clip = lumen_engine::clip::parse_clip(&out.clip_bytes).expect("clip parses");
    let fk = fk_snapshots(&rig, &clip);
    let last = fk.last().expect("frames");
    let wrist = rig.node_index("hand.L").expect("node");
    let d = dist(last[wrist].position, [0.5, 1.56, 0.25]);
    assert!(
        d > 0.05,
        "axis error NOT caught: wrist {:?} sits within {d} m of the correct expectation",
        last[wrist].position
    );
}

// ---------------------------------------------------------------------
// Refusals — named, by code
// ---------------------------------------------------------------------

#[test]
fn refusal_motion_profile_mismatch() {
    let (rig, rig_doc) = rig();
    let profile = registered_profile("valve-biped").expect("profile");
    let map = mapping::registered_mapping("valve-biped").expect("mapping");
    let mut motion = valve_elbow_motion();
    motion.profile = "cmu-bvh".to_string();
    let err =
        ingest(&profile, &map, &rig, &rig_doc, &motion, &request("x")).expect_err("must refuse");
    assert_eq!(err.code(), "LMN-ING-PROFILE-MISMATCH", "{err}");
}

#[test]
fn refusal_cmu_mapping_forced_onto_mmd_profile() {
    // The plan's Phase 0 gate names this exact demo: a
    // deliberately mismatched mapping (CMU profile forced
    // onto an MMD-profile rig) is refused by name.
    let (rig, rig_doc) = rig();
    let mmd = registered_profile("mmd-standard").expect("profile");
    let cmu_map = mapping::registered_mapping("cmu-bvh").expect("mapping");
    let motion = SourceMotion {
        profile: "mmd-standard".to_string(),
        frame_time: 1.0 / 30.0,
        joints: vec![],
        morphs: vec![],
    };
    let err =
        ingest(&mmd, &cmu_map, &rig, &rig_doc, &motion, &request("x")).expect_err("must refuse");
    assert_eq!(err.code(), "LMN-ING-PROFILE-MISMATCH", "{err}");
    assert!(
        err.message().contains("cmu-bvh") && err.message().contains("mmd-standard"),
        "refusal names both profiles: {err}"
    );
}

#[test]
fn refusal_unmapped_joint_names_the_joint() {
    let (rig, rig_doc) = rig();
    let profile = registered_profile("cmu-bvh").expect("profile");
    // Delete the Head pair from the CMU mapping: Head is
    // then neither mapped nor drop-listed.
    let cmu_mapping_json = include_str!("../../../vendor/lumen-ingest/mappings/cmu-bvh.json");
    let mut doc: Value = serde_json::from_str(cmu_mapping_json).expect("json");
    let removed = doc["joints"]
        .as_object_mut()
        .expect("joints object")
        .remove("Head");
    assert!(removed.is_some(), "the CMU mapping maps Head");
    let text = serde_json::to_string(&doc).expect("serialize");
    let map = Mapping::parse(text.as_bytes()).expect("mapping parses");
    let motion = SourceMotion {
        profile: "cmu-bvh".to_string(),
        frame_time: 1.0 / 30.0,
        joints: vec![JointChannel {
            joint: "Head".to_string(),
            keys: vec![JointKey {
                frame: 0,
                translation: None,
                rotation: Some(quat_key([0.0, 1.0, 0.0], 10.0)),
            }],
        }],
        morphs: vec![],
    };
    let err =
        ingest(&profile, &map, &rig, &rig_doc, &motion, &request("x")).expect_err("must refuse");
    assert_eq!(err.code(), "LMN-ING-UNMAPPED", "{err}");
    assert!(
        err.message().contains("Head"),
        "refusal must name the joint: {err}"
    );
}

#[test]
fn refusal_unknown_motion_joint_names_it() {
    let (rig, rig_doc) = rig();
    let profile = registered_profile("valve-biped").expect("profile");
    let map = mapping::registered_mapping("valve-biped").expect("mapping");
    let mut motion = valve_elbow_motion();
    motion.joints.push(JointChannel {
        joint: "ValveBiped.Bip01_L_Wing".to_string(),
        keys: vec![JointKey {
            frame: 0,
            translation: None,
            rotation: Some(quat_key([1.0, 0.0, 0.0], 5.0)),
        }],
    });
    let err =
        ingest(&profile, &map, &rig, &rig_doc, &motion, &request("x")).expect_err("must refuse");
    assert_eq!(err.code(), "LMN-ING-UNKNOWN-JOINT", "{err}");
    assert!(err.message().contains("Wing"), "refusal names it: {err}");
}

#[test]
fn refusal_dropping_a_required_joint() {
    let (rig, _) = rig();
    let profile = registered_profile("cmu-bvh").expect("profile");
    let cmu_mapping_json = include_str!("../../../vendor/lumen-ingest/mappings/cmu-bvh.json");
    let mut doc: Value = serde_json::from_str(cmu_mapping_json).expect("json");
    doc["joints"]
        .as_object_mut()
        .expect("joints object")
        .remove("Hips");
    doc["drop_joints"]
        .as_array_mut()
        .expect("drop list")
        .push(serde_json::json!({"name": "Hips", "reason": "test: try to drop the root"}));
    let text = serde_json::to_string(&doc).expect("serialize");
    let map = Mapping::parse(text.as_bytes()).expect("mapping parses");
    let err = map
        .validate(&profile, &rig)
        .expect_err("dropping the root must refuse");
    assert_eq!(err.code(), "LMN-ING-DROP-REQUIRED", "{err}");
}

// ---------------------------------------------------------------------
// Deviation bounds — refuse rather than approximate
// ---------------------------------------------------------------------

fn violent_motion() -> SourceMotion {
    // 120 fps source, alternating 0°/180° elbow swings:
    // impossible to honour on a 30 fps grid within a tight
    // bound.
    let mut keys = Vec::new();
    for f in 0..=10 {
        let deg = if f % 2 == 0 { 0.0 } else { 180.0 };
        keys.push(JointKey {
            frame: f,
            translation: None,
            rotation: Some(quat_key([0.0, -1.0, 0.0], deg)),
        });
    }
    SourceMotion {
        profile: "cmu-bvh".to_string(),
        frame_time: 1.0 / 120.0,
        joints: vec![JointChannel {
            joint: "LeftForeArm".to_string(),
            keys,
        }],
        morphs: vec![],
    }
}

#[test]
fn deviation_over_bound_refuses_and_within_bound_records() {
    let (rig, rig_doc) = rig();
    let profile = registered_profile("cmu-bvh").expect("profile");
    let map = mapping::registered_mapping("cmu-bvh").expect("mapping");

    let err = ingest(
        &profile,
        &map,
        &rig,
        &rig_doc,
        &violent_motion(),
        &request("violent"),
    )
    .expect_err("over-bound resample must refuse");
    assert_eq!(err.code(), "LMN-ING-DEVIATION", "{err}");
    assert!(
        err.message().contains("lower_arm.L"),
        "refusal names the channel: {err}"
    );

    let mut loose = request("violent-loose");
    loose.bounds.rotation_deg = 200.0;
    let out = ingest(&profile, &map, &rig, &rig_doc, &violent_motion(), &loose)
        .expect("within a declared loose bound it ingests");
    let dev = out
        .record
        .deviations
        .iter()
        .find(|d| d.kind == "rotation_deg")
        .expect("rotation deviation recorded");
    assert!(
        dev.max > 1.0,
        "the honest deviation is on the record, not hidden: {}",
        dev.max
    );
}

// ---------------------------------------------------------------------
// Determinism — twin runs byte-identical
// ---------------------------------------------------------------------

#[test]
fn twin_runs_are_byte_identical() {
    let (rig, rig_doc) = rig();
    let profile = registered_profile("valve-biped").expect("profile");
    let map = mapping::registered_mapping("valve-biped").expect("mapping");
    let a = ingest(
        &profile,
        &map,
        &rig,
        &rig_doc,
        &valve_elbow_motion(),
        &request("valve-flex"),
    )
    .expect("run a");
    let b = ingest(
        &profile,
        &map,
        &rig,
        &rig_doc,
        &valve_elbow_motion(),
        &request("valve-flex"),
    )
    .expect("run b");
    assert_eq!(a.clip_bytes, b.clip_bytes, "clip bytes differ across runs");
    assert_eq!(
        lumen_engine::canonical::to_canonical_json(&a.record.to_value()),
        lumen_engine::canonical::to_canonical_json(&b.record.to_value()),
        "records differ across runs"
    );
    // The clip is a real frozen clip: it verifies.
    let report = lumen_engine::clip::validate_clip(&a.clip_bytes).expect("validates");
    assert_eq!(report.computed_sha256, a.record.clip_freeze_sha256);
    assert_eq!(
        report.freeze_sha256.as_deref(),
        Some(a.record.clip_freeze_sha256.as_str())
    );
}
