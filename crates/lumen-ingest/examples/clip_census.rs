//! Clip census classifier (clip census-and-repair pass,
//! 2026-11-30): for each clip file named on the command line,
//! run the shared core's parser and print the verdict chain.
//!
//! When the first refusal is the quaternion-norm rule, the
//! document is renormalised in memory (the `renormalize_clip`
//! discipline: directions unchanged, cubic rotation channels
//! refused rather than silently altered), thawed, and parsed
//! again, so a clip carrying two defects reports both. A
//! boolean `loop: false` is likewise simulated to `null` (the
//! only unambiguous drift repair) to surface what hides
//! behind it. Nothing is written; this tool only classifies.
//!
//! `--repair IN OUT` performs the census repair: the
//! `renormalize_clip` discipline (directions unchanged,
//! tangents untouched, cubic rotation channels refused) with
//! this pass's own op-log stamp, re-frozen under the emission
//! discipline (serialise once, hash over the reparsed
//! document, insert the freeze textually).
//!
//! `--perturb BEFORE AFTER` instead measures the worst
//! angular difference (degrees) between two documents'
//! rotation channels under the canonical evaluation
//! semantics (step / nlerp / Hermite, result normalised),
//! sampled densely per channel.
//!
//! Usage: clip_census <clip.json> [more clips...]
//!        clip_census --repair <in.json> <out.json>
//!        clip_census --perturb <before.json> <after.json>

use std::process::ExitCode;

use lumen_engine::clip::parse_clip;
use serde_json::Value;

const NORM_EPSILON: f64 = 1e-9;

fn key_norm(value: &Value) -> Option<f64> {
    let components = value.as_array()?;
    if components.len() != 4 {
        return None;
    }
    let mut sum = 0.0;
    for component in components {
        let number = component.as_f64()?;
        sum += number * number;
    }
    Some(sum.sqrt())
}

fn rotation_channels(doc: &Value) -> Vec<(usize, bool)> {
    // (channel index, has cubic keys with off-norm values)
    let mut out = Vec::new();
    let Some(channels) = doc.get("channels").and_then(Value::as_array) else {
        return out;
    };
    for (index, channel) in channels.iter().enumerate() {
        let is_rotation = channel
            .get("target")
            .and_then(|target| target.get("property"))
            .and_then(Value::as_str)
            == Some("rotation");
        if !is_rotation {
            continue;
        }
        let mut cubic_off_norm = false;
        if let Some(keys) = channel.get("keys").and_then(Value::as_array) {
            for key in keys {
                if key.get("interp").and_then(Value::as_str) == Some("cubic") {
                    if let Some(norm) = key.get("value").and_then(key_norm) {
                        if (norm - 1.0).abs() > NORM_EPSILON {
                            cubic_off_norm = true;
                        }
                    }
                }
            }
        }
        out.push((index, cubic_off_norm));
    }
    out
}

/// Renormalises rotation key values in place; returns false
/// when a cubic rotation channel carries off-norm keys (the
/// repair discipline refuses those rather than guessing).
fn renormalise(doc: &mut Value) -> bool {
    if rotation_channels(doc).iter().any(|(_, cubic)| *cubic) {
        return false;
    }
    let Some(channels) = doc.get_mut("channels").and_then(Value::as_array_mut) else {
        return true;
    };
    for channel in channels.iter_mut() {
        let is_rotation = channel
            .get("target")
            .and_then(|target| target.get("property"))
            .and_then(Value::as_str)
            == Some("rotation");
        if !is_rotation {
            continue;
        }
        let Some(keys) = channel.get_mut("keys").and_then(Value::as_array_mut) else {
            continue;
        };
        for key in keys.iter_mut() {
            let Some(value) = key.get_mut("value") else {
                continue;
            };
            let Some(norm) = key_norm(value) else {
                continue;
            };
            if norm == 0.0 || !norm.is_finite() || (norm - 1.0).abs() <= NORM_EPSILON {
                continue;
            }
            if let Some(components) = value.as_array_mut() {
                for component in components.iter_mut() {
                    if let Some(number) = component.as_f64() {
                        *component = serde_json::json!(number / norm);
                    }
                }
            }
        }
    }
    true
}

