//! The XDTS rate sidecar: the frame rate's carrier.
//!
//! Format `lumen-interchange-xdts-sidecar/1` (Owner
//! ruling 2026-12-01, Item 14B decision walk #1: "Write
//! a rate sidecar beside every XDTS export").
//!
//! The XDTS version-10 schema has no frame-rate field
//! anywhere, so an XDTS file alone cannot say how fast
//! its frames run. The sidecar is a small canonical-JSON
//! document written beside every XDTS export — same file
//! name with `.sidecar.json` appended, the crate's
//! `<out>.loss.json` convention — carrying:
//!
//! - `rate`: the clip's frame rate as the exact
//!   `{num, den}` pair the clip document itself carries,
//!   so the carriage is lossless (24000/1001 stays
//!   24000/1001, never a rounded decimal).
//! - `xdts_sha256`: the SHA-256 of the XDTS file's exact
//!   bytes, so the pairing is checkable — a sidecar
//!   belongs to exactly one XDTS document.
//! - `sidecar_sha256`: the SHA-256 of the canonical JSON
//!   of the sidecar's other fields (`format`, `rate`,
//!   `xdts_sha256`), so an edit to the carried rate after
//!   writing is itself detectable.
//!
//! Like every estate artefact, the sidecar is
//! deterministic: canonical JSON, no timestamps, no host
//! data — twin exports write byte-identical sidecars.
//!
//! The read side ([`parse_xdts_with_sidecar`]) is the
//! pairing-aware reader: with a sidecar present it
//! verifies both hashes before trusting the rate; a
//! mismatch in either is a typed refusal
//! (`INT-XDTS-SIDECAR-MISMATCH`) — the sidecar was
//! altered, or it belongs to a different document. With
//! no sidecar it keeps the pre-sidecar behaviour: the
//! sheet parses and the rate is reported unknown. Legacy
//! exports are never refused for lacking one.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use lumen_vector::canonical::{sha256_hex, to_canonical_json};

use crate::timesheet::Timesheet;
use crate::xdts_parse::{ParsedTimesheet, parse_xdts};
use crate::{InterchangeError, InterchangeResult};

/// The sidecar format tag, written into every sidecar.
pub const XDTS_SIDECAR_FORMAT: &str = "lumen-interchange-xdts-sidecar/1";

/// A rate sidecar: the frame rate of one XDTS export,
/// hash-bound to that export's exact bytes and to its
/// own content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XdtsSidecar {
    /// Frame-rate numerator (the clip document's own
    /// representation).
    pub rate_num: u64,
    /// Frame-rate denominator.
    pub rate_den: u64,
    /// SHA-256 of the XDTS file's bytes, lowercase hex.
    pub xdts_sha256: String,
    /// SHA-256 of the sidecar's own content (see the
    /// module docs), lowercase hex.
    pub sidecar_sha256: String,
}

fn shape_error(message: impl Into<String>) -> InterchangeError {
    InterchangeError::new("INT-XDTS-SIDECAR", message)
}

fn mismatch_error(message: impl Into<String>) -> InterchangeError {
    InterchangeError::new("INT-XDTS-SIDECAR-MISMATCH", message)
}

/// The canonical JSON of the sidecar's content fields —
/// the exact bytes `sidecar_sha256` covers.
fn content_json(rate_num: u64, rate_den: u64, xdts_sha256: &str) -> String {
    let mut rate = Map::new();
    rate.insert("den".to_string(), Value::from(rate_den));
    rate.insert("num".to_string(), Value::from(rate_num));
    let mut root = Map::new();
    root.insert(
        "format".to_string(),
        Value::String(XDTS_SIDECAR_FORMAT.to_string()),
    );
    root.insert("rate".to_string(), Value::Object(rate));
    root.insert(
        "xdts_sha256".to_string(),
        Value::String(xdts_sha256.to_string()),
    );
    to_canonical_json(&Value::Object(root))
}

impl XdtsSidecar {
    /// Builds the sidecar for one finished XDTS export:
    /// the timesheet's rate, bound to the export text's
    /// exact bytes.
    pub fn for_export(sheet: &Timesheet, xdts_text: &str) -> XdtsSidecar {
        let xdts_sha256 = sha256_hex(xdts_text.as_bytes());
        let sidecar_sha256 =
            sha256_hex(content_json(sheet.rate_num, sheet.rate_den, &xdts_sha256).as_bytes());
        XdtsSidecar {
            rate_num: sheet.rate_num,
            rate_den: sheet.rate_den,
            xdts_sha256,
            sidecar_sha256,
        }
    }

