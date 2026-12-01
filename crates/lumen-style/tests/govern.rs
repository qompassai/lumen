//! Gates for style governance over `lumen-vector` levels:
//! the recolor trial in miniature. One style edit must
//! recolor exactly the elements that reference the style —
//! verified mechanically by render diffs confined to the
//! edited style's coverage — and nothing else in the level
//! may move: the governed level's strokes are byte-identical
//! to the source level's strokes.

use lumen_style::{
    Resolver, Scope, StyleDef, StyleKind, StyleTable, govern_level, governed_ids, reference_count,
    table_to_value,
};
use lumen_vector::level::level_to_value;
use lumen_vector::{RenderedFrame, Stroke, StrokeKind, Style, VectorLevel, render};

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

fn fill_square(style: &str, x0: f64, y0: f64, x1: f64, y1: f64) -> Stroke {
    let points = vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
    Stroke {
        style: style.to_string(),
        kind: StrokeKind::Fill,
        closed: true,
        controls: straight(&points, true),
        points,
        widths: None,
    }
}

/// A two-element level: a `fur` square and an `ink` square,
/// disjoint, each fully inside the canvas.
fn two_element_level() -> VectorLevel {
    let styles = vec![
        Style {
            id: "fur".to_string(),
            color: [0.91, 0.58, 0.25, 1.0],
        },
        Style {
            id: "ink".to_string(),
            color: [0.10, 0.11, 0.14, 1.0],
        },
    ];
    let strokes = vec![
        fill_square("fur", 10.0, 10.0, 40.0, 40.0),
        fill_square("ink", 60.0, 60.0, 90.0, 90.0),
    ];
    let value = level_to_value("two-element", [100.0, 100.0], &styles, &strokes);
    let text = serde_json::to_string(&value).unwrap();
    VectorLevel::parse(&text).unwrap()
}

fn studio_with_fur(fur: [f64; 4]) -> StyleTable {
    let value = table_to_value(
        "govern-studio",
        Scope::Studio,
        &[StyleDef {
            id: "fur".to_string(),
            kind: StyleKind::Color {
                color: fur,
                curve: None,
            },
        }],
    );
    StyleTable::parse(&serde_json::to_string(&value).unwrap()).unwrap()
}

/// Coverage mask of one style: render the level with that
/// style opaque white and every other style transparent,
/// over a transparent background. A pixel is covered by the
/// style iff the mask's alpha there is non-zero.
fn coverage_mask(level: &VectorLevel, style_id: &str, size: u32) -> RenderedFrame {
    let styles: Vec<Style> = level
        .styles
        .iter()
        .map(|style| Style {
            id: style.id.clone(),
            color: if style.id == style_id {
                [1.0, 1.0, 1.0, 1.0]
            } else {
                [0.0, 0.0, 0.0, 0.0]
            },
        })
        .collect();
    let value = level_to_value(&level.name, level.canvas, &styles, &level.strokes);
    let masked = VectorLevel::parse(&serde_json::to_string(&value).unwrap()).unwrap();
    render(&masked, size, size, [0.0, 0.0, 0.0, 0.0]).unwrap()
}

/// THE TRIAL, in miniature: editing one studio style
/// recolors every element referencing it — and the render
/// diff against the unedited render is confined, pixel for
/// pixel, to that style's coverage.
#[test]
fn one_style_edit_recolors_exactly_its_elements() {
    let level = two_element_level();
    let base = render(&level, 100, 100, PAPER).unwrap();

    let studio = studio_with_fur([0.25, 0.35, 0.85, 1.0]);
    let resolver = Resolver::new(None, Some(&studio));
    assert_eq!(governed_ids(&level, &resolver), vec!["fur".to_string()]);
    assert_eq!(reference_count(&level, "fur"), 1);
    assert_eq!(reference_count(&level, "ink"), 1);

    let governed = govern_level(&level, &resolver, 0).unwrap();
    // The local-only style passes through untouched.
    assert_eq!(governed.style_color("ink"), Some([0.10, 0.11, 0.14, 1.0]));
    // The governed style carries the table's value.
    assert_eq!(governed.style_color("fur"), Some([0.25, 0.35, 0.85, 1.0]));

    let edited = render(&governed, 100, 100, PAPER).unwrap();
    let mask = coverage_mask(&level, "fur", 100);

    let mut changed = 0usize;
    for y in 0..100u32 {
        for x in 0..100u32 {
            if base.pixel(x, y) != edited.pixel(x, y) {
                changed += 1;
                assert!(
                    mask.pixel(x, y)[3] > 0,
                    "pixel ({x},{y}) changed outside fur coverage: base {:?}, edited {:?}",
                    base.pixel(x, y),
                    edited.pixel(x, y)
                );
            }
        }
    }
    assert!(changed > 0, "the edit must change something");

    // Centre pixels carry the exact quantised colours.
    assert_eq!(base.pixel(25, 25), [232, 148, 64, 255]);
    assert_eq!(edited.pixel(25, 25), [64, 89, 217, 255]);
    assert_eq!(
        edited.pixel(75, 75),
        base.pixel(75, 75),
        "ink is ungoverned"
    );
}

