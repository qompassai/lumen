//! The probe CLI — the crate's code surface (DESIGN section 3): every
//! mechanism drivable to surgical precision from the command line.
//!
//! Verbs:
//!   validate <prog.py> [--namespace strict|permissive]
//!   params <prog.py> [--set KEY=VALUE ...]   (no --set: list the census)
//!   canon --min x,y,z --max x,y,z            (canon1 matrix, bit-exact)
//!   corpus                                   (the standing corpus manifest)
//!   doctor  --blender P --python P --driver P --prepare P --work-root P
//!   run <prog.py> --seed-key K [--namespace strict|permissive] (+ doctor's flags)
//!   run <prog.py> --seed-key K --export parts   (parts mode: + parts GLB and ledger)
//!   census <prog.py>                            (the static part census, DESIGN 10.3)
//!   ledger-check --prog P --ledger L --parts-json J --parts-glb G --fused-glb F
//!   prepare <mesh> (+ doctor's flags)
//!
//! Output is JSON on stdout; the exit code is 0 for a completed verb
//! (a verdict is data, not an exit code), 2 for usage errors, 1 for
//! infrastructure failures of the probe itself.

use std::path::PathBuf;
use std::process::ExitCode;

use lumen_geofunc::bridge::{self, BridgeConfig, Namespace};
use lumen_geofunc::{canon, corpus, ledger, params, partcensus, program, registry, validate};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("geofunc_probe: {e}");
            ExitCode::from(2)
        }
    }
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
}

