//! Phase 2 gate battery: the four-task authoring battery
//! (build a rig variant; repaint a shoulder's weights; author
//! a corrective for a named pose; retime a blend) through the
//! code, CLI, TUI, GUI and MCP faces with byte-identical
//! artefacts, plus undo/redo, cross-process continuity (two
//! REAL process invocations), register binding, and the
//! adversarial half (refusals by name).
use std::process::Command;
use std::time::Instant;

use lumen_phase2::editor::{CAPABILITIES, Editor, EditorCommand, EditorDoc};
use lumen_phase2::script::{mcp_call, run_script};

/// The battery script, spoken identically by every face.
const BATTERY: &str = "\
capabilities
rig-variant clavicle.L root
gizmo shoulder.L 10 0 0
paint 7 shoulder.L 750
corrective reach arm.l 120
ik-author arm-reach 1000 1000 0
retime 0 25000
doc-hash
op-log
";

fn run_face_script() -> (Vec<String>, std::time::Duration) {
    let t0 = Instant::now();
    let mut ed = Editor::new();
    let out: Vec<String> = run_script(&mut ed, BATTERY)
        .into_iter()
        .map(|r| r.expect("battery line succeeds"))
        .collect();
    (out, t0.elapsed())
}

#[test]
fn battery_code_face() {
    // Code face: the same four tasks as typed commands.
    let mut ed = Editor::new();
    ed.execute(&EditorCommand::RigVariant {
        bone: "clavicle.L".into(),
        parent: Some("root".into()),
    })
    .unwrap();
    ed.execute(&EditorCommand::GizmoTransform {
        bone: "shoulder.L".into(),
        delta_milli: [10, 0, 0],
    })
    .unwrap();
    ed.execute(&EditorCommand::WeightPaint {
        vertex: 7,
        bone: "shoulder.L".into(),
        weight_milli: 750,
    })
    .unwrap();
    ed.execute(&EditorCommand::CorrectiveAuthor {
        pose: "reach".into(),
        channel: "arm.l".into(),
        delta_milli: 120,
    })
    .unwrap();
    ed.execute(&EditorCommand::IkAuthor {
        name: "arm-reach".into(),
        target_milli: [1000, 1000, 0],
    })
    .unwrap();
    let code_hash = ed
        .execute(&EditorCommand::BlendRetime {
            track: 0,
            start_us: 25_000,
        })
        .unwrap();
    let (script_out, _) = run_face_script();
    assert_eq!(
        code_hash, script_out[7],
        "code and script faces agree on the doc hash"
    );
    assert_eq!(ed.doc.canonical_bytes(), {
        let mut e2 = Editor::new();
        run_script(&mut e2, BATTERY);
        e2.doc.canonical_bytes()
    });
}

#[test]
fn battery_all_faces_byte_identical_and_timed() {
    // In-process faces (code/script core shared by CLI/TUI/GUI
    // binaries) + MCP mapping, each timed.
    let (base, d_code) = run_face_script();
    let mut times = vec![("code/script", d_code)];
    // MCP face: same tasks as tool calls.
    let t0 = Instant::now();
    let mut ed = Editor::new();
    let calls: [(&str, serde_json::Value); 6] = [
        (
            "editor.rig-variant",
            serde_json::json!({"bone":"clavicle.L","parent":"root"}),
        ),
        (
            "editor.gizmo-transform",
            serde_json::json!({"bone":"shoulder.L","dx":10,"dy":0,"dz":0}),
        ),
        (
            "editor.weight-paint",
            serde_json::json!({"vertex":7,"bone":"shoulder.L","weight_milli":750}),
        ),
        (
            "editor.corrective-author",
            serde_json::json!({"pose":"reach","channel":"arm.l","delta_milli":120}),
        ),
        (
            "editor.ik-author",
            serde_json::json!({"name":"arm-reach","x":1000,"y":1000,"z":0}),
        ),
        (
            "editor.blend-retime",
            serde_json::json!({"track":0,"start_us":25000}),
        ),
    ];
    let mut last = String::new();
    for (n, a) in &calls {
        last = mcp_call(&mut ed, n, a).expect("mcp call succeeds");
    }
    times.push(("mcp", t0.elapsed()));
    assert_eq!(last, base[7], "MCP face doc hash matches the script faces");
    assert_eq!(ed.doc.canonical_bytes(), {
        let mut e2 = Editor::new();
        run_script(&mut e2, BATTERY);
        e2.doc.canonical_bytes()
    });
    for (face, d) in &times {
        eprintln!("battery face {face}: {:?}", d);
        assert!(
            d.as_secs() < 5,
            "face {face} completes the battery promptly"
        );
    }
    // Census: every face enumerates exactly CAPABILITIES.
    assert_eq!(base[0], CAPABILITIES.join(","));
}

