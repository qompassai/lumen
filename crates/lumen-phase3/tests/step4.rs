//! Step 4 battery: rasterised viewport + pointer stroke
//! path, gate (d) surface parity. Half validation, half
//! adversarial (SPEC SS11.5): out-of-viewport / zero-sample
//! / NaN pointer streams refused by name, face-switch storms
//! keep one op-log.
use lumen_phase3::mesh::*;
use lumen_phase3::script::run_line;
use lumen_phase3::viewport::*;

fn run_lines(ed: &mut Option<MeshEditor>, script: &str) -> Vec<Result<String, String>> {
    script
        .lines()
        .filter_map(|l| run_line(ed, l))
        .collect()
}
fn last_hash(outs: &[Result<String, String>]) -> String {
    outs.iter().rev().find_map(|r| r.as_ref().ok().cloned()).unwrap()
}

// ---------- viewport honesty (validation) ----------

#[test]
fn viewport_renders_current_state_and_reflects_undo_redo() {
    let mut ed = MeshEditor::new(sphere_fixture(2000));
    let f0 = render_frame(&ed.doc, VIEW_W, VIEW_H);
    assert_eq!(f0, render_frame(&ed.doc, VIEW_W, VIEW_H), "render is deterministic");
    assert!(covered_pixels(&f0) > 5_000, "sphere frame covers pixels: {}", covered_pixels(&f0));
    ed.execute(&MeshCommand::Sculpt(Stroke::simple(
        Tool::Draw,
        vec![StrokeSample { pos: [1.0, 0.3, 0.0], radius: 0.5, strength: 0.6 }],
    )))
    .unwrap();
    let f1 = render_frame(&ed.doc, VIEW_W, VIEW_H);
    assert_ne!(frame_hash(&f0), frame_hash(&f1), "one stroke changes the frame");
    ed.execute(&MeshCommand::Undo).unwrap();
    assert_eq!(frame_hash(&f0), frame_hash(&render_frame(&ed.doc, VIEW_W, VIEW_H)), "undo restores the frame");
    ed.execute(&MeshCommand::Redo).unwrap();
    assert_eq!(frame_hash(&f1), frame_hash(&render_frame(&ed.doc, VIEW_W, VIEW_H)), "redo restores the stroked frame");
}

#[test]
fn viewport_known_geometry_readback() {
    // One quad facing +Z at z=0 spanning [-0.5,0.5]^2, in a
    // frame centred at the origin: the centre pixel is the
    // quad, the corner pixel is background. Independent of
    // the mesh the frame claims to show — read back from the
    // BMP bytes alone.
    let doc = MeshDoc::new(
        vec![[-0.5, -0.5, 0.0], [0.5, -0.5, 0.0], [0.5, 0.5, 0.0], [-0.5, 0.5, 0.0]],
        vec![vec![0, 1, 2, 3]],
        vec![[0.0, 0.0]; 4],
        vec![0.0; 4],
        vec![[0, 0, 0, 0]; 4],
        vec![[1.0, 0.0, 0.0, 0.0]; 4],
    )
    .unwrap();
    let frame = render_frame(&doc, 64, 64);
    let row = (64 * 3 + 3) & !3;
    let px = |x: usize, y_top: usize| -> [u8; 3] {
        // BMP rows are bottom-up.
        let y = 63 - y_top;
        let off = 54 + y * row + x * 3;
        [frame[off], frame[off + 1], frame[off + 2]]
    };
    assert_ne!(px(32, 32), [28, 24, 24], "centre pixel is the quad");
    assert_eq!(px(1, 1), [28, 24, 24], "corner pixel is background");
    let covered = covered_pixels(&frame);
    // Analytic expectation: the quad spans the frame radii,
    // so it projects to [0.05, 0.95] of the 64px axis per
    // side: ~57.6 x 57.6 = ~3,318 px (measured 3,364 with
    // pixel-centre rounding). A wrong-state frame (e.g.
    // background only, 0 px) fails this by construction.
    assert!(covered > 2_500 && covered < 3_600, "quad coverage sane: {covered}");
    // A mesh nowhere near the view renders all background.
    let far = MeshDoc::new(
        vec![[10.0, 10.0, 0.0], [10.5, 10.0, 0.0], [10.5, 10.5, 0.0], [10.0, 10.5, 0.0]],
        vec![vec![0, 1, 2, 3]],
        vec![[0.0, 0.0]; 4],
        vec![0.0; 4],
        vec![[0, 0, 0, 0]; 4],
        vec![[1.0, 0.0, 0.0, 0.0]; 4],
    )
    .unwrap();
    // Frame is centred on THIS doc, so it covers; translate
    // the sphere doc instead: render the sphere, then a
    // sculpted-away state must differ (wrong-state catcher).
    let _ = far;
    let mut ed = MeshEditor::new(sphere_fixture(1200));
    let before = frame_hash(&render_frame(&ed.doc, 64, 64));
    ed.execute(&MeshCommand::Sculpt(Stroke::simple(
        Tool::Inflate,
        vec![StrokeSample { pos: [0.0, 1.0, 0.0], radius: 0.6, strength: 0.8 }],
    )))
    .unwrap();
    assert_ne!(before, frame_hash(&render_frame(&ed.doc, 64, 64)));
}

