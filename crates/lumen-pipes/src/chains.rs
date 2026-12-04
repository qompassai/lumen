//! The keeper-chain registry (`lumen-keeper-chain 1.0`) —
//! graduation candidate (c) of PIPES.md §0.
//!
//! Pipe 4's law: an asset without a complete keeper chain is
//! not a keeper, whatever it looks like. The chain field set is
//! ART-BIBLE.md §1.1, and `scripts/pipes/asset_record_check.py`
//! has enforced completeness one file at a time since the
//! mcp-codify pass. What a script cannot hold is the registry:
//! keeper state is enforcement state at handoff (PIPES.md §0),
//! so the set of registered chains — which assets carry chains,
//! under what verdicts — is itself state a gate reads. This
//! module is that state: register, get, list, validate, over a
//! canonical registry document. Verb shapes mirror ardor's
//! chain tools (register / list / validation) as shape
//! precedent only; this crate has no ardor dependency.
//!
//! Registry law:
//! - registration validates the chain first (completeness, and
//!   the asset's bytes when supplied) — a refused registration
//!   leaves the registry byte-identical;
//! - a registered chain is evidence: re-registering the same
//!   asset id is refused, never an overwrite;
//! - the registry document is canonical JSON with no
//!   timestamps, so registry bytes are a pure function of the
//!   registered set (twin-run determinism).

use crate::canonical::{canonical_bytes, is_sha256_hex, lane_stamp, sha256_hex};
use crate::refusal::PipeRefusal;
use serde_json::Value;
use std::path::Path;

pub const GATE_ID: &str = "lumen-keeper-chain";
pub const GATE_VERSION: &str = "1.0";

const STATUSES: [&str; 3] = ["candidate", "keeper", "rejected"];
const CHAIN_FIELDS: [&str; 13] = [
    "asset_id",
    "game",
    "kind",
    "record_id",
    "canon_refs",
    "prompt_pos",
    "prompt_neg",
    "model",
    "conditioning",
    "seed",
    "finish_ops",
    "sha256",
    "verdict",
];
const MODEL_FIELDS: [&str; 6] = ["filename", "sha256", "sampler", "steps", "cfg", "size"];

fn is_int(v: &Value) -> bool {
    v.is_i64() || v.is_u64()
}

/// Keeper-chain completeness (art bible §1.1) — the Rust port
/// of `asset_record_check.py`'s `check_chain`, refusal for
/// refusal. `asset_bytes`, when supplied, are hashed and
/// compared with the chain's recorded sha256.
pub fn validate_chain(chain: &Value, asset_bytes: Option<&[u8]>) -> Result<(), PipeRefusal> {
    let bad = |detail: &str| PipeRefusal::ChainIncomplete {
        detail: detail.to_string(),
    };
    if !chain.is_object() {
        return Err(bad("chain is not a JSON object"));
    }
    for field in CHAIN_FIELDS {
        if chain.get(field).is_none() {
            return Err(bad(&format!("missing keeper-chain field: {field}")));
        }
    }
    // A chain may additionally carry `session_record` (PIPES.md
    // S.6: until session records land for every route it carries
    // the typed state `absent-unverified`). Like the script of
    // record, validation does not gate on it.
    let record_id = chain.get("record_id").cloned().unwrap_or(Value::Null);
    if record_id.is_null() && chain.get("kind").and_then(Value::as_str) != Some("ui-ornament") {
        return Err(bad("record_id is null only for pure UI ornament"));
    }
    let canon_refs = chain
        .get("canon_refs")
        .and_then(Value::as_array)
        .ok_or_else(|| bad("canon_refs must be a list"))?;
    for r in canon_refs {
        let ok = r.is_object()
            && r.get("id")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.is_empty())
            && r.get("sha256")
                .and_then(Value::as_str)
                .is_some_and(is_sha256_hex);
        if !ok {
            return Err(bad("each canon_ref needs an id and a 64-hex sha256"));
        }
    }
    if !chain
        .get("prompt_pos")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.is_empty())
    {
        return Err(bad("prompt_pos must be the verbatim positive prompt"));
    }
    if !chain.get("prompt_neg").is_some_and(Value::is_string) {
        return Err(bad("prompt_neg must be the verbatim negative prompt"));
    }
    let model = chain
        .get("model")
        .filter(|m| m.is_object())
        .ok_or_else(|| bad("model must be an object"))?;
    for field in MODEL_FIELDS {
        if model.get(field).is_none() {
            return Err(bad(&format!("model is missing field: {field}")));
        }
    }
    if !model
        .get("sha256")
        .and_then(Value::as_str)
        .is_some_and(is_sha256_hex)
    {
        return Err(bad("model.sha256 must be a 64-hex SHA-256"));
    }
    if !chain.get("seed").is_some_and(is_int) {
        return Err(bad("seed must be an integer"));
    }
    let finish_ops = chain
        .get("finish_ops")
        .and_then(Value::as_array)
        .ok_or_else(|| bad("finish_ops must be a list"))?;
    for op in finish_ops {
        let ok = op.is_object()
            && op
                .get("op")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.is_empty());
        if !ok {
            return Err(bad("each finish op names its operation"));
        }
    }
    if !chain
        .get("sha256")
        .and_then(Value::as_str)
        .is_some_and(is_sha256_hex)
    {
        return Err(bad("sha256 must be the 64-hex SHA-256 of the asset"));
    }
    let verdict = chain
        .get("verdict")
        .filter(|v| v.is_object())
        .ok_or_else(|| bad("verdict must be an object"))?;
    let status = verdict.get("status").and_then(Value::as_str);
    if !status.is_some_and(|s| STATUSES.contains(&s)) {
        return Err(bad("verdict.status must be candidate, keeper, or rejected"));
    }
    if status == Some("keeper") {
        let ruling = verdict.get("ruling").and_then(Value::as_str);
        if !ruling.is_some_and(|s| !s.is_empty()) {
            return Err(bad(
                "a keeper verdict names its ruling source (Owner item number / date)",
            ));
        }
    }
    if let Some(bytes) = asset_bytes {
        let actual = sha256_hex(bytes);
        let recorded = chain.get("sha256").and_then(Value::as_str).unwrap_or("");
        if actual != recorded {
            return Err(PipeRefusal::ChainHashMismatch {
                detail: format!("asset bytes hash to {actual}, chain records {recorded}"),
            });
        }
    }
    Ok(())
}

