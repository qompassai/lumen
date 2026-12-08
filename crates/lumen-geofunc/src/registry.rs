//! The gf-1 registry as data (DESIGN.md section 4).
//!
//! `registry_data.json` is a derived artefact: a mechanical extraction of
//! geofunc 1.0.1's registry modules (parse, never import; the derivation
//! tools live in `tools/` and their gate is G-REG). This module never talks
//! to the Python package at runtime. The data's sha256 is pinned here; a
//! mismatch is a hard failure of the crate, not a warning.

use std::collections::BTreeMap;
use std::fmt;

use serde::Deserialize;
use sha2::{Digest, Sha256};

/// sha256 of the `registry_data.json` bytes this crate was built against
/// (geofunc 1.0.1 registry; G-REG extraction, two independent extractors in
/// agreement).
pub const REGISTRY_DATA_SHA256: &str =
    "87cf26981cb19d7ae35c75ca52d760054c337f4803428445ce1f699c92724483";

/// The raw registry data, embedded at build time.
pub const REGISTRY_DATA: &str = include_str!("../registry_data.json");

/// The `gf.gn.<module>` binding modules (GRAMMAR.md section 1.4: the
/// generated binding modules `gn_v0/` carry nine modules; the callable
/// namespaces are these seven, the other two being package glue). The
/// registry carries no function-level census for the GN surface, so every
/// `gf.gn` call is recorded `GN-UNVERIFIED` by the validator (DESIGN
/// section 5.2).
pub const GN_MODULES: [&str; 7] = ["geo", "math", "func", "color", "texture", "zone", "shader"];

#[derive(Debug)]
pub enum RegistryError {
    /// The embedded data does not hash to the pinned value.
    HashMismatch { pinned: String, actual: String },
    /// The embedded data does not parse.
    Parse(serde_json::Error),
}

impl fmt::Display for RegistryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RegistryError::HashMismatch { pinned, actual } => {
                write!(f, "registry data hash mismatch: pinned {pinned}, data hashes to {actual}")
            }
            RegistryError::Parse(e) => write!(f, "registry data does not parse: {e}"),
        }
    }
}

impl std::error::Error for RegistryError {}

/// One parameter of a word's signature, as parsed from the signature text.
#[derive(Debug, Clone, Deserialize)]
pub struct ParamRecord {
    pub name: String,
    /// `pos` (positional), `kw` (keyword-only), `varpos`, or `varkw`.
    pub kind: String,
    pub has_default: bool,
    /// The default as JSON; non-literal defaults carry a `$expr` marker.
    pub default: serde_json::Value,
}

/// A deprecated keyword record (`_dk` in the registry source).
#[derive(Debug, Clone, Deserialize)]
pub struct DeprecatedKw {
    pub sunset: Option<String>,
    pub note: String,
    pub current_in: Option<String>,
}

/// One registry word record.
#[derive(Debug, Clone, Deserialize)]
pub struct WordRecord {
    pub name: String,
    pub section: String,
    pub status: String,
    pub stage: Option<String>,
    pub kind: String,
    pub layer: String,
    pub signature: Option<String>,
    pub params: Vec<ParamRecord>,
    pub dims: BTreeMap<String, String>,
    pub angle_params: Vec<String>,
    pub returns: String,
    pub version_keys: Vec<String>,
    pub sources: Vec<String>,
    pub verify_route: String,
    pub replaces: Vec<String>,
    pub deprecated_kw: BTreeMap<String, DeprecatedKw>,
    pub pf_alias: String,
    pub modes: serde_json::Value,
    pub exception: Option<String>,
    pub features: BTreeMap<String, serde_json::Value>,
    pub delegate: Option<serde_json::Value>,
    pub milestone: Option<String>,
    pub doc: String,
    pub hold: Option<String>,
    pub formal_from: Option<String>,
    /// The op version profile `gf-1` runs for this word.
    pub profile_version: String,
    /// Admission under gf-1 (the `_admitted()` rule of the package).
    pub admitted: bool,
    pub not_admitted_reason: Option<String>,
    /// Keywords forbidden for this word at gf4 (the registry's table).
    pub forbidden_kw: Vec<String>,
    /// The registry segment minimum for the word's `segments` parameter.
    pub segment_min: Option<i64>,
}

impl WordRecord {
    /// The parameter named `name`, if the signature carries it.
    pub fn param(&self, name: &str) -> Option<&ParamRecord> {
        self.params.iter().find(|p| p.name == name)
    }
}

