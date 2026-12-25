//! The frozen cel spec: `lumen-cel-spec/1`.
//!
//! A spec is data of record — the shading parameters a
//! production accepts, frozen before any render consumes
//! them. A human edits the same named fields the code
//! writes; [`CelSpec::validate`] judges both surfaces by
//! the one law.

use serde::{Deserialize, Serialize};

use crate::cel_error::{CelResult, err};
use crate::law;

/// The spec document's format tag.
pub const SPEC_FORMAT: &str = "lumen-cel-spec/1";

/// The law's 2-step threshold table (normalised space).
pub const LAW_THRESHOLDS_2: [f32; 1] = [0.18];
/// The law's 3-step threshold table (the default).
pub const LAW_THRESHOLDS_3: [f32; 2] = [0.12, 0.30];
/// The law's 4-step threshold table.
pub const LAW_THRESHOLDS_4: [f32; 3] = [0.12, 0.22, 0.38];

/// The gain law's target: `gain × raw_max` must equal
/// this (the normalised space's headroom, SK-0702 section
/// 2) within [`GAIN_TOLERANCE`].
pub const GAIN_TARGET: f32 = 0.85;
/// Tolerance on the gain pin.
pub const GAIN_TOLERANCE: f32 = 0.01;

/// Band value ratios by name; the defaults are the law's
/// table. A spec may restate them only within the law's
/// shape (lit == 1.00, strictly decreasing, each in (0, 1]).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Ratios {
    /// Lit band ratio — always 1.00 (the base itself).
    pub lit: f32,
    /// Mid band ratio (4-step only).
    pub mid: f32,
    /// Shadow band ratio.
    pub shadow: f32,
    /// Deep band ratio.
    pub deep: f32,
}

impl Default for Ratios {
    fn default() -> Self {
        Ratios {
            lit: law::RATIO_LIT,
            mid: law::RATIO_MID,
            shadow: law::RATIO_SHADOW,
            deep: law::RATIO_DEEP,
        }
    }
}

/// The inverted-hull outline: width as a percentage of
/// the scene's declared subject height, plus the ink
/// colour (a darkened base hue, as data).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Outline {
    /// Hull thickness, percent of subject height, in the
    /// law's [0.4, 1.0] range.
    pub width_pct: f32,
    /// Ink colour, sRGB in [0, 1].
    pub ink: [f32; 3],
}

/// One cel material: a name and its base colour. Band,
/// rim, and spec colours are DERIVED from the base by the
/// law — a spec never carries picked band colours.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CelMaterial {
    /// Material name (unique within the spec).
    pub name: String,
    /// Base colour, sRGB in [0, 1].
    pub base: [f32; 3],
}

/// The frozen cel spec.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CelSpec {
    /// Format tag: [`SPEC_FORMAT`].
    pub format: String,
    /// Register election bound into `lumen-cel-spec/1`
    /// (Phase 2, Phase 1 residual 3): REQUIRED, no default,
    /// part of the governed document. A cel spec's register
    /// is `cel`; anything else is refused by name.
    #[serde(default)]
    pub register: Option<String>,
    /// Band count per material: 2, 3, or 4.
    pub steps: u8,
    /// Band thresholds in normalised post-gain space: the
    /// law's table for the step count, or custom values
    /// strictly increasing in (0, 1).
    pub thresholds: Vec<f32>,
    /// Band value ratios.
    #[serde(default)]
    pub ratios: Ratios,
    /// Rig gain G (see the crate docs' gain discipline).
    pub gain: f32,
    /// The measured sub-light maximum the gain was
    /// derived from: `gain == 0.85 / raw_max`, pinned by
    /// validation.
    pub raw_max: f32,
    /// Optional hue rotation in degrees applied to the
    /// shadow bands only (the law's 5–10° toward
    /// blue/violet; sign sets the direction, range
    /// [-30, 30]).
    #[serde(default)]
    pub shadow_hue_shift_deg: f32,
    /// Specular band threshold in (0, 1) over the spec
    /// term, or `None` — specular killed (the default).
    #[serde(default)]
    pub spec_threshold: Option<f32>,
    /// Value ratio of the spec band's colour over the
    /// base (default 1.25).
    #[serde(default = "default_spec_value_ratio")]
    pub spec_value_ratio: f32,
    /// Rim band threshold in (0, 1) over the grazing term
    /// `1 - dot(n, view)`, or `None` — no rim band.
    #[serde(default)]
    pub rim_threshold: Option<f32>,
    /// Value ratio of the rim band's colour over the base
    /// (default 1.15).
    #[serde(default = "default_rim_value_ratio")]
    pub rim_value_ratio: f32,
    /// The inverted-hull outline, or `None`.
    #[serde(default)]
    pub outline: Option<Outline>,
    /// The cel materials, 1..=16.
    pub materials: Vec<CelMaterial>,
}