fn verdict(bytes: &[u8]) -> Result<(), (String, String)> {
    match parse_clip(bytes) {
        Ok(_) => Ok(()),
        Err(error) => Err((error.code().to_string(), error.message().to_string())),
    }
}

fn classify(path: &str) -> String {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => return format!("{path}\tUNREADABLE\t{error}"),
    };
    let (code, message) = match verdict(&bytes) {
        Ok(()) => return format!("{path}\tOK"),
        Err(pair) => pair,
    };
    let mut chain = vec![code.clone()];
    let mut current_message = message.clone();
    let mut doc: Value = match serde_json::from_slice(&bytes) {
        Ok(doc) => doc,
        Err(_) => return format!("{path}\tERR {code}\t{message}"),
    };
    for _ in 0..4 {
        let current = chain.last().expect("chain seeded").clone();
        // The loop shape refusal shares TG-CLIP-WRONG-TYPE with
        // other type errors; its message names it exactly.
        let is_loop_shape = current == "TG-CLIP-WRONG-TYPE"
            && current_message == "loop is not an object or null";
        if current == "TG-CLIP-QUATERNION-NORM" {
            if !renormalise(&mut doc) {
                chain.push("REPAIR-REFUSED-CUBIC".to_string());
                break;
            }
            doc.as_object_mut().map(|object| object.remove("freeze"));
        } else if is_loop_shape {
            if doc.get("loop") == Some(&Value::Bool(false)) {
                doc["loop"] = Value::Null;
            } else {
                chain.push("LOOP-AMBIGUOUS".to_string());
                break;
            }
        } else {
            break;
        }
        let serialised = lumen_engine::canonical::to_canonical_json(&doc);
        match verdict(serialised.as_bytes()) {
            Ok(()) => {
                chain.push("THEN-OK".to_string());
                break;
            }
            Err((next_code, next_message)) => {
                if next_code == current && next_message == current_message {
                    chain.push("STUCK".to_string());
                    break;
                }
                current_message = next_message;
                chain.push(next_code);
            }
        }
    }
    format!("{path}\tERR {}\t{message}", chain.join(" -> "))
}

// ---- repair ----

const REPAIR_COMPILER: &str = "lumen-ingest clip_census repair (2026-11-30)";
const REPAIR_SESSION: &str = "clip-census-repair-20261130";