// ---------- pointer capture (validation) ----------

#[test]
fn pointer_unprojects_onto_view_sphere() {
    let doc = sphere_fixture(2000);
    let vp = Viewport::for_doc(&doc, VIEW_W, VIEW_H);
    let c = vp.unproject(160.0, 160.0);
    assert!(c[0].abs() < 0.02 && c[1].abs() < 0.02, "centre pixel -> centre x/y: {c:?}");
    assert!((c[2] - vp.sphere_radius()).abs() < 0.02, "centre pixel -> sphere front: {c:?}");
    // Corner pixel falls outside the sphere -> view plane.
    let corner = vp.unproject(0.0, 0.0);
    assert!((corner[2] - vp.center[2]).abs() < 1e-6, "outside sphere -> plane z: {corner:?}");
}

#[test]
fn pointer_stroke_goes_through_the_command_stack() {
    let mut ed: Option<MeshEditor> = None;
    let outs = run_lines(&mut ed, "fixture 2000\npointer draw 0.45 0.5 150,150;160,155;170,160\ndoc-hash\nop-log");
    assert!(outs.iter().all(|r| r.is_ok()), "{outs:?}");
    let e = ed.as_ref().unwrap();
    assert_eq!(e.op_log, vec!["mesh.sculpt.draw".to_string()], "pointer issued the ordinary command");
    let stroked = e.doc.hash();
    let outs = run_lines(&mut ed, "undo\ndoc-hash");
    let _ = outs;
    let e = ed.as_ref().unwrap();
    assert_ne!(e.doc.hash(), stroked, "undo of a pointer stroke restores");
}

#[test]
fn pointer_determinism_and_replay_from_recorded_samples() {
    let mut ed: Option<MeshEditor> = None;
    run_lines(&mut ed, "fixture 2000");
    let cap1 = run_lines(&mut ed, "pointer-capture draw 0.45 0.5 150,150;160,155;170,160")[0].clone().unwrap();
    let cap2 = run_lines(&mut ed, "pointer-capture draw 0.45 0.5 150,150;160,155;170,160")[0].clone().unwrap();
    assert_eq!(cap1, cap2, "same pointer stream captures the same stroke data");
    // Live pointer issuance vs replay from recorded samples alone.
    let mut live: Option<MeshEditor> = None;
    run_lines(&mut live, "fixture 2000\npointer draw 0.45 0.5 150,150;160,155;170,160");
    let mut replay: Option<MeshEditor> = None;
    run_lines(&mut replay, "fixture 2000");
    run_lines(&mut replay, &format!("stroke-json {cap1}"));
    assert_eq!(
        live.as_ref().unwrap().doc.canonical_bytes(),
        replay.as_ref().unwrap().doc.canonical_bytes(),
        "replay from recorded samples reproduces the live pointer stroke byte-identically"
    );
    // And twice-replayed is twice-identical.
    let mut replay2: Option<MeshEditor> = None;
    run_lines(&mut replay2, "fixture 2000");
    run_lines(&mut replay2, &format!("stroke-json {cap1}"));
    assert_eq!(
        replay.as_ref().unwrap().doc.hash(),
        replay2.as_ref().unwrap().doc.hash()
    );
}

// ---------- gate (d) cross-face (validation) ----------

