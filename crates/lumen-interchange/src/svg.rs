//! The vector level's SVG projection: how a
//! `lumen-vector` level travels inside an OCA export.
//!
//! OCA's vector layer carries SVG media (the spec's
//! `vectorlayer` with `fileType: "svg"`). The projection
//! is geometric: the level's strokes become SVG paths in
//! the level's own canvas coordinates, filled or stroked
//! with their style's colour.
//!
//! What does not survive, and is reported by the OCA
//! exporter (this module names it, the exporter counts
//! it):
//!
//! - **Palette indirection.** A stroke names a style;
//!   the SVG carries the resolved colour. Recolouring by
//!   style edit — the point of the style table — does
//!   not cross.
//! - **Width profiles.** A stroke stroke carries one
//!   width per anchor; SVG strokes carry one width per
//!   path. The profile is flattened to its maximum, the
//!   width the estate's own capsule renderer peaks at;
//!   each flattened profile is quantified (min, mean,
//!   max) in [`ProfileStats`] so the exporter can state
//!   the overstatement numerically in the loss report.
//! - **The renderer's sampling rule.** The estate
//!   renderer flattens curves at a fixed step count and
//!   supersamples; SVG viewers approximate curves their
//!   own way. The geometry is exact; the rasterisation
//!   is the viewer's.
//!
//! Coordinates are written with the canonical float form,
//! so a fixed level projects byte-identically.

use lumen_vector::canonical::fmt_f64;
use lumen_vector::{StrokeKind, VectorLevel};

/// One flattened stroke's width profile, quantified:
/// the profile's minimum, mean, and maximum anchor
/// widths. The maximum is the width the SVG carries;
/// the minimum and mean make the peak's overstatement
/// numerically visible in the loss report (Owner
/// ruling 2026-12-01, Item 14B walk #5: peak stays the
/// exported width; the loss entry must quantify).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProfileStats {
    /// The stroke's index in the level's stroke list.
    pub stroke: usize,
    /// The profile's narrowest anchor width.
    pub min: f64,
    /// The profile's mean anchor width.
    pub mean: f64,
    /// The profile's widest anchor width — the width
    /// the SVG exports.
    pub max: f64,
}

/// The SVG text for one vector level, and the level's
/// width-profile flattening count (how many Stroke-kind
/// strokes carried a non-constant width profile).
pub struct SvgProjection {
    /// The complete SVG document text.
    pub text: String,
    /// Strokes whose per-anchor width profile was
    /// flattened to a single width.
    pub flattened_profiles: u64,
    /// The quantified profile of each flattened stroke,
    /// in stroke order.
    pub profile_stats: Vec<ProfileStats>,
}

/// Projects a vector level to SVG in its own canvas
/// coordinates.
pub fn level_to_svg(level: &VectorLevel) -> SvgProjection {
    let mut flattened = 0_u64;
    let mut profile_stats: Vec<ProfileStats> = Vec::new();
    let mut out = String::new();
    out.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {} {}\" width=\"{}\" height=\"{}\">\n",
        fmt_f64(level.canvas[0]),
        fmt_f64(level.canvas[1]),
        fmt_f64(level.canvas[0]),
        fmt_f64(level.canvas[1]),
    ));
    for (stroke_index, stroke) in level.strokes.iter().enumerate() {
        // The level census guarantees every stroke's style
        // resolves; the fallback is unreachable for a
        // parsed level.
        let [r, g, b, a] = level
            .style_color(&stroke.style)
            .unwrap_or([0.0, 0.0, 0.0, 1.0]);
        let colour = format!("rgb({} {} {})", channel(r), channel(g), channel(b));
        let path = path_data(stroke);
        match stroke.kind {
            StrokeKind::Fill => {
                out.push_str(&format!(
                    "<path d=\"{path}\" fill=\"{colour}\" fill-opacity=\"{}\" fill-rule=\"evenodd\"/>\n",
                    fmt_f64(a)
                ));
            }
            StrokeKind::Stroke => {
                let widths = stroke.widths.as_deref().unwrap_or(&[]);
                let max = widths.iter().copied().fold(0.0_f64, f64::max);
                let constant = widths.iter().all(|w| (*w - max).abs() < 1e-12);
                if !widths.is_empty() && !constant {
                    flattened += 1;
                    let min = widths.iter().copied().fold(f64::INFINITY, f64::min);
                    let mean = widths.iter().sum::<f64>() / widths.len() as f64;
                    profile_stats.push(ProfileStats {
                        stroke: stroke_index,
                        min,
                        mean,
                        max,
                    });
                }
                out.push_str(&format!(
                    "<path d=\"{path}\" fill=\"none\" stroke=\"{colour}\" \
                     stroke-opacity=\"{}\" stroke-width=\"{}\" \
                     stroke-linecap=\"round\" stroke-linejoin=\"round\"/>\n",
                    fmt_f64(a),
                    fmt_f64(max)
                ));
            }
        }
    }
    out.push_str("</svg>\n");
    SvgProjection {
        text: out,
        flattened_profiles: flattened,
        profile_stats,
    }
}

