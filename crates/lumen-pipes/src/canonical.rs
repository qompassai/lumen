//! Canonical JSON and hashing — the pipes' one byte form.
//!
//! Mirrors `scripts/pipes/run_record.py`: key-sorted, compact
//! separators, UTF-8 without ASCII escaping. serde_json's default
//! `Map` is a BTreeMap, so a `Value` built from parsed JSON
//! serializes with sorted keys; floats ride serde_json's
//! `float_roundtrip` behaviour, the same fix the workspace
//! applies everywhere freeze hashes are taken over reparsed
//! documents.

use serde_json::Value;
use sha2::{Digest, Sha256};

/// Canonical bytes for a JSON value (no trailing newline; callers
/// add the record newline where the format carries one).
pub fn canonical_bytes(value: &Value) -> Vec<u8> {
    serde_json::to_string(value)
        .expect("a serde_json::Value always serializes")
        .into_bytes()
}

/// Lowercase hex SHA-256 of a byte string.
pub fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// SHA-256 of a file's bytes, as the pipes record artifact hashes.
pub fn file_hash(path: &std::path::Path) -> std::io::Result<String> {
    let bytes = std::fs::read(path)?;
    Ok(sha256_hex(&bytes))
}

/// True iff `s` is a 64-char lowercase hex SHA-256.
pub fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The Qompass lane stamp (PIPES.md §1): a pipe output without
/// the stamp is not a pipe output.
pub fn lane_stamp() -> Value {
    serde_json::json!({
        "lane": "qompass",
        "origin_lane": "qompass",
        "content_label": "sfw",
    })
}

/// The lane intake rule (PIPES.md §1), shared by every module:
/// `sfw` accepts; `nsfw` is a lane mismatch; anything else —
/// including a missing label — is unclassified and defaults to
/// the NSFW side, fail closed. Returns the refusal code and
/// detail, or `None` when the object may be processed.
pub fn check_lane(obj: &Value) -> Option<(&'static str, String)> {
    if !obj.is_object() {
        return Some(("lane_unclassified", "not a JSON object".to_string()));
    }
    match obj.get("content_label") {
        Some(Value::String(s)) if s == "sfw" => None,
        Some(Value::String(s)) if s == "nsfw" => Some((
            "lane_mismatch",
            "content_label is 'nsfw'; Qompass pipes refuse it".to_string(),
        )),
        other => Some((
            "lane_unclassified",
            format!(
                "content_label is {}; unclassified content defaults to the NSFW side and is refused",
                match other {
                    Some(Value::String(s)) => format!("'{s}'"),
                    Some(v) => v.to_string(),
                    None => "None".to_string(),
                }
            ),
        )),
    }
}
