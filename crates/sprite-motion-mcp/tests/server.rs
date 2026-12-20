//! In-process MCP surface tests: `Server::handle` exercised
//! headlessly, the same dispatch the stdio loop wires to lines.

use std::path::{Path, PathBuf};

use sprite_motion_core::image::{Image, encode_png};
use sprite_motion_core::json::{self, Value};
use sprite_motion_mcp::{ERR_EDITED_AFTER_FREEZE, Server};

fn request(id: i64, method: &str, params: Value) -> Value {
    Value::Obj(vec![
        ("jsonrpc".to_string(), Value::Str("2.0".to_string())),
        ("id".to_string(), Value::Num(id as f64)),
        ("method".to_string(), Value::Str(method.to_string())),
        ("params".to_string(), params),
    ])
}

fn call(id: i64, tool: &str, arguments: Value) -> Value {
    request(
        id,
        "tools/call",
        Value::Obj(vec![
            ("name".to_string(), Value::Str(tool.to_string())),
            ("arguments".to_string(), arguments),
        ]),
    )
}

fn result(response: &Value) -> &Value {
    response.get("result").expect("result present")
}

/// Extract and parse the JSON text payload of a tools/call result.
fn tool_json(response: &Value) -> Value {
    let text = result(response)
        .get("content")
        .and_then(Value::as_arr)
        .and_then(|c| c.first())
        .and_then(|c| c.get("text"))
        .and_then(Value::as_str)
        .expect("text content present");
    json::parse(text).expect("tool payload is JSON")
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sprite-motion-mcp-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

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

fn clip_doc() -> Value {
    let frame_a = Value::Arr(vec![Value::Num(0.0); 21]);
    let mut b = vec![Value::Num(0.0); 21];
    b[4] = Value::Num(0.5);
    Value::Arr(vec![Value::Obj(vec![
        ("name".to_string(), Value::Str("Wave".to_string())),
        ("fps".to_string(), Value::Num(12.0)),
        (
            "frames".to_string(),
            Value::Arr(vec![frame_a, Value::Arr(b)]),
        ),
    ])])
}

#[test]
fn handshake_list_and_notifications() {
    let mut server = Server::default();
    // Notifications get no response.
    let notification = Value::Obj(vec![
        ("jsonrpc".to_string(), Value::Str("2.0".to_string())),
        (
            "method".to_string(),
            Value::Str("notifications/initialized".to_string()),
        ),
    ]);
    assert!(server.handle(&notification).is_none());

    let response = server
        .handle(&request(
            1,
            "initialize",
            Value::Obj(vec![(
                "protocolVersion".to_string(),
                Value::Str("2025-06-18".to_string()),
            )]),
        ))
        .unwrap();
    assert!(server.is_initialized());
    let info = result(&response);
    assert_eq!(
        info.get("protocolVersion").unwrap().as_str().unwrap(),
        "2025-06-18"
    );
    assert_eq!(
        info.get("serverInfo")
            .unwrap()
            .get("name")
            .unwrap()
            .as_str()
            .unwrap(),
        "sprite-motion"
    );

    let response = server
        .handle(&request(2, "tools/list", Value::Null))
        .unwrap();
    let tools = result(&response).get("tools").unwrap().as_arr().unwrap();
    let names: Vec<&str> = tools
        .iter()
        .filter_map(|t| t.get("name").and_then(Value::as_str))
        .collect();
    assert_eq!(
        names,
        [
            "sprite_motion_presets",
            "sprite_motion_rig_inspect",
            "sprite_motion_rig_animal",
            "sprite_motion_clip_freeze",
            "sprite_motion_clip_thaw",
            "sprite_motion_guide_check",
            "sprite_motion_clip_reanchor",
            "sprite_motion_guide_apply",
            "sprite_motion_track",
            "sprite_motion_export_pack",
        ]
    );

    // Unknown method / tool are protocol errors, not panics.
    let response = server
        .handle(&request(3, "bogus/method", Value::Null))
        .unwrap();
    assert_eq!(
        response
            .get("error")
            .unwrap()
            .get("code")
            .unwrap()
            .as_f64()
            .unwrap(),
        -32601.0
    );
    let response = server
        .handle(&call(4, "bogus_tool", Value::Obj(vec![])))
        .unwrap();
    assert_eq!(
        response
            .get("error")
            .unwrap()
            .get("code")
            .unwrap()
            .as_f64()
            .unwrap(),
        -32602.0
    );
}

#[test]
fn presets_freeze_thaw() {
    let mut server = Server::default();
    let response = server
        .handle(&call(1, "sprite_motion_presets", Value::Obj(vec![])))
        .unwrap();
    let presets = tool_json(&response);
    let names: Vec<&str> = presets
        .as_arr()
        .unwrap()
        .iter()
        .filter_map(|c| c.get("name").and_then(Value::as_str))
        .collect();
    assert_eq!(names, ["Idle", "Walk", "Run", "Jump", "Attack"]);

    let response = server
        .handle(&call(
            2,
            "sprite_motion_clip_freeze",
            Value::Obj(vec![("clips".to_string(), clip_doc())]),
        ))
        .unwrap();
    let frozen = tool_json(&response);
    let frozen_text = frozen.get("frozen").unwrap().as_str().unwrap().to_string();
    let hash = frozen.get("sha256").unwrap().as_str().unwrap().to_string();

    let response = server
        .handle(&call(
            3,
            "sprite_motion_clip_thaw",
            Value::Obj(vec![("frozen".to_string(), Value::Str(frozen_text))]),
        ))
        .unwrap();
    let thawed = tool_json(&response);
    assert_eq!(thawed.get("sha256").unwrap().as_str().unwrap(), hash);

    // A malformed clip document is a tool error (isError), not a crash.
    let response = server
        .handle(&call(
            4,
            "sprite_motion_clip_freeze",
            Value::Obj(vec![("clips".to_string(), Value::Num(3.0))]),
        ))
        .unwrap();
    assert_eq!(
        result(&response).get("isError").and_then(Value::as_bool),
        Some(true)
    );
}

#[test]
fn export_pack_and_digest_refusal() {
    let dir = temp_dir("pack");
    let art = write_character(&dir);
    let mut server = Server::default();

    // Freeze first to learn the digest.
    let response = server
        .handle(&call(
            1,
            "sprite_motion_clip_freeze",
            Value::Obj(vec![("clips".to_string(), clip_doc())]),
        ))
        .unwrap();
    let hash = tool_json(&response)
        .get("sha256")
        .unwrap()
        .as_str()
        .unwrap()
        .to_string();

    let out_dir = dir.join("out");
    let args = Value::Obj(vec![
        (
            "art_path".to_string(),
            Value::Str(art.to_str().unwrap().to_string()),
        ),
        ("clips".to_string(), clip_doc()),
        (
            "out_dir".to_string(),
            Value::Str(out_dir.to_str().unwrap().to_string()),
        ),
        ("project".to_string(), Value::Str("Demo".to_string())),
        ("expect_hash".to_string(), Value::Str(hash.clone())),
    ]);
    let response = server
        .handle(&call(2, "sprite_motion_export_pack", args))
        .unwrap();
    let receipt = tool_json(&response);
    assert_eq!(receipt.get("zip").unwrap().as_str().unwrap(), "Demo.zip");
    assert_eq!(receipt.get("clips_sha256").unwrap().as_str().unwrap(), hash);
    assert!(out_dir.join("Demo.zip").exists());
    assert!(out_dir.join("atlas.json").exists());

    // Edited-after-freeze: same request with a stale digest is a
    // protocol refusal with the Gantry-lineage code, and writes nothing.
    let out_dir2 = dir.join("out2");
    let args = Value::Obj(vec![
        (
            "art_path".to_string(),
            Value::Str(art.to_str().unwrap().to_string()),
        ),
        ("clips".to_string(), clip_doc()),
        (
            "out_dir".to_string(),
            Value::Str(out_dir2.to_str().unwrap().to_string()),
        ),
        (
            "expect_hash".to_string(),
            Value::Str(
                "0000000000000000000000000000000000000000000000000000000000000000".to_string(),
            ),
        ),
    ]);
    let response = server
        .handle(&call(3, "sprite_motion_export_pack", args))
        .unwrap();
    let error = response.get("error").expect("refusal is an error");
    assert_eq!(
        error.get("code").unwrap().as_f64().unwrap(),
        ERR_EDITED_AFTER_FREEZE as f64
    );
    assert!(!out_dir2.exists());
}

#[test]
fn rig_animal_tool() {
    let mut server = Server::default();
    // Default: the rest-stance quadruped, 23 solved points.
    let response = server
        .handle(&call(1, "sprite_motion_rig_animal", Value::Obj(vec![])))
        .unwrap();
    let payload = tool_json(&response);
    assert_eq!(payload.get("kind").unwrap().as_str().unwrap(), "animal23");
    assert_eq!(
        payload.get("solved_rest").unwrap().as_arr().unwrap().len(),
        23
    );
    assert_eq!(
        payload.get("joint_names").unwrap().as_arr().unwrap().len(),
        23
    );
    assert_eq!(payload.get("foot_line").unwrap().as_f64().unwrap(), 27.0);
    // A wrong body-joint count is a named tool error, not a panic.
    let bad = Value::Obj(vec![(
        "joints".to_string(),
        Value::Arr(vec![Value::Arr(vec![Value::Num(1.0), Value::Num(2.0)])]),
    )]);
    let response = server
        .handle(&call(2, "sprite_motion_rig_animal", bad))
        .unwrap();
    let content = result(&response)
        .get("content")
        .and_then(Value::as_arr)
        .and_then(|c| c.first())
        .and_then(|c| c.get("text"))
        .and_then(Value::as_str)
        .unwrap()
        .to_string();
    assert!(content.contains("19 body joints"), "{content}");
}

// ---------------------------------------------------------------------------
// Lane L3 tools: reanchor, guide-apply, track.
// ---------------------------------------------------------------------------

#[test]
fn l3_clip_reanchor() {
    use sprite_motion_core::frozen::{FrozenClip, freeze_clip, frozen_document_value};
    use sprite_motion_core::pose::make_clip;

    let dir = temp_dir("l3-reanchor");
    let art = write_character(&dir);
    let art_arg = Value::Str(art.to_str().unwrap().to_string());
    let mut server = Server::default();

    // Reanchor: an airborne frozen clip (root -0.05 throughout)
    // plants nothing and returns byte-identical documents.
    let mut frames: Vec<Vec<f64>> = Vec::new();
    for _ in 0..4 {
        let mut frame = vec![0.0; 21];
        frame[1] = -0.05;
        frames.push(frame);
    }
    let candidate = make_clip("Glide", 30.0, frames);
    let spec: FrozenClip = freeze_clip(&candidate).unwrap();
    let frozen_text = json::write_compact(&Value::Arr(vec![frozen_document_value(&spec)]));
    let response = server
        .handle(&call(
            1,
            "sprite_motion_clip_reanchor",
            Value::Obj(vec![
                ("frozen".to_string(), Value::Str(frozen_text.clone())),
                ("art_path".to_string(), art_arg.clone()),
            ]),
        ))
        .unwrap();
    let payload = tool_json(&response);
    let entry = &payload.get("clips").unwrap().as_arr().unwrap()[0];
    assert_eq!(entry.get("frames_planted").unwrap().as_f64().unwrap(), 0.0);
    assert_eq!(
        payload.get("frozen").unwrap().as_str().unwrap(),
        frozen_text,
        "airborne re-anchor returns the document unchanged"
    );
}

#[test]
fn l3_guide_apply() {
    let dir = temp_dir("l3-guide");
    let art = write_character(&dir);
    let art_arg = Value::Str(art.to_str().unwrap().to_string());
    let mut server = Server::default();

    // Guide-apply: channel 19 hard-locks to 45 degrees.
    let response = server
        .handle(&call(
            2,
            "sprite_motion_guide_apply",
            Value::Obj(vec![
                ("clips".to_string(), clip_doc()),
                (
                    "guide".to_string(),
                    Value::Str(
                        r#"{"format":"OpenSprite/curves-1","channels":{"19":{"keys":[[0,45]],"allowance":0}}}"#
                            .to_string(),
                    ),
                ),
                ("art_path".to_string(), art_arg.clone()),
            ]),
        ))
        .unwrap();
    let payload = tool_json(&response);
    let guided = json::parse(payload.get("clips").unwrap().as_str().unwrap()).unwrap();
    let frames = guided.as_arr().unwrap()[0]
        .get("frames")
        .unwrap()
        .as_arr()
        .unwrap();
    let torso = frames[0].as_arr().unwrap()[19].as_f64().unwrap();
    assert!(
        (torso - 45.0_f64.to_radians()).abs() < 1e-6,
        "torso {torso}"
    );
}

#[test]
fn l3_track() {
    let dir = temp_dir("l3-track");
    let art = write_character(&dir);
    let art_arg = Value::Str(art.to_str().unwrap().to_string());
    let mut server = Server::default();

    // Track: landmarks inverted from the rig the server reports.
    let response = server
        .handle(&call(
            3,
            "sprite_motion_rig_inspect",
            Value::Obj(vec![("art_path".to_string(), art_arg.clone())]),
        ))
        .unwrap();
    let rig = tool_json(&response);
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
    let at = |joint: usize| {
        Value::Arr(vec![
            Value::Num(joints[joint].0 / width),
            Value::Num(joints[joint].1 / height),
        ])
    };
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
    let frame = Value::Arr(marks);
    let frames = Value::Arr(vec![frame.clone(), frame.clone(), frame]);
    let response = server
        .handle(&call(
            4,
            "sprite_motion_track",
            Value::Obj(vec![
                ("art_path".to_string(), art_arg),
                ("frames".to_string(), frames),
            ]),
        ))
        .unwrap();
    let payload = tool_json(&response);
    assert_eq!(payload.get("frames").unwrap().as_f64().unwrap(), 3.0);
    assert_eq!(payload.get("channels").unwrap().as_f64().unwrap(), 21.0);
}
