//! Playback proof tests over the U4 fixture project
//! (Séraphine, the design section 7 fixture): pose hashes are
//! pinned to the section 7 proof values of record, and the
//! full 121-frame run is checked against an independently
//! driven reference (seek-driven session + renderer), the
//! in-test mirror of the `lumen-shell-refcheck` binary.

use std::path::PathBuf;

use lumen_engine::eval::EngineSession;
use lumen_engine::rig::Rig;
use lumen_render::{AtlasImage, Scene};
use lumen_shell::{Playback, StageDoc};

/// Pose hashes of record (DESIGN section 7 proof, re-run
/// 28/28 on the reconciled main this branch is built on).
const POSE_CHECKPOINTS: [(i64, &str); 5] = [
    (
        0,
        "53a2ff81575b4f79cdf245d66db51af7ff7baffc53b0d52d64416aab5ee45421",
    ),
    (
        30,
        "545457d32119ba558f63c2d9c26d267866f44b41f27224aab12e0436820afbf3",
    ),
    (
        60,
        "4350a96492ad64457c7b2f2adad625d31f7bb29f84a5b9f86e1d3787c544b4be",
    ),
    (
        90,
        "fecaefb6fdb5fd902b2c59f29538424db18958045025080db87787c5aa32208f",
    ),
    (
        120,
        "46b2aa5119194ebf9e8ae8cdf915c639f66caac8cef28d78ee89f7c9abb479aa",
    ),
];

/// SHA-256 over the 121 digest lines of the fixture run,
/// pinned at the U4 build (see U4-RECORD.md).
const SEQUENCE_DIGEST: &str = "486ea0a47431a471c160bc8c691e7a18257ac0ed1e5c3358cc19c32c7e3d8df0";

fn project_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/project")
}

fn run_all(playback: &mut Playback) -> Vec<String> {
    let (start, end) = playback.range();
    playback.seek(start).unwrap();
    let mut lines = Vec::new();
    loop {
        lines.push(playback.digest_line().unwrap());
        if playback.frame() == end {
            break;
        }
        playback.advance().unwrap();
    }
    lines
}

#[test]
fn pose_checkpoints_match_section7_of_record() {
    let mut playback = Playback::load(&project_dir()).unwrap();
    for (frame, expected) in POSE_CHECKPOINTS {
        playback.seek(frame).unwrap();
        assert_eq!(playback.pose_hash(), expected, "frame {frame}");
    }
}

#[test]
fn face_state_at_key_frames() {
    let mut playback = Playback::load(&project_dir()).unwrap();
    let face_at = |playback: &mut Playback, frame: i64, id: &str| {
        playback.seek(frame).unwrap();
        playback
            .pose()
            .face
            .iter()
            .find(|(name, _)| name == id)
            .map(|(_, value)| *value)
            .unwrap_or_else(|| panic!("no face channel {id}"))
    };
    assert_eq!(face_at(&mut playback, 90, "Fac_EyeBlink_L"), 1.0);
    assert_eq!(face_at(&mut playback, 90, "Fac_EyeBlink_R"), 1.0);
    assert_eq!(face_at(&mut playback, 59, "Fac_MouthSmile"), 0.15);
    assert_eq!(face_at(&mut playback, 60, "Fac_MouthSmile"), 0.7);
    assert_eq!(face_at(&mut playback, 120, "mat.flush"), 0.35);
}

