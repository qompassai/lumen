//! Per-op reference tests: each op is checked against an
//! independently written computation of its documented
//! definition, on small frames where the expected values are
//! derived in the test itself.

use std::collections::BTreeMap;

use lumen_composite::Frame;
use lumen_composite::graph::{Graph, Op};
use lumen_composite::ops::evaluate;

fn run_single(op_json: &str, layer: &str, frame: Frame) -> Frame {
    let text = format!(
        r#"{{"format":"lumen-composite/1","nodes":[
            {{"id":"src","kind":"input","layer":"{layer}"}},
            {{"id":"op",{op_json}}}
        ],"edges":[{{"from":"src","to":"op","input":0}}],"output":"op"}}"#
    );
    let graph = Graph::from_json(&text).expect("graph parses");
    let mut inputs = BTreeMap::new();
    inputs.insert(layer.to_string(), frame);
    evaluate(&graph, &inputs).expect("evaluation succeeds")
}

fn solid(w: u32, h: u32, px: [f32; 4]) -> Frame {
    Frame::filled(w, h, px).expect("frame builds")
}

fn assert_px(actual: [f32; 4], expected: [f32; 4], what: &str) {
    for c in 0..4 {
        assert!(
            (actual[c] - expected[c]).abs() < 1e-6,
            "{what}: channel {c}: {} != {}",
            actual[c],
            expected[c]
        );
    }
}

#[test]
fn grade_matches_reference() {
    // exposure 2, offset 0.1, saturation 0.5, gamma exponent 1.
    let out = run_single(
        r#""kind":"grade","exposure":2.0,"gamma":1.0,"saturation":0.5,"offset":0.1"#,
        "a",
        solid(1, 1, [0.2, 0.4, 0.6, 0.9]),
    );
    let rgb = [0.2 * 2.0 + 0.1, 0.4 * 2.0 + 0.1, 0.6 * 2.0 + 0.1];
    let grey = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
    let expected = [
        grey + (rgb[0] - grey) * 0.5,
        grey + (rgb[1] - grey) * 0.5,
        grey + (rgb[2] - grey) * 0.5,
        0.9,
    ];
    assert_px(out.pixel(0, 0), expected, "grade");
}

#[test]
fn blur_matches_reference() {
    // 3x1 impulse, radius 1: every output is the clamped mean of
    // the three texels = (0 + 1 + 0)/3 in red.
    let frame = Frame::new(
        3,
        1,
        vec![
            [0.0, 0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0, 1.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
    )
    .expect("frame builds");
    let out = run_single(r#""kind":"blur","radius":1"#, "a", frame);
    for x in 0..3 {
        assert_px(out.pixel(x, 0), [1.0 / 3.0, 0.0, 0.0, 1.0], "blur");
    }
}

#[test]
fn glow_matches_reference() {
    // Single bright texel 2.0, threshold 0.5, strength 1, radius
    // 0: bright-pass is 1.5 at that texel, added back -> 3.5.
    let out = run_single(
        r#""kind":"glow","threshold":0.5,"strength":1.0,"radius":0"#,
        "a",
        solid(1, 1, [2.0, 0.25, 0.0, 1.0]),
    );
    assert_px(out.pixel(0, 0), [3.5, 0.25, 0.0, 1.0], "glow");
}

#[test]
fn matte_chroma_matches_reference() {
    // Target red; a pure-red pixel keys to 0, a distant pixel
    // (distance sqrt(2) > tolerance 0.1 + softness 0.1) keys to 1.
    let frame =
        Frame::new(2, 1, vec![[1.0, 0.0, 0.0, 0.7], [0.0, 0.0, 1.0, 0.7]]).expect("frame builds");
    let out = run_single(
        r#""kind":"matte","mode":"chroma","target":[1.0,0.0,0.0],"tolerance":0.1,"softness":0.1"#,
        "a",
        frame,
    );
    assert_px(out.pixel(0, 0), [1.0, 0.0, 0.0, 0.0], "matte keyed-out");
    assert_px(out.pixel(1, 0), [0.0, 0.0, 1.0, 1.0], "matte kept");
}

#[test]
fn grain_is_seeded_and_repeatable() {
    let frame = solid(4, 4, [0.5, 0.5, 0.5, 1.0]);
    let a = run_single(
        r#""kind":"grain","seed":42,"amount":0.2"#,
        "a",
        frame.clone(),
    );
    let b = run_single(
        r#""kind":"grain","seed":42,"amount":0.2"#,
        "a",
        frame.clone(),
    );
    let c = run_single(r#""kind":"grain","seed":43,"amount":0.2"#, "a", frame);
    assert_eq!(a, b, "same seed must reproduce the same grain");
    assert_ne!(a, c, "a different seed must change the grain");
    // Noise stays inside [-0.5, 0.5) * amount around the base.
    for px in a.pixels() {
        assert!((px[0] - 0.5).abs() <= 0.1 + 1e-6);
        assert_eq!(px[3], 1.0, "grain never touches alpha");
    }
}

#[test]
fn blend_multiply_matches_reference() {
    let text = r#"{"format":"lumen-composite/1","nodes":[
        {"id":"base","kind":"input","layer":"base"},
        {"id":"layer","kind":"input","layer":"layer"},
        {"id":"op","kind":"blend","mode":"multiply","opacity":1.0}
    ],"edges":[
        {"from":"base","to":"op","input":0},
        {"from":"layer","to":"op","input":1}
    ],"output":"op"}"#;
    let graph = Graph::from_json(text).expect("graph parses");
    let mut inputs = BTreeMap::new();
    inputs.insert("base".to_string(), solid(1, 1, [0.5, 0.25, 1.0, 1.0]));
    inputs.insert("layer".to_string(), solid(1, 1, [0.5, 0.5, 0.5, 1.0]));
    let out = evaluate(&graph, &inputs).expect("evaluation succeeds");
    // a = 1: out = base * layer per channel; alpha 1.
    assert_px(out.pixel(0, 0), [0.25, 0.125, 0.5, 1.0], "blend multiply");
}

#[test]
fn bokeh_zero_radius_is_identity_rgb() {
    let text = r#"{"format":"lumen-composite/1","nodes":[
        {"id":"img","kind":"input","layer":"img"},
        {"id":"dep","kind":"input","layer":"dep"},
        {"id":"op","kind":"bokeh","focus_depth":0.5,"coefficient":4.0,"max_radius":3.0}
    ],"edges":[
        {"from":"img","to":"op","input":0},
        {"from":"dep","to":"op","input":1}
    ],"output":"op"}"#;
    let graph = Graph::from_json(text).expect("graph parses");
    let img = Frame::new(
        2,
        2,
        vec![
            [0.1, 0.2, 0.3, 0.8],
            [0.4, 0.5, 0.6, 0.8],
            [0.7, 0.8, 0.9, 0.8],
            [1.0, 0.0, 0.5, 0.8],
        ],
    )
    .expect("frame builds");
    let mut inputs = BTreeMap::new();
    inputs.insert("img".to_string(), img.clone());
    inputs.insert("dep".to_string(), solid(2, 2, [0.5, 0.0, 0.0, 1.0]));
    let out = evaluate(&graph, &inputs).expect("evaluation succeeds");
    // Depth == focus everywhere: radius 0, all taps are the
    // centre, so RGB is the centre colour (to float rounding —
    // nine identical taps summed and divided by 9 can drift one
    // ulp) and alpha is exactly the centre alpha.
    for (actual, expected) in out.pixels().iter().zip(img.pixels()) {
        for c in 0..3 {
            assert!((actual[c] - expected[c]).abs() < 1e-6);
        }
        assert_eq!(actual[3], expected[3]);
    }
}

