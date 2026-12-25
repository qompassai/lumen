//! Digest-equivalence pinning (profile cure, 2026-12-25).
//!
//! Torogao's Phase 2 stack pins its incremental digest
//! byte-equal to the cold document hash after every command
//! class. Lumen's editor maintains its identity
//! incrementally too (cure C-1b) — and, since the profile
//! cure, a bone name->index cache — so the same pin applies
//! here, against lumen's own cold path: after every command
//! in a mixed sequence (authoring, undo, redo, and a state
//! save/load), the maintained hash must equal the hash
//! computed from content alone, and the canonical bytes
//! must be stable under a serialisation round-trip (which
//! is also what proves the never-serialised caches are not
//! part of the document identity).

use lumen_phase2::editor::{Editor, EditorCommand, EditorDoc};

/// The hash computed from content alone: a serialisation
/// round-trip drops the (never-serialised) caches, so the
/// clone's `hash()` takes the cold path.
fn cold_hash(doc: &EditorDoc) -> String {
    let text = serde_json::to_string(doc).expect("doc serialises");
    let cold: EditorDoc = serde_json::from_str(&text).expect("doc deserialises");
    assert_eq!(
        cold.canonical_bytes(),
        doc.canonical_bytes(),
        "canonical bytes are stable under a round-trip"
    );
    cold.hash()
}

fn assert_equivalent(ed: &Editor, step: &str) {
    assert_eq!(
        ed.doc.hash(),
        cold_hash(&ed.doc),
        "incremental digest equals the cold recomputation after {step}"
    );
}

#[test]
fn incremental_digest_matches_cold_after_every_command() {
    let mut ed = Editor::new();
    // A rig deep enough that the bone lookup cache is the
    // path under test: the painted bones sit at the end.
    for i in 0..300 {
        ed.execute(&EditorCommand::RigVariant {
            bone: format!("bone.{i}"),
            parent: Some("root".into()),
        })
        .expect("rig build");
    }
    assert_equivalent(&ed, "rig build");

    let steps: Vec<(&str, EditorCommand)> = vec![
        ("weight-paint late bone", EditorCommand::WeightPaint { vertex: 7, bone: "bone.299".into(), weight_milli: 500 }),
        ("weight-paint overwrite", EditorCommand::WeightPaint { vertex: 7, bone: "bone.299".into(), weight_milli: 900 }),
        ("gizmo late bone", EditorCommand::GizmoTransform { bone: "bone.299".into(), delta_milli: [10, 0, 0] }),
        ("corrective", EditorCommand::CorrectiveAuthor { pose: "reach".into(), channel: "arm".into(), delta_milli: 25 }),
        ("ik", EditorCommand::IkAuthor { name: "hand.ik".into(), target_milli: [1, 2, 3] }),
        ("blend-retime", EditorCommand::BlendRetime { track: 0, start_us: 50_000 }),
        ("rig append", EditorCommand::RigVariant { bone: "bone.late".into(), parent: Some("bone.299".into()) }),
        ("weight-paint appended bone", EditorCommand::WeightPaint { vertex: 9, bone: "bone.late".into(), weight_milli: 100 }),
        ("undo paint", EditorCommand::Undo),
        ("undo append", EditorCommand::Undo),
        ("redo append", EditorCommand::Redo),
        ("weight-paint redone bone", EditorCommand::WeightPaint { vertex: 11, bone: "bone.late".into(), weight_milli: 200 }),
        ("undo paint again", EditorCommand::Undo),
        ("undo append again", EditorCommand::Undo),
        ("undo retime", EditorCommand::Undo),
        ("redo retime", EditorCommand::Redo),
    ];
    for (name, cmd) in &steps {
        ed.execute(cmd).unwrap_or_else(|e| panic!("step {name} executes: {e}"));
        assert_equivalent(&ed, name);
    }

    // Cross-process continuity: a state save/load mid-stream
    // rebuilds both caches from content; the hash continues
    // to match the cold recomputation afterwards.
    let state = ed.save_state();
    let mut ed2 = Editor::load_state(&state).expect("state loads");
    assert_equivalent(&ed2, "state load");
    ed2.execute(&EditorCommand::WeightPaint { vertex: 13, bone: "bone.299".into(), weight_milli: 300 })
        .expect("paint after load");
    assert_equivalent(&ed2, "paint after load");
}

#[test]
fn bone_lookup_tracks_append_undo_redo() {
    let mut ed = Editor::new();
    ed.execute(&EditorCommand::RigVariant { bone: "bone.temp".into(), parent: Some("root".into()) })
        .expect("append");
    ed.execute(&EditorCommand::WeightPaint { vertex: 1, bone: "bone.temp".into(), weight_milli: 500 })
        .expect("paint on the appended bone");
    ed.execute(&EditorCommand::Undo).expect("undo the paint");
    ed.execute(&EditorCommand::Undo).expect("undo the append");
    let refused = ed.execute(&EditorCommand::WeightPaint {
        vertex: 2,
        bone: "bone.temp".into(),
        weight_milli: 500,
    });
    assert!(
        refused.expect_err("a popped bone refuses").starts_with("EditorUnknownBone"),
        "paint on a popped bone refuses by name"
    );
    ed.execute(&EditorCommand::Redo).expect("redo the append");
    ed.execute(&EditorCommand::WeightPaint { vertex: 3, bone: "bone.temp".into(), weight_milli: 500 })
        .expect("paint on the redone bone");
    assert_equivalent(&ed, "append/undo/redo cycle");
}

#[test]
fn bone_lookup_refusals_stay_by_name() {
    let mut ed = Editor::new();
    let dup = ed.execute(&EditorCommand::RigVariant { bone: "root".into(), parent: None });
    assert!(dup.expect_err("duplicate refuses").starts_with("EditorDuplicateBone"));
    let orphan = ed.execute(&EditorCommand::RigVariant {
        bone: "bone.orphan".into(),
        parent: Some("bone.absent".into()),
    });
    assert!(orphan.expect_err("unknown parent refuses").starts_with("EditorUnknownBone"));
    let ghost = ed.execute(&EditorCommand::GizmoTransform { bone: "bone.absent".into(), delta_milli: [1, 0, 0] });
    assert!(ghost.expect_err("unknown bone refuses").starts_with("EditorUnknownBone"));
    assert_equivalent(&ed, "refusals leave the document untouched");
}