fn repair(input_path: &str, output_path: &str) -> String {
    use lumen_engine::canonical::to_canonical_json;
    use lumen_engine::clip::freeze_document;
    let bytes = match std::fs::read(input_path) {
        Ok(bytes) => bytes,
        Err(error) => return format!("REPAIR-ERROR read {input_path}: {error}"),
    };
    let mut doc: Value = match serde_json::from_slice(&bytes) {
        Ok(doc) => doc,
        Err(error) => return format!("REPAIR-ERROR {input_path} is not JSON: {error}"),
    };
    let source_freeze = doc
        .get("freeze")
        .and_then(|freeze| freeze.get("sha256"))
        .and_then(Value::as_str)
        .map(str::to_string);
    // Count and measure before changing anything.
    let mut changed = 0usize;
    let mut worst_before = 0.0f64;
    if let Some(channels) = doc.get("channels").and_then(Value::as_array) {
        for channel in channels {
            let is_rotation = channel
                .get("target")
                .and_then(|target| target.get("property"))
                .and_then(Value::as_str)
                == Some("rotation");
            if !is_rotation {
                continue;
            }
            if let Some(keys) = channel.get("keys").and_then(Value::as_array) {
                for key in keys {
                    if let Some(norm) = key.get("value").and_then(key_norm) {
                        let deviation = (norm - 1.0).abs();
                        if deviation > NORM_EPSILON {
                            changed += 1;
                            worst_before = worst_before.max(deviation);
                            if key.get("interp").and_then(Value::as_str) == Some("cubic") {
                                return "REPAIR-REFUSED cubic rotation channel carries \
                                        off-norm keys; renormalising Hermite endpoints \
                                        is an authoring act"
                                    .to_string();
                            }
                        }
                    }
                }
            }
        }
    }
    if !renormalise(&mut doc) {
        return "REPAIR-REFUSED cubic rotation channel".to_string();
    }
    let op_seq = doc
        .get("op_log")
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0);
    if let Some(op_log) = doc.get_mut("op_log").and_then(Value::as_array_mut) {
        op_log.push(serde_json::json!({
            "actor": "agent",
            "op": format!(
                "repair: renormalised {changed} rotation keys to unit norm \
                 (worst dev {worst_before:.6})"
            ),
            "seq": op_seq,
            "session": REPAIR_SESSION,
        }));
    }
    doc.as_object_mut().map(|object| object.remove("freeze"));
    let frozen = match freeze_document(&doc, REPAIR_COMPILER, "tier2-1e-6") {
        Ok(frozen) => frozen,
        Err(error) => return format!("REPAIR-ERROR freeze failed: {error}"),
    };
    let new_freeze = frozen
        .get("freeze")
        .and_then(|freeze| freeze.get("sha256"))
        .and_then(Value::as_str)
        .expect("freeze_document inserts the hash")
        .to_string();
    // Emission discipline: serialise the document once, hash
    // over the reparsed serialisation, insert the freeze
    // textually (the canonical writer's float defect makes a
    // re-serialised freeze block unreliable).
    let mut serialised_doc = frozen.clone();
    serialised_doc
        .as_object_mut()
        .map(|object| object.remove("freeze"));
    let canonical = to_canonical_json(&serialised_doc);
    let freeze_object = serde_json::json!({
        "band": "tier2-1e-6",
        "compiler": REPAIR_COMPILER,
        "sha256": new_freeze,
    });
    let freeze_text = format!("\"freeze\":{}", to_canonical_json(&freeze_object));
    let needle = "\"format\":\"torogao-motion-clip\\/2\",";
    let Some(position) = canonical.find(needle) else {
        return "REPAIR-ERROR canonical form has no format field".to_string();
    };
    let insert_at = position + needle.len();
    let mut out_text = String::with_capacity(canonical.len() + freeze_text.len() + 2);
    out_text.push_str(&canonical[..insert_at]);
    out_text.push_str(&freeze_text);
    out_text.push(',');
    out_text.push_str(&canonical[insert_at..]);
    out_text.push('\n');
    if let Err(error) = std::fs::write(output_path, &out_text) {
        return format!("REPAIR-ERROR write {output_path}: {error}");
    }
    // The repaired clip must parse in the shared core with
    // zero further repair.
    match verdict(out_text.as_bytes()) {
        Ok(()) => format!(
            "REPAIRED keys={changed} worst_dev={worst_before:.6} freeze {} -> {new_freeze}",
            source_freeze.as_deref().unwrap_or("(working)")
        ),
        Err((code, message)) => {
            format!("REPAIR-ERROR repaired clip still refuses: {code} {message}")
        }
    }
}

// ---- perturbation measurement ----

fn quat(value: &Value) -> Option<[f64; 4]> {
    let components = value.as_array()?;
    if components.len() != 4 {
        return None;
    }
    let mut out = [0.0; 4];
    for (slot, component) in out.iter_mut().zip(components.iter()) {
        *slot = component.as_f64()?;
    }
    Some(out)
}

fn normalised(q: [f64; 4]) -> [f64; 4] {
    let norm = q.iter().map(|c| c * c).sum::<f64>().sqrt();
    if norm == 0.0 {
        return q;
    }
    q.map(|c| c / norm)
}

