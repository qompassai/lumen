//! Register election for production specs (DESIGN §2, RATIFIED
//! 2026-12-25 08:15 PT). `register` is a REQUIRED field of the
//! production spec and part of its canonical hash. There is no
//! default register and no silent fallback. Contamination is
//! refused BY NAME: every refusal names the register, the key,
//! and the law it violates.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The production spec document's format tag.
pub const SPEC_FORMAT: &str = "lumen-production-spec/1";

/// One of the three registers. Per-register laws stay separate
/// (DESIGN §2.2); a material set is a governed artefact of ONE
/// register, never a toggle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Register {
    Cel,
    StylisedReal,
    Photoreal,
}

impl Register {
    pub fn name(self) -> &'static str {
        match self {
            Register::Cel => "cel",
            Register::StylisedReal => "stylised-real",
            Register::Photoreal => "photoreal",
        }
    }
}

/// Hair shading mode named in the spec.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HairMode {
    /// Palette-only hair: a cel / stylised-real device.
    PaletteOnly,
    /// Authored cards with anisotropic response.
    Card,
    /// Physical strand model.
    StrandPhysical,
}

/// Feature keys a register law judges.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Features {
    /// Subsurface scattering enabled.
    #[serde(default)]
    pub sss_enabled: bool,
    /// Band quantisation requested.
    #[serde(default)]
    pub band_quantisation: bool,
    /// The named ramp set (stylised-real law: must be named,
    /// non-empty). `None` or an empty list is unnamed.
    #[serde(default)]
    pub ramp_set: Option<Vec<String>>,
    /// Hair shading mode.
    pub hair: HairMode,
}

impl Default for HairMode {
    fn default() -> Self {
        HairMode::Card
    }
}

/// One governed material set, tagged with the register it was
/// authored for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MaterialSet {
    pub name: String,
    pub register: Register,
}

/// One scene in the production. A per-scene register override
/// is permitted only as an explicit entry naming the scene and
/// the register (DESIGN §2.1 rule 2); it is recorded in the
/// compilation record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneEntry {
    pub name: String,
    #[serde(default)]
    pub register_override: Option<Register>,
}

/// One rendered layer of a frame, with the register it renders
/// under.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayerEntry {
    pub name: String,
    pub register: Register,
}

/// A declared cross-register composite: the ONLY lawful way
/// layers of differing registers share a frame (DESIGN §2.1
/// rule 3). Gated as a composite, never as either register.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompositeDecl {
    pub layers: Vec<String>,
}

/// The register-elected production spec.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProductionSpec {
    pub format: String,
    /// REQUIRED. Absent = refusal by name (`MissingRegister`).
    /// Modelled as Option so the refusal is the compiler's own
    /// named act, not a parser accident.
    #[serde(default)]
    pub register: Option<Register>,
    pub title: String,
    pub features: Features,
    #[serde(default)]
    pub materials: Vec<MaterialSet>,
    #[serde(default)]
    pub scenes: Vec<SceneEntry>,
    #[serde(default)]
    pub layers: Vec<LayerEntry>,
    #[serde(default)]
    pub composite: Option<CompositeDecl>,
}

/// A refusal by name. `code` is the stable refusal name;
/// `message` names register + key + law.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Refusal {
    pub code: &'static str,
    pub message: String,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}
impl std::error::Error for Refusal {}

fn refuse(code: &'static str, message: String) -> Refusal {
    Refusal { code, message }
}

/// The compilation / gate record: what the compiler accepted,
/// including every per-scene override (DESIGN §2.1 rule 2:
/// overrides are reported in the production's gate record).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CompilationRecord {
    pub register: Register,
    pub spec_hash: String,
    /// (scene, register) for every per-scene override, in spec order.
    pub scene_overrides: Vec<(String, Register)>,
    pub composite_layers: Vec<String>,
}

impl ProductionSpec {
    pub fn parse(text: &str) -> Result<ProductionSpec, Refusal> {
        let spec: ProductionSpec = serde_json::from_str(text)
            .map_err(|e| refuse("SpecParse", format!("production spec does not parse: {e}")))?;
        spec.validate()?;
        Ok(spec)
    }

    /// The elected register, or the MissingRegister refusal.
    pub fn register(&self) -> Result<Register, Refusal> {
        self.register.ok_or_else(|| {
            refuse(
                "MissingRegister",
                "key \"register\" is absent: register election is required, part of the \
                 spec hash, with no default and no silent fallback (register law §2.1 rule 1)"
                    .to_string(),
            )
        })
    }