/// One selector record (`gf.sel.<name>`).
#[derive(Debug, Clone, Deserialize)]
pub struct SelectorRecord {
    pub name: String,
    pub signature: String,
    pub params: Vec<ParamRecord>,
    pub form: String,
    pub lowering: String,
    pub stage: String,
    pub status: String,
    pub since: String,
    pub decision: Option<String>,
    pub layer: String,
    pub layer_rule: Option<String>,
}

/// One texture kind record (`gf.tex.<kind>`).
#[derive(Debug, Clone, Deserialize)]
pub struct TexKind {
    pub signature: String,
    #[serde(rename = "type")]
    pub blender_type: String,
}

/// The profile block of the registry data.
#[derive(Debug, Clone, Deserialize)]
pub struct ProfileBlock {
    pub language: String,
    pub profile: String,
    pub registry_format: u32,
    pub program_names: Vec<String>,
    pub segments_min: BTreeMap<String, i64>,
    pub profile_versions: BTreeMap<String, String>,
}

/// The full registry data artefact.
#[derive(Debug, Clone, Deserialize)]
pub struct RegistryData {
    pub profile: ProfileBlock,
    pub words: Vec<WordRecord>,
    pub selectors: Vec<SelectorRecord>,
    pub tex_kinds: BTreeMap<String, TexKind>,
    pub not_admitted: BTreeMap<String, String>,
    pub forbidden_kw: BTreeMap<String, Vec<String>>,
    pub forbidden_kw_why: BTreeMap<String, String>,
}

/// The loaded registry: the data artefact plus name indexes.
#[derive(Debug)]
pub struct Registry {
    data: RegistryData,
    words_by_name: BTreeMap<String, usize>,
    selectors_by_name: BTreeMap<String, usize>,
}

impl Registry {
    /// Load the embedded registry data, verifying the pinned hash first.
    pub fn load() -> Result<Registry, RegistryError> {
        let mut h = Sha256::new();
        h.update(REGISTRY_DATA.as_bytes());
        let actual = format!("{:x}", h.finalize());
        if actual != REGISTRY_DATA_SHA256 {
            return Err(RegistryError::HashMismatch {
                pinned: REGISTRY_DATA_SHA256.to_string(),
                actual,
            });
        }
        let data: RegistryData =
            serde_json::from_str(REGISTRY_DATA).map_err(RegistryError::Parse)?;
        let words_by_name = data
            .words
            .iter()
            .enumerate()
            .map(|(i, w)| (w.name.clone(), i))
            .collect();
        let selectors_by_name = data
            .selectors
            .iter()
            .enumerate()
            .map(|(i, s)| (s.name.clone(), i))
            .collect();
        Ok(Registry { data, words_by_name, selectors_by_name })
    }

    /// The full data artefact.
    pub fn data(&self) -> &RegistryData {
        &self.data
    }

    /// A word record by name, whether admitted or not.
    pub fn word(&self, name: &str) -> Option<&WordRecord> {
        self.words_by_name.get(name).map(|&i| &self.data.words[i])
    }

    /// A selector record by name (the part after `gf.sel.`).
    pub fn selector(&self, name: &str) -> Option<&SelectorRecord> {
        self.selectors_by_name.get(name).map(|&i| &self.data.selectors[i])
    }

    /// A texture kind record by name (the part after `gf.tex.`).
    pub fn tex_kind(&self, name: &str) -> Option<&TexKind> {
        self.data.tex_kinds.get(name)
    }

    /// All admitted words, in registry order.
    pub fn admitted_words(&self) -> impl Iterator<Item = &WordRecord> {
        self.data.words.iter().filter(|w| w.admitted)
    }

    /// The programme-level names the runtime pre-binds (PROGRAM_NAMES).
    pub fn program_names(&self) -> &[String] {
        &self.data.profile.program_names
    }
}

/// The seed law (DESIGN section 8.2): `seed_for(key)` is the first 32 bits
/// of the sha256 of the key's string form, read big-endian — the same
/// derivation the package's `seed_for` performs.
pub fn seed_for(key: &str) -> u32 {
    let mut h = Sha256::new();
    h.update(key.as_bytes());
    let digest = h.finalize();
    u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_loads_and_census_matches() {
        let reg = Registry::load().expect("registry loads");
        assert_eq!(reg.admitted_words().count(), 88);
        assert_eq!(reg.data().tex_kinds.len(), 9);
        assert_eq!(reg.data().selectors.len(), 16);
        assert_eq!(reg.data().words.len(), 103);
    }
}
