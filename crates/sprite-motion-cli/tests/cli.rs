//! In-process CLI surface tests: the same `run` the binary wires to
//! stdio, exercised headlessly.

use std::path::{Path, PathBuf};

use sprite_motion_cli::run;
use sprite_motion_core::image::{Image, encode_png};
use sprite_motion_core::json;

fn invoke(args: &[&str]) -> (i32, String, String) {
    let argv: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    let mut out: Vec<u8> = Vec::new();
    let mut err: Vec<u8> = Vec::new();
    let code = run(&argv, &mut out, &mut err);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sprite-motion-cli-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The same blocky synthetic character the core battery uses.
fn write_character(dir: &Path) -> PathBuf {
    let mut image = Image::new(80, 160);
    let mut fill = |x0: usize, x1: usize, y0: usize, y1: usize, rgba: [u8; 4]| {
        for y in y0..y1 {
            for x in x0..x1 {
                let o = (y * 80 + x) * 4;
                image.data[o..o + 4].copy_from_slice(&rgba);
            }
        }
    };
    fill(30, 50, 10, 35, [220, 180, 150, 255]);
    fill(25, 55, 35, 85, [60, 90, 200, 255]);
    fill(5, 25, 40, 90, [200, 80, 60, 255]);
    fill(55, 75, 40, 90, [200, 80, 60, 255]);
    fill(28, 40, 85, 150, [40, 40, 90, 255]);
    fill(42, 54, 85, 150, [40, 40, 90, 255]);
    let path = dir.join("hero.png");
    std::fs::write(&path, encode_png(&image)).unwrap();
    path
}

fn write_clips(dir: &Path) -> PathBuf {
    // Two 21-channel frames, hand-authored (loose form: no trim keys).
    let frame_a = [0.0_f64; 21].to_vec();
    let mut frame_b = [0.0_f64; 21].to_vec();
    frame_b[4] = 0.5;
    let doc = json::Value::Arr(vec![json::Value::Obj(vec![
        ("name".to_string(), json::Value::Str("Wave".to_string())),
        ("fps".to_string(), json::Value::Num(12.0)),
        (
            "frames".to_string(),
            json::Value::Arr(vec![
                json::Value::Arr(frame_a.iter().map(|&v| json::Value::Num(v)).collect()),
                json::Value::Arr(frame_b.iter().map(|&v| json::Value::Num(v)).collect()),
            ]),
        ),
    ])]);
    let path = dir.join("clips.json");
    std::fs::write(&path, json::write_compact(&doc)).unwrap();
    path
}

#[test]
fn version_and_usage() {
    let (code, out, _) = invoke(&["version"]);
    assert_eq!(code, 0);
    assert!(out.contains("sprite-motion 0.1.0"), "{out}");
    let (code, _, err) = invoke(&[]);
    assert_eq!(code, 2);
    assert!(err.contains("USAGE"), "{err}");
    let (code, _, _) = invoke(&["frobnicate"]);
    assert_eq!(code, 1);
}

#[test]
fn presets_list_builtins() {
    let (code, out, _) = invoke(&["presets"]);
    assert_eq!(code, 0);
    let value = json::parse(&out).unwrap();
    let names: Vec<&str> = value
        .as_arr()
        .unwrap()
        .iter()
        .filter_map(|c| c.get("name").and_then(json::Value::as_str))
        .collect();
    assert_eq!(names, ["Idle", "Walk", "Run", "Jump", "Attack"]);
    let (code, out, _) = invoke(&["presets", "--animals"]);
    assert_eq!(code, 0);
    assert!(out.contains("Pounce"), "{out}");
}

#[test]
fn freeze_thaw_roundtrip_and_hash_stability() {
    let dir = temp_dir("freeze");
    let clips = write_clips(&dir);
    let frozen_path = dir.join("frozen.json");
    let (code, out, err) = invoke(&[
        "freeze",
        clips.to_str().unwrap(),
        "-o",
        frozen_path.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "{err}");
    let hash1 = json::parse(&out)
        .unwrap()
        .get("sha256")
        .unwrap()
        .as_str()
        .unwrap()
        .to_string();
    let (code, out, _) = invoke(&["thaw", frozen_path.to_str().unwrap()]);
    assert_eq!(code, 0);
    let thawed = json::parse(&out).unwrap();
    assert_eq!(
        thawed.get("sha256").unwrap().as_str().unwrap(),
        hash1,
        "freeze -> thaw keeps the set hash"
    );
    assert_eq!(
        thawed
            .get("clips")
            .unwrap()
            .as_arr()
            .unwrap()
            .first()
            .unwrap()
            .get("name")
            .unwrap()
            .as_str()
            .unwrap(),
        "Wave"
    );
}

#[test]
fn freeze_spec_thaw_spec_roundtrip() {
    let dir = temp_dir("freeze-spec");
    let clips = write_clips(&dir);
    let spec_path = dir.join("spec.json");
    let (code, out, err) = invoke(&[
        "freeze-spec",
        clips.to_str().unwrap(),
        "-o",
        spec_path.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "{err}");
    let summary = json::parse(&out).unwrap();
    let frozen_list = summary.get("frozen").unwrap().as_arr().unwrap();
    assert_eq!(frozen_list.len(), 1);
    let spec_hash = frozen_list
        .first()
        .unwrap()
        .get("sha256")
        .unwrap()
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(spec_hash.len(), 64);
    // The written documents are sprite-motion/1, integers only.
    let text = std::fs::read_to_string(&spec_path).unwrap();
    assert!(text.contains("\"format\":\"sprite-motion/1\""), "{text}");
    assert!(text.contains("\"fps_milli\":12000"), "{text}");
    let (code, out, err) = invoke(&["thaw-spec", spec_path.to_str().unwrap()]);
    assert_eq!(code, 0, "{err}");
    let thawed = json::parse(&out).unwrap();
    assert_eq!(
        thawed
            .get("clips")
            .unwrap()
            .as_arr()
            .unwrap()
            .first()
            .unwrap()
            .get("name")
            .unwrap()
            .as_str()
            .unwrap(),
        "Wave"
    );
    // A tampered spec refuses on read, by name, non-zero exit.
    let forged = text.replacen(&spec_hash, &format!("0{}", &spec_hash[1..]), 1);
    std::fs::write(&spec_path, forged).unwrap();
    let (code, _, err) = invoke(&["thaw-spec", spec_path.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert!(err.contains("freeze hash mismatch"), "{err}");
}

#[test]
fn rig_animal_verb() {
    // Default: rest-stance quadruped with the full 23-joint topology.
    let (code, out, err) = invoke(&["rig-animal"]);
    assert_eq!(code, 0, "{err}");
    let summary = json::parse(&out).unwrap();
    assert_eq!(summary.get("kind").unwrap().as_str().unwrap(), "animal23");
    assert_eq!(
        summary.get("solved_rest").unwrap().as_arr().unwrap().len(),
        23
    );
    assert_eq!(summary.get("foot_line").unwrap().as_f64().unwrap(), 27.0);
    // A joints file with the wrong count refuses by name, exit 1.
    let dir = temp_dir("rig-animal");
    let bad = dir.join("bad.json");
    std::fs::write(&bad, "[[1, 2], [3, 4]]").unwrap();
    let (code, _, err) = invoke(&["rig-animal", "--joints", bad.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert!(err.contains("19 body joints"), "{err}");
}

#[test]
fn guide_check_reports_channels() {
    let dir = temp_dir("guide");
    let path = dir.join("g.json");
    std::fs::write(
        &path,
        "{\"format\":\"OpenSprite/curves-1\",\"ground\":true,\"channels\":{\"4\":{\"keys\":[[0,0],[1,45]],\"allowance\":10}}}",
    )
    .unwrap();
    let (code, out, err) = invoke(&["guide-check", path.to_str().unwrap()]);
    assert_eq!(code, 0, "{err}");
    let value = json::parse(&out).unwrap();
    assert_eq!(
        value.get("format").unwrap().as_str().unwrap(),
        "OpenSprite/curves-1"
    );
    assert!(value.get("ground").unwrap().as_bool().unwrap());
    // A bad guide is a clean error, not a panic.
    std::fs::write(&path, "{}").unwrap();
    let (code, _, err) = invoke(&["guide-check", path.to_str().unwrap()]);
    assert_eq!(code, 1);
    assert!(err.contains("OpenSprite"), "{err}");
}

#[test]
fn export_end_to_end_and_digest_refusal() {
    let dir = temp_dir("export");
    let art = write_character(&dir);
    let clips = write_clips(&dir);
    let out1 = dir.join("out1");
    let (code, receipt, err) = invoke(&[
        "export",
        art.to_str().unwrap(),
        clips.to_str().unwrap(),
        out1.to_str().unwrap(),
        "--size",
        "48x48",
        "--padding",
        "2",
        "--project",
        "Demo",
    ]);
    assert_eq!(code, 0, "{err}");
    let receipt = json::parse(&receipt).unwrap();
    assert_eq!(receipt.get("zip").unwrap().as_str().unwrap(), "Demo.zip");
    assert_eq!(receipt.get("frames").unwrap().as_f64().unwrap(), 2.0);
    let hash = receipt
        .get("clips_sha256")
        .unwrap()
        .as_str()
        .unwrap()
        .to_string();
    let zip1 = std::fs::read(out1.join("Demo.zip")).unwrap();
    let atlas = std::fs::read_to_string(out1.join("atlas.json")).unwrap();
    assert!(
        atlas.contains("\"app\": \"OpenSprite\"")
            || atlas.contains("\"app\":\"OpenSprite\"")
            || atlas.contains("OpenSprite")
    );

    // Determinism through the surface: same inputs, same ZIP bytes.
    let out2 = dir.join("out2");
    let (code, _, err) = invoke(&[
        "export",
        art.to_str().unwrap(),
        clips.to_str().unwrap(),
        out2.to_str().unwrap(),
        "--size",
        "48x48",
        "--padding",
        "2",
        "--project",
        "Demo",
        "--expect-hash",
        &hash,
    ]);
    assert_eq!(code, 0, "{err}");
    let zip2 = std::fs::read(out2.join("Demo.zip")).unwrap();
    assert_eq!(zip1, zip2, "surface export is byte-identical across runs");

    // Edited-after-freeze refusal: a wrong digest refuses the export.
    let out3 = dir.join("out3");
    let (code, _, err) = invoke(&[
        "export",
        art.to_str().unwrap(),
        clips.to_str().unwrap(),
        out3.to_str().unwrap(),
        "--expect-hash",
        "0000000000000000000000000000000000000000000000000000000000000000",
    ]);
    assert_eq!(code, 1);
    assert!(err.contains("refusing to export"), "{err}");
    assert!(!out3.exists(), "nothing written on refusal");
}

// ---------------------------------------------------------------------------
// Lane L3 verbs: reanchor, guide-apply, track.
// ---------------------------------------------------------------------------

fn write_root_clip(dir: &Path, root_y: f64) -> PathBuf {
    let frame: Vec<f64> = (0..21)
        .map(|channel| if channel == 1 { root_y } else { 0.0 })
        .collect();
    let doc = json::Value::Arr(vec![json::Value::Obj(vec![
        ("name".to_string(), json::Value::Str("Glide".to_string())),
        ("fps".to_string(), json::Value::Num(30.0)),
        (
            "frames".to_string(),
            json::Value::Arr(vec![
                json::Value::Arr(frame.iter().map(|&v| json::Value::Num(v)).collect()),
                json::Value::Arr(frame.iter().map(|&v| json::Value::Num(v)).collect()),
            ]),
        ),
    ])]);
    let path = dir.join("glide.json");
    std::fs::write(&path, json::write_compact(&doc)).unwrap();
    path
}

#[test]
fn reanchor_verb_airborne_noop_keeps_the_hash() {
    let dir = temp_dir("reanchor");
    let art = write_character(&dir);
    let clips = write_root_clip(&dir, -0.05);
    let spec = dir.join("spec.json");
    let (code, out, err) = invoke(&[
        "freeze-spec",
        clips.to_str().unwrap(),
        "-o",
        spec.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "{err}");
    let summary = json::parse(&out).unwrap();
    let frozen_sha = summary.get("frozen").unwrap().as_arr().unwrap()[0]
        .get("sha256")
        .unwrap()
        .as_str()
        .unwrap()
        .to_string();

    let out_spec = dir.join("spec-out.json");
    let (code, out, err) = invoke(&[
        "reanchor",
        spec.to_str().unwrap(),
        art.to_str().unwrap(),
        "-o",
        out_spec.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "{err}");
    let report = json::parse(&out).unwrap();
    let entry = &report.get("reanchored").unwrap().as_arr().unwrap()[0];
    assert_eq!(entry.get("frames_planted").unwrap().as_f64().unwrap(), 0.0);
    assert_eq!(entry.get("frames_adjusted").unwrap().as_f64().unwrap(), 0.0);
    assert_eq!(
        entry.get("sha256").unwrap().as_str().unwrap(),
        frozen_sha,
        "an airborne clip re-anchors to itself, hash unchanged"
    );
}

#[test]
fn guide_apply_verb_hard_locks_the_channel() {
    let dir = temp_dir("guide-apply");
    let art = write_character(&dir);
    let clips = write_clips(&dir);
    let guide = dir.join("guide.json");
    std::fs::write(
        &guide,
        r#"{"format":"OpenSprite/curves-1","channels":{"19":{"keys":[[0,45]],"allowance":0}}}"#,
    )
    .unwrap();
    let out_path = dir.join("guided.json");
    let (code, _, err) = invoke(&[
        "guide-apply",
        art.to_str().unwrap(),
        clips.to_str().unwrap(),
        guide.to_str().unwrap(),
        "-o",
        out_path.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "{err}");
    let guided = json::parse(&std::fs::read_to_string(&out_path).unwrap()).unwrap();
    let frames = guided.as_arr().unwrap()[0]
        .get("frames")
        .unwrap()
        .as_arr()
        .unwrap();
    assert_eq!(frames.len(), 2);
    for frame in frames {
        let torso = frame.as_arr().unwrap()[19].as_f64().unwrap();
        assert!(
            (torso - 45.0_f64.to_radians()).abs() < 1e-6,
            "channel 19 hard-locked to the curve: {torso}"
        );
    }
}

/// Landmarks for a rig, built by inverting the reader's index map
/// (the same inversion the core tracking gate uses).
fn landmarks_for(joints: &[(f64, f64)], width: f64, height: f64) -> Vec<(f64, f64)> {
    let at = |joint: usize| (joints[joint].0 / width, joints[joint].1 / height);
    let mut marks = vec![at(2); 33];
    marks[11] = at(7);
    marks[12] = at(3);
    marks[13] = at(8);
    marks[14] = at(4);
    marks[15] = at(9);
    marks[16] = at(5);
    marks[17] = at(10);
    marks[18] = at(6);
    marks[19] = at(10);
    marks[20] = at(6);
    marks[21] = at(10);
    marks[22] = at(6);
    marks[23] = at(15);
    marks[24] = at(11);
    marks[25] = at(16);
    marks[26] = at(12);
    marks[27] = at(17);
    marks[28] = at(13);
    marks[29] = at(17);
    marks[30] = at(13);
    marks[31] = at(18);
    marks[32] = at(14);
    marks
}

#[test]
fn track_verb_end_to_end() {
    let dir = temp_dir("track");
    let art = write_character(&dir);
    let (code, out, err) = invoke(&["rig", art.to_str().unwrap()]);
    assert_eq!(code, 0, "{err}");
    let rig = json::parse(&out).unwrap();
    let width = rig.get("width").unwrap().as_f64().unwrap();
    let height = rig.get("height_px").unwrap().as_f64().unwrap();
    let joints: Vec<(f64, f64)> = rig
        .get("joints")
        .unwrap()
        .as_arr()
        .unwrap()
        .iter()
        .map(|pair| {
            let pair = pair.as_arr().unwrap();
            (pair[0].as_f64().unwrap(), pair[1].as_f64().unwrap())
        })
        .collect();
    let frame: Vec<json::Value> = landmarks_for(&joints, width, height)
        .iter()
        .map(|&(x, y)| json::Value::Arr(vec![json::Value::Num(x), json::Value::Num(y)]))
        .collect();
    let doc = json::Value::Arr(vec![
        json::Value::Arr(frame.clone()),
        json::Value::Arr(frame.clone()),
        json::Value::Arr(frame.clone()),
        json::Value::Arr(frame),
    ]);
    let landmarks = dir.join("landmarks.json");
    std::fs::write(&landmarks, json::write_compact(&doc)).unwrap();
    let out_path = dir.join("tracked.json");
    let (code, out, err) = invoke(&[
        "track",
        art.to_str().unwrap(),
        landmarks.to_str().unwrap(),
        "--fps",
        "30",
        "-o",
        out_path.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "{err}");
    let summary = json::parse(&out).unwrap();
    assert_eq!(summary.get("frames").unwrap().as_f64().unwrap(), 4.0);
    assert_eq!(summary.get("channels").unwrap().as_f64().unwrap(), 21.0);
    let tracked = json::parse(&std::fs::read_to_string(&out_path).unwrap()).unwrap();
    let frames = tracked.as_arr().unwrap()[0]
        .get("frames")
        .unwrap()
        .as_arr()
        .unwrap();
    assert_eq!(frames.len(), 4);
}

// ---------- leg-4 verbs: sample / guide-eval / register ----------

#[test]
fn sample_preset_at_zero_progress_is_the_key_frame() {
    let (code, out, _) = invoke(&[
        "sample",
        "--preset",
        "Run",
        "--frame",
        "3",
        "--progress",
        "0",
    ]);
    assert_eq!(code, 0, "{out}");
    let value = json::parse(&out).unwrap();
    let pose = value.get("pose").and_then(json::Value::as_arr).unwrap();
    assert_eq!(pose.len(), 23);
    // Key exactness: progress 0 returns frame 3's channels verbatim.
    let (code2, dump, _) = invoke(&["dump-preset", "Run"]);
    assert_eq!(code2, 0);
    let clips = json::parse(&dump).unwrap();
    let frames = clips.as_arr().unwrap()[0]
        .get("frames")
        .and_then(json::Value::as_arr)
        .unwrap();
    let key = frames[3].as_arr().unwrap();
    for (got, want) in pose.iter().zip(key) {
        assert_eq!(got.as_f64().unwrap(), want.as_f64().unwrap());
    }
}

#[test]
fn sample_rejects_progress_outside_the_unit_interval() {
    let (code, _, err) = invoke(&[
        "sample",
        "--preset",
        "Run",
        "--frame",
        "0",
        "--progress",
        "1.5",
    ]);
    assert_eq!(code, 1);
    assert!(err.contains("[0, 1]"), "{err}");
}

#[test]
fn guide_eval_matches_a_key_exactly() {
    let dir = temp_dir("guide-eval");
    let guide = dir.join("g.json");
    std::fs::write(
        &guide,
        "{\"format\":\"OpenSprite/curves-1\",\"ground\":false,\"channels\":{\"2\":{\"keys\":[[0,1.5],[0.5,-2.0],[1.0,1.5]],\"allowance\":4}}}",
    )
    .unwrap();
    let (code, out, _) = invoke(&[
        "guide-eval",
        guide.to_str().unwrap(),
        "--channel",
        "2",
        "--t",
        "0.5",
    ]);
    assert_eq!(code, 0, "{out}");
    let value = json::parse(&out).unwrap();
    assert_eq!(
        value.get("value").and_then(json::Value::as_f64).unwrap(),
        -2.0
    );
}

#[test]
fn register_emits_a_sprite_motion_manifest() {
    let dir = temp_dir("register");
    let clips = dir.join("clips.json");
    let (code, _, _) = invoke(&["dump-preset", "Run", "-o", clips.to_str().unwrap()]);
    assert_eq!(code, 0);
    let frozen = dir.join("frozen.json");
    let (code, _, _) = invoke(&[
        "freeze-spec",
        clips.to_str().unwrap(),
        "-o",
        frozen.to_str().unwrap(),
    ]);
    assert_eq!(code, 0);
    let rig_hash = "a".repeat(64);
    let (code, out, err) = invoke(&[
        "register",
        frozen.to_str().unwrap(),
        "--character",
        "keeper",
        "--rig-hash",
        &rig_hash,
        "--label",
        "sfw",
    ]);
    assert_eq!(code, 0, "{err}");
    let value = json::parse(&out).unwrap();
    assert_eq!(
        value.get("kind").and_then(json::Value::as_str).unwrap(),
        "sprite-motion"
    );
    assert_eq!(
        value
            .get("content_label")
            .and_then(json::Value::as_str)
            .unwrap(),
        "sfw"
    );
}
