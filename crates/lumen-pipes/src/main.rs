//! `lumen-pipes` — the hand face of the graduated canon-pipe
//! tools (PIPES.md §0 graduations, Owner ruling 2026-12-04).
//!
//! Dual-usability, per estate doctrine: every command answers
//! in human-readable text by default and in canonical JSON
//! with `--json`, over the same library queries — the code
//! surface is exact and deterministic, the hand surface is the
//! same answers readable at a glance. Exit codes are the pipe
//! scripts' own: 0 pass, 2 usage, 3 typed refusal, 4 REVIEW.
//!
//! Usage:
//!   lumen-pipes ledger get <key> --ledger <path> [--json]
//!   lumen-pipes ledger decide <key> --ledger <path> [--json]
//!   lumen-pipes ledger list --ledger <path> [--json]
//!   lumen-pipes ledger check --ledger <path> --tree <root> [--json]
//!   lumen-pipes census run <manifest> --out <census.json>
//!       --record-out <run-record.json>
//!   lumen-pipes census check-stale <census.json> <manifest>
//!   lumen-pipes chain register <chain.json> --registry <path>
//!       [--asset <file>] [--json]
//!   lumen-pipes chain validate <chain.json> [--asset <file>] [--json]
//!   lumen-pipes chain get <asset-id> --registry <path> [--json]
//!   lumen-pipes chain list --registry <path> [--json]

use lumen_pipes::canonical::canonical_bytes;
use lumen_pipes::census::{check_stale, refusal_for_code, run_census};
use lumen_pipes::chains::{validate_chain, Registry};
use lumen_pipes::ledger::Ledger;
use lumen_pipes::refusal::PipeRefusal;
use lumen_pipes::run_record::{write_run_record, REFUSAL_EXIT, USAGE_EXIT};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::ExitCode;

fn print_json(value: &Value) {
    let bytes = canonical_bytes(value);
    println!("{}", String::from_utf8_lossy(&bytes));
}

fn refuse_json(refusal: &PipeRefusal) -> ExitCode {
    let value = serde_json::to_value(refusal).unwrap_or(Value::Null);
    print_json(&value);
    ExitCode::from(REFUSAL_EXIT as u8)
}

const USAGE: &str = "usage:\n  lumen-pipes ledger get <key> --ledger <path> [--json]\n  lumen-pipes ledger decide <key> --ledger <path> [--json]\n  lumen-pipes ledger list --ledger <path> [--json]\n  lumen-pipes ledger check --ledger <path> --tree <root> [--json]\n  lumen-pipes census run <manifest> --out <census.json> --record-out <run-record.json>\n  lumen-pipes census check-stale <census.json> <manifest>\n  lumen-pipes chain register <chain.json> --registry <path> [--asset <file>] [--json]\n  lumen-pipes chain validate <chain.json> [--asset <file>] [--json]\n  lumen-pipes chain get <asset-id> --registry <path> [--json]\n  lumen-pipes chain list --registry <path> [--json]";

fn usage() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(USAGE_EXIT as u8)
}

/// Split `--json` out of the argument list.
fn take_json(args: &mut Vec<String>) -> bool {
    if let Some(i) = args.iter().position(|a| a == "--json") {
        args.remove(i);
        true
    } else {
        false
    }
}

/// Value of `--flag <value>`, removed from the argument list.
fn take_flag(args: &mut Vec<String>, flag: &str) -> Option<String> {
    if let Some(i) = args.iter().position(|a| a == flag) {
        if i + 1 < args.len() {
            let v = args[i + 1].clone();
            args.drain(i..=i + 1);
            return Some(v);
        }
    }
    None
}

