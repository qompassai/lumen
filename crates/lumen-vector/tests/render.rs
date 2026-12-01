//! Renderer gates: twin-render byte identity (planted
//! control), known-geometry coverage, and the resolution-pair
//! crispness property stated as a mechanical measure.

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

fn diagonal_level() -> VectorLevel {
    // A filled diamond and one ink stroke: edges at several
    // angles, so the crispness measure has something to bite.
    let styles = vec![
        Style {
            id: "fur".to_string(),
            color: [0.9, 0.55, 0.2, 1.0],
        },
        Style {
            id: "ink".to_string(),
            color: [0.05, 0.05, 0.08, 1.0],
        },
    ];
    let diamond = vec![[50.0, 8.0], [92.0, 50.0], [50.0, 92.0], [8.0, 50.0]];
    let whisker = vec![[20.0, 62.0], [45.0, 58.0], [70.0, 64.0]];
    let strokes = vec![
        Stroke {
            style: "fur".to_string(),
            kind: StrokeKind::Fill,
            closed: true,
            controls: straight_controls(&diamond, true),
            points: diamond,
            widths: None,
        },
        Stroke {
            style: "ink".to_string(),
            kind: StrokeKind::Stroke,
            closed: false,
            controls: straight_controls(&whisker, false),
            points: whisker,
            widths: Some(vec![3.0, 2.0, 3.0]),
        },
    ];
    let value = level_to_value("diamond", [100.0, 100.0], &styles, &strokes);
    VectorLevel::parse(&serde_json::to_string(&value).expect("serializes"))
        .expect("authored level parses")
}

/// Mean horizontal gradient *energy* of the alpha channel —
/// the stated sharpness measure for the resolution pair.
/// Energy (squared gradient) is what separates a crisp edge
/// from a blurred one: a transition spread over k pixels
/// carries roughly 1/k the energy of the same transition in
/// one step, while plain gradient magnitude sums identically
/// for both and cannot tell them apart.
fn sharpness(rgba: &[u8], width: usize, height: usize) -> f64 {
    let mut total = 0f64;
    let mut count = 0usize;
    for y in 0..height {
        for x in 0..width - 1 {
            let a = rgba[(y * width + x) * 4 + 3] as f64;
            let b = rgba[(y * width + x + 1) * 4 + 3] as f64;
            total += (a - b) * (a - b);
            count += 1;
        }
    }
    total / count as f64
}

/// Bilinear upscale — how a raster image actually reaches a
/// larger canvas on the raster route.
fn bilinear_upscale(src: &[u8], sw: usize, sh: usize, dw: usize, dh: usize) -> Vec<u8> {
    let mut out = vec![0u8; dw * dh * 4];
    for y in 0..dh {
        for x in 0..dw {
            let gx = (x as f64 + 0.5) * sw as f64 / dw as f64 - 0.5;
            let gy = (y as f64 + 0.5) * sh as f64 / dh as f64 - 0.5;
            let x0 = gx.floor().max(0.0) as usize;
            let y0 = gy.floor().max(0.0) as usize;
            let x1 = (x0 + 1).min(sw - 1);
            let y1 = (y0 + 1).min(sh - 1);
            let fx = (gx - x0 as f64).clamp(0.0, 1.0);
            let fy = (gy - y0 as f64).clamp(0.0, 1.0);
            for c in 0..4 {
                let p = |xx: usize, yy: usize| src[(yy * sw + xx) * 4 + c] as f64;
                let top = p(x0, y0) + (p(x1, y0) - p(x0, y0)) * fx;
                let bottom = p(x0, y1) + (p(x1, y1) - p(x0, y1)) * fx;
                out[(y * dw + x) * 4 + c] = (top + (bottom - top) * fy).round() as u8;
            }
        }
    }
    out
}

#[test]
fn twin_render_is_byte_identical() {
    // PLANTED CONTROL: the same level rendered twice must
    // produce the same bytes and the same frame hash.
    let level = diagonal_level();
    let a = render(&level, 200, 200, [0.0, 0.0, 0.0, 0.0]).expect("renders");
    let b = render(&level, 200, 200, [0.0, 0.0, 0.0, 0.0]).expect("renders");
    assert_eq!(a.pixels(), b.pixels());
    assert_eq!(a.hash(), b.hash());
}

#[test]
fn known_geometry_coverage() {
    let level = diagonal_level();
    let frame = render(&level, 100, 100, [0.0, 0.0, 0.0, 0.0]).expect("renders");
    // Diamond center is deep inside the fill: full fur color
    // (within one quantization step per channel).
    let center = frame.pixel(50, 50);
    for (got, want) in center.iter().zip([230i32, 140, 51, 255]) {
        assert!((*got as i32 - want).abs() <= 1, "center pixel {center:?}");
    }
    // Corners are outside every stroke: untouched background.
    assert_eq!(frame.pixel(2, 2), [0, 0, 0, 0]);
    assert_eq!(frame.pixel(97, 97), [0, 0, 0, 0]);
}

#[test]
fn resolution_pair_keeps_edges_crisp() {
    // The resolution-independence property, stated
    // mechanically: the native-resolution render's edges are
    // sharper than a quarter-resolution render upscaled
    // nearest-neighbour to the same size (the raster route's
    // behaviour), and a 4x render downsampled back agrees
    // with the native render to within AA tolerance.
    let level = diagonal_level();
    let native = render(&level, 200, 200, [0.0, 0.0, 0.0, 0.0]).expect("renders");
    let small = render(&level, 50, 50, [0.0, 0.0, 0.0, 0.0]).expect("renders");
    let upscaled = bilinear_upscale(small.pixels(), 50, 50, 200, 200);
    let native_sharp = sharpness(native.pixels(), 200, 200);
    let upscaled_sharp = sharpness(&upscaled, 200, 200);
    assert!(
        native_sharp > upscaled_sharp * 1.5,
        "native sharpness {native_sharp:.3} must clearly exceed upscaled {upscaled_sharp:.3}"
    );

    let big = render(&level, 800, 800, [0.0, 0.0, 0.0, 0.0]).expect("renders");
    let mut max_diff = 0u32;
    let mut total_diff = 0f64;
    for y in 0..200usize {
        for x in 0..200usize {
            // Box-average the corresponding 4x4 block of the
            // 800px render and compare with the native pixel.
            let mut acc = [0f64; 4];
            for by in 0..4usize {
                for bx in 0..4usize {
                    let p = big.pixel((x * 4 + bx) as u32, (y * 4 + by) as u32);
                    for c in 0..4 {
                        acc[c] += p[c] as f64;
                    }
                }
            }
            let native_px = native.pixel(x as u32, y as u32);
            for c in 0..4 {
                let diff = (acc[c] / 16.0 - native_px[c] as f64).abs();
                total_diff += diff;
                max_diff = max_diff.max(diff as u32);
            }
        }
    }
    let mean_diff = total_diff / (200.0 * 200.0 * 4.0);
    assert!(
        mean_diff < 4.0,
        "4x-downsampled render must agree with native render (mean diff {mean_diff:.3}, max {max_diff})"
    );
}