    /// The sidecar as canonical JSON (format
    /// `lumen-interchange-xdts-sidecar/1`). Byte-identical
    /// for identical exports.
    pub fn to_json(&self) -> String {
        let mut rate = Map::new();
        rate.insert("den".to_string(), Value::from(self.rate_den));
        rate.insert("num".to_string(), Value::from(self.rate_num));
        let mut root = Map::new();
        root.insert(
            "format".to_string(),
            Value::String(XDTS_SIDECAR_FORMAT.to_string()),
        );
        root.insert("rate".to_string(), Value::Object(rate));
        root.insert(
            "sidecar_sha256".to_string(),
            Value::String(self.sidecar_sha256.clone()),
        );
        root.insert(
            "xdts_sha256".to_string(),
            Value::String(self.xdts_sha256.clone()),
        );
        to_canonical_json(&Value::Object(root))
    }
}

/// Parses and validates a sidecar document. Shape
/// problems refuse as `INT-XDTS-SIDECAR`; a sidecar whose
/// content no longer matches its own integrity hash
/// refuses as `INT-XDTS-SIDECAR-MISMATCH`.
pub fn parse_sidecar(text: &str) -> InterchangeResult<XdtsSidecar> {
    let doc: Value =
        serde_json::from_str(text).map_err(|e| shape_error(format!("sidecar is not JSON: {e}")))?;
    let root = doc
        .as_object()
        .ok_or_else(|| shape_error("sidecar is not an object"))?;
    match root.get("format").and_then(Value::as_str) {
        Some(XDTS_SIDECAR_FORMAT) => {}
        other => {
            return Err(shape_error(format!(
                "sidecar format is {other:?}, not {XDTS_SIDECAR_FORMAT}"
            )));
        }
    }
    let rate = root
        .get("rate")
        .and_then(Value::as_object)
        .ok_or_else(|| shape_error("sidecar rate is missing"))?;
    let rate_num = positive_u64(rate, "num")?;
    let rate_den = positive_u64(rate, "den")?;
    let xdts_sha256 = hash_field(root, "xdts_sha256")?;
    let sidecar_sha256 = hash_field(root, "sidecar_sha256")?;
    let expected = sha256_hex(content_json(rate_num, rate_den, &xdts_sha256).as_bytes());
    if sidecar_sha256 != expected {
        return Err(mismatch_error(
            "sidecar content does not match its sidecar_sha256; \
             the sidecar was altered after it was written",
        ));
    }
    Ok(XdtsSidecar {
        rate_num,
        rate_den,
        xdts_sha256,
        sidecar_sha256,
    })
}

fn positive_u64(object: &Map<String, Value>, field: &str) -> InterchangeResult<u64> {
    match object.get(field).and_then(Value::as_u64) {
        Some(value) if value > 0 => Ok(value),
        _ => Err(shape_error(format!(
            "sidecar rate {field} is missing or not a positive integer"
        ))),
    }
}

fn hash_field(object: &Map<String, Value>, field: &str) -> InterchangeResult<String> {
    match object.get(field).and_then(Value::as_str) {
        Some(text)
            if text.len() == 64
                && text
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) =>
        {
            Ok(text.to_string())
        }
        _ => Err(shape_error(format!(
            "sidecar {field} is missing or not a lowercase hex SHA-256"
        ))),
    }
}

/// The sidecar's path beside an XDTS file: the export's
/// own name with `.sidecar.json` appended, the crate's
/// companion-file convention (as `.loss.json`).
pub fn sidecar_path_for(xdts_path: &Path) -> PathBuf {
    let mut name = xdts_path.as_os_str().to_os_string();
    name.push(".sidecar.json");
    PathBuf::from(name)
}

