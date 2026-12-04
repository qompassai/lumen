//! Conformance run records (`lumen-pipe-run/1`, PIPES.md §8) —
//! the Rust counterpart of `scripts/pipes/run_record.py`'s
//! writer. A run record is evidence, not a claim: every artifact
//! it names is recorded with the SHA-256 of its bytes at write
//! time, and the shared Python verifier re-derives those hashes
//! unchanged (the format is the seam; both writers conform).

use crate::canonical::{canonical_bytes, file_hash, lane_stamp};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Exit codes, stable across all pipe tools (run_record.py).
pub const OK_EXIT: i32 = 0;
pub const USAGE_EXIT: i32 = 2;
pub const REFUSAL_EXIT: i32 = 3;
pub const REVIEW_EXIT: i32 = 4;

/// Current UTC time as an ISO-8601 string, the shape Python's
/// `datetime.now(timezone.utc).isoformat()` produces. Written
/// from the system clock with a hand-rolled civil conversion —
/// run records carry a timestamp, so they are the one pipe
/// artifact that is not byte-deterministic, exactly as with the
/// Python writer.
pub fn utc_now_iso8601() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let tod = secs % 86_400;
    // Civil-from-days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}+00:00",
        year,
        month,
        day,
        tod / 3600,
        (tod % 3600) / 60,
        tod % 60
    )
}

fn entries(mapping: &BTreeMap<String, PathBuf>) -> Value {
    let mut out = Map::new();
    for (name, path) in mapping {
        let sha = file_hash(path).unwrap_or_default();
        out.insert(
            name.clone(),
            serde_json::json!({"path": path.to_string_lossy(), "sha256": sha}),
        );
    }
    Value::Object(out)
}

/// Write a conformance run record beside the gated artifacts.
/// `inputs`/`outputs` map artifact names to file paths; each is
/// recorded with its SHA-256 at write time. The lane stamp is
/// not optional.
#[allow(clippy::too_many_arguments)]
pub fn write_run_record(
    path: &Path,
    pipe_id: &str,
    pipe_version: &str,
    gate_id: &str,
    gate_version: &str,
    inputs: &BTreeMap<String, PathBuf>,
    outputs: &BTreeMap<String, PathBuf>,
    verdict: &str,
    refusals: &[&str],
    ruling_refs: &[&str],
) -> std::io::Result<Value> {
    let mut record = lane_stamp();
    let obj = record.as_object_mut().expect("stamp is an object");
    obj.insert("record".into(), Value::String("lumen-pipe-run/1".into()));
    obj.insert(
        "pipe".into(),
        serde_json::json!({"id": pipe_id, "version": pipe_version}),
    );
    obj.insert(
        "gate".into(),
        serde_json::json!({"id": gate_id, "version": gate_version}),
    );
    obj.insert("recorded_at".into(), Value::String(utc_now_iso8601()));
    obj.insert("inputs".into(), entries(inputs));
    obj.insert("outputs".into(), entries(outputs));
    obj.insert("verdict".into(), Value::String(verdict.into()));
    obj.insert(
        "refusals".into(),
        Value::Array(
            refusals
                .iter()
                .map(|r| Value::String((*r).into()))
                .collect(),
        ),
    );
    obj.insert(
        "ruling_refs".into(),
        Value::Array(
            ruling_refs
                .iter()
                .map(|r| Value::String((*r).into()))
                .collect(),
        ),
    );
    let mut bytes = canonical_bytes(&record);
    bytes.push(b'\n');
    std::fs::write(path, bytes)?;
    Ok(record)
}
