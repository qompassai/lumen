//! The standing conformance corpus manifest (DESIGN section 13): the
//! geofunc conformance suite's 291 programmes and the 25 public examples,
//! pinned by hash. The corpus itself lives in an estate corpus seat (data,
//! not source); this manifest is the host's identification of it —
//! per-programme sha256, source, licence, and the golden record's outcome
//! — stamped with the registry hash it was censused under. A copy ships in
//! each engine crate, hash-pinned here the same way the registry data is.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// sha256 of the `corpus_manifest.json` bytes this crate was built
/// against. Set by the tranche-2 corpus tooling run; see BUILD-T1T3.md.
pub const CORPUS_MANIFEST_SHA256: &str =
    "7100bcbf0691182dca4f0a0ca3b3f08b5f5e0ebb073d9a863a3e9c7d61de63fb";

/// The raw corpus manifest, embedded at build time.
pub const CORPUS_MANIFEST: &str = include_str!("../corpus_manifest.json");

#[derive(Debug)]
pub enum CorpusError {
    HashMismatch { pinned: String, actual: String },
    Parse(serde_json::Error),
}

impl fmt::Display for CorpusError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CorpusError::HashMismatch { pinned, actual } => {
                write!(f, "corpus manifest hash mismatch: pinned {pinned}, data hashes to {actual}")
            }
            CorpusError::Parse(e) => write!(f, "corpus manifest does not parse: {e}"),
        }
    }
}

impl std::error::Error for CorpusError {}

/// One conformance-suite programme's manifest entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CorpusEntry {
    pub id: String,
    pub family: String,
    /// sha256 of the programme text (the case's `text` field, verbatim).
    pub sha256: String,
    /// The golden record's outcome class: the case ran and produced its
    /// reference GLB.
    pub golden_ok: bool,
    /// The golden record's error class when not ok (e.g. `Refused`).
    #[serde(default)]
    pub golden_error: Option<String>,
    /// `core`, `reserved`, or `informative` (the suite's own tier).
    pub tier: String,
    /// `strict` or `permissive` (the case's declared namespace).
    pub namespace: String,
    /// The case needs the curve extra-objects add-on.
    #[serde(default)]
    pub extra: bool,
}

/// One public example's manifest entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExampleEntry {
    pub slug: String,
    pub licence: String,
    /// sha256 of the shipped `pred.py`.
    pub pred_py_sha256: String,
    /// sha256 of the shipped `pred.glb` — the G-DET-1 expectation of record.
    pub pred_glb_sha256: String,
}

/// The corpus manifest artefact.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CorpusManifest {
    /// The registry data hash the corpus was censused under.
    pub registry_sha256: String,
    /// Where the entries were derived from (artefact + version).
    pub source: String,
    pub programmes: Vec<CorpusEntry>,
    pub examples: Vec<ExampleEntry>,
}

impl CorpusManifest {
    /// Load the embedded manifest, verifying the pinned hash first.
    pub fn load() -> Result<CorpusManifest, CorpusError> {
        let mut h = Sha256::new();
        h.update(CORPUS_MANIFEST.as_bytes());
        let actual = format!("{:x}", h.finalize());
        if actual != CORPUS_MANIFEST_SHA256 {
            return Err(CorpusError::HashMismatch {
                pinned: CORPUS_MANIFEST_SHA256.to_string(),
                actual,
            });
        }
        serde_json::from_str(CORPUS_MANIFEST).map_err(CorpusError::Parse)
    }

    /// Programme entries by id.
    pub fn by_id(&self) -> BTreeMap<&str, &CorpusEntry> {
        self.programmes.iter().map(|e| (e.id.as_str(), e)).collect()
    }
}

/// sha256 hex of a text's UTF-8 bytes (the manifest's programme hash).
pub fn text_sha256(text: &str) -> String {
    let mut h = Sha256::new();
    h.update(text.as_bytes());
    format!("{:x}", h.finalize())
}
