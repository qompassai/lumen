//! The canon census (`lumen-canon-census 1.0`) — graduation
//! candidate (b) of PIPES.md §0: the Rust port of
//! `scripts/pipes/canon_census.py`, beside the shipped
//! lumen-canon machinery whose gate/refusal forms it extends.
//!
//! The port is byte-faithful: over the same manifest and record
//! set it produces the same census artifact bytes, the same
//! state hash, the same refusal codes in the same order, and
//! the same exit discipline as the script of record. The script
//! stays in tree as the parity oracle; the crate's battery pins
//! both shipped fixture sets against the script's own outputs.
//!
//! Checks (PIPES.md §4): counts (declared vs found); orphans in
//! both directions (manifest entries with no file, record files
//! the manifest does not declare, references to ids that do not
//! resolve, id mismatches); differentiation per declared pair
//! (name equality is a collision outright; descriptor overlap
//! is reported numerically — the machine reports, the Owner
//! decides); sanitization of shippable fields against the
//! project denylist (findings carry field locations; nothing is
//! edited); staleness via the recorded state hash.
//!
//! Every record passes the lane gate first; a lane refusal
//! aborts the census pre-mutation — no census artifact exists
//! for a refused run.

use crate::canonical::{canonical_bytes, check_lane, file_hash, sha256_hex};
use crate::refusal::PipeRefusal;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

pub const GATE_ID: &str = "lumen-canon-census";
pub const GATE_VERSION: &str = "1.0";

/// One completed census: the artifact value (the exact document
/// the script writes), the refusal codes it carries in script
/// order, and the record files it read (for the run record).
#[derive(Debug)]
pub struct CensusOutcome {
    pub census: Value,
    pub refusal_codes: Vec<&'static str>,
    pub files_by_id: BTreeMap<String, PathBuf>,
}

impl CensusOutcome {
    pub fn verified(&self) -> bool {
        self.refusal_codes.is_empty()
    }
    /// The artifact bytes the script of record writes:
    /// canonical JSON plus a trailing newline.
    pub fn artifact_bytes(&self) -> Vec<u8> {
        let mut bytes = canonical_bytes(&self.census);
        bytes.push(b'\n');
        bytes
    }
    pub fn state_hash(&self) -> &str {
        self.census
            .get("state_hash")
            .and_then(Value::as_str)
            .unwrap_or("")
    }
}

fn load_json(path: &Path) -> Result<Value, PipeRefusal> {
    let text = std::fs::read_to_string(path).map_err(|e| PipeRefusal::Malformed {
        detail: format!("{}: {e}", path.display()),
    })?;
    serde_json::from_str(&text).map_err(|e| PipeRefusal::Malformed {
        detail: format!("{}: {e}", path.display()),
    })
}

/// SHA-256 over the canonical (id, file-hash) set — the state a
/// census ran against, and the staleness yardstick.
fn record_state_hash(files_by_id: &BTreeMap<String, PathBuf>) -> String {
    let mut items: Vec<(String, String)> = files_by_id
        .iter()
        .map(|(rid, p)| (rid.clone(), file_hash(p).unwrap_or_default()))
        .collect();
    items.sort();
    let array: Vec<Value> = items
        .into_iter()
        .map(|(a, b)| Value::Array(vec![Value::String(a), Value::String(b)]))
        .collect();
    sha256_hex(&canonical_bytes(&Value::Array(array)))
}

fn descriptor_tokens(record: &Value) -> BTreeSet<String> {
    let mut tokens = BTreeSet::new();
    if let Some(name) = record.get("display_name").and_then(Value::as_str) {
        for tok in name.to_lowercase().split_whitespace() {
            tokens.insert(tok.to_string());
        }
    }
    if let Some(invs) = record.get("identity_invariants").and_then(Value::as_array) {
        for inv in invs {
            if let Some(name) = inv.get("name").and_then(Value::as_str) {
                tokens.insert(name.to_lowercase());
            }
        }
    }
    tokens
}

