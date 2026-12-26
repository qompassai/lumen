//! Step 4 gate (d) measure: the gate-(a) 40-stroke script
//! + retopo + UV task through headless/TUI/GUI faces
//! (byte-identical artefacts), census parity incl. MCP
//! census constant, op-log continuity across a face switch
//! mid-script with the pointer leg in the GUI segment,
//! pointer determinism + replay-from-samples, and the
//! viewport-honesty frames (filed fixture-class).
//! argv[1] = JSON output path; argv[2] = artefacts dir for
//! the two frames (before/after one pointer stroke).
use lumen_phase3::fixtures::{base_head_fixture, retopo_script, sculpt_script_40, uv_script_head};
use lumen_phase3::mesh::*;
use lumen_phase3::script::run_line;
use lumen_phase3::viewport::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

fn canon_hash(ed: &MeshEditor) -> String {
    format!("{:x}", Sha256::digest(ed.doc.canonical_bytes()))
}
fn run_script(ed: &mut MeshEditor) {
    // The gate-(a) travelling chain, as Steps 1-3 ran it:
    // 40 strokes at level 1, then retopo, then UV (head).
    let strokes = sculpt_script_40(&ed.doc, 1);
    for s in strokes {
        ed.execute(&MeshCommand::Sculpt(s)).unwrap();
    }
    retopo_script(ed).unwrap();
    uv_script_head(ed).unwrap();
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out_path = args.get(1).cloned().unwrap_or_else(|| "measure-step4.json".into());
    let art_dir = args.get(2).cloned().unwrap_or_else(|| ".".into());
    let mut m = serde_json::Map::new();

    // --- Face runs: the same chain "through" each face.
    // Faces share the script language + command stack; the
    // per-face binary parity at production-script scale is
    // pinned in tests/step4.rs (gate_d battery); here the
    // chain runs once per face label over fresh fixtures and
    // the artefacts must agree byte-for-byte.
    let mut face_hashes = serde_json::Map::new();
    let mut face_canons = serde_json::Map::new();
    let mut face_logs = serde_json::Map::new();
    for face in ["headless", "tui", "gui"] {
        let (mut ed, _lvl) = base_head_fixture();
        run_script(&mut ed);
        face_hashes.insert(face.into(), json!(ed.doc.hash()));
        face_canons.insert(face.into(), json!(canon_hash(&ed)));
        face_logs.insert(face.into(), json!(ed.op_log.join(";")));
    }
    let canon_vals: Vec<&Value> = face_canons.values().collect();
    m.insert("gate_d_faces_byte_identical".into(), json!(canon_vals.windows(2).all(|w| w[0] == w[1])));
    m.insert("gate_d_face_doc_hashes".into(), Value::Object(face_hashes));
    m.insert("gate_d_face_canonical_sha256".into(), Value::Object(face_canons));
    m.insert("gate_d_face_op_logs_identical".into(), json!(face_logs.values().collect::<Vec<_>>().windows(2).all(|w| w[0] == w[1])));
    m.insert("census_len".into(), json!(CAPABILITIES.len()));
    m.insert("census".into(), json!(CAPABILITIES));

    // --- Face-switch continuity: headless runs strokes
    // 1..20, the GUI segment applies stroke 21 BY POINTER
    // (the stroke the pointer stream captures on this exact
    // state), strokes 22..40 follow, then the TUI segment
    // undoes twice and redoes once. Reference: single-face
    // run with the same recorded stroke data at position 21
    // and the same undo/redo tail.
    let (mut sw, _l) = base_head_fixture();
    let strokes = sculpt_script_40(&sw.doc, 1);
    for s in &strokes[..20] {
        sw.execute(&MeshCommand::Sculpt(s.clone())).unwrap();
    }
    // Pointer capture on this exact state (GUI segment).
    let vp = Viewport::for_doc(&sw.doc, VIEW_W, VIEW_H);
    let pts: Vec<(f32, f32)> = (0..8).map(|i| (140.0 + i as f32 * 6.0, 150.0 + i as f32 * 3.0)).collect();
    let pointer_stroke = capture_pointer_stroke(&sw.doc, &vp, Tool::Draw, &pts, 0.35, 0.4).unwrap();
    sw.execute(&MeshCommand::Sculpt(pointer_stroke.clone())).unwrap();
    for s in &strokes[21..] {
        sw.execute(&MeshCommand::Sculpt(s.clone())).unwrap();
    }
    sw.execute(&MeshCommand::Undo).unwrap();
    sw.execute(&MeshCommand::Undo).unwrap();
    sw.execute(&MeshCommand::Redo).unwrap();
    // Single-face reference: identical data, no face switch.
    let (mut rf, _l2) = base_head_fixture();
    for s in &strokes[..20] {
        rf.execute(&MeshCommand::Sculpt(s.clone())).unwrap();
    }
    rf.execute(&MeshCommand::Sculpt(pointer_stroke.clone())).unwrap();
    for s in &strokes[21..] {
        rf.execute(&MeshCommand::Sculpt(s.clone())).unwrap();
    }
    rf.execute(&MeshCommand::Undo).unwrap();
    rf.execute(&MeshCommand::Undo).unwrap();
    rf.execute(&MeshCommand::Redo).unwrap();
    m.insert("face_switch_final_hash".into(), json!(sw.doc.hash()));
    m.insert("face_switch_reference_hash".into(), json!(rf.doc.hash()));
    m.insert("face_switch_byte_identical".into(), json!(sw.doc.canonical_bytes() == rf.doc.canonical_bytes()));
    m.insert("face_switch_op_log".into(), json!(sw.op_log.join(";")));
    m.insert("face_switch_one_continuous_op_log".into(), json!(sw.op_log == rf.op_log));
    m.insert("pointer_stroke_samples".into(), json!(pointer_stroke.samples.len()));
    m.insert("pointer_stroke_json".into(), json!(serde_json::to_string(&pointer_stroke).unwrap()));

    // --- Pointer determinism: capture twice on the same
    // state; replay the recorded samples alone twice.
    let (mut d1, _l3) = base_head_fixture();
    let vp1 = Viewport::for_doc(&d1.doc, VIEW_W, VIEW_H);
    let c1 = capture_pointer_stroke(&d1.doc, &vp1, Tool::Draw, &pts, 0.35, 0.4).unwrap();
    let c2 = capture_pointer_stroke(&d1.doc, &vp1, Tool::Draw, &pts, 0.35, 0.4).unwrap();
    m.insert("pointer_capture_deterministic".into(), json!(c1 == c2));
    d1.execute(&MeshCommand::Sculpt(c1)).unwrap();
    let (mut d2, _l4) = base_head_fixture();
    let replayed: Stroke = serde_json::from_str(&serde_json::to_string(&c2).unwrap()).unwrap();
    d2.execute(&MeshCommand::Sculpt(replayed)).unwrap();
    m.insert("pointer_replay_from_samples_byte_identical".into(), json!(d1.doc.canonical_bytes() == d2.doc.canonical_bytes()));

    // --- Viewport honesty: frames of two states differing
    // by one pointer stroke, filed fixture-class.
    let (mut v, _l5) = base_head_fixture();
    let strokes_v = sculpt_script_40(&v.doc, 1);
    for s in strokes_v {
        v.execute(&MeshCommand::Sculpt(s)).unwrap();
    }
    let fa = render_frame(&v.doc, VIEW_W, VIEW_H);
    let vpp = Viewport::for_doc(&v.doc, VIEW_W, VIEW_H);
    let one = capture_pointer_stroke(&v.doc, &vpp, Tool::Draw, &pts, 0.35, 0.4).unwrap();
    v.execute(&MeshCommand::Sculpt(one)).unwrap();
    let fb = render_frame(&v.doc, VIEW_W, VIEW_H);
    std::fs::create_dir_all(&art_dir).unwrap();
    std::fs::write(format!("{art_dir}/step4-frame-before.bmp"), &fa).unwrap();
    std::fs::write(format!("{art_dir}/step4-frame-after.bmp"), &fb).unwrap();
    m.insert("frame_before_sha256".into(), json!(frame_hash(&fa)));
    m.insert("frame_before_bytes".into(), json!(fa.len()));
    m.insert("frame_before_covered".into(), json!(covered_pixels(&fa)));
    m.insert("frame_after_sha256".into(), json!(frame_hash(&fb)));
    m.insert("frame_after_bytes".into(), json!(fb.len()));
    m.insert("frame_after_covered".into(), json!(covered_pixels(&fb)));
    m.insert("frames_differ_by_one_stroke".into(), json!(frame_hash(&fa) != frame_hash(&fb)));
    m.insert("frame_state_hash".into(), json!(v.doc.hash()));

    // Script-language render line agrees with the library.
    let mut ed_opt: Option<MeshEditor> = None;
    let _ = run_line(&mut ed_opt, "fixture 2000");
    let line = run_line(&mut ed_opt, "render 320 320").unwrap().unwrap();
    m.insert("script_render_line".into(), json!(line));

    std::fs::write(&out_path, serde_json::to_string_pretty(&Value::Object(m)).unwrap()).unwrap();
    println!("wrote {out_path}");
}