fn default_spec_value_ratio() -> f32 {
    1.25
}

fn default_rim_value_ratio() -> f32 {
    1.15
}

impl CelSpec {
    /// A spec carrying the law's defaults for a step count
    /// (thresholds and ratios from the tables, gain pinned
    /// to a stated raw maximum, specular killed, no rim,
    /// no outline). Productions start here and freeze
    /// their deviations as data.
    pub fn law_default(steps: u8, raw_max: f32, materials: Vec<CelMaterial>) -> CelSpec {
        let thresholds = match steps {
            2 => LAW_THRESHOLDS_2.to_vec(),
            4 => LAW_THRESHOLDS_4.to_vec(),
            _ => LAW_THRESHOLDS_3.to_vec(),
        };
        CelSpec {
            format: SPEC_FORMAT.to_string(),
            register: Some("cel".to_string()),
            steps,
            thresholds,
            ratios: Ratios::default(),
            gain: if raw_max > 0.0 {
                GAIN_TARGET / raw_max
            } else {
                0.0
            },
            raw_max,
            shadow_hue_shift_deg: 0.0,
            spec_threshold: None,
            spec_value_ratio: default_spec_value_ratio(),
            rim_threshold: None,
            rim_value_ratio: default_rim_value_ratio(),
            outline: None,
            materials,
        }
    }

    /// Parses a spec document from JSON text.
    pub fn parse(text: &str) -> CelResult<CelSpec> {
        let spec: CelSpec = serde_json::from_str(text)
            .map_err(|e| err("LMN-CEL-001", format!("cel spec does not parse: {e}")))?;
        spec.validate()?;
        Ok(spec)
    }

    /// Serialises the spec in its canonical document form
    /// (field order as declared; the freeze discipline's
    /// stable text).
    pub fn to_document(&self) -> String {
        serde_json::to_string_pretty(self).expect("CelSpec serialises")
    }

    /// The number of bands per material.
    pub fn band_count(&self) -> usize {
        self.thresholds.len() + 1
    }

    /// The value ratio of a band (0 = lowest).
    pub fn band_ratio(&self, band: usize) -> f32 {
        law::band_ratios(self.steps, &self.ratios)[band]
    }

    /// The derived colour of one band of one material, in
    /// sRGB floats. The hue shift applies to the shadow
    /// bands only (bands whose ratio is at or below the
    /// shadow ratio, excluding the lit band).
    pub fn band_colour(&self, material: usize, band: usize) -> [f32; 3] {
        let base = self.materials[material].base;
        let ratio = self.band_ratio(band);
        let shift = if band + 1 < self.band_count() && ratio <= self.ratios.shadow + 1e-6 {
            self.shadow_hue_shift_deg
        } else {
            0.0
        };
        law::band_colour(base, ratio, shift)
    }

    /// The derived rim band colour of one material, if the
    /// rim band is enabled.
    pub fn rim_colour(&self, material: usize) -> Option<[f32; 3]> {
        self.rim_threshold
            .map(|_| law::value_scaled(self.materials[material].base, self.rim_value_ratio))
    }

    /// The derived spec band colour of one material, if
    /// the specular band is enabled.
    pub fn spec_colour(&self, material: usize) -> Option<[f32; 3]> {
        self.spec_threshold
            .map(|_| law::value_scaled(self.materials[material].base, self.spec_value_ratio))
    }