fn ledger_cmd(args: &mut Vec<String>) -> ExitCode {
    let json = take_json(args);
    let ledger_path = match take_flag(args, "--ledger") {
        Some(p) => PathBuf::from(p),
        None => return usage(),
    };
    let tree_arg = take_flag(args, "--tree");
    let ledger = match Ledger::load(&ledger_path) {
        Ok(l) => l,
        Err(r) => return refuse_json(&r),
    };
    match args.first().map(|s| s.as_str()) {
        Some("get") | Some("decide") if args.len() == 2 => {
            let key = &args[1];
            let result = if args[0] == "decide" {
                ledger.decide(key)
            } else {
                ledger.get(key)
            };
            match result {
                Ok(answer) => {
                    if json {
                        print_json(&serde_json::to_value(&answer).unwrap_or(Value::Null));
                    } else {
                        println!("{} — {}", answer.key, answer.value);
                        println!(
                            "  state: {} · origin: {} ({})",
                            answer.state.as_str(),
                            answer.origin.source,
                            answer.origin.ruling_ref
                        );
                        if let Some(last) = &answer.last_change {
                            println!(
                                "  last change: seq {} {} ({})",
                                last.seq, last.action, last.ruling_ref
                            );
                        }
                    }
                    ExitCode::SUCCESS
                }
                Err(r) => refuse_json(&r),
            }
        }
        Some("list") if args.len() == 1 => {
            if json {
                let rows: Vec<Value> = ledger
                    .entries
                    .iter()
                    .map(|e| {
                        serde_json::json!({
                            "key": e.key, "value": e.value, "state": e.state,
                        })
                    })
                    .collect();
                print_json(&Value::Array(rows));
            } else {
                for e in &ledger.entries {
                    println!("{} — {} [{}]", e.key, e.value, e.state.as_str());
                }
            }
            ExitCode::SUCCESS
        }
        Some("check") if args.len() == 1 => {
            let tree = match &tree_arg {
                Some(p) => PathBuf::from(p),
                None => return usage(),
            };
            let findings = ledger.cross_check(&tree);
            if findings.is_empty() {
                if json {
                    print_json(&serde_json::json!({"cross_check": "pass", "findings": []}));
                } else {
                    println!(
                        "cross-check: PASS — every entry's provenance resolves against the tree"
                    );
                }
                ExitCode::SUCCESS
            } else {
                if json {
                    let rows: Vec<Value> = findings
                        .iter()
                        .map(|f| serde_json::to_value(f).unwrap_or(Value::Null))
                        .collect();
                    print_json(&serde_json::json!({"cross_check": "refused", "findings": rows}));
                } else {
                    for f in &findings {
                        println!("cross-check finding: {f}");
                    }
                }
                ExitCode::from(REFUSAL_EXIT as u8)
            }
        }
        _ => usage(),
    }
}

fn census_cmd(args: &mut Vec<String>) -> ExitCode {
    match args.first().map(|s| s.as_str()) {
        Some("run") if args.len() >= 2 => {
            let manifest = PathBuf::from(&args[1]);
            let out = match take_flag(args, "--out") {
                Some(p) => PathBuf::from(p),
                None => return usage(),
            };
            let record_out = match take_flag(args, "--record-out") {
                Some(p) => PathBuf::from(p),
                None => return usage(),
            };
            match run_census(&manifest) {
                Ok(outcome) => {
                    if std::fs::write(&out, outcome.artifact_bytes()).is_err() {
                        eprintln!("cannot write census artifact {}", out.display());
                        return ExitCode::from(USAGE_EXIT as u8);
                    }
                    let mut inputs: BTreeMap<String, PathBuf> = BTreeMap::new();
                    inputs.insert("manifest".into(), manifest.clone());
                    for (rid, p) in &outcome.files_by_id {
                        inputs.insert(format!("record:{rid}"), p.clone());
                    }
                    let mut outputs: BTreeMap<String, PathBuf> = BTreeMap::new();
                    outputs.insert("census".into(), out.clone());
                    let verdict = if outcome.verified() {
                        "canon verified"
                    } else {
                        "refused"
                    };
                    let codes: Vec<&str> = outcome.refusal_codes.clone();
                    let _ = write_run_record(
                        &record_out,
                        "canon",
                        "1.0",
                        lumen_pipes::census::GATE_ID,
                        lumen_pipes::census::GATE_VERSION,
                        &inputs,
                        &outputs,
                        verdict,
                        &codes,
                        &[],
                    );
                    print_json(&outcome.census);
                    if outcome.verified() {
                        ExitCode::SUCCESS
                    } else {
                        let first = refusal_for_code(outcome.refusal_codes[0]);
                        eprintln!(
                            "{}: census completed with findings; verified state refused (ids: {})",
                            first.code(),
                            outcome.refusal_codes.join(", ")
                        );
                        ExitCode::from(REFUSAL_EXIT as u8)
                    }
                }
                Err(r) => {
                    // Lane refusal: the run record still lands,
                    // with no census artifact (pre-mutation).
                    let mut inputs: BTreeMap<String, PathBuf> = BTreeMap::new();
                    inputs.insert("manifest".into(), manifest.clone());
                    let _ = write_run_record(
                        &record_out,
                        "canon",
                        "1.0",
                        lumen_pipes::census::GATE_ID,
                        lumen_pipes::census::GATE_VERSION,
                        &inputs,
                        &BTreeMap::new(),
                        "refused",
                        &[r.code()],
                        &[],
                    );
                    refuse_json(&r)
                }
            }
        }
        Some("check-stale") if args.len() == 3 => {
            let census = PathBuf::from(&args[1]);
            let manifest = PathBuf::from(&args[2]);
            match check_stale(&census, &manifest) {
                Ok((state, recorded, current)) => {
                    print_json(&serde_json::json!({
                        "state": state, "recorded": recorded, "current": current,
                    }));
                    ExitCode::SUCCESS
                }
                Err(r) => refuse_json(&r),
            }
        }
        _ => usage(),
    }
}

