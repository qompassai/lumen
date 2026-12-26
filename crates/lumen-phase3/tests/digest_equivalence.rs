//! Digest equivalence (Phase 2 pattern): after every command
//! in a mixed sequence the maintained incremental digest must
//! equal cold from-content recomputation, and canonical bytes
//! must be identical — lumen's ruled identity definition.
use lumen_phase3::mesh::*;

#[test]
fn incremental_equals_cold_after_every_command() {
    let mut ed = MeshEditor::new(sphere_fixture(5000));
    assert_eq!(ed.doc.hash(), ed.doc.cold_hash());
    for s in stroke_script(11) {
        let tool = s.tool;
        ed.execute(&MeshCommand::Sculpt(s)).unwrap();
        assert_eq!(ed.doc.hash(), ed.doc.cold_hash(), "after {tool:?}");
    }
    for _ in 0..3 {
        ed.execute(&MeshCommand::Undo).unwrap();
        assert_eq!(ed.doc.hash(), ed.doc.cold_hash(), "after undo");
    }
    for _ in 0..2 {
        ed.execute(&MeshCommand::Redo).unwrap();
        assert_eq!(ed.doc.hash(), ed.doc.cold_hash(), "after redo");
    }
    // State save/load: relational reproduction across processes.
    let text = ed.save_state();
    let loaded = MeshEditor::load_state(&text).unwrap();
    assert_eq!(loaded.doc.canonical_bytes(), ed.doc.canonical_bytes());
    assert_eq!(loaded.doc.hash(), ed.doc.hash());
}

#[test]
fn falloff_formulas_exact() {
    use lumen_phase3::mesh::{Falloff, falloff};
    assert_eq!(falloff(Falloff::Linear, 0.5, 1.0), 0.5);
    assert_eq!(falloff(Falloff::Constant, 0.9, 1.0), 1.0);
    assert_eq!(falloff(Falloff::Constant, 1.0, 1.0), 0.0);
    assert!((falloff(Falloff::Smooth, 0.5, 1.0) - 0.5).abs() < 1e-7);
    assert!((falloff(Falloff::Sphere, 0.0, 1.0) - 1.0).abs() < 1e-7);
    assert_eq!(falloff(Falloff::Smooth, 2.0, 1.0), 0.0);
}

#[test]
fn incremental_equals_cold_across_levels() {
    // Step 2: digest equivalence after every command incl.
    // set_level, cross-level strokes, undo/redo, save/load.
    let mut ed = MeshEditor::new(sphere_fixture(4000));
    let check = |ed: &MeshEditor, what: &str| {
        assert_eq!(ed.doc.hash(), ed.doc.cold_hash(), "after {what}");
    };
    check(&ed, "fixture");
    ed.execute(&MeshCommand::SetLevel(1)).unwrap();
    check(&ed, "set_level 1");
    for (i, tool) in [Tool::Draw, Tool::Inflate, Tool::Mask].iter().enumerate() {
        let mut s = Stroke::simple(*tool, vec![StrokeSample {
            pos: [1.0 - i as f32 * 0.5, 0.3, 0.0], radius: 0.35, strength: 0.4 }]);
        s.level = 1;
        ed.execute(&MeshCommand::Sculpt(s)).unwrap();
        check(&ed, "level-1 stroke");
    }
    let mut s0 = Stroke::simple(Tool::Smooth, vec![StrokeSample {
        pos: [0.0, 1.0, 0.0], radius: 0.4, strength: 0.5 }]);
    s0.level = 0;
    ed.execute(&MeshCommand::Sculpt(s0)).unwrap();
    check(&ed, "level-0 stroke");
    ed.execute(&MeshCommand::SetLevel(0)).unwrap();
    check(&ed, "set_level 0 (switch)");
    ed.execute(&MeshCommand::Undo).unwrap();
    check(&ed, "undo");
    ed.execute(&MeshCommand::Redo).unwrap();
    check(&ed, "redo");
    let text = ed.save_state();
    let loaded = MeshEditor::load_state(&text).unwrap();
    assert_eq!(loaded.doc.canonical_bytes(), ed.doc.canonical_bytes());
    assert_eq!(loaded.doc.hash(), ed.doc.hash());
    assert_eq!(loaded.doc.hash(), loaded.doc.cold_hash());
}
