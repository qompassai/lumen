//! Rig-contract gates (estate-rigmap/1, lumen bundle): the
//! canonical map loads sound, a rest-pose take drives to
//! identity, a planted rotation lands on the hand-computed
//! quaternion, twin runs are byte-identical, refusals are
//! named, the amended pose ranges govern (not the falsified
//! pre-amendment ones), and the undriven census names every
//! channel with no rig target.
use lumen_facestate::rigdrive::{
    LM_RD_HEADER, LM_RD_MAP, LM_RD_NO_GROUPS, LM_RD_RANGE, LM_RD_UNKNOWN_CHANNEL, RigMap,
    default_rigmap, drive_take, group_channels, load_rigmap,
};
use serde_json::{Value, json};

fn map() -> RigMap {
    default_rigmap().expect("canonical rigmap loads")
}

/// A take header declaring all three groups. `old_pose_ranges`
/// declares the pre-amendment pose envelope (0..1 / -2..2)
/// instead of the amended one.
fn header(old_pose_ranges: bool) -> String {
    let groups: Vec<Value> = ["pose", "hand_left", "hand_right"]
        .iter()
        .map(|gid| {
            let channels: Vec<Value> = group_channels(gid)
                .iter()
                .map(|(cid, lo, hi)| {
                    let (lo, hi) = if old_pose_ranges && *gid == "pose" {
                        if cid.ends_with("_Z") {
                            (-2.0, 2.0)
                        } else if cid.ends_with("_V") {
                            (*lo, *hi)
                        } else {
                            (0.0, 1.0)
                        }
                    } else {
                        (*lo, *hi)
                    };
                    json!({"id": cid, "min": lo, "max": hi, "default": 0.0})
                })
                .collect();
            json!({"id": gid, "channels": channels})
        })
        .collect();
    json!({
        "format": "estate-faceparams/1",
        "driver": {"name": "planted", "version": "0"},
        "params": [],
        "groups": groups,
    })
    .to_string()
}

/// One frame whose group blocks equal the map's rest pose
/// (visibility 1.0), for the named groups only.
fn rest_frame(map: &RigMap, i: i64, groups: &[&str]) -> String {
    let mut g = serde_json::Map::new();
    for gid in groups {
        let mut block = serde_json::Map::new();
        for (cid, _, _) in group_channels(gid) {
            let (name, axis) = cid.rsplit_once('_').unwrap();
            let value = if axis == "V" {
                1.0
            } else {
                let pos = map.rest_landmark(gid, name).expect("rest landmark");
                pos[["X", "Y", "Z"].iter().position(|a| *a == axis).unwrap()]
            };
            block.insert(cid.clone(), json!(value));
        }
        g.insert(gid.to_string(), Value::Object(block));
    }
    json!({"i": i, "t": (i as f64) / 30.0, "g": g}).to_string()
}

fn take(header: String, frames: Vec<String>) -> String {
    let mut s = header;
    for f in frames {
        s.push('\n');
        s.push_str(&f);
    }
    s.push('\n');
    s
}

fn output_frames(output: &str) -> Vec<Value> {
    output
        .lines()
        .skip(1)
        .map(|l| serde_json::from_str(l).expect("output frame parses"))
        .collect()
}

#[test]
fn canonical_map_is_sound() {
    let m = map();
    let ids = m.target_ids();
    assert_eq!(ids.len(), 54, "14 pose + 40 hand targets");
    assert!(ids.contains(&"pose.Spine".to_string()));
    assert!(ids.contains(&"pose.Head".to_string()));
    assert!(ids.contains(&"hand_left.PinkyTip".to_string()));
    assert!(ids.contains(&"hand_right.ThumbCmc".to_string()));
    assert_eq!(m.root_id, "pose.Root");
}

#[test]
fn rest_take_drives_identity() {
    let m = map();
    let frames: Vec<String> = (0..3)
        .map(|i| rest_frame(&m, i, &["pose", "hand_left", "hand_right"]))
        .collect();
    let drive = drive_take(&take(header(false), frames), &m).expect("rest take drives");
    let frames = output_frames(&drive.output);
    assert_eq!(frames.len(), 3);
    for f in &frames {
        // Hip midpoint rest (0.5, 0.52, 0) -> rig (0.5, -0.52, 0).
        let root = f["root"].as_array().unwrap();
        for (got, want) in root.iter().zip([0.5, -0.52, 0.0]) {
            assert!((got.as_f64().unwrap() - want).abs() < 1e-12, "{root:?}");
        }
        let bones = f["bones"].as_object().unwrap();
        assert_eq!(bones.len(), 54);
        for (id, q) in bones {
            let q = q.as_array().unwrap();
            for (k, want) in [1.0, 0.0, 0.0, 0.0].iter().enumerate() {
                assert!(
                    (q[k].as_f64().unwrap() - want).abs() < 1e-12,
                    "bone {id} at rest: {q:?}"
                );
            }
        }
    }
    assert_eq!(drive.report["frames_in"], json!(3));
    assert_eq!(drive.report["frames_driven"], json!(3));
    assert_eq!(
        drive.report["refusals"],
        json!([]),
        "no refusals at rest: {}",
        drive.report
    );
}

