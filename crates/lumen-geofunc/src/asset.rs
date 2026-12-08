//! The freeze asset format `geofunc-programme/1` (DESIGN section 9):
//! manifest types, version discipline, and bundle read/write. The freeze
//! verb itself is tranche 5; the format types live here from the start so
//! every earlier tranche records against the real shape.
//!
//! Versioning rules (section 9.3): the format version is the `/1` suffix;
//! readers refuse a format major they do not implement; fields are
//! additive within a major. A change to the programme *text* is a new
//! asset, never a revision; a parameter-only change is a new revision
//! with a `supersedes` link to the previous manifest's hash.

use std::fmt;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// The format token of the asset manifest.
pub const FORMAT: &str = "geofunc-programme/1";

#[derive(Debug)]
pub enum AssetError {
    /// The manifest's format token is not one this reader implements.
    Format(String),
    Io(std::io::Error),
    Json(serde_json::Error),
}

impl fmt::Display for AssetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AssetError::Format(t) => write!(f, "unsupported asset format {t:?}"),
            AssetError::Io(e) => write!(f, "asset io: {e}"),
            AssetError::Json(e) => write!(f, "asset manifest does not parse: {e}"),
        }
    }
}

impl std::error::Error for AssetError {}

/// One parameter of the frozen census: the value *as frozen*, in corpus
/// number style, with its byte span in the programme text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FrozenParameter {
    pub name: String,
    pub value: String,
    pub span: [usize; 2],
}

/// The canon block: the normalisation pin and the exact vocabulary the
/// programme was validated against.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CanonBlock {
    pub pin: String,
    pub registry_sha256: String,
    pub gf_profile: String,
}

/// The validator's verdict as recorded at freeze time (kept separate from
/// the executor's verdict — DESIGN section 5.6).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ValidatorBlock {
    pub verdict: String,
    #[serde(default)]
    pub notes: Vec<String>,
}

/// The executor posture a freeze ran under.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExecutorBlock {
    pub blender: String,
    pub blender_sha256: String,
    pub geofunc: String,
    pub gf_namespace: String,
    /// `absent` or `present` (DESIGN section 11).
    pub extra_objects: String,
}

/// The fused run's summary counts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunBlock {
    pub ok: bool,
    pub dt: f64,
    pub n_verts: u64,
    pub n_faces: u64,
    pub n_objects: u64,
}

/// Hashes of the bundle's derived artefacts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutputsBlock {
    pub fused_glb_sha256: String,
    #[serde(default)]
    pub parts_glb_sha256: Option<String>,
    #[serde(default)]
    pub ledger_sha256: Option<String>,
}

/// One material-slot binding (part -> slot), DESIGN section 14.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaterialSlot {
    pub part: String,
    pub slot: String,
}

/// One pivot record (DESIGN section 15): the authored local frame and the
/// composed assembled frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pivot {
    pub part: String,
    pub point: [f64; 3],
    pub axis: [f64; 3],
    #[serde(default)]
    pub limits_deg: Option<[f64; 2]>,
}

/// One LOD level record (DESIGN section 16).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LodLevel {
    pub level: u32,
    pub glb_sha256: String,
    /// `parameter` or `decimation`.
    pub method: String,
    pub faces: u64,
}

/// The LOD arm's record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LodBlock {
    pub levels: Vec<LodLevel>,
}

/// The collision arm's record (DESIGN section 17).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CollisionBlock {
    pub record_sha256: String,
    pub builder: String,
    pub budgets: CollisionBudgets,
}

/// The collision budgets of record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CollisionBudgets {
    pub threshold: f64,
    pub hull_cap: u32,
    pub volume_error_cap: f64,
}

/// Provenance is recorded, never laundered (DESIGN section 9.2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Provenance {
    /// `human` or `model`.
    pub kind: String,
    pub detail: String,
}

/// The `geofunc-programme/1` manifest (`asset.json` in the bundle).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssetManifest {
    pub format: String,
    pub asset_id: String,
    pub revision: u64,
    pub sample_key: String,
    pub seed: u32,
    pub programme_sha256: String,
    pub executed_programme_sha256: String,
    pub parameters: Vec<FrozenParameter>,
    pub canon: CanonBlock,
    pub validator: ValidatorBlock,
    pub executor: ExecutorBlock,
    pub run: RunBlock,
    pub outputs: OutputsBlock,
    #[serde(default)]
    pub material_slots: Vec<MaterialSlot>,
    #[serde(default)]
    pub pivots: Vec<Pivot>,
    #[serde(default)]
    pub lod: Option<LodBlock>,
    #[serde(default)]
    pub collision: Option<CollisionBlock>,
    pub provenance: Provenance,
    /// The previous revision's manifest sha256, or null at revision 1.
    #[serde(default)]
    pub supersedes: Option<String>,
}

impl AssetManifest {
    /// Read and format-check a bundle's `asset.json`.
    pub fn read(bundle: &Path) -> Result<AssetManifest, AssetError> {
        let text = std::fs::read_to_string(bundle.join("asset.json")).map_err(AssetError::Io)?;
        let manifest: AssetManifest = serde_json::from_str(&text).map_err(AssetError::Json)?;
        if manifest.format != FORMAT {
            return Err(AssetError::Format(manifest.format.clone()));
        }
        Ok(manifest)
    }

    /// Write the manifest into a bundle directory (the caller owns the
    /// rest of the bundle's contents).
    pub fn write(&self, bundle: &Path) -> Result<(), AssetError> {
        if self.format != FORMAT {
            return Err(AssetError::Format(self.format.clone()));
        }
        let text = serde_json::to_string_pretty(self).map_err(AssetError::Json)?;
        std::fs::write(bundle.join("asset.json"), text + "\n").map_err(AssetError::Io)?;
        Ok(())
    }
}
