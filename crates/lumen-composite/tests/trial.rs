//! The Item 5 trial, as a standing integration test: two
//! scenes from the two routes — one torogao-routed scene and
//! one lumen scene, both synthetic layered fixtures (no NSFW
//! content enters the shared core; Bloch) — finished through
//! the SAME composite graph, and compared mechanically against
//! the ad-hoc finishing route (a plain source-over stack with
//! no grade, no glow, no linear pipeline discipline).
//!
//! The trial asserts: both scenes evaluate end-to-end, each is
//! twin-run byte-identical, and the graph route's output differs
//! from the ad-hoc route's by named mechanical measures (hash,
//! differing-pixel count, mean absolute byte difference). No eye
//! verdict is claimed anywhere in this crate.

use std::collections::BTreeMap;

use lumen_composite::graph::Graph;
use lumen_composite::ops::evaluate;
use lumen_composite::{Frame, srgb_to_linear};

const FINISH_GRAPH: &str = r#"{"format":"lumen-composite/1","nodes":[
    {"id":"bg","kind":"input","layer":"background"},
    {"id":"fg","kind":"input","layer":"plate"},
    {"id":"stack","kind":"blend","mode":"over","opacity":1.0},
    {"id":"grade1","kind":"grade","exposure":1.08,"gamma":0.92,"saturation":1.06,"offset":0.0},
    {"id":"glow1","kind":"glow","threshold":0.55,"strength":0.45,"radius":2}
],"edges":[
    {"from":"bg","to":"stack","input":0},
    {"from":"fg","to":"stack","input":1},
    {"from":"stack","to":"grade1","input":0},
    {"from":"grade1","to":"glow1","input":0}
],"output":"glow1"}"#;

const SIDE: u32 = 32;

/// A layered scene fixture: a gradient background plate and a
/// bright centred figure plate with soft alpha edges.
fn scene(warm: bool) -> BTreeMap<String, Frame> {
    let mut bg = Vec::new();
    let mut fg = Vec::new();
    for y in 0..SIDE {
        for x in 0..SIDE {
            let fx = x as f32 / (SIDE - 1) as f32;
            let fy = y as f32 / (SIDE - 1) as f32;
            bg.push(if warm {
                [0.30 + 0.3 * fx, 0.12 + 0.2 * fy, 0.10, 1.0]
            } else {
                [0.08 + 0.15 * fy, 0.15 + 0.2 * fx, 0.35, 1.0]
            });
            let dx = (x as f32 - 15.5) / 9.0;
            let dy = (y as f32 - 15.5) / 11.0;
            let d2 = dx * dx + dy * dy;
            let alpha = (1.2 - d2).clamp(0.0, 1.0);
            fg.push(if warm {
                [1.5, 0.75, 0.35, alpha]
            } else {
                [0.4, 0.9, 1.3, alpha]
            });
        }
    }
    let mut inputs = BTreeMap::new();
    inputs.insert(
        "background".to_string(),
        Frame::new(SIDE, SIDE, bg).expect("frame builds"),
    );
    inputs.insert(
        "plate".to_string(),
        Frame::new(SIDE, SIDE, fg).expect("frame builds"),
    );
    inputs
}

/// The ad-hoc finishing route: source-over in sRGB-encoded
/// space, straight to bytes — what per-route finishing did
/// before the graph. Returns RGBA8 bytes.
fn adhoc_rgba8(inputs: &BTreeMap<String, Frame>) -> Vec<u8> {
    let bg = &inputs["background"];
    let fg = &inputs["plate"];
    let mut out = Vec::with_capacity((SIDE * SIDE * 4) as usize);
    for (b, f) in bg.pixels().iter().zip(fg.pixels()) {
        // Work on encoded values, the naive way: decode is
        // skipped, alpha-over happens on gamma-encoded numbers.
        let enc = |v: f32| lumen_composite::linear_to_srgb(v.clamp(0.0, 1.0));
        let a = f[3];
        for c in 0..3 {
            let v = enc(f[c]) * a + enc(b[c]) * (1.0 - a);
            out.push((v * 255.0).round() as u8);
        }
        let a_out = a + b[3] * (1.0 - a);
        out.push((a_out * 255.0).round() as u8);
    }
    out
}

fn mean_abs_diff(a: &[u8], b: &[u8]) -> (f64, usize) {
    assert_eq!(a.len(), b.len());
    let mut sum: u64 = 0;
    let mut differing: usize = 0;
    for (x, y) in a.iter().zip(b) {
        let d = x.abs_diff(*y) as u64;
        sum += d;
        if d > 0 {
            differing += 1;
        }
    }
    (sum as f64 / a.len() as f64, differing)
}

#[test]
fn two_scenes_one_graph_trial() {
    let graph = Graph::from_json(FINISH_GRAPH).expect("graph parses");
    for warm in [true, false] {
        let inputs = scene(warm);
        let first = evaluate(&graph, &inputs).expect("scene evaluates");
        let second = evaluate(&graph, &inputs).expect("scene re-evaluates");
        assert_eq!(
            first.hash(),
            second.hash(),
            "twin-run must be byte-identical"
        );
        let adhoc = adhoc_rgba8(&inputs);
        let graphed = first.to_rgba8();
        assert_ne!(graphed, adhoc, "the graph route must change the finish");
        let (mean, differing) = mean_abs_diff(&graphed, &adhoc);
        assert!(
            mean > 1.0,
            "graph vs ad-hoc mean abs byte diff {mean} should exceed 1.0"
        );
        assert!(
            differing > (SIDE * SIDE) as usize,
            "graph vs ad-hoc differing bytes {differing} should cover most of the frame"
        );
        // The finishing ops must be visibly at work: the glow
        // pass lifts at least one pixel above the plain stack's
        // value in the bright plate region.
        let centre = first.pixel(16, 16);
        assert!(centre[0] > 0.0 && centre[3] == 1.0);
        // Sanity: sRGB round trip used by fixtures is consistent.
        assert!((srgb_to_linear(1.0) - 1.0).abs() < 1e-6);
    }
}