fn evaluate_channel_at(channel: &Value, frame: f64) -> Option<[f64; 4]> {
    let keys = channel.get("keys")?.as_array()?;
    if keys.is_empty() {
        return None;
    }
    let frame_of = |key: &Value| key.get("frame").and_then(Value::as_f64);
    let first = keys.first()?;
    if frame <= frame_of(first)? {
        return quat(first.get("value")?).map(normalised);
    }
    for pair in keys.windows(2) {
        let (k0, k1) = (&pair[0], &pair[1]);
        let (f0, f1) = (frame_of(k0)?, frame_of(k1)?);
        if frame > f1 {
            continue;
        }
        let v0 = quat(k0.get("value")?)?;
        let v1 = quat(k1.get("value")?)?;
        let interp = k0.get("interp").and_then(Value::as_str).unwrap_or("step");
        let u = if f1 > f0 { (frame - f0) / (f1 - f0) } else { 0.0 };
        let value = match interp {
            "linear" => {
                let dot: f64 = v0.iter().zip(v1.iter()).map(|(a, b)| a * b).sum();
                let v1 = if dot < 0.0 { v1.map(|c| -c) } else { v1 };
                [
                    v0[0] + (v1[0] - v0[0]) * u,
                    v0[1] + (v1[1] - v0[1]) * u,
                    v0[2] + (v1[2] - v0[2]) * u,
                    v0[3] + (v1[3] - v0[3]) * u,
                ]
            }
            "cubic" => {
                let dt = f1 - f0;
                let m0 = k0.get("out_tangent").and_then(quat).unwrap_or([0.0; 4]);
                let m1 = k1.get("in_tangent").and_then(quat).unwrap_or([0.0; 4]);
                let (u2, u3) = (u * u, u * u * u);
                let h00 = 2.0 * u3 - 3.0 * u2 + 1.0;
                let h10 = u3 - 2.0 * u2 + u;
                let h01 = -2.0 * u3 + 3.0 * u2;
                let h11 = u3 - u2;
                [
                    h00 * v0[0] + h10 * dt * m0[0] + h01 * v1[0] + h11 * dt * m1[0],
                    h00 * v0[1] + h10 * dt * m0[1] + h01 * v1[1] + h11 * dt * m1[1],
                    h00 * v0[2] + h10 * dt * m0[2] + h01 * v1[2] + h11 * dt * m1[2],
                    h00 * v0[3] + h10 * dt * m0[3] + h01 * v1[3] + h11 * dt * m1[3],
                ]
            }
            _ => v0,
        };
        return Some(normalised(value));
    }
    quat(keys.last()?.get("value")?).map(normalised)
}

fn perturb(before_path: &str, after_path: &str) -> String {
    let load = |path: &str| -> Option<Value> {
        serde_json::from_slice(&std::fs::read(path).ok()?).ok()
    };
    let (Some(before), Some(after)) = (load(before_path), load(after_path)) else {
        return "PERTURB-ERROR unreadable input".to_string();
    };
    let channels_of = |doc: &Value| -> Vec<Value> {
        doc.get("channels")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|channel| {
                channel
                    .get("target")
                    .and_then(|target| target.get("property"))
                    .and_then(Value::as_str)
                    == Some("rotation")
            })
            .collect()
    };
    let (before_channels, after_channels) = (channels_of(&before), channels_of(&after));
    if before_channels.len() != after_channels.len() {
        return "PERTURB-ERROR rotation channel count differs".to_string();
    }
    let (start, end) = (
        before["range"]["start"].as_f64().unwrap_or(0.0),
        before["range"]["end"].as_f64().unwrap_or(0.0),
    );
    let span = (end - start).max(1.0);
    let step = (span / 4000.0).max(0.02);
    let mut worst = 0.0f64;
    for (before_channel, after_channel) in before_channels.iter().zip(after_channels.iter()) {
        let mut t = start;
        while t <= end {
            if let (Some(a), Some(b)) = (
                evaluate_channel_at(before_channel, t),
                evaluate_channel_at(after_channel, t),
            ) {
                let dot: f64 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
                let angle = 2.0 * dot.abs().min(1.0).acos() * 180.0 / std::f64::consts::PI;
                worst = worst.max(angle);
            }
            t += step;
        }
    }
    format!("PERTURB {worst:.4} deg")
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--repair") {
        if args.len() != 3 {
            eprintln!("usage: clip_census --repair <in.json> <out.json>");
            return ExitCode::FAILURE;
        }
        println!("{}", repair(&args[1], &args[2]));
        return ExitCode::SUCCESS;
    }
    if args.first().map(String::as_str) == Some("--perturb") {
        if args.len() != 3 {
            eprintln!("usage: clip_census --perturb <before.json> <after.json>");
            return ExitCode::FAILURE;
        }
        println!("{}", perturb(&args[1], &args[2]));
        return ExitCode::SUCCESS;
    }
    if args.is_empty() {
        eprintln!("usage: clip_census <clip.json> [more clips...]");
        return ExitCode::FAILURE;
    }
    for path in &args {
        println!("{}", classify(path));
    }
    ExitCode::SUCCESS
}