fn chain_cmd(args: &mut Vec<String>) -> ExitCode {
    let json = take_json(args);
    let asset = take_flag(args, "--asset").map(PathBuf::from);
    let registry_arg = take_flag(args, "--registry");
    let asset_bytes = asset.as_ref().and_then(|p| std::fs::read(p).ok());
    match args.first().map(|s| s.as_str()) {
        Some("validate") if args.len() == 2 => {
            let text = match std::fs::read_to_string(&args[1]) {
                Ok(t) => t,
                Err(e) => {
                    return refuse_json(&PipeRefusal::Malformed {
                        detail: format!("{}: {e}", args[1]),
                    })
                }
            };
            let chain: Value = match serde_json::from_str(&text) {
                Ok(v) => v,
                Err(e) => {
                    return refuse_json(&PipeRefusal::Malformed {
                        detail: format!("{}: {e}", args[1]),
                    })
                }
            };
            match validate_chain(&chain, asset_bytes.as_deref()) {
                Ok(()) => {
                    if json {
                        print_json(&serde_json::json!({"accepted": true, "check": "chain"}));
                    } else {
                        println!(
                            "chain complete: {}",
                            chain.get("asset_id").and_then(Value::as_str).unwrap_or("")
                        );
                    }
                    ExitCode::SUCCESS
                }
                Err(r) => refuse_json(&r),
            }
        }
        Some("register") if args.len() == 2 => {
            let registry_path = match &registry_arg {
                Some(p) => PathBuf::from(p),
                None => return usage(),
            };
            let text = match std::fs::read_to_string(&args[1]) {
                Ok(t) => t,
                Err(e) => {
                    return refuse_json(&PipeRefusal::Malformed {
                        detail: format!("{}: {e}", args[1]),
                    })
                }
            };
            let chain: Value = match serde_json::from_str(&text) {
                Ok(v) => v,
                Err(e) => {
                    return refuse_json(&PipeRefusal::Malformed {
                        detail: format!("{}: {e}", args[1]),
                    })
                }
            };
            let mut registry = match Registry::load(&registry_path) {
                Ok(r) => r,
                Err(r) => return refuse_json(&r),
            };
            match registry.register(chain.clone(), asset_bytes.as_deref()) {
                Ok(()) => {
                    if let Err(r) = registry.save(&registry_path) {
                        return refuse_json(&r);
                    }
                    if json {
                        print_json(&serde_json::json!({
                            "registered": chain.get("asset_id").and_then(Value::as_str).unwrap_or(""),
                        }));
                    } else {
                        println!(
                            "registered: {}",
                            chain.get("asset_id").and_then(Value::as_str).unwrap_or("")
                        );
                    }
                    ExitCode::SUCCESS
                }
                Err(r) => refuse_json(&r),
            }
        }
        Some("get") if args.len() == 2 => {
            let registry_path = match &registry_arg {
                Some(p) => PathBuf::from(p),
                None => return usage(),
            };
            let registry = match Registry::load(&registry_path) {
                Ok(r) => r,
                Err(r) => return refuse_json(&r),
            };
            match registry.get(&args[1]) {
                Some(chain) => {
                    if json {
                        print_json(chain);
                    } else {
                        println!(
                            "{} — verdict {}",
                            args[1],
                            chain
                                .get("verdict")
                                .and_then(|v| v.get("status"))
                                .and_then(Value::as_str)
                                .unwrap_or("")
                        );
                    }
                    ExitCode::SUCCESS
                }
                None => refuse_json(&PipeRefusal::Malformed {
                    detail: format!("no chain registered for {}", args[1]),
                }),
            }
        }
        Some("list") if args.len() == 1 => {
            let registry_path = match &registry_arg {
                Some(p) => PathBuf::from(p),
                None => return usage(),
            };
            let registry = match Registry::load(&registry_path) {
                Ok(r) => r,
                Err(r) => return refuse_json(&r),
            };
            let rows = registry.list();
            if json {
                let values: Vec<Value> = rows
                    .iter()
                    .map(|(id, status)| {
                        serde_json::json!({"asset_id": id, "verdict_status": status})
                    })
                    .collect();
                print_json(&Value::Array(values));
            } else if rows.is_empty() {
                println!("registry is empty");
            } else {
                for (id, status) in rows {
                    println!("{id} — {status}");
                }
            }
            ExitCode::SUCCESS
        }
        _ => usage(),
    }
}

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        return usage();
    }
    let cmd = args.remove(0);
    match cmd.as_str() {
        "ledger" => ledger_cmd(&mut args),
        "census" => census_cmd(&mut args),
        "chain" => chain_cmd(&mut args),
        _ => usage(),
    }
}