    /// Judges the spec against the law. Every rule is a
    /// named, typed refusal — a spec that fails validation
    /// is not cel, and nothing renders it.
    pub fn validate(&self) -> CelResult<()> {
        if self.format != SPEC_FORMAT {
            return Err(err(
                "LMN-CEL-001",
                format!("format {:?} is not {SPEC_FORMAT:?}", self.format),
            ));
        }
        match self.register.as_deref() {
            None => {
                return Err(err(
                    "LMN-CEL-011",
                    "MissingRegister: key \"register\" is absent: register election is required in lumen-cel-spec/1, with no default and no silent fallback (register law SS2.1 rule 1)"
                        .to_string(),
                ));
            }
            Some("cel") => {}
            Some(other) => {
                return Err(err(
                    "LMN-CEL-011",
                    format!(
                        "CelSpecRegisterMismatch: register {other:?} in a lumen-cel-spec/1 document: the cel spec layer carries the cel register only; per-register spec sets are separate governed artefacts (register law SS2.3)"
                    ),
                ));
            }
        }
        if !(2..=4).contains(&self.steps) {
            return Err(err(
                "LMN-CEL-002",
                format!("steps {} is outside {{2, 3, 4}}", self.steps),
            ));
        }
        if self.thresholds.len() != usize::from(self.steps) - 1 {
            return Err(err(
                "LMN-CEL-003",
                format!(
                    "{} thresholds for {} steps (want {})",
                    self.thresholds.len(),
                    self.steps,
                    self.steps - 1
                ),
            ));
        }
        let mut prev = 0.0f32;
        for &t in &self.thresholds {
            if !t.is_finite() || t <= prev || t >= 1.0 {
                return Err(err(
                    "LMN-CEL-003",
                    format!(
                        "thresholds {:?} are not strictly increasing in (0, 1)",
                        self.thresholds
                    ),
                ));
            }
            prev = t;
        }
        let r = &self.ratios;
        if !(r.lit == 1.0
            && r.mid < r.lit
            && r.shadow < r.mid
            && r.deep < r.shadow
            && r.deep > 0.0
            && [r.lit, r.mid, r.shadow, r.deep]
                .iter()
                .all(|v| v.is_finite()))
        {
            return Err(err(
                "LMN-CEL-004",
                format!(
                    "ratios lit {} / mid {} / shadow {} / deep {} break the law's shape (lit == 1.00, strictly decreasing, in (0, 1])",
                    r.lit, r.mid, r.shadow, r.deep
                ),
            ));
        }
        if !self.gain.is_finite() || self.gain <= 0.0 {
            return Err(err(
                "LMN-CEL-005",
                format!("gain {} is not a positive finite number", self.gain),
            ));
        }
        if !self.raw_max.is_finite() || self.raw_max <= 0.0 || self.raw_max > 1.0 {
            return Err(err(
                "LMN-CEL-005",
                format!("raw_max {} is outside (0, 1]", self.raw_max),
            ));
        }
        if (self.gain * self.raw_max - GAIN_TARGET).abs() > GAIN_TOLERANCE {
            return Err(err(
                "LMN-CEL-005",
                format!(
                    "gain {} x raw_max {} = {} departs from the law's {} by more than {} — the gain is pinned to the measured maximum, never assumed",
                    self.gain,
                    self.raw_max,
                    self.gain * self.raw_max,
                    GAIN_TARGET,
                    GAIN_TOLERANCE
                ),
            ));
        }
        if !self.shadow_hue_shift_deg.is_finite() || self.shadow_hue_shift_deg.abs() > 30.0 {
            return Err(err(
                "LMN-CEL-006",
                format!(
                    "shadow hue shift {} is outside [-30, 30] degrees",
                    self.shadow_hue_shift_deg
                ),
            ));
        }
        if let Some(t) = self.spec_threshold
            && (!t.is_finite() || t <= 0.0 || t >= 1.0)
        {
            return Err(err(
                "LMN-CEL-007",
                format!("spec threshold {t} is outside (0, 1)"),
            ));
        }
        if !self.spec_value_ratio.is_finite()
            || self.spec_value_ratio <= 0.0
            || self.spec_value_ratio > 4.0
        {
            return Err(err(
                "LMN-CEL-007",
                format!(
                    "spec value ratio {} is outside (0, 4]",
                    self.spec_value_ratio
                ),
            ));
        }
        if let Some(t) = self.rim_threshold
            && (!t.is_finite() || t <= 0.0 || t >= 1.0)
        {
            return Err(err(
                "LMN-CEL-008",
                format!("rim threshold {t} is outside (0, 1)"),
            ));
        }
        if !self.rim_value_ratio.is_finite()
            || self.rim_value_ratio <= 0.0
            || self.rim_value_ratio > 4.0
        {
            return Err(err(
                "LMN-CEL-008",
                format!("rim value ratio {} is outside (0, 4]", self.rim_value_ratio),
            ));
        }
        if let Some(o) = &self.outline {
            if !o.width_pct.is_finite() || o.width_pct < 0.4 || o.width_pct > 1.0 {
                return Err(err(
                    "LMN-CEL-009",
                    format!(
                        "outline width {} % of subject height is outside the law's [0.4, 1.0]",
                        o.width_pct
                    ),
                ));
            }
            if o.ink.iter().any(|c| !c.is_finite() || *c < 0.0 || *c > 1.0) {
                return Err(err(
                    "LMN-CEL-009",
                    format!("outline ink {:?} has a component outside [0, 1]", o.ink),
                ));
            }
        }
        if self.materials.is_empty() || self.materials.len() > 16 {
            return Err(err(
                "LMN-CEL-010",
                format!("{} materials is outside 1..=16", self.materials.len()),
            ));
        }
        for (i, m) in self.materials.iter().enumerate() {
            if m.base
                .iter()
                .any(|c| !c.is_finite() || *c < 0.0 || *c > 1.0)
            {
                return Err(err(
                    "LMN-CEL-010",
                    format!(
                        "material {i} ({:?}) base {:?} has a component outside [0, 1]",
                        m.name, m.base
                    ),
                ));
            }
            if self.materials[..i].iter().any(|o| o.name == m.name) {
                return Err(err(
                    "LMN-CEL-010",
                    format!("duplicate material name {:?}", m.name),
                ));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn law_spec() -> CelSpec {
        CelSpec::law_default(
            3,
            0.99,
            vec![
                CelMaterial {
                    name: "cloth".into(),
                    base: [0.30, 0.42, 0.80],
                },
                CelMaterial {
                    name: "skin".into(),
                    base: [0.92, 0.72, 0.58],
                },
            ],
        )
    }

    #[test]
    fn law_default_validates_and_round_trips() {
        let spec = law_spec();
        spec.validate().expect("law default is valid");
        let text = spec.to_document();
        let back = CelSpec::parse(&text).expect("round trip parses");
        assert_eq!(back, spec);
    }

    #[test]
    fn validation_refusals_are_typed() {
        // Validation half: each mutation names its code.
        let mut s = law_spec();
        s.steps = 5;
        assert_eq!(s.validate().unwrap_err().code, "LMN-CEL-002");

        let mut s = law_spec();
        s.thresholds = vec![0.30, 0.12];
        assert_eq!(s.validate().unwrap_err().code, "LMN-CEL-003");

        let mut s = law_spec();
        s.thresholds = vec![0.12];
        assert_eq!(s.validate().unwrap_err().code, "LMN-CEL-003");

        let mut s = law_spec();
        s.ratios.mid = 0.50; // shadow 0.58 no longer sits below mid
        assert_eq!(s.validate().unwrap_err().code, "LMN-CEL-004");

        let mut s = law_spec();
        s.gain = 1.0; // unmeasured gain: 1.0 x 0.99 != 0.85
        assert_eq!(s.validate().unwrap_err().code, "LMN-CEL-005");

        let mut s = law_spec();
        s.outline = Some(Outline {
            width_pct: 1.4,
            ink: [0.0, 0.0, 0.0],
        });
        assert_eq!(s.validate().unwrap_err().code, "LMN-CEL-009");

        let mut s = law_spec();
        s.materials.push(CelMaterial {
            name: "cloth".into(),
            base: [0.0, 0.0, 0.0],
        });
        assert_eq!(s.validate().unwrap_err().code, "LMN-CEL-010");
    }

    #[test]
    fn custom_thresholds_may_replace_the_tables() {
        // Adversarial half: the law admits measured custom
        // thresholds if they keep the normalised shape.
        let mut s = law_spec();
        s.thresholds = vec![0.10, 0.42];
        s.validate()
            .expect("strictly increasing in (0,1) is lawful");
        s.thresholds = vec![0.10, 1.42];
        assert_eq!(s.validate().unwrap_err().code, "LMN-CEL-003");
    }

    #[test]
    fn band_colour_assignment_matches_the_tables() {
        let s = law_spec();
        // 3-step: bands are [deep, shadow, lit].
        assert_eq!(s.band_ratio(0), law::RATIO_DEEP);
        assert_eq!(s.band_ratio(1), law::RATIO_SHADOW);
        assert_eq!(s.band_ratio(2), law::RATIO_LIT);
        // Lit is the base colour itself (to float round-trip).
        let lit = s.band_colour(0, 2);
        for i in 0..3 {
            assert!(
                (lit[i] - s.materials[0].base[i]).abs() < 0.001,
                "lit == base"
            );
        }
    }
}
