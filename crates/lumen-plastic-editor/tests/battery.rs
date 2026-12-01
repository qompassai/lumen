//! The command-stack gate (editor command-stack standard §5):
//! execute/undo/redo round-trips on every command class,
//! composite-group undo as a single step, stack-viewer
//! read-back, redo-tail truncation, and refusal of a command
//! that would produce an invalid document.

use lumen_plastic::{Bone, Puppet, SourceBinding, VertexWeights, WeightEntry};
use lumen_plastic_editor::{
    Command, Editor, cmd_generate_grid, cmd_paint_rigidity, cmd_paint_weight, cmd_remove_bone,
    cmd_remove_vertex, cmd_set_angle_key, cmd_set_root_key,
};

fn source() -> SourceBinding {
    SourceBinding {
        asset_id: "battery/doc".to_string(),
        sha256: "b".repeat(64),
        width: 120,
        height: 120,
    }
}

fn bone(id: &str, parent: Option<u32>, head: [f64; 2]) -> Bone {
    Bone {
        id: id.to_string(),
        parent,
        rest_head: head,
        rest_angle: -std::f64::consts::FRAC_PI_2,
        length: 30.0,
        angle_min: -0.5,
        angle_max: 0.5,
    }
}

/// A base document: 2x2 grid (9 vertices), two bones, one
/// weighted vertex, one angle key.
fn base() -> Puppet {
    let mut ed = Editor::new(Puppet::blank("battery", source()));
    ed.execute(cmd_generate_grid(
        ed.document(),
        0.0,
        0.0,
        100.0,
        100.0,
        2,
        2,
    ))
    .unwrap();
    ed.execute(Command::AddBone {
        bone: bone("hips", None, [50.0, 90.0]),
    })
    .unwrap();
    ed.execute(Command::AddBone {
        bone: bone("chest", Some(0), [50.0, 50.0]),
    })
    .unwrap();
    ed.execute(cmd_paint_weight(ed.document(), 4, 1, 1.0).unwrap())
        .unwrap();
    ed.execute(cmd_set_angle_key(ed.document(), 1, 0, Some(0.1)))
        .unwrap();
    ed.document().clone()
}

fn roundtrip(base: &Puppet, command: Command) {
    let mut ed = Editor::new(base.clone());
    ed.execute(command).unwrap();
    let after = ed.document().clone();
    assert_ne!(&after, base, "command must change the document");
    assert!(ed.undo().unwrap());
    assert_eq!(
        ed.document(),
        base,
        "undo must restore the exact prior state"
    );
    assert!(ed.redo().unwrap());
    assert_eq!(
        ed.document(),
        &after,
        "redo must reproduce the post-execute state"
    );
}

#[test]
fn every_command_class_round_trips() {
    let doc = base();
    roundtrip(
        &doc,
        Command::SetName {
            before: "battery".to_string(),
            after: "renamed".to_string(),
        },
    );
    roundtrip(
        &doc,
        Command::SetSource {
            before: source(),
            after: SourceBinding {
                asset_id: "battery/other".to_string(),
                ..source()
            },
        },
    );
    roundtrip(&doc, cmd_generate_grid(&doc, 10.0, 10.0, 80.0, 80.0, 3, 3));
    roundtrip(&doc, Command::AddVertex { at: [25.0, 25.0] });
    roundtrip(&doc, cmd_remove_vertex(&doc, 0));
    roundtrip(
        &doc,
        Command::MoveVertex {
            index: 4,
            before: doc.mesh.vertices[4],
            after: [55.0, 45.0],
        },
    );
    roundtrip(&doc, Command::AddTriangle { tri: [0, 1, 3] });
    roundtrip(
        &doc,
        Command::RemoveTriangle {
            index: 0,
            tri: doc.mesh.triangles[0],
        },
    );
    roundtrip(
        &doc,
        Command::AddBone {
            bone: bone("head", Some(1), [50.0, 20.0]),
        },
    );
    roundtrip(&doc, cmd_remove_bone(&doc, 1));
    let mut rest = doc.bones[1].clone();
    let rest_before = rest.clone();
    rest.rest_head = [52.0, 48.0];
    roundtrip(
        &doc,
        Command::SetBoneRest {
            index: 1,
            before: rest_before,
            after: rest,
        },
    );
    roundtrip(
        &doc,
        Command::SetBoneLimits {
            index: 1,
            before: [-0.5, 0.5],
            after: [-0.25, 0.25],
        },
    );
    roundtrip(
        &doc,
        Command::SetBoneParent {
            index: 1,
            before: Some(0),
            after: None,
        },
    );
    roundtrip(&doc, cmd_paint_weight(&doc, 0, 0, 1.0).unwrap());
    roundtrip(
        &doc,
        Command::SetVertexWeights {
            vertex: 4,
            before: doc.weights[4].clone(),
            after: VertexWeights {
                entries: vec![
                    WeightEntry {
                        bone: 0,
                        weight: 0.5,
                    },
                    WeightEntry {
                        bone: 1,
                        weight: 0.5,
                    },
                ],
            },
        },
    );
    roundtrip(&doc, cmd_paint_rigidity(&doc, 0, 0.75));
    roundtrip(
        &doc,
        Command::PaintRigidityStroke {
            changes: vec![(0, 0.0, 0.5), (1, 0.0, 0.5), (2, 0.0, 0.5)],
        },
    );
    roundtrip(&doc, cmd_set_angle_key(&doc, 1, 12, Some(-0.2)));
    roundtrip(&doc, cmd_set_angle_key(&doc, 1, 0, None));
    roundtrip(&doc, cmd_set_root_key(&doc, 6, Some([0.0, -2.0])));
}

