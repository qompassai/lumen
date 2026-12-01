//! The `lumen-vector-level/1` document model and its
//! field-strict parser.
//!
//! A vector level is one drawing, authored once and renderable
//! at any resolution: a canvas in design units, a palette of
//! named styles, and strokes in painter's order. Every stroke
//! is a cubic-Bezier spline (anchor points plus one control
//! pair per segment) bound to a palette style by ID. Line
//! geometry and color are stored apart — a stroke carries a
//! style *reference*, never a color — so a palette edit
//! recolors every stroke that references the style (the
//! ink/paint separation the OpenToonz level model is built on,
//! §2.9 of the adaptation inventory, present here from birth).
//!
//! A stroke is either `fill` (its closed spline outline is
//! painted) or `stroke` (its open or closed spline is drawn
//! with a per-anchor width profile). Nothing is repaired,
//! dropped, or clamped: invalid input is a typed
//! [`VectorError`] carrying the `LVL-*` code vocabulary, and
//! checks run in a fixed order so the reported error is
//! deterministic.

use std::collections::BTreeMap;
use std::fmt;

use serde_json::Value;

use crate::canonical::{sha256_hex, to_canonical_json};

/// The format stamp. This constant is the one match site for
/// the token; every comparison goes through it.
pub const VECTOR_LEVEL_FORMAT: &str = "lumen-vector-level/1";
/// Maximum document size, in bytes.
pub const DOCUMENT_BYTES_MAX: usize = 4_194_304;
/// Maximum palette styles in one level.
pub const STYLES_MAX: usize = 256;
/// Maximum strokes in one level.
pub const STROKES_MAX: usize = 2048;
/// Maximum anchor points across all strokes.
pub const POINTS_TOTAL_MAX: usize = 65_536;
/// Maximum absolute coordinate or width magnitude.
pub const MAGNITUDE_MAX: f64 = 1.0e6;

/// A typed refusal. `code` is the stable `LVL-*` vocabulary;
/// `message` names the offending field or id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VectorError {
    /// Stable error code (`LVL-*`).
    pub code: &'static str,
    /// Human-readable detail naming the offending field/id.
    pub message: String,
}

impl fmt::Display for VectorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for VectorError {}

/// Result alias for vector-level operations.
pub type VectorResult<T> = Result<T, VectorError>;

fn err(code: &'static str, message: impl Into<String>) -> VectorError {
    VectorError {
        code,
        message: message.into(),
    }
}

/// One palette style: an id and the color it names. Strokes
/// reference styles by id; the color lives only here.
#[derive(Debug, Clone, PartialEq)]
pub struct Style {
    /// Style id (unique within the level).
    pub id: String,
    /// RGBA color, each component in `[0, 1]`.
    pub color: [f64; 4],
}

/// Whether a stroke paints its outline or draws its path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StrokeKind {
    /// The closed spline outline is filled (even-odd).
    Fill,
    /// The spline is stroked with a per-anchor width profile.
    Stroke,
}

/// One spline stroke: anchors, one cubic control pair per
/// segment, and the style it is bound to.
#[derive(Debug, Clone, PartialEq)]
pub struct Stroke {
    /// Id of the palette style this stroke is bound to.
    pub style: String,
    /// Fill or stroke rendering.
    pub kind: StrokeKind,
    /// Whether the path wraps from the last anchor back to
    /// the first (one extra segment). Fills are always closed
    /// in effect; the flag must still be stated and true.
    pub closed: bool,
    /// Anchor points in canvas design units, `[x, y]`.
    pub points: Vec<[f64; 2]>,
    /// One `[c1, c2]` control pair per segment; segment count
    /// is `points.len() - 1 + (closed as usize)`.
    pub controls: Vec<[[f64; 2]; 2]>,
    /// Per-anchor stroke widths in design units. Present
    /// exactly when `kind == StrokeKind::Stroke`, one per
    /// anchor.
    pub widths: Option<Vec<f64>>,
}

/// A parsed, validated vector level.
#[derive(Debug, Clone, PartialEq)]
pub struct VectorLevel {
    /// Level name.
    pub name: String,
    /// Canvas size in design units: `[width, height]`.
    pub canvas: [f64; 2],
    /// Palette styles, in document order.
    pub styles: Vec<Style>,
    /// Strokes, in painter's order (first = back).
    pub strokes: Vec<Stroke>,
    document: Value,
}

