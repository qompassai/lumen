//! The brush parameter record and the 11 standard brushes as data rows.

use serde::{Deserialize, Serialize};

use crate::spec::PaintError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BrushType {
    Default,
    Marker,
    Spray,
    Custom,
    Image,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RotateMode {
    None,
    Random,
    Natural,
}

/// One brush parameter record (SPEC.md). `pressure` names the brush's
/// default pressure model; the stroke's own model is authoritative.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Brush {
    pub name: String,
    pub weight: f64,
    pub scatter: f64,
    pub sharpness: f64,
    pub grain: f64,
    pub opacity: f64,
    pub spacing: f64,
    pub pressure: String,
    #[serde(rename = "type")]
    pub brush_type: BrushType,
    pub rotate: RotateMode,
    pub marker_tip: f64,
}

impl Brush {
    pub fn validate(&self) -> Result<(), PaintError> {
        for (field, v) in [
            ("weight", self.weight),
            ("scatter", self.scatter),
            ("sharpness", self.sharpness),
            ("grain", self.grain),
            ("opacity", self.opacity),
            ("spacing", self.spacing),
            ("marker_tip", self.marker_tip),
        ] {
            if !v.is_finite() {
                return Err(PaintError::NonFinite(field.to_string()));
            }
        }
        if self.weight <= 0.0 {
            return Err(PaintError::OutOfRange("weight must be > 0".into()));
        }
        if self.spacing <= 0.0 {
            return Err(PaintError::OutOfRange("spacing must be > 0".into()));
        }
        if !(0.0..=1.0).contains(&self.opacity) {
            return Err(PaintError::OutOfRange("opacity must be in [0, 1]".into()));
        }
        if !(0.0..=1.0).contains(&self.sharpness) {
            return Err(PaintError::OutOfRange("sharpness must be in [0, 1]".into()));
        }
        if !(0.0..=1.0).contains(&self.marker_tip) {
            return Err(PaintError::OutOfRange(
                "marker_tip must be in [0, 1]".into(),
            ));
        }
        if !matches!(self.pressure.as_str(), "bump" | "custom" | "linear") {
            return Err(PaintError::OutOfRange(format!(
                "unknown pressure model name: {}",
                self.pressure
            )));
        }
        Ok(())
    }

    /// Per-step alpha before pressure/jitter: default and spray use
    /// opacity directly; other types divide by min(weight, 1.3).
    pub fn base_alpha(&self) -> f64 {
        let a = match self.brush_type {
            BrushType::Default | BrushType::Spray => self.opacity,
            _ => self.opacity / self.weight.min(1.3),
        };
        a.clamp(0.0, 1.0)
    }

    /// Tip diameter in px at pressure 1 and density 1 (SPEC.md units).
    pub fn tip_diameter(&self) -> f64 {
        self.weight * 10.0
    }

    /// Whether this brush type renders through the stamp path.
    pub fn uses_stamps(&self) -> bool {
        matches!(self.brush_type, BrushType::Custom | BrushType::Image)
    }

    /// Whether this brush type gets linear-ramp end caps.
    pub fn has_end_caps(&self) -> bool {
        matches!(
            self.brush_type,
            BrushType::Marker | BrushType::Custom | BrushType::Image
        )
    }
}

// A data-row constructor: one argument per brush parameter field.
#[allow(clippy::too_many_arguments)]
fn row(
    name: &str,
    weight: f64,
    scatter: f64,
    sharpness: f64,
    grain: f64,
    opacity: f64,
    spacing: f64,
    brush_type: BrushType,
    rotate: RotateMode,
    marker_tip: f64,
) -> Brush {
    Brush {
        name: name.to_string(),
        weight,
        scatter,
        sharpness,
        grain,
        opacity,
        spacing,
        pressure: "bump".to_string(),
        brush_type,
        rotate,
        marker_tip,
    }
}

/// The 11 standard brushes as data rows. Charcoal (weight 0.35,
/// scatter 1.5, spacing 0.03) and spray (type spray, scatter 6,
/// spacing 0.5) carry the values named in the grill record; the
/// remaining rows are estate-authored in the same parameter space.
pub fn standard_brushes() -> Vec<Brush> {
    use BrushType::*;
    use RotateMode::*;
    vec![
        row("pen", 0.3, 0.0, 0.9, 0.1, 1.0, 0.08, Default, None, 0.0),
        row(
            "rotring", 0.2, 0.0, 1.0, 0.05, 1.0, 0.08, Default, None, 0.0,
        ),
        row("2B", 0.5, 0.3, 0.5, 0.6, 0.9, 0.05, Default, None, 0.0),
        row("HB", 0.4, 0.2, 0.6, 0.45, 0.95, 0.05, Default, None, 0.0),
        row("2H", 0.35, 0.15, 0.7, 0.35, 0.9, 0.05, Default, None, 0.0),
        row(
            "cpencil", 0.45, 0.4, 0.5, 0.5, 0.85, 0.05, Default, None, 0.0,
        ),
        row("pastel", 0.9, 0.8, 0.3, 0.7, 0.8, 0.04, Custom, Random, 0.0),
        row(
            "crayon", 0.7, 0.6, 0.35, 0.75, 0.85, 0.04, Default, None, 0.0,
        ),
        row(
            "charcoal", 0.35, 1.5, 0.25, 0.85, 0.9, 0.03, Default, None, 0.0,
        ),
        row("spray", 1.2, 6.0, 0.0, 0.3, 0.6, 0.5, Spray, None, 0.0),
        row(
            "marker", 1.0, 0.0, 0.8, 0.15, 0.85, 0.06, Marker, None, 0.45,
        ),
    ]
}

/// Look up a standard brush by name.
pub fn standard_brush(name: &str) -> Option<Brush> {
    standard_brushes().into_iter().find(|b| b.name == name)
}