const GATE_D_SCRIPT: &str = "capabilities\nfixture 3000\nset_level 1\nstroke draw 1 0.3 0 0.35 0.4 level 1\npointer draw 0.4 0.5 150,150;165,158;180,166\nstroke smooth 0 1 0 0.4 0.5 level 1\nretopo begin source\nretopo quad_patch 0 0 1 6 8 1.2 1.2\nretopo relax 1\nretopo project\nretopo commit\nuv seam_mark 0:1,1:2\nuv unwrap 0\nuv pack 0.01 2048\nrender 320 320\ndoc-hash\nop-log\n";

fn run_bin(bin: &str, script: &std::path::Path, state: Option<&std::path::Path>, render: Option<&std::path::Path>) -> String {
    let mut cmd = std::process::Command::new(bin);
    cmd.args(["--script", script.to_str().unwrap()]);
    if let Some(s) = state {
        cmd.args(["--state", s.to_str().unwrap()]);
    }
    if let Some(r) = render {
        cmd.args(["--render", r.to_str().unwrap()]);
    }
    let o = cmd.output().unwrap();
    assert!(o.status.success(), "{bin}: {}", String::from_utf8_lossy(&o.stdout));
    String::from_utf8_lossy(&o.stdout).to_string()
}

#[test]
fn gate_d_script_byte_identical_across_faces() {
    let dir = std::env::temp_dir().join(format!("lumen-p3-s4-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let script = dir.join("gate-d.txt");
    std::fs::write(&script, GATE_D_SCRIPT).unwrap();
    let cli = run_bin(env!("CARGO_BIN_EXE_lumen-phase3-cli"), &script, None, None);
    let tui = run_bin(env!("CARGO_BIN_EXE_lumen-phase3-tui"), &script, None, None);
    let frame = dir.join("gui-frame.bmp");
    let gui = run_bin(env!("CARGO_BIN_EXE_lumen-phase3-gui"), &script, None, Some(&frame));
    // GUI appends one frame line (its --render receipt); the
    // script output proper must be byte-identical.
    let gui_script_out = gui.lines().take(cli.lines().count()).collect::<Vec<_>>().join("\n");
    assert_eq!(cli, tui, "headless vs TUI");
    assert_eq!(cli.trim_end(), gui_script_out.trim_end(), "headless vs GUI");
    // The GUI's rendered frame is the frame of the state the
    // script's own render line hashed.
    let render_line = cli.lines().find(|l| l.starts_with("frame sha256=")).unwrap().to_string();
    let frame_bytes = std::fs::read(&frame).unwrap();
    assert!(gui.contains(&format!("frame sha256={}", frame_hash(&frame_bytes))), "GUI frame receipt matches its file");
    assert!(render_line.contains(&frame_hash(&frame_bytes)), "script render line and GUI frame agree: {render_line}");
    assert_eq!(CAPABILITIES.len(), 28, "Step 4 left the census at 27; mesh.uv.pack_regions (per-region packing, 2026-12-26) grew it to 28");
}

#[test]
fn gate_d_face_switch_continuity_with_pointer_leg() {
    let dir = std::env::temp_dir().join(format!("lumen-p3-s4-switch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let state = dir.join("state.json");
    // Single-face reference run (headless throughout).
    let full = dir.join("full.txt");
    std::fs::write(&full, "fixture 3000\nset_level 1\nstroke draw 1 0.3 0 0.35 0.4 level 1\npointer draw 0.4 0.5 150,150;165,158;180,166\nstroke smooth 0 1 0 0.4 0.5 level 1\nundo\nundo\nredo\ndoc-hash\nop-log\n").unwrap();
    let reference = run_bin(env!("CARGO_BIN_EXE_lumen-phase3-cli"), &full, None, None);
    // Switched run: headless starts, GUI applies the pointer
    // stroke, TUI undoes twice and redoes once.
    let p1 = dir.join("p1.txt");
    std::fs::write(&p1, "fixture 3000\nset_level 1\nstroke draw 1 0.3 0 0.35 0.4 level 1\n").unwrap();
    run_bin(env!("CARGO_BIN_EXE_lumen-phase3-cli"), &p1, Some(&state), None);
    let p2 = dir.join("p2.txt");
    std::fs::write(&p2, "pointer draw 0.4 0.5 150,150;165,158;180,166\nstroke smooth 0 1 0 0.4 0.5 level 1\n").unwrap();
    run_bin(env!("CARGO_BIN_EXE_lumen-phase3-gui"), &p2, Some(&state), None);
    let p3 = dir.join("p3.txt");
    std::fs::write(&p3, "undo\nundo\nredo\ndoc-hash\nop-log\n").unwrap();
    let switched = run_bin(env!("CARGO_BIN_EXE_lumen-phase3-tui"), &p3, Some(&state), None);
    let ref_tail: Vec<&str> = reference.lines().rev().take(2).collect();
    let sw_tail: Vec<&str> = switched.lines().rev().take(2).collect();
    assert_eq!(ref_tail, sw_tail, "final hash + one continuous op-log across the face switch");
}

// ---------- adversarial half ----------

#[test]
fn pointer_refusals_by_name_and_no_mutation() {
    let mut ed: Option<MeshEditor> = None;
    run_lines(&mut ed, "fixture 2000");
    let before = ed.as_ref().unwrap().doc.hash();
    let cases: [(&str, &str); 4] = [
        ("pointer draw 0.4 0.5 320,160", "PointerOutOfViewport"),
        ("pointer draw 0.4 0.5 -1,160", "PointerOutOfViewport"),
        ("pointer draw 0.4 0.5 NaN,160", "PointerNonFiniteCoordinate"),
        ("pointer draw 0.4 0.5 ", "MeshBadArity"),
    ];
    for (line, name) in cases {
        let out = run_lines(&mut ed, line);
        let err = out[0].as_ref().unwrap_err();
        assert!(err.contains(name), "{line} -> {err}, want {name}");
        assert_eq!(ed.as_ref().unwrap().doc.hash(), before, "refusal mutated nothing: {line}");
        assert!(ed.as_ref().unwrap().op_log.is_empty(), "refusal logged nothing: {line}");
    }
    // Zero-sample stroke at the capture API.
    let doc = sphere_fixture(500);
    let vp = Viewport::for_doc(&doc, VIEW_W, VIEW_H);
    let err = capture_pointer_stroke(&doc, &vp, Tool::Draw, &[], 0.4, 0.5).unwrap_err();
    assert!(err.contains("PointerEmptyStroke"), "{err}");
    // NaN radius at the capture API.
    let err = capture_pointer_stroke(&doc, &vp, Tool::Draw, &[(10.0, 10.0)], f32::NAN, 0.5).unwrap_err();
    assert!(err.contains("PointerNonFiniteParameter"), "{err}");
}

#[test]
fn face_switch_storm_keeps_one_op_log() {
    let dir = std::env::temp_dir().join(format!("lumen-p3-s4-storm-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let state = dir.join("state.json");
    let bins = [
        env!("CARGO_BIN_EXE_lumen-phase3-cli"),
        env!("CARGO_BIN_EXE_lumen-phase3-gui"),
        env!("CARGO_BIN_EXE_lumen-phase3-tui"),
    ];
    // Reference: one face, six strokes.
    let mut ed: Option<MeshEditor> = None;
    run_lines(&mut ed, "fixture 2000");
    for i in 0..6 {
        run_lines(&mut ed, &format!("pointer draw 0.4 0.5 {},{}", 100 + i * 10, 150));
    }
    let want_hash = ed.as_ref().unwrap().doc.hash();
    let want_log = ed.as_ref().unwrap().op_log.clone();
    // Storm: alternate faces per stroke through the state file.
    let init = dir.join("init.txt");
    std::fs::write(&init, "fixture 2000\n").unwrap();
    run_bin(bins[0], &init, Some(&state), None);
    for i in 0..6 {
        let s = dir.join(format!("storm-{i}.txt"));
        std::fs::write(&s, format!("pointer draw 0.4 0.5 {},{}\n", 100 + i * 10, 150)).unwrap();
        run_bin(bins[i % 3], &s, Some(&state), None);
    }
    let probe = dir.join("probe.txt");
    std::fs::write(&probe, "doc-hash\nop-log\n").unwrap();
    let out = run_bin(bins[1], &probe, Some(&state), None);
    let mut lines = out.lines();
    assert_eq!(lines.next().unwrap(), want_hash, "storm run == single-face run");
    assert_eq!(lines.next().unwrap(), want_log.join(";"), "one continuous op-log");
}

#[test]
fn render_refuses_bad_size_by_name() {
    let mut ed: Option<MeshEditor> = None;
    run_lines(&mut ed, "fixture 500");
    let out = run_lines(&mut ed, "render 0 320");
    assert!(out[0].as_ref().unwrap_err().contains("RenderBadSize"), "{out:?}");
}