impl VectorLevel {
    /// Parses and validates a level document. Field-strict:
    /// unknown fields are refused, never ignored.
    pub fn parse(text: &str) -> VectorResult<VectorLevel> {
        if text.len() > DOCUMENT_BYTES_MAX {
            return Err(err("LVL-204", "document exceeds the byte bound"));
        }
        let document: Value = serde_json::from_str(text)
            .map_err(|e| err("LVL-101", format!("document is not valid JSON: {e}")))?;
        let root = document
            .as_object()
            .ok_or_else(|| err("LVL-101", "document root is not an object"))?;
        check_fields(
            root,
            &["canvas", "format", "name", "palette", "strokes"],
            "document",
        )?;

        let format = root
            .get("format")
            .and_then(Value::as_str)
            .ok_or_else(|| err("LVL-102", "format is missing or not a string"))?;
        if format != VECTOR_LEVEL_FORMAT {
            return Err(err(
                "LVL-102",
                format!("format stamp is {format:?}, not {VECTOR_LEVEL_FORMAT:?}"),
            ));
        }
        let name = root
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| err("LVL-101", "name is missing or not a string"))?
            .to_string();
        if name.is_empty() || name.len() > 128 {
            return Err(err("LVL-101", "name is empty or over 128 bytes"));
        }

        let canvas_obj = root
            .get("canvas")
            .and_then(Value::as_object)
            .ok_or_else(|| err("LVL-101", "canvas is missing or not an object"))?;
        check_fields(canvas_obj, &["height", "width"], "canvas")?;
        let canvas = [
            number(canvas_obj, "width", "canvas")?,
            number(canvas_obj, "height", "canvas")?,
        ];
        if canvas[0] <= 0.0 || canvas[1] <= 0.0 {
            return Err(err("LVL-203", "canvas width/height must be positive"));
        }

        let palette_raw = root
            .get("palette")
            .and_then(Value::as_array)
            .ok_or_else(|| err("LVL-101", "palette is missing or not an array"))?;
        if palette_raw.len() > STYLES_MAX {
            return Err(err("LVL-204", "palette exceeds the style bound"));
        }
        let mut styles: Vec<Style> = Vec::new();
        for (index, raw) in palette_raw.iter().enumerate() {
            let obj = raw
                .as_object()
                .ok_or_else(|| err("LVL-101", format!("palette[{index}] is not an object")))?;
            check_fields(obj, &["color", "id"], &format!("palette[{index}]"))?;
            let id = obj
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| err("LVL-101", format!("palette[{index}].id is missing")))?
                .to_string();
            if id.is_empty() || id.len() > 64 {
                return Err(err(
                    "LVL-101",
                    format!("palette[{index}].id is empty or over 64 bytes"),
                ));
            }
            if styles.iter().any(|s: &Style| s.id == id) {
                return Err(err("LVL-202", format!("duplicate style id {id:?}")));
            }
            let color_raw = obj
                .get("color")
                .and_then(Value::as_array)
                .ok_or_else(|| err("LVL-101", format!("palette[{index}].color is not an array")))?;
            if color_raw.len() != 4 {
                return Err(err(
                    "LVL-205",
                    format!("palette[{index}].color must have exactly 4 components"),
                ));
            }
            let mut color = [0.0f64; 4];
            for (c, component) in color_raw.iter().enumerate() {
                let v = component.as_f64().ok_or_else(|| {
                    err(
                        "LVL-205",
                        format!("palette[{index}].color[{c}] is not a number"),
                    )
                })?;
                if !v.is_finite() || !(0.0..=1.0).contains(&v) {
                    return Err(err(
                        "LVL-205",
                        format!("palette[{index}].color[{c}] = {v} is outside [0, 1]"),
                    ));
                }
                color[c] = v;
            }
            styles.push(Style { id, color });
        }

        let strokes_raw = root
            .get("strokes")
            .and_then(Value::as_array)
            .ok_or_else(|| err("LVL-101", "strokes is missing or not an array"))?;
        if strokes_raw.len() > STROKES_MAX {
            return Err(err("LVL-204", "level exceeds the stroke bound"));
        }
        let mut strokes: Vec<Stroke> = Vec::new();
        let mut points_total = 0usize;
        for (index, raw) in strokes_raw.iter().enumerate() {
            strokes.push(parse_stroke(raw, index, &styles, &mut points_total)?);
        }

        Ok(VectorLevel {
            name,
            canvas,
            styles,
            strokes,
            document,
        })
    }

    /// The color a style id names.
    pub fn style_color(&self, id: &str) -> Option<[f64; 4]> {
        self.styles.iter().find(|s| s.id == id).map(|s| s.color)
    }

    /// The document in canonical byte form. Two parses of the
    /// same document produce byte-identical canonical forms.
    pub fn to_canonical_json(&self) -> String {
        to_canonical_json(&self.document)
    }

    /// SHA-256 of the canonical byte form — the level's
    /// freeze identity.
    pub fn document_hash(&self) -> String {
        sha256_hex(self.to_canonical_json().as_bytes())
    }
}