fn channel(value: f64) -> u32 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u32
}

/// The path data for one stroke: move to the first
/// anchor, one cubic segment per control pair, closed
/// with `Z` when the stroke is closed.
fn path_data(stroke: &lumen_vector::Stroke) -> String {
    let mut out = String::new();
    let Some(first) = stroke.points.first() else {
        return out;
    };
    out.push_str(&format!("M {} {}", fmt_f64(first[0]), fmt_f64(first[1])));
    let segments = stroke.points.len().saturating_sub(1) + usize::from(stroke.closed);
    for segment in 0..segments {
        let end = if segment + 1 < stroke.points.len() {
            stroke.points[segment + 1]
        } else {
            stroke.points[0]
        };
        let controls = stroke
            .controls
            .get(segment)
            .copied()
            .unwrap_or([stroke.points[segment], end]);
        out.push_str(&format!(
            " C {} {}, {} {}, {} {}",
            fmt_f64(controls[0][0]),
            fmt_f64(controls[0][1]),
            fmt_f64(controls[1][0]),
            fmt_f64(controls[1][1]),
            fmt_f64(end[0]),
            fmt_f64(end[1])
        ));
    }
    if stroke.closed {
        out.push_str(" Z");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level() -> VectorLevel {
        VectorLevel::parse(
            r#"{
              "format": "lumen-vector-level/1",
              "name": "dot",
              "canvas": {"width": 100.0, "height": 80.0},
              "palette": [{"id": "ink", "color": [0.0, 0.0, 0.0, 1.0]}],
              "strokes": [
                {"style": "ink", "kind": "stroke", "closed": false,
                 "points": [[10.0, 10.0], [90.0, 70.0]],
                 "controls": [[[40.0, 10.0], [60.0, 70.0]]],
                 "widths": [2.0, 6.0]}
              ]
            }"#,
        )
        .expect("parses")
    }

    #[test]
    fn projection_carries_geometry_and_peak_width() {
        let projection = level_to_svg(&level());
        assert!(projection.text.contains("viewBox=\"0 0 100.0 80.0\""));
        assert!(projection.text.contains("stroke-width=\"6.0\""));
        assert!(
            projection
                .text
                .contains("M 10.0 10.0 C 40.0 10.0, 60.0 70.0, 90.0 70.0")
        );
        assert_eq!(projection.flattened_profiles, 1);
    }

    #[test]
    fn projection_is_byte_deterministic() {
        assert_eq!(level_to_svg(&level()).text, level_to_svg(&level()).text);
    }

    #[test]
    fn a_flattened_profile_is_quantified() {
        let projection = level_to_svg(&level());
        assert_eq!(projection.profile_stats.len(), 1);
        let stats = projection.profile_stats[0];
        assert_eq!(stats.stroke, 0);
        assert_eq!(stats.min, 2.0);
        assert_eq!(stats.mean, 4.0);
        assert_eq!(stats.max, 6.0);
    }
}
