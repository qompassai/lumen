//! Adversarial half (DESIGN SS11.5): malformed meshes, oversize
//! strokes refused by name, determinism attacks.
use lumen_phase3::mesh::*;

#[test]
fn oversize_stroke_refused_by_name() {
    let mut ed = MeshEditor::new(sphere_fixture(1000));
    let samples = (0..MAX_SAMPLES + 1)
        .map(|_| StrokeSample {
            pos: [0.0, 0.0, 0.0],
            radius: 0.1,
            strength: 0.1,
        })
        .collect();
    let err = ed
        .execute(&MeshCommand::Sculpt(Stroke::simple(Tool::Draw, samples)))
        .unwrap_err();
    assert!(err.contains("StrokeTooManySamples"), "{err}");
}

#[test]
fn empty_and_bad_strokes_refused_by_name() {
    let mut ed = MeshEditor::new(sphere_fixture(1000));
    let err = ed
        .execute(&MeshCommand::Sculpt(Stroke::simple(Tool::Draw, vec![])))
        .unwrap_err();
    assert!(err.contains("StrokeEmpty"), "{err}");
    let mut s = Stroke::simple(
        Tool::Draw,
        vec![StrokeSample {
            pos: [f32::NAN, 0.0, 0.0],
            radius: 0.1,
            strength: 0.1,
        }],
    );
    let err = ed.execute(&MeshCommand::Sculpt(s.clone())).unwrap_err();
    assert!(err.contains("StrokeNonFiniteSample"), "{err}");
    s.samples[0].pos = [0.0, 0.0, 0.0];
    s.samples[0].radius = -1.0;
    let err = ed.execute(&MeshCommand::Sculpt(s)).unwrap_err();
    assert!(err.contains("StrokeNonPositiveRadius"), "{err}");
    let mut s2 = Stroke::simple(
        Tool::Draw,
        vec![StrokeSample {
            pos: [0.0, 0.0, 0.0],
            radius: 0.1,
            strength: 0.1,
        }],
    );
    s2.level = 3;
    let err = ed.execute(&MeshCommand::Sculpt(s2)).unwrap_err();
    assert!(err.contains("StrokeUnsupportedLevel"), "{err}");
}

#[test]
fn malformed_meshes_refused_by_name() {
    let n = 4;
    let bad_index = MeshDoc::new(
        vec![[0.0; 3]; n],
        vec![vec![0, 1, 99]],
        vec![[0.0; 2]; n],
        vec![0.0; n],
        vec![[0; 4]; n],
        vec![[1.0, 0.0, 0.0, 0.0]; n],
    );
    assert!(bad_index.unwrap_err().contains("MeshFaceIndexOutOfRange"));
    let mismatch = MeshDoc::new(
        vec![[0.0; 3]; n],
        vec![],
        vec![[0.0; 2]; 2],
        vec![0.0; n],
        vec![[0; 4]; n],
        vec![[1.0, 0.0, 0.0, 0.0]; n],
    );
    assert!(mismatch.unwrap_err().contains("MeshSectionLengthMismatch"));
    let nan = MeshDoc::new(
        vec![[f32::NAN, 0.0, 0.0], [0.0; 3], [0.0; 3], [0.0; 3]],
        vec![],
        vec![[0.0; 2]; n],
        vec![0.0; n],
        vec![[0; 4]; n],
        vec![[1.0, 0.0, 0.0, 0.0]; n],
    );
    assert!(nan.unwrap_err().contains("MeshNonFinitePosition"));
    let bad_mask = MeshDoc::new(
        vec![[0.0; 3]; n],
        vec![],
        vec![[0.0; 2]; n],
        vec![2.0; n],
        vec![[0; 4]; n],
        vec![[1.0, 0.0, 0.0, 0.0]; n],
    );
    assert!(bad_mask.unwrap_err().contains("MeshMaskOutOfRange"));
}

#[test]
fn determinism_attack_repeated_replay_and_seed_isolation() {
    // Same log, many replays, interleaved with other editors:
    // hash-map state in one editor must never leak into another.
    let base = sphere_fixture(6000);
    let mut reference = MeshEditor::new(base.clone());
    for s in stroke_script(77) {
        reference.execute(&MeshCommand::Sculpt(s)).unwrap();
    }
    for trial in 0..5 {
        let mut noise = MeshEditor::new(sphere_fixture(1500 + trial * 100));
        let _ = noise.execute(&MeshCommand::Sculpt(stroke_script(trial as u64)[0].clone()));
        let mut r = MeshEditor::new(base.clone());
        for s in stroke_script(77) {
            r.execute(&MeshCommand::Sculpt(s)).unwrap();
        }
        assert_eq!(
            r.doc.canonical_bytes(),
            reference.doc.canonical_bytes(),
            "trial {trial}"
        );
    }
    // Undo on empty history and redo on empty stack refuse by name.
    let mut ed = MeshEditor::new(sphere_fixture(500));
    assert!(
        ed.execute(&MeshCommand::Undo)
            .unwrap_err()
            .contains("MeshNothingToUndo")
    );
    assert!(
        ed.execute(&MeshCommand::Redo)
            .unwrap_err()
            .contains("MeshNothingToRedo")
    );
}

#[test]
fn grab_touched_set_bound_to_anchor() {
    // A Grab whose later samples wander far must not move
    // vertices near the wander point (SS3.6 anchor binding).
    let mut ed = MeshEditor::new(sphere_fixture(3000));
    let far_before = ed.doc.positions.clone();
    let s = Stroke::simple(
        Tool::Grab,
        vec![
            StrokeSample {
                pos: [1.0, 0.0, 0.0],
                radius: 0.2,
                strength: 1.0,
            },
            StrokeSample {
                pos: [-1.0, 0.0, 0.0],
                radius: 0.2,
                strength: 1.0,
            },
        ],
    );
    ed.execute(&MeshCommand::Sculpt(s)).unwrap();
    let far = far_before
        .iter()
        .enumerate()
        .min_by(|a, b| a.1[0].partial_cmp(&b.1[0]).unwrap())
        .unwrap()
        .0;
    assert_eq!(
        ed.doc.positions[far], far_before[far],
        "vertex at wander point must not move"
    );
}
