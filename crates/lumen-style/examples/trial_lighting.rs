//! Trial for the style-table route (OpenToonz walk Item 9):
//! the Item 2 trial character, migrated to shared style
//! governance.
//!
//! The character's geometry is unchanged from the vector
//! trial — same strokes, same local palette (the "day"
//! values). What the migration adds is the layer above the
//! palette: a **studio style table** carrying the same five
//! style IDs. Three lighting states — day, dusk, night —
//! are then produced by editing the studio table alone and
//! re-governing the level. No stroke is repainted, because
//! no stroke carries a colour.
//!
//! The example verifies the trial mechanically: every pixel
//! that differs between the day and night renders must lie
//! inside the coverage of the styles whose values differ
//! (fur, fur_light, nose). Ink and glint are constant across
//! the states, so their coverage may not change.
//!
//! Usage: `trial_lighting <output-dir>`
//! Writes `character-day.png`, `character-dusk.png`,
//! `character-night.png` and prints the frame hashes, the
//! governed-style census, and the confinement result.

use std::path::{Path, PathBuf};

use lumen_style::{
    Resolver, Scope, StyleDef, StyleKind, StyleTable, govern_level, governed_ids, reference_count,
    table_to_value,
};
use lumen_vector::level::level_to_value;
use lumen_vector::{RenderedFrame, Stroke, StrokeKind, Style, VectorLevel, render};

const PAPER: [f32; 4] = [0.96, 0.94, 0.90, 1.0];
const WIDTH: u32 = 960;
const HEIGHT: u32 = 540;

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

/// The trial character, exactly as authored for the Item 2
/// vector trial: the migration source. Its local palette
/// holds the day values.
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

fn color_style(id: &str, rgba: [f64; 4]) -> StyleDef {
    StyleDef {
        id: id.to_string(),
        kind: StyleKind::Color {
            color: rgba,
            curve: None,
        },
    }
}

/// One lighting state as a studio table. The three states
/// differ ONLY in the fur / fur_light / nose values; ink
/// and glint are the same entries in every table.
fn lighting_state(name: &str, fur: [f64; 4], fur_light: [f64; 4], nose: [f64; 4]) -> StyleTable {
    let value = table_to_value(
        name,
        Scope::Studio,
        &[
            color_style("fur", fur),
            color_style("fur_light", fur_light),
            color_style("glint", [1.0, 1.0, 1.0, 1.0]),
            color_style("ink", [0.10, 0.11, 0.14, 1.0]),
            color_style("nose", nose),
        ],
    );
    let text = serde_json::to_string(&value).expect("authored value serializes");
    StyleTable::parse(&text).expect("authored table passes the validation gate")
}

/// Coverage mask of a set of styles at the trial size.
fn coverage_of(level: &VectorLevel, ids: &[&str]) -> Vec<bool> {
    let styles: Vec<Style> = level
        .styles
        .iter()
        .map(|style| Style {
            id: style.id.clone(),
            color: if ids.contains(&style.id.as_str()) {
                [1.0, 1.0, 1.0, 1.0]
            } else {
                [0.0, 0.0, 0.0, 0.0]
            },
        })
        .collect();
    let value = level_to_value(&level.name, level.canvas, &styles, &level.strokes);
    let masked = VectorLevel::parse(&serde_json::to_string(&value).unwrap()).unwrap();
    let frame = render(&masked, WIDTH, HEIGHT, [0.0, 0.0, 0.0, 0.0]).unwrap();
    frame
        .pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|px| px[3] > 0)
        .collect()
}

fn write_png(dir: &Path, name: &str, frame: &RenderedFrame) {
    let image = image::RgbaImage::from_raw(frame.width(), frame.height(), frame.pixels().to_vec())
        .expect("frame fits");
    image.save(dir.join(name)).expect("png writes");
}

fn main() {
    let dir = PathBuf::from(
        std::env::args()
            .nth(1)
            .expect("usage: trial_lighting <output-dir>"),
    );
    std::fs::create_dir_all(&dir).expect("output dir");
    let level = character();
    println!("level document hash: {}", level.document_hash());
    println!(
        "strokes: {}, styles: {}",
        level.strokes.len(),
        level.styles.len()
    );

    let states = [
        (
            "day",
            lighting_state(
                "trial-studio-day",
                [0.91, 0.58, 0.25, 1.0],
                [0.98, 0.86, 0.64, 1.0],
                [0.85, 0.38, 0.38, 1.0],
            ),
        ),
        (
            "dusk",
            lighting_state(
                "trial-studio-dusk",
                [0.80, 0.44, 0.20, 1.0],
                [0.96, 0.68, 0.42, 1.0],
                [0.78, 0.33, 0.33, 1.0],
            ),
        ),
        (
            "night",
            lighting_state(
                "trial-studio-night",
                [0.30, 0.34, 0.52, 1.0],
                [0.50, 0.56, 0.76, 1.0],
                [0.44, 0.29, 0.40, 1.0],
            ),
        ),
    ];

    let mut frames: Vec<(&str, RenderedFrame)> = Vec::new();
    for (name, table) in &states {
        let resolver = Resolver::new(None, Some(table));
        let governed = govern_level(&level, &resolver, 0).expect("governance applies");
        let frame = render(&governed, WIDTH, HEIGHT, PAPER).expect("state renders");
        println!(
            "{name}: table hash {}, frame hash {}",
            table.document_hash(),
            frame.hash()
        );
        write_png(&dir, &format!("character-{name}.png"), &frame);
        frames.push((name, frame));
    }

    // The migration census: every style of the character is
    // governed by the studio table, and each edit's reach is
    // a stroke count, not an impression.
    let day_resolver = Resolver::new(None, Some(&states[0].1));
    let governed = governed_ids(&level, &day_resolver);
    println!("governed style ids: {governed:?}");
    for id in &governed {
        println!(
            "  {id}: {} strokes recolor per edit",
            reference_count(&level, id)
        );
    }

    // Confinement: day vs night may differ only inside the
    // coverage of the styles whose values differ.
    let day = &frames[0].1;
    let night = &frames[2].1;
    let mask = coverage_of(&level, &["fur", "fur_light", "nose"]);
    let mut changed = 0usize;
    let mut outside = 0usize;
    for (i, covered) in mask.iter().enumerate() {
        let a = &day.pixels()[i * 4..i * 4 + 4];
        let b = &night.pixels()[i * 4..i * 4 + 4];
        if a != b {
            changed += 1;
            if !covered {
                outside += 1;
            }
        }
    }
    println!("day→night: {changed} pixels changed, {outside} outside the edited styles' coverage");
    assert_eq!(
        outside, 0,
        "the recolor must be confined to styled elements"
    );
    assert!(changed > 0, "the states must actually differ");
    println!("trial: PASS — three lighting states from table edits alone");
}