fn round4(x: f64) -> f64 {
    (x * 10_000.0).round() / 10_000.0
}

/// Run the census over a manifest. A lane refusal on any record
/// aborts with that refusal (the script's `census is None`
/// path); malformed inputs are typed refusals, never panics.
pub fn run_census(manifest_path: &Path) -> Result<CensusOutcome, PipeRefusal> {
    let manifest = load_json(manifest_path)?;
    let base = manifest_path
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    let base = base.canonicalize().unwrap_or(base);
    let declared = manifest
        .get("records")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut records: HashMap<String, Value> = HashMap::new();
    let mut files_by_id: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut orphans: Vec<Value> = Vec::new();

    for entry in &declared {
        let rid = entry.get("id").and_then(Value::as_str).unwrap_or("");
        let rel = entry.get("file").and_then(Value::as_str).unwrap_or("");
        let path = base.join(rel);
        let path = path.canonicalize().unwrap_or(path);
        if !path.exists() {
            orphans.push(serde_json::json!({"kind": "manifest_without_file", "id": rid}));
            continue;
        }
        let record = load_json(&path)?;
        if let Some((code, detail)) = check_lane(&record) {
            return Err(match code {
                "lane_mismatch" => PipeRefusal::LaneMismatch {
                    detail: format!("{rid}: {detail}"),
                },
                _ => PipeRefusal::LaneUnclassified {
                    detail: format!("{rid}: {detail}"),
                },
            });
        }
        let found_id = record.get("id").and_then(Value::as_str);
        if found_id != Some(rid) {
            orphans.push(serde_json::json!({
                "kind": "id_mismatch", "id": rid, "found": found_id,
            }));
        }
        records.insert(rid.to_string(), record);
        files_by_id.insert(rid.to_string(), path);
    }

    let declared_files: BTreeSet<PathBuf> = declared
        .iter()
        .map(|e| {
            let p = base.join(e.get("file").and_then(Value::as_str).unwrap_or(""));
            p.canonicalize().unwrap_or(p)
        })
        .collect();
    let mut dir_files: Vec<PathBuf> = std::fs::read_dir(&base)
        .map(|rd| {
            rd.filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| {
                    p.file_name()
                        .map(|n| n.to_string_lossy().ends_with(".record.json"))
                        .unwrap_or(false)
                })
                .collect()
        })
        .unwrap_or_default();
    dir_files.sort();
    for path in dir_files {
        let canon = path.canonicalize().unwrap_or_else(|_| path.clone());
        if !declared_files.contains(&canon) {
            orphans.push(serde_json::json!({
                "kind": "file_without_manifest",
                "file": path.file_name().unwrap_or_default().to_string_lossy(),
            }));
        }
    }

    let declared_ids: BTreeSet<&str> = declared
        .iter()
        .filter_map(|e| e.get("id").and_then(Value::as_str))
        .collect();
    // The script iterates records in manifest (insertion) order.
    for entry in &declared {
        let rid = entry.get("id").and_then(Value::as_str).unwrap_or("");
        let Some(record) = records.get(rid) else {
            continue;
        };
        if let Some(refs) = record.get("references").and_then(Value::as_array) {
            for r in refs {
                if let Some(r) = r.as_str() {
                    if !declared_ids.contains(r) {
                        orphans.push(serde_json::json!({
                            "kind": "unresolved_reference", "id": rid, "references": r,
                        }));
                    }
                }
            }
        }
    }

    let mut refusal_codes: Vec<&'static str> = Vec::new();
    if !orphans.is_empty() {
        refusal_codes.push("canon_orphan");
    }

    let mut differentiation: Vec<Value> = Vec::new();
    if let Some(pairs) = manifest.get("declared_pairs").and_then(Value::as_array) {
        for pair in pairs {
            let pair_arr = pair.as_array().cloned().unwrap_or_default();
            let a_id = pair_arr.first().and_then(Value::as_str).unwrap_or("");
            let b_id = pair_arr.get(1).and_then(Value::as_str).unwrap_or("");
            let a = records.get(a_id);
            let b = records.get(b_id);
            match (a, b) {
                (Some(a), Some(b)) => {
                    if a.get("display_name") == b.get("display_name") {
                        differentiation.push(serde_json::json!({
                            "pair": pair, "verdict": "collision",
                        }));
                        refusal_codes.push("differentiation_collision");
                    } else {
                        let ta = descriptor_tokens(a);
                        let tb = descriptor_tokens(b);
                        let union = ta.union(&tb).count();
                        let overlap = if union == 0 {
                            0.0
                        } else {
                            ta.intersection(&tb).count() as f64 / union as f64
                        };
                        differentiation.push(serde_json::json!({
                            "pair": pair, "verdict": "distinct",
                            "descriptor_overlap": round4(overlap),
                        }));
                    }
                }
                _ => {
                    differentiation.push(serde_json::json!({
                        "pair": pair, "verdict": "unresolved",
                    }));
                }
            }
        }
    }

    let mut hits: Vec<Value> = Vec::new();
    let denylist: Vec<&str> = manifest
        .get("denylist")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let shippable: Vec<&str> = manifest
        .get("shippable_fields")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let mut sorted_ids: Vec<&String> = records.keys().collect();
    sorted_ids.sort();
    for rid in sorted_ids {
        let record = &records[rid];
        for field in &shippable {
            let Some(value) = record.get(field).and_then(Value::as_str) else {
                continue;
            };
            for term in &denylist {
                if value.contains(term) {
                    hits.push(serde_json::json!({
                        "record": rid, "field": field, "term": term,
                    }));
                }
            }
        }
    }
    if !hits.is_empty() {
        refusal_codes.push("sanitization_hit");
    }

    let verified = refusal_codes.is_empty();
    let mut census = Map::new();
    census.insert(
        "counts".into(),
        serde_json::json!({"declared": declared.len(), "found": records.len()}),
    );
    census.insert("differentiation".into(), Value::Array(differentiation));
    census.insert(
        "gate".into(),
        Value::String(format!("{GATE_ID} {GATE_VERSION}")),
    );
    census.insert("orphans".into(), Value::Array(orphans));
    census.insert(
        "project".into(),
        manifest.get("project").cloned().unwrap_or(Value::Null),
    );
    census.insert("sanitization_hits".into(), Value::Array(hits));
    census.insert(
        "state_hash".into(),
        Value::String(record_state_hash(&files_by_id)),
    );
    census.insert("verified".into(), Value::Bool(verified));

    Ok(CensusOutcome {
        census: Value::Object(census),
        refusal_codes,
        files_by_id,
    })
}

