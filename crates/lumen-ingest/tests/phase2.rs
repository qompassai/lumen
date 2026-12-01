//! The Phase 2 control battery (INGEST-PLAN.md Phase 2):
//! BVH + ASF/AMC native readers.
//!
//! Independence discipline: expected values come from
//! `oracle.py` — a from-spec Python parse of the same files
//! (committed beside this file) — or are hand-derived in the
//! test (the conjugation control, the Euler-order control).
//! The corpus sample is named in the Phase 2 record:
//! walking 02_01, running 09_01, dance 05_02, pantomime
//! 24_01, two-subject 18_01, jumping 13_11, drawn from the
//! database's own category index. Corpus files are read
//! from the intake home on primo (never copied into the
//! tree; the corpus is an ingest source, not a
//! redistributable — one *converted* BVH fixture is
//! committed under `fixtures/` for the BVH differential,
//! per the corpus terms recorded in the intake record).

use std::collections::HashMap;

use serde_json::Value;

use lumen_engine::rig::Rig;
use lumen_ingest::asfamc::{
    ASFAMC_ADAPTER_ID, ingest_asfamc, mapping_document, parse_amc, parse_asf, profile_document,
};
use lumen_ingest::bvh::{
    ingest_bvh, parse_bvh, profile_document as bvh_profile_document, to_source_motion,
};
use lumen_ingest::census::{evaluator_snapshots, summarize};
use lumen_ingest::mapping::{self, Mapping};
use lumen_ingest::math::{q_angle_between_deg, q_axis_angle, q_conj, q_mul, q_rotate};
use lumen_ingest::motion::{RotationKey, SourceMotion};
use lumen_ingest::profile::{JointClass, Profile, registered_profile};
use lumen_ingest::retarget::{DeviationBounds, IngestRequest, RotationMode, ingest};

// ---------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------

fn corpus_dir() -> String {
    std::env::var("LUMEN_INGEST_CMU_DIR").unwrap_or_else(|_| {
        "/home/phaedrus/.local/share/pax/ingest-corpus-cmu-20261130/data/all_asfamc/subjects"
            .to_string()
    })
}

fn corpus_file(subject: &str, file: &str) -> Vec<u8> {
    let path = format!("{}/{}/{}", corpus_dir(), subject, file);
    std::fs::read(&path).unwrap_or_else(|e| {
        panic!("corpus file {path} unreadable ({e}); the Phase 2 corpus gates run on primo against the intake home")
    })
}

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

/// Test-local source-space FK over a profile + motion,
/// written for this file (the Phase 0 independence pattern):
/// returns per-joint world positions in profile units at
/// one frame, and each joint's world rotation.
fn source_fk(
    profile: &Profile,
    motion: &SourceMotion,
    frame: i64,
) -> (Vec<[f64; 3]>, Vec<[f64; 4]>) {
    let parents = profile.parents();
    let mut keys: HashMap<&str, (Option<[f64; 3]>, Option<RotationKey>)> = HashMap::new();
    for ch in &motion.joints {
        for k in &ch.keys {
            if k.frame == frame {
                keys.insert(ch.joint.as_str(), (k.translation, k.rotation));
            }
        }
    }
    let mut pos = vec![[0.0; 3]; profile.joints.len()];
    let mut rot = vec![[0.0, 0.0, 0.0, 1.0]; profile.joints.len()];
    for (i, joint) in profile.joints.iter().enumerate() {
        let (translation, rotation) = keys
            .get(joint.name.as_str())
            .copied()
            .unwrap_or((None, None));
        let local_rot = rotation.map(|r| r.to_quat()).unwrap_or(joint.rest_rotation);
        match parents[i] {
            None => {
                pos[i] = translation.unwrap_or(joint.rest_offset);
                rot[i] = local_rot;
            }
            Some(p) => {
                let off = q_rotate(rot[p], joint.rest_offset);
                pos[i] = [pos[p][0] + off[0], pos[p][1] + off[1], pos[p][2] + off[2]];
                rot[i] = q_mul(rot[p], local_rot);
            }
        }
    }
    (pos, rot)
}