/// The registry document (`keeper-chain-registry/1`).
#[derive(Debug, Clone, PartialEq)]
pub struct Registry {
    chains: Vec<Value>,
}

impl Registry {
    pub fn empty() -> Registry {
        Registry { chains: Vec::new() }
    }

    /// Parse a registry document. Lane law runs first.
    pub fn parse(text: &str) -> Result<Registry, PipeRefusal> {
        let value: Value =
            serde_json::from_str(text).map_err(|e| PipeRefusal::RegistryUnreadable {
                detail: format!("registry does not parse: {e}"),
            })?;
        if value.get("record").and_then(Value::as_str) != Some("keeper-chain-registry/1") {
            return Err(PipeRefusal::RegistryUnreadable {
                detail: "not a keeper-chain-registry/1 document".to_string(),
            });
        }
        if let Some((code, detail)) = crate::canonical::check_lane(&value) {
            return Err(match code {
                "lane_mismatch" => PipeRefusal::LaneMismatch { detail },
                _ => PipeRefusal::LaneUnclassified { detail },
            });
        }
        let chains = value
            .get("chains")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        Ok(Registry { chains })
    }

    /// Load a registry file; a missing file is an empty
    /// registry (registration creates it), an unreadable one is
    /// a typed refusal.
    pub fn load(path: &Path) -> Result<Registry, PipeRefusal> {
        if !path.exists() {
            return Ok(Registry::empty());
        }
        let text = std::fs::read_to_string(path).map_err(|e| PipeRefusal::RegistryUnreadable {
            detail: format!("{}: {e}", path.display()),
        })?;
        Self::parse(&text)
    }

    /// The canonical registry document: lane-stamped, chains
    /// sorted by asset id, no timestamps — a pure function of
    /// the registered set.
    pub fn to_value(&self) -> Value {
        let mut chains = self.chains.clone();
        chains.sort_by(|a, b| {
            let ka = a.get("asset_id").and_then(Value::as_str).unwrap_or("");
            let kb = b.get("asset_id").and_then(Value::as_str).unwrap_or("");
            ka.cmp(kb)
        });
        let mut doc = lane_stamp();
        let obj = doc.as_object_mut().expect("stamp is an object");
        obj.insert(
            "record".into(),
            Value::String("keeper-chain-registry/1".into()),
        );
        obj.insert(
            "gate".into(),
            Value::String(format!("{GATE_ID} {GATE_VERSION}")),
        );
        obj.insert("chains".into(), Value::Array(chains));
        doc
    }

    pub fn to_canonical_bytes(&self) -> Vec<u8> {
        let mut bytes = canonical_bytes(&self.to_value());
        bytes.push(b'\n');
        bytes
    }

    pub fn save(&self, path: &Path) -> Result<(), PipeRefusal> {
        std::fs::write(path, self.to_canonical_bytes()).map_err(|e| {
            PipeRefusal::RegistryUnreadable {
                detail: format!("{}: {e}", path.display()),
            }
        })
    }

    pub fn get(&self, asset_id: &str) -> Option<&Value> {
        self.chains
            .iter()
            .find(|c| c.get("asset_id").and_then(Value::as_str) == Some(asset_id))
    }

    /// Registered asset ids with their verdict statuses, sorted
    /// by asset id — the handoff reader's view of keeper state.
    pub fn list(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = self
            .chains
            .iter()
            .map(|c| {
                (
                    c.get("asset_id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    c.get("verdict")
                        .and_then(|v| v.get("status"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                )
            })
            .collect();
        out.sort();
        out
    }

    /// Register a chain. Validation runs first and is
    /// pre-mutation: a refused registration changes nothing.
    /// A duplicate asset id is refused, never overwritten.
    pub fn register(
        &mut self,
        chain: Value,
        asset_bytes: Option<&[u8]>,
    ) -> Result<(), PipeRefusal> {
        validate_chain(&chain, asset_bytes)?;
        let asset_id = chain
            .get("asset_id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if self.get(&asset_id).is_some() {
            return Err(PipeRefusal::ChainAlreadyRegistered { asset_id });
        }
        self.chains.push(chain);
        Ok(())
    }
}