    /// Canonical document bytes: the spec serialised in declared
    /// field order with the register present. The hash is over
    /// these bytes, so changing only the register changes the hash.
    pub fn canonical_bytes(&self) -> Vec<u8> {
        serde_json::to_string(self)
            .expect("ProductionSpec serialises")
            .into_bytes()
    }

    pub fn spec_hash(&self) -> String {
        let mut h = Sha256::new();
        h.update(self.canonical_bytes());
        format!("{:x}", h.finalize())
    }

    /// Judges the spec against the register law. Every rule is a
    /// named refusal.
    pub fn validate(&self) -> Result<CompilationRecord, Refusal> {
        if self.format != SPEC_FORMAT {
            return Err(refuse(
                "BadFormat",
                format!("format {:?} is not {SPEC_FORMAT:?}", self.format),
            ));
        }
        let reg = self.register()?;
        let f = &self.features;
        // (a) cel + SSS.
        if reg == Register::Cel && f.sss_enabled {
            return Err(refuse(
                "CelSssRefused",
                "register cel, key \"features.sss_enabled\": the cel law forbids SSS \
                 (SSS = 0; SSS bleed is a melt under cel law §2.2 rule 4)"
                    .to_string(),
            ));
        }
        // (b) photoreal + band quantisation.
        if reg == Register::Photoreal && f.band_quantisation {
            return Err(refuse(
                "PhotorealBandQuantisationRefused",
                "register photoreal, key \"features.band_quantisation\": the photoreal \
                 law is physical and energy-conserving; band quantisation is a cel \
                 device (register law §2.2 rule 5)"
                    .to_string(),
            ));
        }
        // (c) stylised-real + unnamed/empty ramp set.
        if reg == Register::StylisedReal {
            let unnamed = match &f.ramp_set {
                None => true,
                Some(v) => v.is_empty() || v.iter().any(|s| s.trim().is_empty()),
            };
            if unnamed {
                return Err(refuse(
                    "StylisedRealUnnamedRampSetRefused",
                    "register stylised-real, key \"features.ramp_set\": the stylised-real \
                     law requires a NAMED ramp set; an unnamed or empty ramp set is \
                     refused (register law §2.2 rule 7)"
                        .to_string(),
                ));
            }
        }
        // (d) photoreal + palette-only hair.
        if reg == Register::Photoreal && f.hair == HairMode::PaletteOnly {
            return Err(refuse(
                "PhotorealPaletteHairRefused",
                "register photoreal, key \"features.hair\": palette-only hair is a cel / \
                 stylised-real device; photoreal hair shades under a named physical \
                 model (register law §2.2 rule 5)"
                    .to_string(),
            ));
        }
        // (e) material set register mismatch.
        for m in &self.materials {
            if m.register != reg {
                return Err(refuse(
                    "MaterialRegisterMismatchRefused",
                    format!(
                        "register {}, key \"materials\": material set {:?} is tagged \
                         register {}; per-register material sets are separate governed \
                         artefacts, never a toggle (register law §2.3)",
                        reg.name(),
                        m.name,
                        m.register.name()
                    ),
                ));
            }
        }
        // (f) layers of differing registers in one frame.
        let frame_registers: Vec<Register> = self.layers.iter().map(|l| l.register).collect();
        let mixed = frame_registers.iter().any(|r| *r != reg);
        if mixed {
            match &self.composite {
                None => {
                    return Err(refuse(
                        "UndeclaredCrossRegisterLayersRefused",
                        format!(
                            "register {}, key \"layers\": layers of differing registers \
                             share one frame with no declared composite; a cross-register \
                             composite must be declared in the spec with its layer list \
                             (register law §2.1 rule 3)",
                            reg.name()
                        ),
                    ));
                }
                Some(c) => {
                    let declared: std::collections::BTreeSet<&str> =
                        c.layers.iter().map(|s| s.as_str()).collect();
                    for l in &self.layers {
                        if !declared.contains(l.name.as_str()) {
                            return Err(refuse(
                                "CompositeLayerListIncompleteRefused",
                                format!(
                                    "register {}, key \"composite.layers\": layer {:?} is \
                                     not in the declared composite's layer list (register \
                                     law §2.1 rule 3)",
                                    reg.name(),
                                    l.name
                                ),
                            ));
                        }
                    }
                }
            }
        }
        Ok(CompilationRecord {
            register: reg,
            spec_hash: self.spec_hash(),
            scene_overrides: self
                .scenes
                .iter()
                .filter_map(|s| s.register_override.map(|r| (s.name.clone(), r)))
                .collect(),
            composite_layers: self
                .composite
                .as_ref()
                .map(|c| c.layers.clone())
                .unwrap_or_default(),
        })
    }
}
