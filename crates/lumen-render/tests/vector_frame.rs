//! The vector route through the render stage: a vector level
//! enters as a frame source and produces the same
//! `FrameBuffer` bytes `lumen-vector`'s own renderer produces
//! (the frame type is shared; the rasterization is the
//! vector crate's contract).

use lumen_render::vector::render_vector_level;
use lumen_vector::level::level_to_value;
use lumen_vector::{Stroke, StrokeKind, Style, VectorLevel, render};

#[test]
fn vector_level_renders_through_the_stage() {
    let styles = vec![Style {
        id: "ink".to_string(),
        color: [0.2, 0.3, 0.9, 1.0],
    }];
    let points = vec![[20.0, 20.0], [80.0, 20.0], [80.0, 80.0], [20.0, 80.0]];
    let n = points.len();
    let controls: Vec<[[f64; 2]; 2]> = (0..n)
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
        .collect();
    let strokes = vec![Stroke {
        style: "ink".to_string(),
        kind: StrokeKind::Fill,
        closed: true,
        points,
        controls,
        widths: None,
    }];
    let value = level_to_value("stage-square", [100.0, 100.0], &styles, &strokes);
    let level = VectorLevel::parse(&value.to_string()).expect("level parses");

    let via_stage = render_vector_level(&level, 120, 120, [0.0, 0.0, 0.0, 0.0])
        .expect("stage renders the vector level");
    let direct = render(&level, 120, 120, [0.0, 0.0, 0.0, 0.0]).expect("direct render");
    assert_eq!(via_stage.pixels(), direct.pixels());
    assert_eq!(via_stage.hash(), direct.hash());
    // The square's center is covered; a corner is not.
    assert_eq!(via_stage.pixel(60, 60)[3], 255);
    assert_eq!(via_stage.pixel(2, 2)[3], 0);
}