#[test]
fn planted_rotation_lands_on_the_hand_computed_quaternion() {
    let m = map();
    // Move LeftElbow from rest (0.78, 0.28, 0) to (0.60, 0.46, 0):
    // the upper-arm direction goes from rig +x to rig -y, a
    // -90-degree rotation about rig z: q = [cos45, 0, 0, -sin45].
    let mut frame: Value =
        serde_json::from_str(&rest_frame(&m, 0, &["pose", "hand_left", "hand_right"])).unwrap();
    frame["g"]["pose"]["LeftElbow_X"] = json!(0.60);
    frame["g"]["pose"]["LeftElbow_Y"] = json!(0.46);
    let drive =
        drive_take(&take(header(false), vec![frame.to_string()]), &m).expect("planted take drives");
    let frames = output_frames(&drive.output);
    let q = frames[0]["bones"]["pose.LeftElbow"].as_array().unwrap();
    let s = std::f64::consts::FRAC_1_SQRT_2;
    assert!((q[0].as_f64().unwrap() - s).abs() < 1e-12, "{q:?}");
    assert_eq!(q[1], json!(0.0));
    assert_eq!(q[2], json!(0.0));
    assert!((q[3].as_f64().unwrap() + s).abs() < 1e-12, "{q:?}");
    // The forearm bone moved too (its `from` is the elbow).
    assert_ne!(
        frames[0]["bones"]["pose.LeftWrist"],
        json!([1.0, 0.0, 0.0, 0.0])
    );
}

#[test]
fn twin_runs_are_byte_identical() {
    let m = map();
    let mut frames = Vec::new();
    for i in 0..4 {
        let mut frame: Value =
            serde_json::from_str(&rest_frame(&m, i, &["pose", "hand_left"])).unwrap();
        frame["g"]["pose"]["Nose_X"] = json!(0.5 + 0.01 * i as f64);
        frame["g"]["pose"]["LeftWrist_Y"] = json!(0.28 + 0.03 * i as f64);
        frames.push(frame.to_string());
    }
    let text = take(header(false), frames);
    let a = drive_take(&text, &m).expect("first run drives");
    let b = drive_take(&text, &m).expect("second run drives");
    assert_eq!(a.output, b.output);
    assert_eq!(a.report.to_string(), b.report.to_string());
}

#[test]
fn refusals_are_named() {
    let m = map();
    // (a) No groups declared: whole-drive refusal.
    let err = drive_take(
        &take(
            json!({"format": "estate-faceparams/1", "params": [], "groups": []}).to_string(),
            vec![json!({"i": 0, "t": 0.0}).to_string()],
        ),
        &m,
    )
    .expect_err("no-groups take must refuse");
    assert_eq!(err.code(), LM_RD_NO_GROUPS, "{err}");
    // (b) A frame with the pose group absent is refused whole,
    // by name; its neighbours still drive.
    let frames = vec![
        rest_frame(&m, 0, &["pose", "hand_left", "hand_right"]),
        rest_frame(&m, 1, &["hand_left", "hand_right"]),
        rest_frame(&m, 2, &["pose"]),
    ];
    let drive = drive_take(&take(header(false), frames), &m).expect("mixed take drives");
    assert_eq!(output_frames(&drive.output).len(), 2);
    let refusals = drive.report["refusals"].as_array().unwrap();
    assert!(
        refusals
            .iter()
            .any(|r| r["code"] == json!("pose_group_absent") && r["frames"] == json!([1])),
        "{refusals:?}"
    );
    // Frame 2 carries no hands: every hand bone refuses by name.
    assert!(
        refusals.iter().any(|r| r["code"] == json!("group_absent")
            && r["subject"] == json!("hand_left.ThumbCmc")
            && r["frames"] == json!([2])),
        "{refusals:?}"
    );
    // (c) A missing endpoint channel refuses the bone for that
    // frame, naming the channel; the frame still drives.
    let mut frame: Value = serde_json::from_str(&rest_frame(&m, 0, &["pose"])).unwrap();
    frame["g"]["pose"]
        .as_object_mut()
        .unwrap()
        .remove("LeftAnkle_X");
    let drive = drive_take(&take(header(false), vec![frame.to_string()]), &m)
        .expect("channel-absent take drives");
    let refusals = drive.report["refusals"].as_array().unwrap();
    assert!(
        refusals.iter().any(|r| r["code"] == json!("channel_absent")
            && r["subject"] == json!("pose.LeftAnkle (LeftAnkle_X)")
            && r["frames"] == json!([0])),
        "{refusals:?}"
    );
    let driven = output_frames(&drive.output);
    let bones = driven[0]["bones"].as_object().unwrap();
    assert!(!bones.contains_key("pose.LeftAnkle"), "{bones:?}");
    assert!(!bones.contains_key("pose.LeftFoot"), "{bones:?}");
    // (d) A degenerate (zero-length) bone direction refuses
    // the bone for that frame, by name.
    let mut frame: Value = serde_json::from_str(&rest_frame(&m, 0, &["pose"])).unwrap();
    for axis in ["X", "Y", "Z"] {
        frame["g"]["pose"][format!("LeftElbow_{axis}")] =
            frame["g"]["pose"][format!("LeftShoulder_{axis}")].clone();
    }
    let drive = drive_take(&take(header(false), vec![frame.to_string()]), &m)
        .expect("degenerate take drives");
    let refusals = drive.report["refusals"].as_array().unwrap();
    assert!(
        refusals
            .iter()
            .any(|r| r["code"] == json!("degenerate_bone_direction")
                && r["subject"] == json!("pose.LeftElbow")
                && r["frames"] == json!([0])),
        "{refusals:?}"
    );
    // (e) A value outside the AMENDED spec range refuses.
    let mut frame: Value = serde_json::from_str(&rest_frame(&m, 0, &["pose"])).unwrap();
    frame["g"]["pose"]["Nose_Y"] = json!(7.5);
    let err = drive_take(&take(header(false), vec![frame.to_string()]), &m)
        .expect_err("out-of-range take must refuse");
    assert_eq!(err.code(), LM_RD_RANGE, "{err}");
    // (f) An unknown channel refuses by name.
    let mut frame: Value = serde_json::from_str(&rest_frame(&m, 0, &["pose"])).unwrap();
    frame["g"]["pose"]["Nose_W"] = json!(0.5);
    let err = drive_take(&take(header(false), vec![frame.to_string()]), &m)
        .expect_err("unknown-channel take must refuse");
    assert_eq!(err.code(), LM_RD_UNKNOWN_CHANNEL, "{err}");
}

