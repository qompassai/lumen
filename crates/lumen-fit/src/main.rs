//! lumen-fit CLI — the hand surface for the SK-0687 fitting
//! instruments. Every subcommand prints one deterministic JSON
//! report to stdout. Exit codes: 0 = clean, 1 = a gate flagged
//! (sweep), 2 = usage / setup failure (refusals print to stderr).

use lumen_fit::*;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("lumen-fit: {e}");
            ExitCode::from(2)
        }
    }
}

fn need<'a>(args: &'a [String], i: usize, what: &str) -> Result<&'a String, FitError> {
    args.get(i)
        .ok_or_else(|| FitError(format!("missing argument: {what}")))
}

fn opt(args: &[String], flag: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == flag).map(|w| w[1].clone())
}

fn read_file(path: &str) -> Result<Vec<u8>, FitError> {
    std::fs::read(path).map_err(|e| FitError(format!("read {path}: {e}")))
}

fn print_json<T: serde::Serialize>(v: &T) -> Result<ExitCode, FitError> {
    println!(
        "{}",
        serde_json::to_string_pretty(v).map_err(|e| FitError(e.to_string()))?
    );
    Ok(ExitCode::SUCCESS)
}

fn run(args: &[String]) -> Result<ExitCode, FitError> {
    let cmd = need(args, 0, "subcommand")?.as_str();
    match cmd {
        "refgap" => {
            let load_points = |path: &str| -> Result<Vec<[f32; 3]>, FitError> {
                let raw = read_file(path)?;
                let v: serde_json::Value = serde_json::from_slice(&raw)
                    .map_err(|e| FitError(format!("refgap points {path}: {e}")))?;
                let arr = v.get("points").unwrap_or(&v);
                let arr = arr.as_array().ok_or_else(|| FitError(format!("refgap points {path}: not an array")))?;
                arr.iter().map(|p| {
                    let a = p.as_array().filter(|a| a.len() == 3).ok_or_else(|| FitError("refgap point must be [x,y,z]".into()))?;
                    Ok([a[0].as_f64().unwrap_or(f64::NAN) as f32, a[1].as_f64().unwrap_or(f64::NAN) as f32, a[2].as_f64().unwrap_or(f64::NAN) as f32])
                }).collect()
            };
            let cand = load_points(need(args, 1, "candidate.json")?)?;
            let refr = load_points(need(args, 2, "reference.json")?)?;
            print_json(&lumen_fit::refgap::refgap(&cand, &refr)?)
        }
        "agree" => {
            let model = load_model(&read_file(need(args, 1, "model.glb")?)?)?;
            let reference = load_model(&read_file(need(args, 2, "reference.glb")?)?)?;
            print_json(&agree(&model, &reference))
        }
        "sections" => {
            let model = load_model(&read_file(need(args, 1, "model.glb")?)?)?;
            let band = opt(args, "--band")
                .ok_or_else(|| FitError("sections needs --band <y0>:<y1> (metres)".into()))?;
            let (y0, y1) = band
                .split_once(':')
                .ok_or_else(|| FitError("bad --band, want <y0>:<y1>".into()))?;
            let step: f32 = opt(args, "--step-mm")
                .unwrap_or_else(|| "2".into())
                .parse::<f32>()
                .map_err(|_| FitError("bad --step-mm".into()))?
                / 1000.0;
            let mesh = opt(args, "--mesh");
            let profile = sections(
                &model,
                y0.parse().map_err(|_| FitError("bad band y0".into()))?,
                y1.parse().map_err(|_| FitError("bad band y1".into()))?,
                step,
                mesh.as_deref(),
            )?;
            if let Some(ref_path) = opt(args, "--compare") {
                let reference = load_model(&read_file(&ref_path)?)?;
                let ref_profile = sections(
                    &reference,
                    y0.parse().map_err(|_| FitError("bad band y0".into()))?,
                    y1.parse().map_err(|_| FitError("bad band y1".into()))?,
                    step,
                    mesh.as_deref(),
                )?;
                print_json(&serde_json::json!({
                    "operation": "sections-compare",
                    "model": profile,
                    "reference": ref_profile,
                    "peak_height_delta_mm": profile.peak_height_mm - ref_profile.peak_height_mm,
                    "peak_width_delta_mm": profile.peak_width_mm - ref_profile.peak_width_mm,
                    "peak_circumference_delta_mm": profile.peak_circumference_mm - ref_profile.peak_circumference_mm,
                    "peak_circumference_height_delta_mm": profile.peak_circumference_height_mm - ref_profile.peak_circumference_height_mm,
                }))
            } else {
                print_json(&profile)
            }
        }
        "sweep" => {
            let model = load_model(&read_file(need(args, 1, "model.glb")?)?)?;
            let target = opt(args, "--target")
                .ok_or_else(|| FitError("sweep needs --target <name>".into()))?;
            let filter = opt(args, "--mesh").unwrap_or_default();
            let steps: usize = opt(args, "--steps")
                .unwrap_or_else(|| "101".into())
                .parse()
                .map_err(|_| FitError("bad --steps".into()))?;
            let report = sweep(&model, &target, &filter, steps)?;
            let flagged = report.flagged;
            let _ = print_json(&report)?;
            Ok(if flagged {
                ExitCode::from(1)
            } else {
                ExitCode::SUCCESS
            })
        }
        "propose" => {
            let raw = read_file(need(args, 1, "responses.json")?)?;
            let input: ProposeInput = serde_json::from_slice(&raw)
                .map_err(|e| FitError(format!("propose input: {e}")))?;
            print_json(&propose(&input)?)
        }
        "spec-get" => {
            let raw = read_file(need(args, 1, "spec.json")?)?;
            let spec: serde_json::Value =
                serde_json::from_slice(&raw).map_err(|e| FitError(format!("spec parse: {e}")))?;
            let v = spec_get(&spec, need(args, 2, "dotted.path")?)?;
            print_json(&serde_json::json!({"path": args[2], "value": v}))
        }
        "spec-hash" => {
            let raw = read_file(need(args, 1, "spec.json")?)?;
            let spec: serde_json::Value =
                serde_json::from_slice(&raw).map_err(|e| FitError(format!("spec parse: {e}")))?;
            print_json(&serde_json::json!({
                "sha256": sha256_hex(&raw),
                "body_hash": spec_hash(&spec),
            }))
        }
        "spec-set" => {
            let path = need(args, 1, "spec.json")?;
            let raw = read_file(path)?;
            let spec: serde_json::Value =
                serde_json::from_slice(&raw).map_err(|e| FitError(format!("spec parse: {e}")))?;
            let dotted = need(args, 2, "dotted.path")?;
            let expected: serde_json::Value = serde_json::from_str(
                &opt(args, "--expected")
                    .ok_or_else(|| FitError("spec-set needs --expected <json>".into()))?,
            )
            .map_err(|e| FitError(format!("--expected: {e}")))?;
            let value: serde_json::Value = serde_json::from_str(
                &opt(args, "--value")
                    .ok_or_else(|| FitError("spec-set needs --value <json>".into()))?,
            )
            .map_err(|e| FitError(format!("--value: {e}")))?;
            let min = opt(args, "--min")
                .map(|s| s.parse::<f64>())
                .transpose()
                .map_err(|_| FitError("bad --min".into()))?;
            let max = opt(args, "--max")
                .map(|s| s.parse::<f64>())
                .transpose()
                .map_err(|_| FitError("bad --max".into()))?;
            let out = spec_set(&spec, dotted, &expected, &value, min, max)?;
            let text = serde_json::to_string_pretty(&out).map_err(|e| FitError(e.to_string()))?;
            // atomic write: temp file in the same directory, then rename
            let tmp = format!("{path}.tmp-fit");
            std::fs::write(&tmp, format!("{text}\n"))
                .map_err(|e| FitError(format!("write {tmp}: {e}")))?;
            std::fs::rename(&tmp, path).map_err(|e| FitError(format!("rename to {path}: {e}")))?;
            let new_raw = read_file(path)?;
            print_json(&serde_json::json!({
                "path": dotted,
                "value": value,
                "sha256": sha256_hex(&new_raw),
            }))
        }
        other => Err(FitError(format!(
            "unknown subcommand '{other}' — agree | sections | sweep | propose | spec-get | spec-set | spec-hash"
        ))),
    }
}