/// Map a census refusal code string back to its typed refusal.
pub fn refusal_for_code(code: &str) -> PipeRefusal {
    match code {
        "canon_orphan" => PipeRefusal::CanonOrphan,
        "differentiation_collision" => PipeRefusal::DifferentiationCollision,
        "sanitization_hit" => PipeRefusal::SanitizationHit,
        "census_stale" => PipeRefusal::CensusStale,
        other => PipeRefusal::Malformed {
            detail: format!("unknown census refusal code {other}"),
        },
    }
}

/// Staleness (the script's `--check-stale`): recompute the state
/// hash over the manifest and compare with the census on file.
/// Returns ("CURRENT"|"STALE", recorded, current).
pub fn check_stale(
    census_path: &Path,
    manifest_path: &Path,
) -> Result<(String, String, String), PipeRefusal> {
    let census = load_json(census_path)?;
    let recorded = census
        .get("state_hash")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let outcome = run_census(manifest_path).map_err(|e| match e {
        PipeRefusal::LaneMismatch { .. } | PipeRefusal::LaneUnclassified { .. } => {
            PipeRefusal::LaneUnclassified {
                detail: "census re-run refused; staleness unknown".to_string(),
            }
        }
        other => other,
    })?;
    let current = outcome.state_hash().to_string();
    let state = if current == recorded {
        "CURRENT"
    } else {
        "STALE"
    };
    Ok((state.to_string(), recorded, current))
}