#[test]
fn amended_ranges_govern_and_superseded_headers_are_named() {
    let m = map();
    // The real takes' signature excursion: ankle Y at 3.32 —
    // outside the falsified 0..1, inside the amended -1..6.
    let mut frame: Value = serde_json::from_str(&rest_frame(&m, 0, &["pose"])).unwrap();
    frame["g"]["pose"]["LeftAnkle_Y"] = json!(3.32);
    // Under a current-spec header it simply drives.
    let drive = drive_take(&take(header(false), vec![frame.to_string()]), &m)
        .expect("current-header take drives");
    assert!(drive.findings.iter().all(|f| f.code != LM_RD_HEADER));
    // Under a pre-amendment header (the takes of record) it
    // still drives — against the current spec — and the
    // divergence is named in findings and report.
    let drive = drive_take(&take(header(true), vec![frame.to_string()]), &m)
        .expect("superseded-header take drives");
    assert!(
        drive.findings.iter().any(|f| f.code == LM_RD_HEADER),
        "{:?}",
        drive.findings
    );
    let notes = drive.report["header_notes"].as_array().unwrap();
    assert!(
        notes.iter().any(|n| n["group"] == json!("pose")
            && n["code"] == json!("header_declared_ranges_superseded")),
        "{notes:?}"
    );
}

#[test]
fn undriven_census_names_every_unconsumed_channel() {
    let m = map();
    let drive = drive_take(&take(header(false), vec![rest_frame(&m, 0, &["pose"])]), &m)
        .expect("rest take drives");
    let undriven: Vec<String> = drive.report["undriven"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["channel"].as_str().unwrap().to_string())
        .collect();
    // 81 = 48 (XYZ of the 16 unconsumed pose landmarks) + 33
    // (every pose visibility channel); hands are fully consumed.
    assert_eq!(undriven.len(), 81, "{undriven:?}");
    for named in [
        "pose/Nose_V",
        "pose/LeftEye_X",
        "pose/LeftHeel_Z",
        "pose/RightThumb_Y",
        "pose/LeftShoulder_V",
    ] {
        assert!(undriven.contains(&named.to_string()), "missing {named}");
    }
    for consumed in [
        "pose/Nose_X",
        "pose/LeftShoulder_X",
        "pose/LeftFootIndex_Z",
        "hand_left/Wrist_X",
        "hand_right/PinkyTip_Z",
    ] {
        assert!(
            !undriven.contains(&consumed.to_string()),
            "{consumed} is driven"
        );
    }
    assert!(
        drive.report["undriven"]
            .as_array()
            .unwrap()
            .iter()
            .all(|u| u["reason"] == json!("no_rig_target"))
    );
}

#[test]
fn map_refusals_are_named() {
    // A bone endpoint naming a landmark outside its group.
    let bad = json!({
        "format": "estate-rigmap/1",
        "to_rig_matrix": [[1, 0, 0], [0, -1, 0], [0, 0, -1]],
        "root": {"id": "pose.Root", "group": "pose",
                 "point": {"midpoint": ["LeftHip", "RightHip"]}, "scale": 1.0},
        "bones": [{"id": "pose.Elbow", "group": "pose",
                   "from": "LeftShoulder", "to": "Elbow"}],
        "rest_landmarks": {"pose": {}},
    });
    let err = load_rigmap(&bad.to_string()).expect_err("unsound map must refuse");
    assert_eq!(err.code(), LM_RD_MAP, "{err}");
}