#[test]
fn full_run_matches_independent_reference() {
    let dir = project_dir();
    let mut playback = Playback::load(&dir).unwrap();
    let lines = run_all(&mut playback);
    assert_eq!(lines.len(), 121);
    assert_eq!(Playback::sequence_digest(&lines), SEQUENCE_DIGEST);

    // Independent reference: parse the fixture files directly,
    // drive the session by seek, render through lumen-render.
    let stage_doc = StageDoc::parse(&std::fs::read(dir.join("stage.json")).unwrap()).unwrap();
    let rig = Rig::parse(&std::fs::read(dir.join(&stage_doc.rig)).unwrap()).unwrap();
    let mut session = EngineSession::new(rig.clone());
    let clip = session
        .load_clip(&std::fs::read(dir.join(&stage_doc.clip)).unwrap())
        .unwrap();
    let mut scene = Scene::new(stage_doc.stage.clone());
    for binding in &rig.sprites {
        let columns = stage_doc
            .atlas_columns
            .iter()
            .find(|(path, _)| path == &binding.atlas)
            .unwrap()
            .1;
        let image =
            AtlasImage::decode_png(&std::fs::read(dir.join(&binding.atlas)).unwrap()).unwrap();
        scene.add_atlas(&binding.atlas, image, columns).unwrap();
    }
    for (index, frame) in (clip.range_start..=clip.range_end).enumerate() {
        session.seek(frame).unwrap();
        let pose = session.pose();
        let rendered = scene.render(&rig, pose).unwrap();
        let expected = format!("{} {} {}", frame, pose.hash(), rendered.hash());
        assert_eq!(lines[index], expected, "frame {frame}");
    }
}

#[test]
fn twin_playbacks_are_byte_identical() {
    let mut first = Playback::load(&project_dir()).unwrap();
    let mut second = Playback::load(&project_dir()).unwrap();
    assert_eq!(run_all(&mut first), run_all(&mut second));
}

#[test]
fn holds_at_clip_end() {
    let mut playback = Playback::load(&project_dir()).unwrap();
    playback.seek(120).unwrap();
    let held = playback.pose_hash();
    for _ in 0..5 {
        playback.advance().unwrap();
    }
    assert_eq!(playback.frame(), 120);
    assert_eq!(playback.pose_hash(), held);
}

#[test]
fn seek_equals_step() {
    let mut stepped = Playback::load(&project_dir()).unwrap();
    stepped.seek(0).unwrap();
    for _ in 0..60 {
        stepped.advance().unwrap();
    }
    let mut sought = Playback::load(&project_dir()).unwrap();
    sought.seek(60).unwrap();
    assert_eq!(stepped.pose_hash(), sought.pose_hash());
    assert_eq!(
        stepped.render().unwrap().hash(),
        sought.render().unwrap().hash()
    );
}

/// Copies the fixture project to a temp dir with one stage
/// field rewritten, for pin-refusal controls.
fn mutated_project(mutate: impl Fn(&mut serde_json::Value)) -> PathBuf {
    let src = project_dir();
    let dst = std::env::temp_dir().join(format!(
        "lumen-shell-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let copy = |from: &PathBuf, to: &PathBuf| {
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(from, to).unwrap();
    };
    copy(&src.join("rig.json"), &dst.join("rig.json"));
    copy(
        &src.join("clips/seraphine-idle.clip.json"),
        &dst.join("clips/seraphine-idle.clip.json"),
    );
    copy(
        &src.join("assets/seraphine_sheet_fullbody.png"),
        &dst.join("assets/seraphine_sheet_fullbody.png"),
    );
    let mut stage: serde_json::Value =
        serde_json::from_slice(&std::fs::read(src.join("stage.json")).unwrap()).unwrap();
    mutate(&mut stage);
    std::fs::write(
        dst.join("stage.json"),
        serde_json::to_string_pretty(&stage).unwrap(),
    )
    .unwrap();
    dst
}

#[test]
fn pin_mismatches_refuse() {
    let wrong_rig = mutated_project(|stage| {
        stage["pins"]["rig_sha256"] = serde_json::Value::String("0".repeat(64));
    });
    let error = Playback::load(&wrong_rig).err().expect("load must refuse");
    assert_eq!(error.code(), "LMN-SHL-003");

    let wrong_hierarchy = mutated_project(|stage| {
        stage["pins"]["clip_rig"] = serde_json::Value::String("f".repeat(64));
    });
    let error = Playback::load(&wrong_hierarchy)
        .err()
        .expect("load must refuse");
    assert_eq!(error.code(), "LMN-SHL-003");

    let wrong_freeze = mutated_project(|stage| {
        stage["pins"]["clip_freeze"] = serde_json::Value::String("a".repeat(64));
    });
    let error = Playback::load(&wrong_freeze)
        .err()
        .expect("load must refuse");
    assert_eq!(error.code(), "LMN-SHL-003");
}