fn run_bin(
    bin: &str,
    script: &std::path::Path,
    state: Option<&std::path::Path>,
) -> (String, std::time::Duration) {
    let t0 = Instant::now();
    let mut cmd = Command::new(bin);
    cmd.arg("--script").arg(script);
    if let Some(s) = state {
        cmd.arg("--state").arg(s);
    }
    let out = cmd.output().expect("face binary runs");
    assert!(
        out.status.success(),
        "face failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    (String::from_utf8(out.stdout).unwrap(), t0.elapsed())
}

#[test]
fn battery_process_faces_and_cross_process_undo() {
    let dir = std::env::temp_dir().join(format!("lumen-p2-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let script = dir.join("battery.txt");
    std::fs::write(&script, BATTERY).unwrap();
    let (inproc, _) = run_face_script();
    let expected = inproc.join("\n") + "\n";
    // CLI / TUI / GUI as separate processes, timed per face.
    for (name, bin) in [
        ("cli", env!("CARGO_BIN_EXE_lumen-phase2-cli")),
        ("tui", env!("CARGO_BIN_EXE_lumen-phase2-tui")),
        ("gui", env!("CARGO_BIN_EXE_lumen-phase2-gui")),
    ] {
        let (out, d) = run_bin(bin, &script, None);
        eprintln!("battery face {name} (process): {:?}", d);
        if name == "gui" {
            assert!(out == expected, "GUI face output differs");
        } else {
            assert_eq!(out, expected, "{name} face output differs");
        }
    }
    // Cross-process continuity: process 1 runs the battery and
    // persists state; process 2 (separate invocation) resumes
    // and undoes the retime, then process 3 redoes it.
    let state = dir.join("state.json");
    let _ = std::fs::remove_file(&state);
    let (out1, _) = run_bin(
        env!("CARGO_BIN_EXE_lumen-phase2-cli"),
        &script,
        Some(&state),
    );
    assert_eq!(out1, expected);
    let undo_script = dir.join("undo.txt");
    std::fs::write(&undo_script, "undo\ndoc-hash\nop-log\n").unwrap();
    let (out2, _) = run_bin(
        env!("CARGO_BIN_EXE_lumen-phase2-tui"),
        &undo_script,
        Some(&state),
    );
    let lines: Vec<&str> = out2.lines().collect();
    // After undo, the doc equals the pre-retime doc: recompute.
    let mut ed = Editor::new();
    let pre: Vec<String> = run_script(&mut ed, &BATTERY.replace("retime 0 25000\n", ""))
        .into_iter()
        .map(|r| r.unwrap())
        .collect();
    assert_eq!(
        lines[1], pre[6],
        "cross-process undo restores the pre-retime doc hash"
    );
    assert!(
        lines[2].contains("editor.undo"),
        "op-log carries the undo across processes"
    );
    let redo_script = dir.join("redo.txt");
    std::fs::write(&redo_script, "redo\ndoc-hash\n").unwrap();
    let (out3, _) = run_bin(
        env!("CARGO_BIN_EXE_lumen-phase2-gui"),
        &redo_script,
        Some(&state),
    );
    let lines3: Vec<&str> = out3.lines().collect();
    assert_eq!(
        lines3[1], inproc[7],
        "cross-process redo restores the battery doc hash"
    );
}

#[test]
fn dispatch_census_matches_command_census() {
    // The MCP face retired with the root fold-in (2026-12-25):
    // the root `lumen` server now serves this stack through its
    // editor_call tool, dispatching through the same mcp_call
    // driven here. The census contract this battery pins is
    // unchanged: every census name routes to a command (never
    // EditorUnknownTool), an unknown name refuses by name, and
    // a live call returns the doc hash.
    let mut ed = Editor::new();
    for name in CAPABILITIES {
        let routed = mcp_call(&mut ed, name, &serde_json::json!({}));
        assert!(
            !matches!(&routed, Err(e) if e.starts_with("EditorUnknownTool")),
            "{name} must route through the dispatch: {routed:?}"
        );
    }
    let unknown = mcp_call(&mut ed, "editor.bogus", &serde_json::json!({}));
    assert!(
        matches!(&unknown, Err(e) if e.starts_with("EditorUnknownTool")),
        "unknown name refuses by name: {unknown:?}"
    );
    let call = mcp_call(
        &mut ed,
        "editor.weight-paint",
        &serde_json::json!({"vertex": 7, "bone": "shoulder.L", "weight_milli": 750}),
    );
    assert!(call.is_ok(), "dispatch call returns the doc hash: {call:?}");
}

#[test]
fn undo_redo_and_refusals_by_name() {
    // Validation half.
    let mut ed = Editor::new();
    let h0 = ed.doc.hash();
    ed.execute(&EditorCommand::WeightPaint {
        vertex: 1,
        bone: "shoulder.L".into(),
        weight_milli: 500,
    })
    .unwrap();
    assert_ne!(ed.doc.hash(), h0);
    ed.execute(&EditorCommand::Undo).unwrap();
    assert_eq!(ed.doc.hash(), h0, "undo restores the original doc");
    ed.execute(&EditorCommand::Redo).unwrap();
    assert_ne!(ed.doc.hash(), h0);
    // Adversarial half: refusals by name, doc untouched.
    let before = ed.doc.hash();
    for (cmd, code) in [
        (
            EditorCommand::WeightPaint {
                vertex: 1,
                bone: "nope".into(),
                weight_milli: 1,
            },
            "EditorUnknownBone",
        ),
        (
            EditorCommand::WeightPaint {
                vertex: 1,
                bone: "shoulder.L".into(),
                weight_milli: 1001,
            },
            "EditorWeightOutOfRange",
        ),
        (
            EditorCommand::RigVariant {
                bone: "root".into(),
                parent: None,
            },
            "EditorDuplicateBone",
        ),
        (
            EditorCommand::BlendRetime {
                track: 99,
                start_us: 0,
            },
            "EditorUnknownTrack",
        ),
        (
            EditorCommand::GizmoTransform {
                bone: "ghost".into(),
                delta_milli: [1, 0, 0],
            },
            "EditorUnknownBone",
        ),
    ] {
        let err = ed.execute(&cmd).unwrap_err();
        assert!(err.starts_with(code), "refusal names {code}: {err}");
    }
    assert_eq!(
        ed.doc.hash(),
        before,
        "refused commands never mutate the doc"
    );
    let mut fresh = Editor::new();
    assert!(
        fresh
            .execute(&EditorCommand::Undo)
            .unwrap_err()
            .starts_with("EditorNothingToUndo")
    );
    // Default doc is well-formed.
    let _ = EditorDoc::default();
}

#[test]
fn register_bound_into_cel_spec_and_scene() {
    use lumen_cel::scene::CelScene;
    use lumen_cel::spec::CelSpec;
    // Cel spec: register cel validates; absent is refused by
    // name; a non-cel register is refused by name.
    let ok = CelSpec::law_default(
        3,
        0.99,
        vec![lumen_cel::spec::CelMaterial {
            name: "cloth".into(),
            base: [0.3, 0.42, 0.8],
        }],
    );
    ok.validate().expect("cel spec with register cel validates");
    let text = ok.to_document();
    assert!(
        text.contains("\"register\": \"cel\"") || text.contains("\"register\":\"cel\""),
        "register is in the document: {text}"
    );
    let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
    v.as_object_mut().unwrap().remove("register");
    let err = CelSpec::parse(&v.to_string()).unwrap_err();
    assert!(
        err.message.contains("MissingRegister"),
        "absent register refused by name: {}",
        err.message
    );
    let mut v2: serde_json::Value = serde_json::from_str(&text).unwrap();
    v2["register"] = serde_json::json!("photoreal");
    let err2 = CelSpec::parse(&v2.to_string()).unwrap_err();
    assert!(
        err2.message.contains("CelSpecRegisterMismatch"),
        "non-cel refused by name: {}",
        err2.message
    );
    // Scene: same binding at the scene layer.
    let scene = CelScene {
        format: "lumen-cel-scene/1".into(),
        register: Some("cel".into()),
        vertices: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        triangles: vec![[0, 1, 2]],
        tri_materials: vec![0],
        key_direction: [0.0, 0.0, 1.0],
        ambient_floor: 0.1,
        background: [0.93, 0.94, 0.96],
        subject_height: 1.0,
        view_direction: [0.0, 0.0, 1.0],
        up: [0.0, 1.0, 0.0],
        width: 16,
        height: 16,
        fit_margin: 1.08,
    };
    scene
        .validate(1)
        .expect("scene with register cel validates");
    let mut bad = scene.clone();
    bad.register = None;
    assert!(
        bad.validate(1)
            .unwrap_err()
            .message
            .contains("MissingRegister")
    );
    let mut bad2 = scene.clone();
    bad2.register = Some("photoreal".into());
    assert!(
        bad2.validate(1)
            .unwrap_err()
            .message
            .contains("SceneRegisterMismatch")
    );
}
