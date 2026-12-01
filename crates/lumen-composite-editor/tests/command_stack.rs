//! The editor gate battery (command-stack standard §5):
//! execute/undo/redo round-trips on every command class,
//! composite-group undo as a single step, stack-viewer
//! read-back, and a full hand-built graph that freezes and
//! evaluates identically to the same graph authored as data
//! (dual-usability parity, proven mechanically).

use std::collections::BTreeMap;

use lumen_composite::Frame;
use lumen_composite::graph::{BlendMode, Edge, Graph, MatteMode, Op};
use lumen_composite::ops::evaluate;
use lumen_composite_editor::{Command, Document, NodeData, Stack};

fn node(id: &str, op: Op) -> NodeData {
    NodeData {
        id: id.to_string(),
        op,
    }
}

fn build_graph_by_hand() -> (Document, Stack) {
    let mut doc = Document::empty();
    let mut stack = Stack::new();
    let mut run = |doc: &mut Document, command: Command| {
        stack.execute(doc, command).expect("command applies");
    };
    run(
        &mut doc,
        Command::AddNode {
            node: node(
                "bg",
                Op::Input {
                    layer: "background".into(),
                },
            ),
        },
    );
    run(
        &mut doc,
        Command::AddNode {
            node: node(
                "fg",
                Op::Input {
                    layer: "plate".into(),
                },
            ),
        },
    );
    run(
        &mut doc,
        Command::AddNode {
            node: node(
                "stack",
                Op::Blend {
                    mode: BlendMode::Over,
                    opacity: 1.0,
                },
            ),
        },
    );
    run(
        &mut doc,
        Command::AddNode {
            node: node(
                "grade1",
                Op::Grade {
                    exposure: 1.1,
                    gamma: 0.9,
                    saturation: 1.05,
                    offset: 0.0,
                },
            ),
        },
    );
    run(
        &mut doc,
        Command::ConnectEdge {
            edge: Edge {
                from: "bg".into(),
                to: "stack".into(),
                input: 0,
            },
        },
    );
    run(
        &mut doc,
        Command::ConnectEdge {
            edge: Edge {
                from: "fg".into(),
                to: "stack".into(),
                input: 1,
            },
        },
    );
    run(
        &mut doc,
        Command::ConnectEdge {
            edge: Edge {
                from: "stack".into(),
                to: "grade1".into(),
                input: 0,
            },
        },
    );
    run(
        &mut doc,
        Command::SetOutput {
            before: String::new(),
            after: "grade1".into(),
        },
    );
    (doc, stack)
}

#[test]
fn hand_built_graph_freezes_and_matches_data_authored() {
    let (doc, _stack) = build_graph_by_hand();
    let frozen = doc.freeze().expect("hand-built graph freezes");
    let data = Graph::from_json(
        r#"{"format":"lumen-composite/1","nodes":[
            {"id":"bg","kind":"input","layer":"background"},
            {"id":"fg","kind":"input","layer":"plate"},
            {"id":"stack","kind":"blend","mode":"over","opacity":1.0},
            {"id":"grade1","kind":"grade","exposure":1.1,"gamma":0.9,"saturation":1.05,"offset":0.0}
        ],"edges":[
            {"from":"bg","to":"stack","input":0},
            {"from":"fg","to":"stack","input":1},
            {"from":"stack","to":"grade1","input":0}
        ],"output":"grade1"}"#,
    )
    .expect("data-authored graph parses");
    assert_eq!(
        frozen, data,
        "hand and code authoring must produce the same graph"
    );
    // And both evaluate to the same frame.
    let mut inputs = BTreeMap::new();
    inputs.insert(
        "background".to_string(),
        Frame::filled(4, 4, [0.2, 0.3, 0.4, 1.0]).expect("frame"),
    );
    inputs.insert(
        "plate".to_string(),
        Frame::filled(4, 4, [1.2, 0.6, 0.2, 0.5]).expect("frame"),
    );
    let a = evaluate(&frozen, &inputs).expect("hand graph evaluates");
    let b = evaluate(&data, &inputs).expect("data graph evaluates");
    assert_eq!(a.hash(), b.hash());
}