/// Governance is a palette-only transformation: the strokes
/// of the governed level are byte-identical to the source
/// level's strokes in canonical form.
#[test]
fn governed_level_strokes_are_byte_identical() {
    let level = two_element_level();
    let studio = studio_with_fur([0.25, 0.35, 0.85, 1.0]);
    let resolver = Resolver::new(None, Some(&studio));
    let governed = govern_level(&level, &resolver, 0).unwrap();

    let strokes_of = |text: &str| -> String {
        let doc: serde_json::Value = serde_json::from_str(text).unwrap();
        lumen_style::canonical::to_canonical_json(&doc["strokes"])
    };
    assert_eq!(
        strokes_of(&level.to_canonical_json()),
        strokes_of(&governed.to_canonical_json())
    );
    // And the documents do differ — in the palette alone.
    assert_ne!(level.document_hash(), governed.document_hash());
}

/// PLANTED CONTROL: a texture-typed shared style cannot
/// govern a colour slot. The refusal names the id; nothing
/// is silently substituted.
#[test]
fn texture_style_cannot_govern_a_colour_slot() {
    let level = two_element_level();
    let value = table_to_value(
        "texture-studio",
        Scope::Studio,
        &[StyleDef {
            id: "fur".to_string(),
            kind: StyleKind::Texture {
                texture: "fur-weave-01".to_string(),
            },
        }],
    );
    let studio = StyleTable::parse(&serde_json::to_string(&value).unwrap()).unwrap();
    let resolver = Resolver::new(None, Some(&studio));
    let err = govern_level(&level, &resolver, 0).unwrap_err();
    assert_eq!(err.code, "STY-206");
    assert!(err.message.contains("fur"), "{}", err.message);
}

/// An animated shared style governs at the requested
/// frame: the level's palette takes the curve's value at
/// that frame, exactly.
#[test]
fn animated_style_governs_at_the_sampled_frame() {
    use lumen_style::CurveKey;
    let level = two_element_level();
    let value = table_to_value(
        "animated-studio",
        Scope::Studio,
        &[StyleDef {
            id: "fur".to_string(),
            kind: StyleKind::Color {
                color: [0.5, 0.75, 1.0, 1.0],
                curve: Some(vec![
                    CurveKey {
                        frame: 0,
                        color: [0.5, 0.75, 1.0, 1.0],
                    },
                    CurveKey {
                        frame: 48,
                        color: [0.0, 0.25, 0.5, 1.0],
                    },
                ]),
            },
        }],
    );
    let studio = StyleTable::parse(&serde_json::to_string(&value).unwrap()).unwrap();
    let resolver = Resolver::new(None, Some(&studio));

    let at_start = govern_level(&level, &resolver, 0).unwrap();
    assert_eq!(at_start.style_color("fur"), Some([0.5, 0.75, 1.0, 1.0]));
    let at_mid = govern_level(&level, &resolver, 24).unwrap();
    assert_eq!(at_mid.style_color("fur"), Some([0.25, 0.5, 0.75, 1.0]));
    let at_end = govern_level(&level, &resolver, 48).unwrap();
    assert_eq!(at_end.style_color("fur"), Some([0.0, 0.25, 0.5, 1.0]));
}

/// Twin-run: governing and rendering the same level under
/// the same tables produces byte-identical frames.
#[test]
fn twin_govern_and_render_are_byte_identical() {
    let level = two_element_level();
    let studio = studio_with_fur([0.25, 0.35, 0.85, 1.0]);
    let resolver = Resolver::new(None, Some(&studio));
    let a = render(
        &govern_level(&level, &resolver, 0).unwrap(),
        100,
        100,
        PAPER,
    )
    .unwrap();
    let b = render(
        &govern_level(&level, &resolver, 0).unwrap(),
        100,
        100,
        PAPER,
    )
    .unwrap();
    assert_eq!(a.pixels(), b.pixels());
    assert_eq!(a.hash(), b.hash());
}
