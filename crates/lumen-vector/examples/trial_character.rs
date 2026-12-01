//! Trial for the vector-medium route (OpenToonz walk Item 2):
//! one character authored purely as vector data — there is
//! no stroke editor yet, so the drawing is code — rendered at
//! 1080p and 4K, and set against the raster route's equivalent
//! (a quarter-resolution render upscaled to the same canvas).
//!
//! Usage: `trial_character <output-dir>`
//! Writes `character-1080p.png`, `character-4k.png`,
//! `character-raster-equiv-1080p.png` and prints the frame
//! hashes plus the stated crispness measure (mean horizontal
//! gradient energy of luminance) for each.

use std::path::{Path, PathBuf};

use lumen_vector::level::level_to_value;
use lumen_vector::{Stroke, StrokeKind, Style, VectorLevel, render};

const PAPER: [f32; 4] = [0.96, 0.94, 0.90, 1.0];

fn straight(points: &[[f64; 2]], closed: bool) -> Vec<[[f64; 2]; 2]> {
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

/// A closed ellipse as four cubic segments (kappa approx).
fn ellipse(cx: f64, cy: f64, rx: f64, ry: f64) -> (Vec<[f64; 2]>, Vec<[[f64; 2]; 2]>) {
    let kx = rx * 0.552_284_749_8;
    let ky = ry * 0.552_284_749_8;
    let points = vec![[cx, cy - ry], [cx + rx, cy], [cx, cy + ry], [cx - rx, cy]];
    let controls = vec![
        [[cx + kx, cy - ry], [cx + rx, cy - ky]],
        [[cx + rx, cy + ky], [cx + kx, cy + ry]],
        [[cx - kx, cy + ry], [cx - rx, cy + ky]],
        [[cx - rx, cy - ky], [cx - kx, cy - ry]],
    ];
    (points, controls)
}

fn fill(style: &str, points: Vec<[f64; 2]>, controls: Vec<[[f64; 2]; 2]>) -> Stroke {
    Stroke {
        style: style.to_string(),
        kind: StrokeKind::Fill,
        closed: true,
        points,
        controls,
        widths: None,
    }
}

fn ink_path(
    style: &str,
    points: Vec<[f64; 2]>,
    controls: Vec<[[f64; 2]; 2]>,
    width: f64,
    closed: bool,
) -> Stroke {
    let widths = points.iter().map(|_| width).collect();
    Stroke {
        style: style.to_string(),
        kind: StrokeKind::Stroke,
        closed,
        points,
        controls,
        widths: Some(widths),
    }
}

fn character() -> VectorLevel {
    let styles = vec![
        Style {
            id: "fur".to_string(),
            color: [0.91, 0.58, 0.25, 1.0],
        },
        Style {
            id: "fur_light".to_string(),
            color: [0.98, 0.86, 0.64, 1.0],
        },
        Style {
            id: "glint".to_string(),
            color: [1.0, 1.0, 1.0, 1.0],
        },
        Style {
            id: "ink".to_string(),
            color: [0.10, 0.11, 0.14, 1.0],
        },
        Style {
            id: "nose".to_string(),
            color: [0.85, 0.38, 0.38, 1.0],
        },
    ];
    let mut strokes: Vec<Stroke> = Vec::new();

    // Ears (behind the head), then inner ears.
    let ear_l = vec![[620.0, 430.0], [760.0, 170.0], [890.0, 400.0]];
    let ear_r = vec![[1300.0, 430.0], [1160.0, 170.0], [1030.0, 400.0]];
    strokes.push(fill("fur", ear_l.clone(), straight(&ear_l, true)));
    strokes.push(fill("fur", ear_r.clone(), straight(&ear_r, true)));
    let inner_l = vec![[680.0, 390.0], [765.0, 245.0], [835.0, 380.0]];
    let inner_r = vec![[1240.0, 390.0], [1155.0, 245.0], [1085.0, 380.0]];
    strokes.push(fill("fur_light", inner_l.clone(), straight(&inner_l, true)));
    strokes.push(fill("fur_light", inner_r.clone(), straight(&inner_r, true)));

    // Head: filled ellipse + ink outline on the same spline.
    let (head_points, head_controls) = ellipse(960.0, 560.0, 335.0, 330.0);
    strokes.push(fill("fur", head_points.clone(), head_controls.clone()));
    strokes.push(ink_path("ink", head_points, head_controls, 15.0, true));
    for ear in [&ear_l, &ear_r] {
        strokes.push(ink_path(
            "ink",
            ear.clone(),
            straight(ear, true),
            13.0,
            true,
        ));
    }

    // Muzzle.
    let (muzzle_points, muzzle_controls) = ellipse(960.0, 690.0, 175.0, 112.0);
    strokes.push(fill("fur_light", muzzle_points, muzzle_controls));

    // Eyes + glints.
    for cx in [828.0, 1092.0] {
        let (eye_points, eye_controls) = ellipse(cx, 505.0, 47.0, 72.0);
        strokes.push(fill("ink", eye_points, eye_controls));
        let (glint_points, glint_controls) = ellipse(cx - 15.0, 478.0, 14.0, 20.0);
        strokes.push(fill("glint", glint_points, glint_controls));
    }

    // Nose + mouth.
    let nose = vec![[922.0, 602.0], [998.0, 602.0], [960.0, 650.0]];
    strokes.push(fill("nose", nose.clone(), straight(&nose, true)));
    let mouth = vec![[898.0, 700.0], [960.0, 724.0], [1022.0, 700.0]];
    let mouth_controls = vec![
        [[928.0, 724.0], [938.0, 726.0]],
        [[982.0, 726.0], [992.0, 724.0]],
    ];
    strokes.push(ink_path("ink", mouth, mouth_controls, 10.0, false));

    // Whiskers: three per side, gently curved.
    for (from, to) in [
        ([712.0, 636.0], [428.0, 596.0]),
        ([706.0, 690.0], [436.0, 700.0]),
        ([716.0, 744.0], [472.0, 800.0]),
        ([1208.0, 636.0], [1492.0, 596.0]),
        ([1214.0, 690.0], [1484.0, 700.0]),
        ([1204.0, 744.0], [1448.0, 800.0]),
    ] {
        let mid = [(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0 - 12.0];
        let points = vec![from, mid, to];
        let controls = vec![
            [
                [
                    from[0] + (mid[0] - from[0]) / 3.0,
                    from[1] + (mid[1] - from[1]) / 3.0,
                ],
                [
                    from[0] + 2.0 * (mid[0] - from[0]) / 3.0,
                    from[1] + 2.0 * (mid[1] - from[1]) / 3.0,
                ],
            ],
            [
                [
                    mid[0] + (to[0] - mid[0]) / 3.0,
                    mid[1] + (to[1] - mid[1]) / 3.0,
                ],
                [
                    mid[0] + 2.0 * (to[0] - mid[0]) / 3.0,
                    mid[1] + 2.0 * (to[1] - mid[1]) / 3.0,
                ],
            ],
        ];
        strokes.push(ink_path("ink", points, controls, 8.0, false));
    }

    let value = level_to_value("trial-cat", [1920.0, 1080.0], &styles, &strokes);
    let text = serde_json::to_string(&value).expect("authored value serializes");
    VectorLevel::parse(&text).expect("authored level passes the validation gate")
}

fn luminance_sharpness(rgba: &[u8], width: usize, height: usize) -> f64 {
    let lum = |x: usize, y: usize| -> f64 {
        let i = (y * width + x) * 4;
        0.2126 * rgba[i] as f64 + 0.7152 * rgba[i + 1] as f64 + 0.0722 * rgba[i + 2] as f64
    };
    let mut total = 0f64;
    let mut count = 0usize;
    for y in 0..height {
        for x in 0..width - 1 {
            let d = lum(x, y) - lum(x + 1, y);
            total += d * d;
            count += 1;
        }
    }
    total / count as f64
}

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

fn write_png(dir: &Path, name: &str, rgba: &[u8], width: u32, height: u32) {
    let image = image::RgbaImage::from_raw(width, height, rgba.to_vec()).expect("frame fits");
    image.save(dir.join(name)).expect("png writes");
}

fn main() {
    let dir = PathBuf::from(
        std::env::args()
            .nth(1)
            .expect("usage: trial_character <output-dir>"),
    );
    std::fs::create_dir_all(&dir).expect("output dir");
    let level = character();
    println!("level document hash: {}", level.document_hash());
    println!(
        "strokes: {}, styles: {}",
        level.strokes.len(),
        level.styles.len()
    );

    let hd = render(&level, 1920, 1080, PAPER).expect("1080p renders");
    println!("1080p frame hash: {}", hd.hash());
    println!(
        "1080p luminance sharpness: {:.2}",
        luminance_sharpness(hd.pixels(), 1920, 1080)
    );
    write_png(&dir, "character-1080p.png", hd.pixels(), 1920, 1080);

    let uhd = render(&level, 3840, 2160, PAPER).expect("4K renders");
    println!("4K frame hash: {}", uhd.hash());
    println!(
        "4K luminance sharpness: {:.2}",
        luminance_sharpness(uhd.pixels(), 3840, 2160)
    );
    write_png(&dir, "character-4k.png", uhd.pixels(), 3840, 2160);

    // The raster route's equivalent: the drawing baked at
    // quarter resolution, upscaled to the same canvas.
    let quarter = render(&level, 480, 270, PAPER).expect("quarter renders");
    let raster_equiv = bilinear_upscale(quarter.pixels(), 480, 270, 1920, 1080);
    println!(
        "raster-equivalent 1080p luminance sharpness: {:.2}",
        luminance_sharpness(&raster_equiv, 1920, 1080)
    );
    write_png(
        &dir,
        "character-raster-equiv-1080p.png",
        &raster_equiv,
        1920,
        1080,
    );
}