/// Max local rotation angle from rest per joint, degrees,
/// computed from the motion's own keys.
fn max_angle_from_rest(profile: &Profile, motion: &SourceMotion) -> HashMap<String, f64> {
    let mut out: HashMap<String, f64> = HashMap::new();
    for ch in &motion.joints {
        let joint = &profile.joints[profile.joint_index(&ch.joint).expect("joint in profile")];
        let rest = joint.rest_rotation;
        for k in &ch.keys {
            if let Some(r) = k.rotation {
                let rel = q_mul(q_conj(rest), r.to_quat());
                let angle = q_angle_between_deg(rel, [0.0, 0.0, 0.0, 1.0]);
                let slot = out.entry(ch.joint.clone()).or_insert(0.0);
                if angle > *slot {
                    *slot = angle;
                }
            }
        }
    }
    out
}

fn root_displacement_m(profile: &Profile, motion: &SourceMotion) -> f64 {
    let root = motion
        .joints
        .iter()
        .find(|ch| {
            profile.parents()[profile.joint_index(&ch.joint).expect("root in profile")].is_none()
        })
        .expect("motion carries a root channel");
    let first = root
        .keys
        .first()
        .and_then(|k| k.translation)
        .expect("root first translation");
    let last = root
        .keys
        .last()
        .and_then(|k| k.translation)
        .expect("root last translation");
    let d = [
        (last[0] - first[0]) * profile.unit_meters,
        (last[1] - first[1]) * profile.unit_meters,
        (last[2] - first[2]) * profile.unit_meters,
    ];
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

fn close(a: f64, b: f64, tol: f64, what: &str) {
    assert!(
        (a - b).abs() <= tol,
        "{what}: {a} vs expected {b} (tol {tol})"
    );
}

fn close3(a: [f64; 3], b: [f64; 3], tol: f64, what: &str) {
    for i in 0..3 {
        close(a[i], b[i], tol, &format!("{what}[{i}]"));
    }
}

// ---------------------------------------------------------------------
// ASF/AMC — structure + limits census
// ---------------------------------------------------------------------

#[test]
fn asf_structure_and_limits_census_subject01() {
    let skel = parse_asf(&corpus_file("01", "01.asf")).expect("ASF parses");
    assert_eq!(skel.bones.len(), 30);
    assert_eq!(skel.version, "1.10");
    close(
        skel.unit_meters(),
        0.0564444,
        1e-6,
        "unit_meters from :units length 0.45",
    );
    // Hierarchy: root's children are the two hip joints and
    // lowerback.
    let root_children = &skel
        .hierarchy
        .iter()
        .find(|(p, _)| p == "root")
        .expect("root row")
        .1;
    assert_eq!(
        root_children,
        &vec![
            "lhipjoint".to_string(),
            "rhipjoint".to_string(),
            "lowerback".to_string()
        ]
    );
    // Limits census: 56 rows over the skeleton; ltibia's
    // single rx limit is (-10, 170) — read from the file.
    let census = skel.limits_census();
    assert_eq!(census.len(), 56);
    let ltibia: Vec<_> = census.iter().filter(|(b, _, _, _)| b == "ltibia").collect();
    assert_eq!(ltibia.len(), 1);
    assert_eq!((ltibia[0].2, ltibia[0].3), (-10.0, 170.0));
    // Axis + dof declarations survive: lfemur axis (0,0,20)
    // XYZ, dof rx ry rz.
    let lfemur = skel.bone("lfemur").expect("lfemur");
    assert_eq!(lfemur.axis_angles, [0.0, 0.0, 20.0]);
    assert_eq!(lfemur.dof.len(), 3);
    // lhipjoint declares no dof (offset-only joint).
    assert!(skel.bone("lhipjoint").expect("lhipjoint").dof.is_empty());
}

// ---------------------------------------------------------------------
// ASF/AMC — known-motion control (hand-derived conjugation)
// ---------------------------------------------------------------------

const MINI_ASF: &str = "\
:version 1.10
:name MINI
:units
  mass 1.0
  length 0.45
  angle deg
:root
   order TX TY TZ RX RY RZ
   axis XYZ
   position 0 0 0
   orientation 0 0 0
:bonedata
  begin
     id 1
     name elbow
     direction 0 -1 0
     length 10
     axis 0 0 90  XYZ
    dof rx
  end
:hierarchy
  begin
    root elbow
  end
";

const MINI_AMC: &str = "\
:FULLY-SPECIFIED
:DEGREES
1
root 0 0 0 0 0 0
elbow 90
";

#[test]
fn asfamc_known_motion_conjugation_hand_derived() {
    let skel = parse_asf(MINI_ASF.as_bytes()).expect("mini ASF parses");
    let motion = parse_amc(MINI_AMC.as_bytes(), &skel).expect("mini AMC parses");
    let elbow = &motion
        .joints
        .iter()
        .find(|c| c.joint == "elbow")
        .expect("elbow channel");
    let quat = match elbow.keys[0].rotation {
        Some(RotationKey::Quat(q)) => q,
        other => panic!("expected a quaternion key, got {other:?}"),
    };
    // Hand derivation: C = Rz(90) (the bone's axis), M =
    // Rx(90) (the AMC value). The Acclaim local rotation is
    // C^-1 * M * C, a rotation of 90 degrees about the axis
    // C^-1 * x = Rz(-90) * (1,0,0) = (0,-1,0).
    let expected = q_axis_angle([0.0, -1.0, 0.0], std::f64::consts::FRAC_PI_2);
    let angle = q_angle_between_deg(quat, expected);
    assert!(
        angle < 1e-6,
        "conjugated rotation misses the hand derivation by {angle} deg"
    );
}

// ---------------------------------------------------------------------
// ASF/AMC — corpus census agreement with the independent oracle
// ---------------------------------------------------------------------

// One oracle row: a from-spec Python parse of the same
// files (tests/oracle.py).
struct OracleRow {
    subject: &'static str,
    trial: &'static str,
    frames: usize,
    disp: f64,
    picks: [(&'static str, f64); 5],
    head0: [f64; 3],
    head1: [f64; 3],
    toes0: [f64; 3],
    toes1: [f64; 3],
}

const ORACLE: &[OracleRow] = &[
    OracleRow {
        subject: "02",
        trial: "02_01",
        frames: 343,
        disp: 3.3619722823459197,
        picks: [
            ("ltibia", 73.4559),
            ("rfemur", 37.6679),
            ("head", 6.4805),
            ("lradius", 71.6451),
            ("lowerback", 10.2985),
        ],
        head0: [0.5647, 1.5537, -1.68904],
        head1: [0.62531, 1.59955, 1.62273],
        toes0: [0.70633, 0.09479, -1.2366],
        toes1: [0.75629, -0.03121, 1.77478],
    },
    OracleRow {
        subject: "09",
        trial: "09_01",
        frames: 148,
        disp: 4.3631444823182886,
        picks: [
            ("ltibia", 116.596),
            ("rfemur", 50.6451),
            ("head", 5.0986),
            ("lradius", 126.05),
            ("lowerback", 18.5414),
        ],
        head0: [0.03128, 1.60691, -1.48736],
        head1: [-0.02365, 1.60083, 2.85965],
        toes0: [0.12876, 0.0338, -1.23086],
        toes1: [0.0389, -0.09575, 2.99667],
    },
    OracleRow {
        subject: "05",
        trial: "05_02",
        frames: 1123,
        disp: 1.3331717747481413,
        picks: [
            ("ltibia", 72.5985),
            ("rfemur", 71.2347),
            ("head", 21.5027),
            ("lradius", 116.88),
            ("lowerback", 20.3182),
        ],
        head0: [0.16656, 1.53669, -0.81746],
        head1: [0.0258, 1.52995, 0.53448],
        toes0: [0.33607, -0.02501, -1.04234],
        toes1: [-0.2963, -0.00762, 0.58848],
    },
    OracleRow {
        subject: "24",
        trial: "24_01",
        frames: 2072,
        disp: 0.06283790123372322,
        picks: [
            ("ltibia", 24.0469),
            ("rfemur", 28.5509),
            ("head", 176.2895),
            ("lradius", 139.111),
            ("lowerback", 15.3761),
        ],
        head0: [0.04477, 1.74792, -0.26837],
        head1: [0.02929, 1.28948, -0.77848],
        toes0: [0.54744, -0.04928, 0.08752],
        toes1: [0.58689, 0.46757, 0.80633],
    },
    OracleRow {
        subject: "18",
        trial: "18_01",
        frames: 303,
        disp: 0.13326613100737328,
        picks: [
            ("ltibia", 47.0326),
            ("rfemur", 41.7228),
            ("head", 14.439),
            ("lradius", 57.1704),
            ("lowerback", 9.2742),
        ],
        head0: [0.5966, 1.64133, 0.96034],
        head1: [0.6286, 1.64437, 0.88337],
        toes0: [0.2116, 0.16048, 0.41667],
        toes1: [0.57309, 0.01222, 0.98779],
    },
    OracleRow {
        subject: "13",
        trial: "13_11",
        frames: 415,
        disp: 1.339059495616749,
        picks: [
            ("ltibia", 83.045),
            ("rfemur", 56.4784),
            ("head", 8.5439),
            ("lradius", 80.7382),
            ("lowerback", 26.4905),
        ],
        head0: [0.0572, 1.70342, -0.72724],
        head1: [0.02045, 1.69453, 0.59313],
        toes0: [0.16934, 0.05984, -0.5291],
        toes1: [0.18222, 0.05246, 0.85673],
    },
];

#[test]
fn asfamc_corpus_census_agrees_with_independent_oracle() {
    for row in ORACLE {
        let (subject, trial, frames, disp, picks, head0, head1, toes0, toes1) = (
            row.subject,
            row.trial,
            &row.frames,
            &row.disp,
            &row.picks,
            &row.head0,
            &row.head1,
            &row.toes0,
            &row.toes1,
        );
        let skel = parse_asf(&corpus_file(subject, &format!("{subject}.asf"))).expect("ASF parses");
        let profile =
            Profile::from_value(&profile_document(&skel, subject)).expect("profile builds");
        let mut motion =
            parse_amc(&corpus_file(subject, &format!("{trial}.amc")), &skel).expect("AMC parses");
        motion.profile = profile.name.clone();
        // Frame census.
        let root = motion
            .joints
            .iter()
            .find(|c| c.joint == "root")
            .expect("root channel");
        assert_eq!(root.keys.len(), *frames, "{trial} frame count");
        // Root displacement (metres).
        close(
            root_displacement_m(&profile, &motion),
            *disp,
            0.005,
            &format!("{trial} root displacement"),
        );
        // Per-bone max rotation from rest.
        let angles = max_angle_from_rest(&profile, &motion);
        for (bone, want) in picks {
            close(
                angles[*bone],
                *want,
                0.05,
                &format!("{trial} {bone} max angle"),
            );
        }
        // FK agreement at the first and last frame (metres).
        let last = *frames as i64 - 1;
        for (frame, head_want, toes_want) in [(0, head0, toes0), (last, head1, toes1)] {
            let (pos, _) = source_fk(&profile, &motion, frame);
            let unit = profile.unit_meters;
            let head = profile.joint_index("head").expect("head");
            let toes = profile.joint_index("ltoes").expect("ltoes");
            close3(
                [
                    pos[head][0] * unit,
                    pos[head][1] * unit,
                    pos[head][2] * unit,
                ],
                *head_want,
                0.01,
                &format!("{trial} frame {frame} head FK"),
            );
            close3(
                [
                    pos[toes][0] * unit,
                    pos[toes][1] * unit,
                    pos[toes][2] * unit,
                ],
                *toes_want,
                0.01,
                &format!("{trial} frame {frame} ltoes FK"),
            );
        }
    }
}

// ---------------------------------------------------------------------
// ASF/AMC — full ingest, ingest-law record, twin-run
// ---------------------------------------------------------------------

#[test]
fn asfamc_full_ingest_walk_record_and_twin_run() {
    let asf = corpus_file("02", "02.asf");
    let amc = corpus_file("02", "02_01.amc");
    let (rig, rig_doc) = rig();
    let run = |req: &IngestRequest| ingest_asfamc(&asf, &amc, "02", &rig, &rig_doc, req);
    let (out1, record1, _p, _m) = run(&request("cmu-02_01-walk", 120)).expect("ingest succeeds");
    let (out2, record2, _p2, _m2) =
        run(&request("cmu-02_01-walk", 120)).expect("twin ingest succeeds");
    // Twin-run byte-identity (clip + record).
    assert_eq!(out1.clip_bytes, out2.clip_bytes);
    assert_eq!(
        lumen_engine::canonical::to_canonical_json(&record1),
        lumen_engine::canonical::to_canonical_json(&record2)
    );
    // Decision-7 pins: adapter identity, both source
    // hashes, mapping hash present in the core record.
    assert_eq!(record1["format_adapter"], ASFAMC_ADAPTER_ID);
    let files = record1["source_files"].as_array().expect("source files");
    assert_eq!(files.len(), 2);
    assert_eq!(
        files[0]["sha256"],
        lumen_engine::canonical::sha256_hex(&asf)
    );
    assert_eq!(
        files[1]["sha256"],
        lumen_engine::canonical::sha256_hex(&amc)
    );
    assert!(record1["mapping"]["hash"].as_str().is_some());
    // Named losses: ASF limits censused-not-carried, the
    // 120 Hz assumption, dropped joints by name.
    let losses = record1["losses"].as_array().expect("losses");
    assert!(losses.iter().any(|l| {
        l.as_str()
            .unwrap_or("")
            .contains("limits censused, not carried")
    }));
    assert!(
        losses
            .iter()
            .any(|l| l.as_str().unwrap_or("").contains("120 Hz"))
    );
    let dropped: Vec<&str> = record1["dropped_joints"]
        .as_array()
        .expect("dropped joints")
        .iter()
        .filter_map(|d| d["name"].as_str())
        .collect();
    // The record names drops that carried motion keys;
    // motionless drops (the offset-only hip joints, which
    // have no AMC channel) are named in the mapping's
    // authored drop list.
    for name in ["upperback", "lowerneck", "lfingers", "lthumb", "lwrist"] {
        assert!(dropped.contains(&name), "record dropped joints name {name}");
    }
    let (_o, _r, _p, mapping) = run(&request("cmu-02_01-walk", 120)).expect("ingest succeeds");
    let mapping_drops: Vec<&str> = mapping
        .drop_joints
        .iter()
        .map(|d| d.name.as_str())
        .collect();
    for name in ["lhipjoint", "rhipjoint", "upperback", "lfingers"] {
        assert!(
            mapping_drops.contains(&name),
            "mapping drop list names {name}"
        );
    }
    assert_eq!(record1["asf_limits_census"]["rows"], 56);
    // The frozen clip censuses sanely through the engine
    // evaluator: the hips travel most of the source walk's
    // displacement (scaled by the record's root_scale).
    let snapshots = evaluator_snapshots(&rig, &out1.clip_bytes).expect("evaluator census");
    let summary = summarize(&rig, &snapshots);
    let scale = record1["root_scale"].as_f64().expect("root scale");
    close(
        summary.root_displacement,
        3.3619722823459197 * scale,
        0.05,
        "frozen walk root displacement vs oracle x root_scale",
    );
}

// ---------------------------------------------------------------------
// ASF/AMC — refusals by name
// ---------------------------------------------------------------------

#[test]
fn asfamc_refusals_name_the_offender() {
    let skel = parse_asf(MINI_ASF.as_bytes()).expect("mini ASF parses");
    let unknown = ":FULLY-SPECIFIED\n:DEGREES\n1\nroot 0 0 0 0 0 0\nwing 45\n";
    let err = parse_amc(unknown.as_bytes(), &skel).expect_err("unknown bone must refuse");
    assert_eq!(err.code(), "LMN-ING-UNKNOWN-JOINT");
    assert!(
        err.message().contains("wing"),
        "refusal names the bone: {}",
        err.message()
    );
    let wrong_count = ":FULLY-SPECIFIED\n:DEGREES\n1\nroot 0 0 0 0 0 0\nelbow 90 45\n";
    let err = parse_amc(wrong_count.as_bytes(), &skel).expect_err("wrong value count must refuse");
    assert_eq!(err.code(), "LMN-ING-ASFAMC");
    assert!(
        err.message().contains("elbow"),
        "refusal names the bone: {}",
        err.message()
    );
}

// ---------------------------------------------------------------------
// BVH — known-motion control: declared per-joint Euler order
// ---------------------------------------------------------------------

/// Builds a BVH whose hierarchy is the registered cmu-bvh
/// profile's, with per-joint channel declarations: the root
/// and most joints declare ZXY; LeftLeg declares XZY. The
/// motion ramps the root +Z at 1 inch/frame and LeftLeg to
/// (X=90, Z=90) over 30 frames.
fn authored_bvh() -> String {
    let profile = registered_profile("cmu-bvh").expect("cmu profile");
    let mut children: HashMap<String, Vec<String>> = HashMap::new();
    let mut root_name = String::new();
    for j in &profile.joints {
        match &j.parent {
            None => root_name = j.name.clone(),
            Some(p) => children.entry(p.clone()).or_default().push(j.name.clone()),
        }
    }
    let mut out = String::from("HIERARCHY\n");
    fn emit(
        out: &mut String,
        profile: &Profile,
        children: &HashMap<String, Vec<String>>,
        name: &str,
        depth: usize,
    ) {
        let pad = "\t".repeat(depth);
        let joint = &profile.joints[profile.joint_index(name).expect("joint")];
        if depth == 0 {
            out.push_str(&format!("ROOT {name}\n"));
        } else {
            out.push_str(&format!("{pad}JOINT {name}\n"));
        }
        out.push_str(&format!("{pad}{{\n"));
        out.push_str(&format!(
            "{pad}\tOFFSET {} {} {}\n",
            joint.rest_offset[0], joint.rest_offset[1], joint.rest_offset[2]
        ));
        let channels = if depth == 0 {
            "6 Xposition Yposition Zposition Zrotation Xrotation Yrotation"
        } else if name == "LeftLeg" {
            "3 Xrotation Zrotation Yrotation"
        } else {
            "3 Zrotation Xrotation Yrotation"
        };
        out.push_str(&format!("{pad}\tCHANNELS {channels}\n"));
        let kids = children.get(name).cloned().unwrap_or_default();
        for kid in &kids {
            emit(out, profile, children, kid, depth + 1);
        }
        if kids.is_empty() {
            out.push_str(&format!(
                "{pad}\tEnd Site\n{pad}\t{{\n{pad}\t\tOFFSET 0 -2 0\n{pad}\t}}\n"
            ));
        }
        out.push_str(&format!("{pad}}}\n"));
    }
    emit(&mut out, &profile, &children, &root_name, 0);
    // Channel layout follows the emitted (depth-first)
    // declaration order: root 6 channels, every other joint
    // 3. Compute LeftLeg's offset in that order.
    fn dfs_order(children: &HashMap<String, Vec<String>>, name: &str, out: &mut Vec<String>) {
        out.push(name.to_string());
        for kid in children.get(name).cloned().unwrap_or_default() {
            dfs_order(children, &kid, out);
        }
    }
    let mut order: Vec<String> = Vec::new();
    dfs_order(&children, &root_name, &mut order);
    out.push_str("MOTION\nFrames: 31\nFrame Time: 0.0333333\n");
    let width = 6 + 3 * (profile.joints.len() - 1);
    let left_leg_pos = order
        .iter()
        .position(|n| n == "LeftLeg")
        .expect("LeftLeg in order");
    let left_leg_start = 6 + 3 * (left_leg_pos - 1);
    for frame in 0..31 {
        let mut row = vec![0.0; width];
        row[2] = frame as f64; // root Zposition: 1 inch/frame
        let ramp = (frame as f64) * 3.0;
        row[left_leg_start] = ramp; // Xrotation
        row[left_leg_start + 1] = ramp; // Zrotation (declared second)
        out.push_str(
            &row.iter()
                .map(|v| v.to_string())
                .collect::<Vec<_>>()
                .join(" "),
        );
        out.push('\n');
    }
    out
}

#[test]
fn bvh_known_motion_declared_euler_order_is_obeyed() {
    let text = authored_bvh();
    let profile = registered_profile("cmu-bvh").expect("cmu profile");
    let file = parse_bvh(text.as_bytes()).expect("authored BVH parses");
    assert_eq!(file.frames, 31);
    let motion = to_source_motion(&file, &profile).expect("conversion succeeds");
    let leg = motion
        .joints
        .iter()
        .find(|c| c.joint == "LeftLeg")
        .expect("LeftLeg channel");
    let quat = match leg.keys[30].rotation {
        Some(RotationKey::Euler {
            angles,
            order,
            degrees,
        }) => {
            assert!(degrees);
            assert_eq!(
                order.token(),
                "XZY",
                "the reader carries the file's declared order"
            );
            RotationKey::Euler {
                angles,
                order,
                degrees,
            }
            .to_quat()
        }
        other => panic!("expected an Euler key, got {other:?}"),
    };
    // XZY with (90, 90, 0): Rx(90) * Rz(90) — hand-composed
    // here from axis-angle quaternions.
    let expected = q_mul(
        q_axis_angle([1.0, 0.0, 0.0], std::f64::consts::FRAC_PI_2),
        q_axis_angle([0.0, 0.0, 1.0], std::f64::consts::FRAC_PI_2),
    );
    assert!(
        q_angle_between_deg(quat, expected) < 1e-6,
        "declared-order composite missed"
    );
    // The reversed (hardcoded-ZXY-style) reading is a
    // different rotation — the control's teeth.
    let reversed = q_mul(
        q_axis_angle([0.0, 0.0, 1.0], std::f64::consts::FRAC_PI_2),
        q_axis_angle([1.0, 0.0, 0.0], std::f64::consts::FRAC_PI_2),
    );
    assert!(q_angle_between_deg(quat, reversed) > 10.0);
    // End-to-end: ingest and census. The composite's angle
    // from rest is 120 degrees; the hips travel
    // 30 in * 0.0254 m * root_scale.
    let mapping = mapping::registered_mapping("cmu-bvh").expect("cmu mapping");
    let (rig, rig_doc) = rig();
    let out = ingest(
        &profile,
        &mapping,
        &rig,
        &rig_doc,
        &motion,
        &request("bvh-control", 30),
    )
    .expect("ingest succeeds");
    let snapshots = evaluator_snapshots(&rig, &out.clip_bytes).expect("evaluator census");
    let summary = summarize(&rig, &snapshots);
    let knee = summary
        .max_angle_from_rest_deg
        .iter()
        .find(|(id, _)| id == "lower_leg.L")
        .expect("lower_leg.L censused");
    close(
        knee.1,
        120.0,
        1.0,
        "lower_leg.L max angle from rest (composite)",
    );
    close(
        summary.root_displacement,
        30.0 * 0.0254 * out.record.root_scale,
        0.02,
        "hips displacement vs authored root travel x root_scale",
    );
}

// ---------------------------------------------------------------------
// BVH — corpus differential on the converted CMU fixture
// ---------------------------------------------------------------------

const BVH_FIXTURE: &str = include_str!("fixtures/02_01.bvh");

#[test]
fn bvh_corpus_fixture_agrees_with_independent_oracle() {
    let file = parse_bvh(BVH_FIXTURE.as_bytes()).expect("fixture parses");
    assert_eq!(file.frames, 343);
    // 31 hierarchy joints + 7 End Sites.
    assert_eq!(file.joints.len(), 38);
    // Generated profile + conversion.
    let core_names = [
        "lowerback",
        "thorax",
        "upperneck",
        "head",
        "lclavicle",
        "lhumerus",
        "lradius",
        "lhand",
        "rclavicle",
        "rhumerus",
        "rradius",
        "rhand",
        "lfemur",
        "ltibia",
        "lfoot",
        "ltoes",
        "rfemur",
        "rtibia",
        "rfoot",
        "rtoes",
    ];
    let profile = Profile::from_value(&bvh_profile_document(&file, "cmu-asf-02", &|name| {
        if core_names.contains(&name) || name == "root" {
            JointClass::Required
        } else {
            JointClass::Optional
        }
    }))
    .expect("generated profile builds");
    let motion = to_source_motion(&file, &profile).expect("conversion succeeds");
    // Oracle (BVH read): root displacement 132.361 inches;
    // per-joint max angles identical to the ASF/AMC census
    // of the same trial (the fixture is that trial).
    close(
        root_displacement_m(&profile, &motion),
        132.361 * 0.0254,
        0.01,
        "BVH fixture root displacement",
    );
    let angles = max_angle_from_rest(&profile, &motion);
    for (bone, want) in [
        ("ltibia", 73.4559),
        ("rfemur", 37.6679),
        ("head", 6.4805),
        ("lradius", 71.6451),
        ("lowerback", 10.2985),
    ] {
        close(
            angles[bone],
            want,
            0.05,
            &format!("BVH fixture {bone} max angle"),
        );
    }
    // FK agreement with the oracle's BVH FK (inches x
    // 0.0254), head at the first and last frame.
    for (frame, want_in) in [
        (
            0,
            [22.232395819306834, 61.16918094969306, -66.49748495636032],
        ),
        (
            342,
            [24.618530578521106, 62.974389822593366, 63.88714088154761],
        ),
    ] {
        let (pos, _) = source_fk(&profile, &motion, frame);
        let head = profile.joint_index("head").expect("head");
        close3(
            [
                pos[head][0] * 0.0254,
                pos[head][1] * 0.0254,
                pos[head][2] * 0.0254,
            ],
            [
                want_in[0] * 0.0254,
                want_in[1] * 0.0254,
                want_in[2] * 0.0254,
            ],
            0.01,
            &format!("BVH fixture frame {frame} head FK"),
        );
    }
}

#[test]
fn bvh_full_ingest_twin_run_byte_identical() {
    let skel = parse_asf(&corpus_file("02", "02.asf")).expect("ASF parses");
    let file = parse_bvh(BVH_FIXTURE.as_bytes()).expect("fixture parses");
    let core_names = [
        "lowerback",
        "thorax",
        "upperneck",
        "head",
        "lclavicle",
        "lhumerus",
        "lradius",
        "lhand",
        "rclavicle",
        "rhumerus",
        "rradius",
        "rhand",
        "lfemur",
        "ltibia",
        "lfoot",
        "ltoes",
        "rfemur",
        "rtibia",
        "rfoot",
        "rtoes",
    ];
    let profile = Profile::from_value(&bvh_profile_document(&file, "cmu-asf-02", &|name| {
        if core_names.contains(&name) || name == "root" {
            JointClass::Required
        } else {
            JointClass::Optional
        }
    }))
    .expect("generated profile builds");
    let mapping = Mapping::from_value(&mapping_document(&skel, "02")).expect("mapping builds");
    let (rig, rig_doc) = rig();
    let run = || {
        ingest_bvh(
            BVH_FIXTURE.as_bytes(),
            &profile,
            &mapping,
            &rig,
            &rig_doc,
            &request("cmu-02_01-walk-bvh", 120),
        )
    };
    let (out1, record1) = run().expect("BVH ingest succeeds");
    let (out2, record2) = run().expect("twin BVH ingest succeeds");
    assert_eq!(out1.clip_bytes, out2.clip_bytes);
    assert_eq!(
        lumen_engine::canonical::to_canonical_json(&record1),
        lumen_engine::canonical::to_canonical_json(&record2)
    );
    assert_eq!(record1["format_adapter"], "lumen-ingest-bvh/1");
    assert_eq!(
        record1["source_files"][0]["sha256"],
        lumen_engine::canonical::sha256_hex(BVH_FIXTURE.as_bytes())
    );
}

// ---------------------------------------------------------------------
// BVH — refusals by name
// ---------------------------------------------------------------------

#[test]
fn bvh_refusals_name_the_offender() {
    let profile = registered_profile("cmu-bvh").expect("cmu profile");
    // An extra joint the profile does not declare.
    let mut text = authored_bvh();
    text = text.replace(
        "JOINT LeftHand",
        "JOINT LeftWing\n\t\t{\n\t\tOFFSET 0 -3 0\n\t\tCHANNELS 3 Zrotation Xrotation Yrotation\n\t\t}\n\t\tJOINT LeftHand",
    );
    // The motion width changed (+3 channels); widen rows.
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let motion_at = lines.iter().position(|l| l == "MOTION").expect("MOTION");
    for line in &mut lines[motion_at + 3..] {
        let mut nums: Vec<&str> = line.split_whitespace().collect();
        nums.extend(["0", "0", "0"]);
        *line = nums.join(" ");
    }
    let text = lines.join("\n");
    let file = parse_bvh(text.as_bytes()).expect("wing BVH parses");
    let err = to_source_motion(&file, &profile).expect_err("unknown joint must refuse");
    assert_eq!(err.code(), "LMN-ING-UNKNOWN-JOINT");
    assert!(
        err.message().contains("LeftWing"),
        "refusal names the joint: {}",
        err.message()
    );
    // A truncated motion refuses as a BVH defect.
    let truncated = "HIERARCHY\nROOT Hips\n{\nOFFSET 0 0 0\nCHANNELS 3 Xrotation Yrotation Zrotation\n}\nMOTION\nFrames: 2\nFrame Time: 0.0333333\n0 0 0\n";
    let err = parse_bvh(truncated.as_bytes()).expect_err("truncated motion must refuse");
    assert_eq!(err.code(), "LMN-ING-BVH");
}
