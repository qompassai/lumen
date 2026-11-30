//! Repairs a frozen clip whose rotation keys were stored
//! unnormalised (per-frame nlerp samples written raw by the
//! authoring compiler): every rotation key value is scaled
//! to unit norm — its rotation direction is unchanged — the
//! repair is entered in the clip's op log, and the document
//! is re-frozen.
//!
//! Usage: `renormalize_clip <in.json> <out.frozen.json>`
//!
//! Refuses a rotation channel carrying `cubic` segments:
//! renormalising a Hermite segment's endpoint values
//! without re-deriving its tangents would change the
//! segment's shape, which is an authoring act, not a
//! repair.
//!
//! The freeze follows the emission discipline the ingest
//! Phase 0 record established for this workspace's
//! serde_json float-parsing defect (iterated parse/format
//! does not reach a fixpoint for a share of values, so a
//! hash computed over an in-memory document need not match
//! the hash over its serialised form): serialise once,
//! reparse those exact bytes, compute the freeze hash over
//! the reparsed document, and insert the freeze block into
//! the serialised text — never re-serialising the values —
//! then verify the result through the canonical parser.

use std::process::ExitCode;

use lumen_engine::canonical::to_canonical_json;
use lumen_engine::clip::{freeze_document, freeze_hash, parse_clip};
use serde_json::Value;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        eprintln!("usage: renormalize_clip <in.json> <out.frozen.json>");
        return ExitCode::from(2);
    }
    match run(&args[1], &args[2]) {
        Ok(summary) => {
            println!("{summary}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("renormalize refused: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Inserts a top-level `"freeze"` entry into a canonical
/// JSON object text, at its sorted position, without
/// touching the serialised values.
fn insert_freeze(text: &str, freeze_json: &str) -> Result<String, Box<dyn std::error::Error>> {
    let bytes = text.as_bytes();
    if bytes.first() != Some(&b'{') {
        return Err("canonical text is not an object".into());
    }
    // Scan top-level entries: (key, entry_start, entry_end).
    let mut index = 1usize;
    let mut insert_at: Option<usize> = None;
    let skip_string = |mut i: usize| -> usize {
        i += 1; // opening quote
        while i < bytes.len() {
            match bytes[i] {
                b'\\' => i += 2,
                b'"' => return i + 1,
                _ => i += 1,
            }
        }
        i
    };
    let skip_value = |mut i: usize| -> usize {
        let mut depth = 0i64;
        while i < bytes.len() {
            match bytes[i] {
                b'"' => {
                    i = skip_string(i);
                    continue;
                }
                b'{' | b'[' => depth += 1,
                b'}' | b']' => {
                    if depth == 0 {
                        return i;
                    }
                    depth -= 1;
                    if depth == 0 {
                        return i + 1;
                    }
                }
                b',' if depth == 0 => return i,
                _ => {}
            }
            i += 1;
        }
        i
    };
    while index < bytes.len() && bytes[index] != b'}' {
        let entry_start = index;
        let key_end = skip_string(index);
        let key: String = serde_json::from_slice(&bytes[index..key_end])?;
        // The ':' sits at key_end; the value starts after it.
        let entry_end = skip_value(key_end + 1);
        if key.as_str() > "freeze" {
            insert_at = Some(entry_start);
            break;
        }
        index = entry_end;
        if index < bytes.len() && bytes[index] == b',' {
            index += 1;
        }
    }
    let entry = format!("\"freeze\":{freeze_json}");
    let out = match insert_at {
        Some(at) => format!("{}{entry},{}", &text[..at], &text[at..]),
        None => {
            // Append as the last entry (before the closing brace).
            let close = text.rfind('}').ok_or("no closing brace")?;
            if close == 1 {
                format!("{{{entry}}}")
            } else {
                format!("{},{entry}}}", &text[..close])
            }
        }
    };
    Ok(out)
}

fn run(input: &str, output: &str) -> Result<String, Box<dyn std::error::Error>> {
    let bytes = std::fs::read(input)?;
    let mut doc: Value = serde_json::from_slice(&bytes)?;
    let source_freeze = doc
        .get("freeze")
        .and_then(|freeze| freeze.get("sha256"))
        .and_then(Value::as_str)
        .unwrap_or("none")
        .to_string();
    let mut changed = 0usize;
    let mut worst_before = 0.0f64;
    if let Some(channels) = doc.get_mut("channels").and_then(Value::as_array_mut) {
        for channel in channels.iter_mut() {
            let is_rotation = channel
                .get("target")
                .and_then(|target| target.get("property"))
                .and_then(Value::as_str)
                == Some("rotation");
            if !is_rotation {
                continue;
            }
            if let Some(keys) = channel.get_mut("keys").and_then(Value::as_array_mut) {
                for key in keys.iter_mut() {
                    if key.get("interp").and_then(Value::as_str) == Some("cubic") {
                        return Err(
                            "a rotation channel carries a cubic segment; renormalising its \
                             values without re-deriving tangents is an authoring act, not \
                             a repair"
                                .into(),
                        );
                    }
                    if let Some(value) = key.get_mut("value").and_then(Value::as_array_mut) {
                        let components: Vec<f64> = value
                            .iter()
                            .map(|component| component.as_f64().unwrap_or(0.0))
                            .collect();
                        if components.len() != 4 {
                            continue;
                        }
                        let norm = components
                            .iter()
                            .map(|component| component * component)
                            .sum::<f64>()
                            .sqrt();
                        if norm == 0.0 || (norm - 1.0).abs() <= 1e-9 {
                            continue;
                        }
                        worst_before = worst_before.max((norm - 1.0).abs());
                        for (slot, component) in value.iter_mut().zip(components.iter()) {
                            *slot = serde_json::json!(component / norm);
                        }
                        changed += 1;
                    }
                }
            }
        }
    }
    let op_log = doc
        .get_mut("op_log")
        .and_then(Value::as_array_mut)
        .ok_or("clip carries no op_log array")?;
    let seq = op_log.len() as u64;
    op_log.push(serde_json::json!({
        "actor": "agent",
        "op": format!(
            "renormalised {changed} rotation keys to unit norm (worst dev {worst_before:.4}); \
             directions unchanged; src freeze {}",
            &source_freeze[..source_freeze.len().min(12)]
        ),
        "seq": seq,
        "session": "vmd-authoring-20261130",
    }));
    doc.as_object_mut()
        .ok_or("document root is not an object")?
        .remove("freeze");
    // Validate through the core's own freeze path (the
    // returned document is discarded; the freeze below is
    // assembled under the emission discipline).
    freeze_document(
        &doc,
        "lumen-ingest renormalize_clip (2026-11-30)",
        "tier2-1e-6",
    )?;
    let serialised = to_canonical_json(&doc);
    let reparsed: Value = serde_json::from_slice(serialised.as_bytes())?;
    let hash = freeze_hash(&reparsed);
    let freeze_json = to_canonical_json(&serde_json::json!({
        "band": "tier2-1e-6",
        "compiler": "lumen-ingest renormalize_clip (2026-11-30)",
        "sha256": hash,
    }));
    let final_text = insert_freeze(&serialised, &freeze_json)?;
    parse_clip(final_text.as_bytes())?;
    std::fs::write(output, &final_text)?;
    Ok(format!(
        "renormalised {changed} rotation keys (worst deviation {worst_before:.6}); \
         source freeze {source_freeze} -> repaired freeze {hash}; wrote {output}"
    ))
}