fn parse_stroke(
    raw: &Value,
    index: usize,
    styles: &[Style],
    points_total: &mut usize,
) -> VectorResult<Stroke> {
    let at = format!("strokes[{index}]");
    let obj = raw
        .as_object()
        .ok_or_else(|| err("LVL-101", format!("{at} is not an object")))?;
    // `widths` is conditionally present; the field check below
    // is kind-aware, so the closed set is checked in two parts.
    for key in obj.keys() {
        if !["closed", "controls", "kind", "points", "style", "widths"].contains(&key.as_str()) {
            return Err(err(
                "LVL-101",
                format!("{at} carries unknown field {key:?}"),
            ));
        }
    }
    let style = obj
        .get("style")
        .and_then(Value::as_str)
        .ok_or_else(|| err("LVL-101", format!("{at}.style is missing or not a string")))?
        .to_string();
    if !styles.iter().any(|s| s.id == style) {
        return Err(err(
            "LVL-201",
            format!("{at} references unresolved style id {style:?}"),
        ));
    }
    let kind = match obj.get("kind").and_then(Value::as_str) {
        Some("fill") => StrokeKind::Fill,
        Some("stroke") => StrokeKind::Stroke,
        other => {
            return Err(err(
                "LVL-101",
                format!("{at}.kind is {other:?}, not \"fill\" or \"stroke\""),
            ));
        }
    };
    let closed = obj
        .get("closed")
        .and_then(Value::as_bool)
        .ok_or_else(|| err("LVL-101", format!("{at}.closed is missing or not a bool")))?;
    if kind == StrokeKind::Fill && !closed {
        return Err(err("LVL-203", format!("{at} is a fill but not closed")));
    }

    let points_raw = obj
        .get("points")
        .and_then(Value::as_array)
        .ok_or_else(|| err("LVL-101", format!("{at}.points is missing or not an array")))?;
    let minimum = if closed { 3 } else { 2 };
    if points_raw.len() < minimum {
        return Err(err(
            "LVL-203",
            format!(
                "{at} has {} anchors; a {} path needs at least {minimum}",
                points_raw.len(),
                if closed { "closed" } else { "open" }
            ),
        ));
    }
    *points_total += points_raw.len();
    if *points_total > POINTS_TOTAL_MAX {
        return Err(err("LVL-204", "level exceeds the total anchor bound"));
    }
    let mut points: Vec<[f64; 2]> = Vec::new();
    for (p, raw_point) in points_raw.iter().enumerate() {
        points.push(point(raw_point, &format!("{at}.points[{p}]"))?);
    }

    let segments = points.len() - 1 + usize::from(closed);
    let controls_raw = obj
        .get("controls")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            err(
                "LVL-101",
                format!("{at}.controls is missing or not an array"),
            )
        })?;
    if controls_raw.len() != segments {
        return Err(err(
            "LVL-203",
            format!(
                "{at} has {} control pairs for {segments} segments",
                controls_raw.len()
            ),
        ));
    }
    let mut controls: Vec<[[f64; 2]; 2]> = Vec::new();
    for (s, raw_pair) in controls_raw.iter().enumerate() {
        let pair = raw_pair
            .as_array()
            .ok_or_else(|| err("LVL-101", format!("{at}.controls[{s}] is not an array")))?;
        if pair.len() != 2 {
            return Err(err(
                "LVL-203",
                format!("{at}.controls[{s}] must hold exactly 2 control points"),
            ));
        }
        controls.push([
            point(&pair[0], &format!("{at}.controls[{s}][0]"))?,
            point(&pair[1], &format!("{at}.controls[{s}][1]"))?,
        ]);
    }

    let widths = match (kind, obj.get("widths")) {
        (StrokeKind::Stroke, Some(raw_widths)) => {
            let arr = raw_widths
                .as_array()
                .ok_or_else(|| err("LVL-101", format!("{at}.widths is not an array")))?;
            if arr.len() != points.len() {
                return Err(err(
                    "LVL-203",
                    format!("{at} has {} widths for {} anchors", arr.len(), points.len()),
                ));
            }
            let mut parsed: Vec<f64> = Vec::new();
            for (w, raw_width) in arr.iter().enumerate() {
                let v = raw_width
                    .as_f64()
                    .ok_or_else(|| err("LVL-101", format!("{at}.widths[{w}] is not a number")))?;
                if !v.is_finite() || v <= 0.0 || v > MAGNITUDE_MAX {
                    return Err(err(
                        "LVL-203",
                        format!("{at}.widths[{w}] = {v} is not a positive width in bound"),
                    ));
                }
                parsed.push(v);
            }
            Some(parsed)
        }
        (StrokeKind::Stroke, None) => {
            return Err(err(
                "LVL-203",
                format!("{at} is a stroke but carries no widths"),
            ));
        }
        (StrokeKind::Fill, Some(_)) => {
            return Err(err("LVL-203", format!("{at} is a fill but carries widths")));
        }
        (StrokeKind::Fill, None) => None,
    };

    Ok(Stroke {
        style,
        kind,
        closed,
        points,
        controls,
        widths,
    })
}