#[test]
fn warp_zero_strength_is_identity() {
    let text = r#"{"format":"lumen-composite/1","nodes":[
        {"id":"img","kind":"input","layer":"img"},
        {"id":"off","kind":"input","layer":"off"},
        {"id":"op","kind":"warp","strength":0.0}
    ],"edges":[
        {"from":"img","to":"op","input":0},
        {"from":"off","to":"op","input":1}
    ],"output":"op"}"#;
    let graph = Graph::from_json(text).expect("graph parses");
    let img =
        Frame::new(2, 1, vec![[0.25, 0.5, 0.75, 1.0], [0.9, 0.8, 0.7, 1.0]]).expect("frame builds");
    let mut inputs = BTreeMap::new();
    inputs.insert("img".to_string(), img.clone());
    inputs.insert("off".to_string(), solid(2, 1, [0.9, 0.1, 0.0, 1.0]));
    let out = evaluate(&graph, &inputs).expect("evaluation succeeds");
    assert_eq!(out, img);
}

#[test]
fn key_mix_matches_reference() {
    let text = r#"{"format":"lumen-composite/1","nodes":[
        {"id":"fg","kind":"input","layer":"fg"},
        {"id":"bg","kind":"input","layer":"bg"},
        {"id":"m","kind":"input","layer":"m"},
        {"id":"op","kind":"key_mix"}
    ],"edges":[
        {"from":"fg","to":"op","input":0},
        {"from":"bg","to":"op","input":1},
        {"from":"m","to":"op","input":2}
    ],"output":"op"}"#;
    let graph = Graph::from_json(text).expect("graph parses");
    let mut inputs = BTreeMap::new();
    inputs.insert("fg".to_string(), solid(1, 1, [1.0, 0.0, 0.0, 1.0]));
    inputs.insert("bg".to_string(), solid(1, 1, [0.0, 0.0, 1.0, 1.0]));
    inputs.insert("m".to_string(), solid(1, 1, [0.0, 0.0, 0.0, 0.25]));
    let out = evaluate(&graph, &inputs).expect("evaluation succeeds");
    assert_px(out.pixel(0, 0), [0.25, 0.0, 0.75, 1.0], "key_mix");
}

#[test]
fn op_kinds_are_the_curated_ten() {
    let kinds = [
        Op::Input { layer: "x".into() }.kind(),
        Op::Blend {
            mode: lumen_composite::graph::BlendMode::Over,
            opacity: 1.0,
        }
        .kind(),
        Op::Grade {
            exposure: 1.0,
            gamma: 1.0,
            saturation: 1.0,
            offset: 0.0,
        }
        .kind(),
        Op::Blur { radius: 1 }.kind(),
        Op::Glow {
            threshold: 0.0,
            strength: 1.0,
            radius: 1,
        }
        .kind(),
        Op::Bokeh {
            focus_depth: 0.0,
            coefficient: 1.0,
            max_radius: 1.0,
        }
        .kind(),
        Op::Warp { strength: 1.0 }.kind(),
        Op::Matte {
            mode: lumen_composite::graph::MatteMode::Luma,
            target: [0.0; 3],
            tolerance: 0.0,
            softness: 0.0,
        }
        .kind(),
        Op::KeyMix.kind(),
        Op::Grain {
            seed: 0,
            amount: 0.0,
        }
        .kind(),
    ];
    assert_eq!(
        kinds,
        [
            "input", "blend", "grade", "blur", "glow", "bokeh", "warp", "matte", "key_mix", "grain"
        ]
    );
}