#[test]
fn composite_undoes_as_a_single_step() {
    let doc = base();
    let mut ed = Editor::new(doc.clone());
    ed.execute_group(
        "drag-and-repaint",
        vec![
            Command::MoveVertex {
                index: 4,
                before: doc.mesh.vertices[4],
                after: [60.0, 40.0],
            },
            cmd_paint_rigidity(&doc, 4, 0.3),
        ],
    )
    .unwrap();
    assert_eq!(ed.stack_view().len(), 1);
    assert_eq!(ed.stack_view()[0].name, "drag-and-repaint");
    assert!(ed.undo().unwrap());
    assert_eq!(ed.document(), &doc);
}

#[test]
fn stack_view_shows_names_and_cursor() {
    let doc = base();
    let mut ed = Editor::new(doc);
    ed.execute(cmd_set_root_key(ed.document(), 3, Some([1.0, 1.0])))
        .unwrap();
    ed.execute(cmd_set_root_key(ed.document(), 9, Some([2.0, 2.0])))
        .unwrap();
    assert!(ed.undo().unwrap());
    let view = ed.stack_view();
    assert_eq!(view.len(), 2);
    assert_eq!(view[0].name, "set-root-key");
    assert!(view[0].applied);
    assert!(!view[1].applied, "undone entry sits past the cursor");
}

#[test]
fn new_execute_truncates_the_redo_tail() {
    let doc = base();
    let mut ed = Editor::new(doc);
    ed.execute(cmd_set_root_key(ed.document(), 3, Some([1.0, 1.0])))
        .unwrap();
    assert!(ed.undo().unwrap());
    assert!(ed.can_redo());
    ed.execute(cmd_set_root_key(ed.document(), 4, Some([5.0, 5.0])))
        .unwrap();
    assert!(!ed.can_redo());
    assert_eq!(ed.stack_view().len(), 1);
}

#[test]
fn invalid_command_is_refused_and_document_untouched() {
    let doc = base();
    let mut ed = Editor::new(doc.clone());
    // Limits that exclude the rest offset 0 are invalid data.
    let err = ed
        .execute(Command::SetBoneLimits {
            index: 1,
            before: [-0.5, 0.5],
            after: [0.2, 0.4],
        })
        .unwrap_err();
    assert_eq!(err.code(), "PLASTIC-BONE-LIMITS");
    assert_eq!(ed.document(), &doc);
    assert!(ed.stack_view().is_empty());
}

#[test]
fn edit_clears_a_freeze() {
    let mut doc = base();
    doc.freeze().unwrap();
    assert!(doc.freeze.is_some());
    let mut ed = Editor::new(doc);
    ed.execute(cmd_set_root_key(ed.document(), 2, Some([0.0, 1.0])))
        .unwrap();
    assert!(
        ed.document().freeze.is_none(),
        "an edit must clear the freeze it invalidates"
    );
}