fn check_fields(
    obj: &serde_json::Map<String, Value>,
    allowed: &[&str],
    at: &str,
) -> VectorResult<()> {
    for key in obj.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(err(
                "LVL-101",
                format!("{at} carries unknown field {key:?}"),
            ));
        }
    }
    Ok(())
}

fn number(obj: &serde_json::Map<String, Value>, field: &str, at: &str) -> VectorResult<f64> {
    let v = obj.get(field).and_then(Value::as_f64).ok_or_else(|| {
        err(
            "LVL-101",
            format!("{at}.{field} is missing or not a number"),
        )
    })?;
    if !v.is_finite() || v.abs() > MAGNITUDE_MAX {
        return Err(err(
            "LVL-203",
            format!("{at}.{field} = {v} is not finite in bound"),
        ));
    }
    Ok(v)
}

fn point(raw: &Value, at: &str) -> VectorResult<[f64; 2]> {
    let arr = raw
        .as_array()
        .ok_or_else(|| err("LVL-101", format!("{at} is not an array")))?;
    if arr.len() != 2 {
        return Err(err("LVL-203", format!("{at} must hold exactly [x, y]")));
    }
    let mut out = [0.0f64; 2];
    for (i, component) in arr.iter().enumerate() {
        let v = component
            .as_f64()
            .ok_or_else(|| err("LVL-101", format!("{at}[{i}] is not a number")))?;
        if !v.is_finite() || v.abs() > MAGNITUDE_MAX {
            return Err(err(
                "LVL-203",
                format!("{at}[{i}] = {v} is not finite in bound"),
            ));
        }
        out[i] = v;
    }
    Ok(out)
}

/// Builds a document `Value` from a typed level — the
/// authoring path for code-authored levels (the trial path
/// until the Phase B stroke editor exists). The result is
/// re-parsed by [`VectorLevel::parse`] in tests, so authored
/// and loaded levels meet at the same validation gate.
pub fn level_to_value(
    level_name: &str,
    canvas: [f64; 2],
    styles: &[Style],
    strokes: &[Stroke],
) -> Value {
    let mut root = BTreeMap::new();
    root.insert(
        "canvas".to_string(),
        Value::Object({
            let mut canvas_obj = serde_json::Map::new();
            canvas_obj.insert("width".to_string(), Value::from(canvas[0]));
            canvas_obj.insert("height".to_string(), Value::from(canvas[1]));
            canvas_obj
        }),
    );
    root.insert("format".to_string(), Value::from(VECTOR_LEVEL_FORMAT));
    root.insert("name".to_string(), Value::from(level_name));
    root.insert(
        "palette".to_string(),
        Value::Array(
            styles
                .iter()
                .map(|style| {
                    let mut obj = serde_json::Map::new();
                    obj.insert(
                        "color".to_string(),
                        Value::Array(style.color.iter().map(|c| Value::from(*c)).collect()),
                    );
                    obj.insert("id".to_string(), Value::from(style.id.clone()));
                    Value::Object(obj)
                })
                .collect(),
        ),
    );
    root.insert(
        "strokes".to_string(),
        Value::Array(
            strokes
                .iter()
                .map(|stroke| {
                    let mut obj = serde_json::Map::new();
                    obj.insert("closed".to_string(), Value::from(stroke.closed));
                    obj.insert(
                        "controls".to_string(),
                        Value::Array(
                            stroke
                                .controls
                                .iter()
                                .map(|pair| {
                                    Value::Array(vec![
                                        Value::Array(vec![
                                            Value::from(pair[0][0]),
                                            Value::from(pair[0][1]),
                                        ]),
                                        Value::Array(vec![
                                            Value::from(pair[1][0]),
                                            Value::from(pair[1][1]),
                                        ]),
                                    ])
                                })
                                .collect(),
                        ),
                    );
                    obj.insert(
                        "kind".to_string(),
                        Value::from(match stroke.kind {
                            StrokeKind::Fill => "fill",
                            StrokeKind::Stroke => "stroke",
                        }),
                    );
                    obj.insert(
                        "points".to_string(),
                        Value::Array(
                            stroke
                                .points
                                .iter()
                                .map(|p| Value::Array(vec![Value::from(p[0]), Value::from(p[1])]))
                                .collect(),
                        ),
                    );
                    obj.insert("style".to_string(), Value::from(stroke.style.clone()));
                    if let Some(widths) = &stroke.widths {
                        obj.insert(
                            "widths".to_string(),
                            Value::Array(widths.iter().map(|w| Value::from(*w)).collect()),
                        );
                    }
                    Value::Object(obj)
                })
                .collect(),
        ),
    );
    Value::Object(root.into_iter().collect())
}
