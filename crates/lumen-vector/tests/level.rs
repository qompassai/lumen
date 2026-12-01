//! Parser and canonical-form gates for `lumen-vector-level/1`,
//! including the planted controls the verifier clause requires:
//! an unresolved style id must be refused loudly (LVL-201).

use lumen_vector::level::level_to_value;
use lumen_vector::{Stroke, StrokeKind, Style, VectorLevel};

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

fn square_level() -> String {
    let styles = vec![Style {
        id: "ink".to_string(),
        color: [0.1, 0.2, 0.3, 1.0],
    }];
    let points = vec![[25.0, 25.0], [75.0, 25.0], [75.0, 75.0], [25.0, 75.0]];
    let strokes = vec![Stroke {
        style: "ink".to_string(),
        kind: StrokeKind::Fill,
        closed: true,
        controls: straight_controls(&points, true),
        points,
        widths: None,
    }];
    let value = level_to_value("square", [100.0, 100.0], &styles, &strokes);
    serde_json::to_string(&value).expect("authored value serializes")
}

#[test]
fn parses_and_canonical_form_is_a_fixpoint() {
    let text = square_level();
    let a = VectorLevel::parse(&text).expect("authored level parses");
    let b = VectorLevel::parse(&text).expect("second parse succeeds");
    assert_eq!(a.to_canonical_json(), b.to_canonical_json());
    assert_eq!(a.document_hash(), b.document_hash());
    // Re-parsing the canonical form yields the same canonical
    // form byte for byte (the freeze fixpoint).
    let c = VectorLevel::parse(&a.to_canonical_json()).expect("canonical form re-parses");
    assert_eq!(a.to_canonical_json(), c.to_canonical_json());
    assert_eq!(a.document_hash(), c.document_hash());
}

#[test]
fn unresolved_style_id_is_refused_loudly() {
    // PLANTED CONTROL: a stroke bound to a style the palette
    // does not define must fail at load with LVL-201.
    let text = square_level().replace("\"ink\"", "\"ghost\"");
    // The replace also renamed the palette entry; rename only
    // the stroke's reference back apart by rebuilding instead:
    let mut value: serde_json::Value = serde_json::from_str(&text).expect("json");
    value["palette"][0]["id"] = serde_json::Value::from("ink");
    let broken = serde_json::to_string(&value).expect("serializes");
    let error = VectorLevel::parse(&broken).expect_err("unresolved style must be refused");
    assert_eq!(error.code, "LVL-201");
    assert!(
        error.message.contains("ghost"),
        "message names the id: {error}"
    );
}

#[test]
fn duplicate_style_id_is_refused() {
    let mut value: serde_json::Value = serde_json::from_str(&square_level()).expect("json");
    let dup = value["palette"][0].clone();
    value["palette"].as_array_mut().expect("array").push(dup);
    let text = serde_json::to_string(&value).expect("serializes");
    let error = VectorLevel::parse(&text).expect_err("duplicate style must be refused");
    assert_eq!(error.code, "LVL-202");
}

#[test]
fn unknown_field_is_refused() {
    let mut value: serde_json::Value = serde_json::from_str(&square_level()).expect("json");
    value["surprise"] = serde_json::Value::from(1);
    let text = serde_json::to_string(&value).expect("serializes");
    let error = VectorLevel::parse(&text).expect_err("unknown field must be refused");
    assert_eq!(error.code, "LVL-101");
}

#[test]
fn wrong_format_stamp_is_refused() {
    let text = square_level().replace("lumen-vector-level/1", "lumen-vector-level/2");
    let error = VectorLevel::parse(&text).expect_err("wrong stamp must be refused");
    assert_eq!(error.code, "LVL-102");
}

#[test]
fn fill_carrying_widths_is_refused() {
    let mut value: serde_json::Value = serde_json::from_str(&square_level()).expect("json");
    value["strokes"][0]["widths"] = serde_json::Value::from(vec![1.0, 1.0, 1.0, 1.0]);
    let text = serde_json::to_string(&value).expect("serializes");
    let error = VectorLevel::parse(&text).expect_err("fill with widths must be refused");
    assert_eq!(error.code, "LVL-203");
}