#[test]
fn undo_redo_round_trip_restores_exact_states() {
    let (mut doc, mut stack) = build_graph_by_hand();
    let full = doc.clone();
    // Undo everything: the document returns to empty.
    while stack.undo(&mut doc).expect("undo works") {}
    assert_eq!(doc, Document::empty());
    // Redo everything: the exact built state returns.
    while stack.redo(&mut doc).expect("redo works") {}
    assert_eq!(doc, full);
    doc.freeze().expect("redone graph still freezes");
}

#[test]
fn composite_undoes_as_one_step() {
    let mut doc = Document::empty();
    let mut stack = Stack::new();
    let group = Command::Composite {
        label: "add-blur-stage".to_string(),
        commands: vec![
            Command::AddNode {
                node: node("blur1", Op::Blur { radius: 2 }),
            },
            Command::SetOutput {
                before: String::new(),
                after: "blur1".into(),
            },
        ],
    };
    stack.execute(&mut doc, group).expect("composite applies");
    assert_eq!(stack.executed_count(), 1, "a composite is one stack entry");
    assert!(stack.undo(&mut doc).expect("undo works"));
    assert_eq!(
        doc,
        Document::empty(),
        "one undo step removes the whole group"
    );
}

#[test]
fn replace_op_edits_every_parameter_and_undoes() {
    let mut doc = Document::empty();
    let mut stack = Stack::new();
    stack
        .execute(
            &mut doc,
            Command::AddNode {
                node: node(
                    "m",
                    Op::Matte {
                        mode: MatteMode::Luma,
                        target: [0.0, 1.0, 0.0],
                        tolerance: 0.1,
                        softness: 0.1,
                    },
                ),
            },
        )
        .expect("add applies");
    let edit = Command::replace_op(
        &doc,
        "m",
        Op::Matte {
            mode: MatteMode::Chroma,
            target: [0.2, 0.9, 0.1],
            tolerance: 0.25,
            softness: 0.05,
        },
    )
    .expect("replace builds");
    stack.execute(&mut doc, edit).expect("replace applies");
    assert_eq!(
        doc.nodes()[0].op,
        Op::Matte {
            mode: MatteMode::Chroma,
            target: [0.2, 0.9, 0.1],
            tolerance: 0.25,
            softness: 0.05,
        }
    );
    assert!(stack.undo(&mut doc).expect("undo works"));
    assert_eq!(
        doc.nodes()[0].op,
        Op::Matte {
            mode: MatteMode::Luma,
            target: [0.0, 1.0, 0.0],
            tolerance: 0.1,
            softness: 0.1,
        },
        "undo restores the exact before-op"
    );
}

#[test]
fn remove_node_captures_edges_and_undo_restores() {
    let (mut doc, mut stack) = build_graph_by_hand();
    let before = doc.clone();
    let remove = Command::remove_node(&doc, "stack").expect("remove builds");
    stack.execute(&mut doc, remove).expect("remove applies");
    assert_eq!(doc.nodes().len(), 3);
    assert!(doc.edges().is_empty(), "edges touching the node go with it");
    assert!(stack.undo(&mut doc).expect("undo works"));
    assert_eq!(doc, before, "undo restores node and edges exactly");
}

#[test]
fn refused_commands_change_nothing_and_are_not_pushed() {
    let mut doc = Document::empty();
    let mut stack = Stack::new();
    let dup = Command::AddNode {
        node: node("a", Op::Blur { radius: 1 }),
    };
    stack
        .execute(&mut doc, dup.clone())
        .expect("first add applies");
    let err = stack
        .execute(&mut doc, dup)
        .expect_err("duplicate must refuse");
    assert_eq!(err.code(), "duplicate_id");
    assert_eq!(stack.executed_count(), 1);
    assert_eq!(doc.nodes().len(), 1);
}

#[test]
fn stack_viewer_reads_back_names_and_cursor() {
    let (doc, stack) = build_graph_by_hand();
    let (names, cursor) = stack.view();
    assert_eq!(cursor, names.len());
    assert_eq!(cursor, 8);
    assert_eq!(names[0], "add-node");
    assert_eq!(names[7], "set-output");
    drop(doc);
}

#[test]
fn document_json_round_trip() {
    let (doc, _stack) = build_graph_by_hand();
    let text = doc.to_json().expect("serializes");
    let back = Document::from_json_lenient(&text).expect("reparses");
    assert_eq!(doc, back);
    // A frozen document's JSON is a valid composite graph.
    Graph::from_json(&text).expect("frozen JSON parses as a graph");
}