/// An XDTS sheet read back, with the frame rate the
/// sidecar carried — or `None` when no sidecar was
/// supplied (a legacy export: the rate is unknown, and
/// saying so is the honest read).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XdtsRead {
    /// The parsed timing table.
    pub sheet: ParsedTimesheet,
    /// The frame rate as `(num, den)`, recovered from
    /// the sidecar; `None` when no sidecar was supplied.
    pub rate: Option<(u64, u64)>,
    /// The verified sidecar, when one was supplied.
    pub sidecar: Option<XdtsSidecar>,
}

/// Reads an XDTS document back with its rate sidecar.
///
/// - Sidecar supplied: both hashes are verified before
///   the rate is trusted. A sidecar altered after
///   writing, or one belonging to a different XDTS
///   document, refuses as `INT-XDTS-SIDECAR-MISMATCH`.
/// - No sidecar: the sheet parses as it always has and
///   the rate comes back `None` — unknown, stated,
///   never guessed and never a refusal.
pub fn parse_xdts_with_sidecar(
    xdts_text: &str,
    sidecar_text: Option<&str>,
) -> InterchangeResult<XdtsRead> {
    let sidecar = match sidecar_text {
        None => None,
        Some(text) => {
            let sidecar = parse_sidecar(text)?;
            let actual = sha256_hex(xdts_text.as_bytes());
            if sidecar.xdts_sha256 != actual {
                return Err(mismatch_error(format!(
                    "sidecar is bound to XDTS sha256 {} but the document \
                     hashes to {actual}; the sidecar belongs to a \
                     different document",
                    sidecar.xdts_sha256
                )));
            }
            Some(sidecar)
        }
    };
    let sheet = parse_xdts(xdts_text)?;
    let rate = sidecar.as_ref().map(|s| (s.rate_num, s.rate_den));
    Ok(XdtsRead {
        sheet,
        rate,
        sidecar,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timesheet::timesheet_from_clip_document;
    use crate::xdts::{XdtsOptions, export_xdts};

    fn export() -> (String, XdtsSidecar) {
        let doc = serde_json::json!({
            "name": "cut-1",
            "rate": {"num": 24000, "den": 1001},
            "range": {"start": 0, "end": 23},
            "exposure": [
                {"column": "body", "cells": [
                    {"asset": "a", "start": 0, "end": 23}
                ]}
            ]
        });
        let sheet = timesheet_from_clip_document(&doc).expect("censused");
        let (text, _) = export_xdts(&sheet, &XdtsOptions::default()).expect("exports");
        let sidecar = XdtsSidecar::for_export(&sheet, &text);
        (text, sidecar)
    }

    #[test]
    fn sidecar_round_trips_with_the_exact_rate() {
        let (text, sidecar) = export();
        let parsed = parse_sidecar(&sidecar.to_json()).expect("sidecar parses");
        assert_eq!(parsed, sidecar);
        let read =
            parse_xdts_with_sidecar(&text, Some(&sidecar.to_json())).expect("paired read succeeds");
        assert_eq!(read.rate, Some((24000, 1001)));
    }

    #[test]
    fn a_missing_sidecar_reads_with_rate_unknown() {
        let (text, _) = export();
        let read = parse_xdts_with_sidecar(&text, None).expect("legacy read succeeds");
        assert_eq!(read.rate, None);
        assert!(read.sidecar.is_none());
    }

    #[test]
    fn a_tampered_rate_is_a_mismatch_refusal() {
        let (text, sidecar) = export();
        let tampered = sidecar.to_json().replace("\"num\":24000", "\"num\":24");
        assert_ne!(tampered, sidecar.to_json());
        let error = parse_xdts_with_sidecar(&text, Some(&tampered))
            .expect_err("an edited rate breaks the sidecar's integrity hash");
        assert_eq!(error.code, "INT-XDTS-SIDECAR-MISMATCH");
    }

    #[test]
    fn a_foreign_format_tag_is_refused() {
        let (_, sidecar) = export();
        // Mutate the parsed document rather than the
        // text: canonical JSON escapes `/` as `\/`, so
        // the raw tag never appears verbatim in the
        // serialized form.
        let mut doc: Value = serde_json::from_str(&sidecar.to_json()).expect("json");
        doc["format"] = Value::String("lumen-interchange-xdts-sidecar/2".to_string());
        let error = parse_sidecar(&doc.to_string()).expect_err("unknown format refused");
        assert_eq!(error.code, "INT-XDTS-SIDECAR");
    }
}
