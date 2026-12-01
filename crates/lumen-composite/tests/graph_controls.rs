//! Structural controls (the verifier clause's planted errors):
//! an invalid graph must fail the freeze loudly, with the named
//! code — never a silent default. Plus the twin-run and
//! round-trip guarantees.

use std::collections::BTreeMap;

use lumen_composite::Frame;
use lumen_composite::graph::Graph;
use lumen_composite::ops::evaluate;

fn code_of(text: &str) -> &'static str {
    Graph::from_json(text)
        .expect_err("graph must be refused")
        .code()
}

#[test]
fn dangling_edge_from_missing_node_trips() {
    let code = code_of(
        r#"{"format":"lumen-composite/1","nodes":[
            {"id":"a","kind":"input","layer":"x"},
            {"id":"b","kind":"blur","radius":1}
        ],"edges":[{"from":"ghost","to":"b","input":0}],"output":"b"}"#,
    );
    assert_eq!(code, "dangling_edge");
}

#[test]
fn dangling_edge_to_missing_node_trips() {
    let code = code_of(
        r#"{"format":"lumen-composite/1","nodes":[
            {"id":"a","kind":"input","layer":"x"}
        ],"edges":[{"from":"a","to":"ghost","input":0}],"output":"a"}"#,
    );
    assert_eq!(code, "dangling_edge");
}

#[test]
fn unknown_op_trips() {
    let code = code_of(
        r#"{"format":"lumen-composite/1","nodes":[
            {"id":"a","kind":"input","layer":"x"},
            {"id":"b","kind":"sparkle_rain","radius":1}
        ],"edges":[{"from":"a","to":"b","input":0}],"output":"b"}"#,
    );
    assert_eq!(code, "unknown_op");
}

#[test]
fn cycle_trips() {
    let code = code_of(
        r#"{"format":"lumen-composite/1","nodes":[
            {"id":"a","kind":"blur","radius":1},
            {"id":"b","kind":"blur","radius":1}
        ],"edges":[
            {"from":"a","to":"b","input":0},
            {"from":"b","to":"a","input":0}
        ],"output":"a"}"#,
    );
    assert_eq!(code, "cycle");
}

#[test]
fn missing_slot_trips() {
    let code = code_of(
        r#"{"format":"lumen-composite/1","nodes":[
            {"id":"a","kind":"input","layer":"x"},
            {"id":"b","kind":"blend","mode":"over","opacity":1.0}
        ],"edges":[{"from":"a","to":"b","input":0}],"output":"b"}"#,
    );
    assert_eq!(code, "missing_slot");
}

#[test]
fn missing_output_trips() {
    let code = code_of(
        r#"{"format":"lumen-composite/1","nodes":[
            {"id":"a","kind":"input","layer":"x"}
        ],"edges":[],"output":"nope"}"#,
    );
    assert_eq!(code, "missing_output");
}

#[test]
fn wrong_format_trips() {
    let code = code_of(r#"{"format":"something-else/9","nodes":[],"edges":[],"output":"a"}"#);
    assert_eq!(code, "graph_format");
}

const TRIAL_GRAPH: &str = r#"{"format":"lumen-composite/1","nodes":[
    {"id":"bg","kind":"input","layer":"background"},
    {"id":"fg","kind":"input","layer":"plate"},
    {"id":"stack","kind":"blend","mode":"over","opacity":1.0},
    {"id":"grade1","kind":"grade","exposure":1.1,"gamma":0.9,"saturation":1.05,"offset":0.0},
    {"id":"glow1","kind":"glow","threshold":0.6,"strength":0.5,"radius":2},
    {"id":"grain1","kind":"grain","seed":7,"amount":0.02}
],"edges":[
    {"from":"bg","to":"stack","input":0},
    {"from":"fg","to":"stack","input":1},
    {"from":"stack","to":"grade1","input":0},
    {"from":"grade1","to":"glow1","input":0},
    {"from":"glow1","to":"grain1","input":0}
],"output":"grain1"}"#;

fn trial_inputs() -> BTreeMap<String, Frame> {
    let mut inputs = BTreeMap::new();
    let mut bg = Vec::new();
    let mut fg = Vec::new();
    for y in 0..16u32 {
        for x in 0..16u32 {
            bg.push([x as f32 / 15.0, y as f32 / 15.0, 0.25, 1.0]);
            let inside = (4..12).contains(&x) && (4..12).contains(&y);
            fg.push(if inside {
                [1.4, 0.8, 0.3, 1.0]
            } else {
                [0.0, 0.0, 0.0, 0.0]
            });
        }
    }
    inputs.insert(
        "background".to_string(),
        Frame::new(16, 16, bg).expect("frame builds"),
    );
    inputs.insert(
        "plate".to_string(),
        Frame::new(16, 16, fg).expect("frame builds"),
    );
    inputs
}

#[test]
fn twin_run_is_byte_identical() {
    let graph = Graph::from_json(TRIAL_GRAPH).expect("graph parses");
    let inputs = trial_inputs();
    let first = evaluate(&graph, &inputs).expect("first run");
    let second = evaluate(&graph, &inputs).expect("second run");
    assert_eq!(first.to_rgba8(), second.to_rgba8());
    assert_eq!(first.hash(), second.hash());
}

#[test]
fn json_round_trip_is_stable() {
    let graph = Graph::from_json(TRIAL_GRAPH).expect("graph parses");
    let text = graph.to_json().expect("serializes");
    let reparsed = Graph::from_json(&text).expect("reparses");
    assert_eq!(graph, reparsed);
    let inputs = trial_inputs();
    let a = evaluate(&graph, &inputs).expect("original evaluates");
    let b = evaluate(&reparsed, &inputs).expect("reparsed evaluates");
    assert_eq!(a.hash(), b.hash());
}

#[test]
fn missing_layer_is_a_typed_refusal() {
    let graph = Graph::from_json(TRIAL_GRAPH).expect("graph parses");
    let err = evaluate(&graph, &BTreeMap::new()).expect_err("must refuse");
    assert_eq!(err.code(), "missing_layer");
}