fn has_flag(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

fn positional(args: &[String], skip: usize) -> Option<String> {
    args.iter().filter(|a| !a.starts_with("--")).nth(skip).cloned()
}

fn bridge_config(args: &[String]) -> Result<BridgeConfig, String> {
    let need = |name: &str| {
        flag(args, name).ok_or_else(|| format!("missing required flag {name}"))
    };
    let mut cfg = BridgeConfig::new(
        PathBuf::from(need("--blender")?),
        PathBuf::from(need("--python")?),
        PathBuf::from(need("--driver")?),
        PathBuf::from(need("--prepare")?),
        PathBuf::from(need("--work-root")?),
    );
    if let Some(t) = flag(args, "--timeout-s") {
        cfg.timeout_s = t.parse().map_err(|_| "bad --timeout-s".to_string())?;
    }
    if let Some(m) = flag(args, "--mem-gb") {
        cfg.mem_gb = m.parse().map_err(|_| "bad --mem-gb".to_string())?;
    }
    cfg.extra_objects = has_flag(args, "--extra-objects");
    Ok(cfg)
}

fn namespace(args: &[String]) -> Namespace {
    match flag(args, "--namespace").as_deref() {
        Some("permissive") => Namespace::Permissive,
        _ => Namespace::Strict,
    }
}

fn print_json(v: &serde_json::Value) {
    println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
}

fn run(args: &[String]) -> Result<ExitCode, String> {
    let verb = args.first().map(|s| s.as_str()).unwrap_or("");
    match verb {
        "validate" => {
            let path = positional(args, 1).ok_or("usage: validate <prog.py>")?;
            let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
            let reg = registry::Registry::load().map_err(|e| e.to_string())?;
            let mode = if namespace(args) == Namespace::Permissive {
                validate::NamespaceMode::Permissive
            } else {
                validate::NamespaceMode::Strict
            };
            let verdict = validate::validate(&reg, &text, mode);
            let (notes, external) = match &verdict {
                validate::Verdict::Valid { notes, external_routes } => {
                    (notes.clone(), external_routes.clone())
                }
                _ => (Vec::new(), Vec::new()),
            };
            let (params, _) = params::find_params(&text, usize::MAX);
            print_json(&serde_json::json!({
                "verdict": verdict.class(),
                "rendered": verdict.render(),
                "cause": verdict.cause(),
                "notes": notes,
                "external_routes": external,
                "params_total": params.len(),
                "params_surfaced": params.len().min(params::MAX_SLIDERS),
            }));
            Ok(ExitCode::SUCCESS)
        }
        "params" => {
            let path = positional(args, 1).ok_or("usage: params <prog.py>")?;
            let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
            let sets: Vec<(String, f64)> = args
                .windows(2)
                .filter(|w| w[0] == "--set")
                .map(|w| {
                    let (k, v) = w[1].split_once('=').ok_or("bad --set (want KEY=VALUE)")?;
                    Ok((k.to_string(), v.parse::<f64>().map_err(|_| "bad --set value")?))
                })
                .collect::<Result<_, String>>()?;
            let (found, _) = params::find_params(&text, usize::MAX);
            if sets.is_empty() {
                let list: Vec<serde_json::Value> = found
                    .iter()
                    .map(|p| serde_json::to_value(p).unwrap_or_default())
                    .collect();
                print_json(&serde_json::json!({"params": list}));
                return Ok(ExitCode::SUCCESS);
            }
            let mut values: Vec<Option<f64>> = vec![None; found.len()];
            for (key, value) in &sets {
                let idx = found
                    .iter()
                    .position(|p| &p.key == key)
                    .ok_or_else(|| format!("no parameter named {key}"))?;
                values[idx] = Some(*value);
            }
            let new = params::apply_params(&text, &found, &values)?;
            print!("{new}");
            Ok(ExitCode::SUCCESS)
        }
        "constants-check" => {
            let a = positional(args, 1).ok_or("usage: constants-check <a.py> <b.py>")?;
            let b = positional(args, 2).ok_or("usage: constants-check <a.py> <b.py>")?;
            let ta = std::fs::read_to_string(&a).map_err(|e| e.to_string())?;
            let tb = std::fs::read_to_string(&b).map_err(|e| e.to_string())?;
            print_json(&serde_json::json!({
                "only_constants_changed": params::only_constants_changed(&ta, &tb),
            }));
            Ok(ExitCode::SUCCESS)
        }
        "canon" => {
            let parse3 = |name: &str| -> Result<[f64; 3], String> {
                let raw = flag(args, name).ok_or_else(|| format!("missing {name}"))?;
                let parts: Vec<f64> = raw
                    .split(',')
                    .map(|p| p.trim().parse::<f64>())
                    .collect::<Result<_, _>>()
                    .map_err(|_| format!("bad {name}"))?;
                parts.try_into().map_err(|_| format!("{name} wants x,y,z"))
            };
            let (center, scale) = canon::norm_from_bounds(parse3("--min")?, parse3("--max")?);
            let matrix = canon::compose_norm_matrix(center, scale);
            let bits: Vec<String> = matrix
                .iter()
                .flatten()
                .map(|v| format!("{:016x}", v.to_bits()))
                .collect();
            print_json(&serde_json::json!({
                "canon": canon::CANON_VERSION,
                "center": center,
                "scale": scale,
                "matrix": matrix,
                "matrix_bits": bits,
            }));
            Ok(ExitCode::SUCCESS)
        }
        "corpus" => {
            let manifest = corpus::CorpusManifest::load().map_err(|e| e.to_string())?;
            print_json(&serde_json::json!({
                "registry_sha256": manifest.registry_sha256,
                "source": manifest.source,
                "programmes": manifest.programmes.len(),
                "examples": manifest.examples.len(),
            }));
            Ok(ExitCode::SUCCESS)
        }
        "doctor" => {
            let cfg = bridge_config(args)?;
            match bridge::doctor(&cfg) {
                Ok(report) => {
                    print_json(&serde_json::to_value(&report).unwrap_or_default());
                    Ok(ExitCode::SUCCESS)
                }
                Err(class) => {
                    print_json(&serde_json::json!({"class": class.name(), "detail": class.detail()}));
                    Ok(ExitCode::from(1))
                }
            }
        }
        "run" => {
            let path = positional(args, 1).ok_or("usage: run <prog.py> --seed-key K")?;
            let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
            let seed_key = flag(args, "--seed-key").ok_or("missing --seed-key")?;
            let cfg = bridge_config(args)?;
            if flag(args, "--export").as_deref() == Some("parts") {
                let outcome = bridge::run_parts(&cfg, &text, &seed_key, namespace(args));
                print_json(&serde_json::json!({
                    "class": outcome.class.name(),
                    "detail": outcome.class.detail(),
                    "record": outcome.record,
                    "glb": outcome.glb.as_ref().map(|p| p.to_string_lossy().to_string()),
                    "parts_glb": outcome.parts_glb.as_ref().map(|p| p.to_string_lossy().to_string()),
                    "ledger": outcome.ledger_path.as_ref().map(|p| p.to_string_lossy().to_string()),
                    "job_dir": outcome.job_dir.to_string_lossy().to_string(),
                }));
                return Ok(if outcome.class == bridge::RunClass::Ok {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::from(1)
                });
            }
            let outcome = bridge::run(&cfg, &text, &seed_key, namespace(args));
            print_json(&serde_json::json!({
                "class": outcome.class.name(),
                "detail": outcome.class.detail(),
                "record": outcome.record,
                "glb": outcome.glb.as_ref().map(|p| p.to_string_lossy().to_string()),
                "job_dir": outcome.job_dir.to_string_lossy().to_string(),
            }));
            Ok(if outcome.class == bridge::RunClass::Ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            })
        }
        "census" => {
            let path = positional(args, 1).ok_or("usage: census <prog.py>")?;
            let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
            let prog = program::Program::parse(&text);
            match partcensus::census_programme(&prog) {
                Ok(c) => {
                    print_json(&serde_json::json!({
                        "shape": c.shape.as_str(),
                        "result_name": c.result_name,
                        "result_source": c.result_source,
                        "parts": c.parts.iter().map(|p| serde_json::json!({
                            "name": p.name,
                            "raw_name": p.raw_name,
                            "source": p.source,
                            "status": p.status,
                            "notes": p.notes,
                        })).collect::<Vec<_>>(),
                        "notes": c.notes,
                    }));
                    Ok(ExitCode::SUCCESS)
                }
                Err(cause) => {
                    print_json(&serde_json::json!({"census": "UNCENSUSABLE", "cause": cause}));
                    Ok(ExitCode::from(1))
                }
            }
        }
        "ledger-check" => {
            let need = |name: &str| {
                flag(args, name).ok_or_else(|| format!("missing required flag {name}"))
            };
            let prog_path = need("--prog")?;
            let text = std::fs::read_to_string(&prog_path).map_err(|e| e.to_string())?;
            let prog = program::Program::parse(&text);
            let census = partcensus::census_programme(&prog)
                .map_err(|c| format!("census refused: {c}"))?;
            let report: ledger::PartsReport = serde_json::from_str(
                &std::fs::read_to_string(need("--parts-json")?).map_err(|e| e.to_string())?,
            )
            .map_err(|e| format!("parts report does not parse: {e}"))?;
            let led: ledger::Ledger = serde_json::from_str(
                &std::fs::read_to_string(need("--ledger")?).map_err(|e| e.to_string())?,
            )
            .map_err(|e| format!("ledger does not parse: {e}"))?;
            let nodes = ledger::glb_node_faces(&PathBuf::from(need("--parts-glb")?))
                .map_err(|e| e.to_string())?;
            let fused_faces = match bridge::glb_cap_check(&PathBuf::from(need("--fused-glb")?)) {
                bridge::CapVerdict::Ok { faces, .. } => faces,
                other => return Err(format!("fused GLB cap check: {other:?}")),
            };
            match ledger::verify_ledger(&census, &report, &led, &nodes, fused_faces) {
                Ok(()) => {
                    print_json(&serde_json::json!({"ok": true, "accounted": led.accounted()}));
                    Ok(ExitCode::SUCCESS)
                }
                Err(e) => {
                    print_json(&serde_json::json!({"ok": false, "error": e}));
                    Ok(ExitCode::from(1))
                }
            }
        }
        "prepare" => {
            let path = positional(args, 1).ok_or("usage: prepare <mesh>")?;
            let cfg = bridge_config(args)?;
            let outcome = bridge::prepare(&cfg, &PathBuf::from(path));
            print_json(&serde_json::json!({
                "class": outcome.class.name(),
                "detail": outcome.class.detail(),
                "record": outcome.record,
                "glb": outcome.glb.as_ref().map(|p| p.to_string_lossy().to_string()),
                "job_dir": outcome.job_dir.to_string_lossy().to_string(),
            }));
            Ok(if outcome.class == bridge::RunClass::Ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            })
        }
        _ => Err(format!(
            "unknown verb {verb:?} (want validate|params|canon|corpus|doctor|run|census|ledger-check|prepare)"
        )),
    }
}
