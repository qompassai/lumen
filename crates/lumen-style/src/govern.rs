//! Governance of `lumen-vector` levels by shared style
//! tables.
//!
//! A vector level carries a document-local palette; that
//! stays the level's own business. Governance is the layer
//! above it: when a level's style ID also exists in the
//! shared tables, the **shared table governs** — the level
//! is re-issued with the shared style's value (at the
//! requested frame, for animated styles) in place of its
//! local colour. Geometry, stroke order, and unshared local
//! styles pass through untouched, so governing a level is a
//! palette-only transformation: the strokes of the governed
//! level are byte-identical to the strokes of the source.
//!
//! This is the mechanism the trial exercises: one character,
//! three lighting states, produced by editing the studio
//! table alone — no stroke of the character is repainted,
//! because no stroke carries a colour.

use lumen_vector::level::level_to_value;
use lumen_vector::{Style as LevelStyle, VectorLevel};

use crate::table::{ResolvedStyle, Resolver, StyleError, StyleResult};

fn err(code: &'static str, message: impl Into<String>) -> StyleError {
    StyleError {
        code,
        message: message.into(),
    }
}

/// The level's style IDs that the shared tables govern
/// (present in the resolver), in palette order.
pub fn governed_ids(level: &VectorLevel, resolver: &Resolver) -> Vec<String> {
    level
        .styles
        .iter()
        .filter(|style| resolver.contains(&style.id))
        .map(|style| style.id.clone())
        .collect()
}

/// How many strokes of the level reference a style id —
/// the mechanical reach of a style edit.
pub fn reference_count(level: &VectorLevel, style_id: &str) -> usize {
    level.strokes.iter().filter(|s| s.style == style_id).count()
}

/// Re-issues `level` with every shared-governed palette
/// entry replaced by the shared style's value at `frame`.
/// Local-only styles keep their document-local colour.
///
/// A shared **texture** style cannot govern a colour slot:
/// that is a typed `STY-206` refusal naming the id, never a
/// silent substitution.
pub fn govern_level(
    level: &VectorLevel,
    resolver: &Resolver,
    frame: i64,
) -> StyleResult<VectorLevel> {
    let mut styles: Vec<LevelStyle> = Vec::with_capacity(level.styles.len());
    for style in &level.styles {
        if resolver.contains(&style.id) {
            match resolver.resolve(&style.id, frame)? {
                ResolvedStyle::Color(color) => styles.push(LevelStyle {
                    id: style.id.clone(),
                    color,
                }),
                ResolvedStyle::Texture(texture) => {
                    return Err(err(
                        "STY-206",
                        format!(
                            "style id {:?} is texture-typed (texture {texture:?}) and cannot govern a colour slot",
                            style.id
                        ),
                    ));
                }
            }
        } else {
            styles.push(style.clone());
        }
    }
    let value = level_to_value(&level.name, level.canvas, &styles, &level.strokes);
    let text = crate::canonical::to_canonical_json(&value);
    VectorLevel::parse(&text).map_err(|e| {
        err(
            "STY-101",
            format!("governed level failed re-validation: {e}"),
        )
    })
}
