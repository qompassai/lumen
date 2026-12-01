//! Trial for the autoinbetweening lane (OpenToonz walk
//! Item 7): two key drawings authored as vector data — a
//! face whose mouth flattens and whose arm lowers, plus a
//! tuft that exists only in key B — a run of in-betweens at
//! t = 0.25 / 0.5 / 0.75 with the tuft fading in, rendered
//! through the vector renderer.
//!
//! Usage: `cargo run --example trial -- <output-dir>`
//! Writes the key levels, the generated levels, the run
//! record (all canonical JSON), and PNG renders of every
//! level. The correspondence report and hashes print to
//! stdout; no eye verdict is claimed — the renders are
//! evidence.

use std::path::PathBuf;

use lumen_inbetween::{InbetweenParams, UnmatchedHandling, run};
use lumen_vector::canonical::to_canonical_json;
use lumen_vector::level::level_to_value;
use lumen_vector::{Stroke, StrokeKind, Style, VectorLevel, render};

fn straight_controls(points: &[[f64; 2]], closed: bool) -> Vec<[[f64; 2]; 2]> {
    let n = points.len();
    let segments = n - 1 + usize::from(closed);
    (0..segments)
        .map(|i| {
            let a = points[i % n];
            let b = points[(i + 1) % n];
            [
                [a[0] + (b[0] - a[0]) / 3.0, a[1] + (b[1] - a[1]) / 3.0],
                [
                    a[0] + 2.0 * (b[0] - a[0]) / 3.0,
                    a[1] + 2.0 * (b[1] - a[1]) / 3.0,
                ],
            ]
        })
        .collect()
}

fn stroke(style: &str, points: &[[f64; 2]], width: f64) -> Stroke {
    Stroke {
        style: style.to_string(),
        kind: StrokeKind::Stroke,
        closed: false,
        controls: straight_controls(points, false),
        points: points.to_vec(),
        widths: Some(vec![width; points.len()]),
    }
}

fn level(name: &str, styles: &[Style], strokes: &[Stroke]) -> VectorLevel {
    let value = level_to_value(name, [240.0, 240.0], styles, strokes);
    VectorLevel::parse(&to_canonical_json(&value)).expect("authored level parses")
}

fn head_stroke() -> Stroke {
    let points = vec![[120.0, 50.0], [175.0, 105.0], [120.0, 160.0], [65.0, 105.0]];
    let k = 55.0 * 0.5523;
    let controls = vec![
        [[120.0 + k, 50.0], [175.0, 105.0 - k]],
        [[175.0, 105.0 + k], [120.0 + k, 160.0]],
        [[120.0 - k, 160.0], [65.0, 105.0 + k]],
        [[65.0, 105.0 - k], [120.0 - k, 50.0]],
    ];
    Stroke {
        style: "ink".to_string(),
        kind: StrokeKind::Stroke,
        closed: true,
        controls,
        points,
        widths: Some(vec![4.5; 4]),
    }
}

fn keys() -> (VectorLevel, VectorLevel) {
    let ink = Style {
        id: "ink".to_string(),
        color: [0.08, 0.08, 0.1, 1.0],
    };
    let tuft_style = Style {
        id: "tuft".to_string(),
        color: [0.85, 0.25, 0.2, 1.0],
    };
    let mouth_a = Stroke {
        style: "ink".to_string(),
        kind: StrokeKind::Stroke,
        closed: false,
        points: vec![[98.0, 128.0], [120.0, 142.0], [142.0, 128.0]],
        controls: vec![
            [[106.0, 138.0], [113.0, 142.0]],
            [[127.0, 142.0], [134.0, 138.0]],
        ],
        widths: Some(vec![4.0; 3]),
    };
    let mouth_b = Stroke {
        style: "ink".to_string(),
        kind: StrokeKind::Stroke,
        closed: false,
        points: vec![[98.0, 134.0], [120.0, 137.0], [142.0, 134.0]],
        controls: vec![
            [[106.0, 136.0], [113.0, 137.0]],
            [[127.0, 137.0], [134.0, 136.0]],
        ],
        widths: Some(vec![4.0; 3]),
    };
    let build = |mouth: Stroke, forearm: Stroke| -> Vec<Stroke> {
        vec![
            head_stroke(),
            stroke("ink", &[[100.0, 100.0], [110.0, 100.0]], 4.0),
            stroke("ink", &[[130.0, 100.0], [140.0, 100.0]], 4.0),
            mouth,
            stroke("ink", &[[72.0, 196.0], [110.0, 186.0]], 8.0),
            forearm,
        ]
    };
    let a = level(
        "trial-face",
        std::slice::from_ref(&ink),
        &build(
            mouth_a,
            stroke("ink", &[[110.0, 186.0], [146.0, 156.0]], 8.0),
        ),
    );
    let mut b_strokes = build(
        mouth_b,
        stroke("ink", &[[110.0, 186.0], [150.0, 206.0]], 8.0),
    );
    b_strokes.push(stroke(
        "tuft",
        &[[128.0, 42.0], [136.0, 26.0], [144.0, 42.0]],
        3.0,
    ));
    let b = level("trial-face", &[ink, tuft_style], &b_strokes);
    (a, b)
}

fn write_png(level: &VectorLevel, path: &PathBuf) {
    let frame = render(level, 480, 480, [1.0, 1.0, 1.0, 1.0]).expect("render");
    let image = image::RgbaImage::from_raw(frame.width(), frame.height(), frame.pixels().to_vec())
        .expect("frame bytes form an image");
    image.save(path).expect("write png");
}

fn main() {
    let out_dir = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "trial-out".to_string()),
    );
    std::fs::create_dir_all(&out_dir).expect("create output dir");

    let (a, b) = keys();
    let params = InbetweenParams {
        unmatched: UnmatchedHandling::Fade,
        ..InbetweenParams::default()
    };
    let output = run(&a, &b, &[0.25, 0.5, 0.75], &params).expect("run generates");

    println!("correspondence:");
    for pair in &output.report.pairs {
        println!(
            "  pair a[{}] <-> b[{}] cost {:.4} path {}",
            pair.a_index,
            pair.b_index,
            pair.cost,
            pair.path.name()
        );
    }
    for unmatched in output
        .report
        .unmatched_a
        .iter()
        .chain(output.report.unmatched_b.iter())
    {
        println!(
            "  unmatched {}[{}] style {:?} reason {}",
            unmatched.side.name(),
            unmatched.index,
            unmatched.style,
            unmatched.reason.name()
        );
    }

    let write_level = |name: &str, level: &VectorLevel| {
        std::fs::write(
            out_dir.join(format!("{name}.json")),
            level.to_canonical_json(),
        )
        .expect("write level");
        write_png(level, &out_dir.join(format!("{name}.png")));
        println!("{name}: document_hash {}", level.document_hash());
    };
    write_level("key_a", &a);
    write_level("key_b", &b);
    for (index, level) in output.levels.iter().enumerate() {
        write_level(
            &format!("inbetween_{}", ["025", "050", "075"][index]),
            level,
        );
    }
    std::fs::write(out_dir.join("run_record.json"), &output.record_canonical)
        .expect("write run record");
    println!("run record hash: {}", output.record_hash);
    println!("artefacts in {}", out_dir.display());
}
