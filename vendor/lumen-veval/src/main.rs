//! veval — human-usable verdict-pack surface over visual-evaluator-core.
//!
//! Usage: veval evaluate <input.json>
//! Exit: 0 = no FAIL checks, 1 = at least one FAIL, 2 = input error.
//! NOT_MEASURABLE never fails the run and never counts as a pass; it
//! is printed in the pack and in the summary line.

use lumen_veval::json;
use lumen_veval::{Verdict, evaluate, verdict_pack};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 || args[1] != "evaluate" {
        eprintln!("usage: veval evaluate <input.json>");
        return ExitCode::from(2);
    }
    let text = match std::fs::read_to_string(&args[2]) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("cannot read {}: {e}", args[2]);
            return ExitCode::from(2);
        }
    };
    let input = match json::parse(&text) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("input is not valid JSON: {e}");
            return ExitCode::from(2);
        }
    };
    if input.get("format").and_then(json::Json::as_str) != Some("eval-input/1") {
        eprintln!("input format must be \"eval-input/1\"");
        return ExitCode::from(2);
    }
    let results = evaluate(&input);
    let pack = verdict_pack(&input, &results);
    println!("{}", json::to_canonical(&pack));
    let fails = results
        .iter()
        .filter(|r| r.verdict == Verdict::Fail)
        .count();
    let nm = results
        .iter()
        .filter(|r| r.verdict == Verdict::NotMeasurable)
        .count();
    eprintln!(
        "veval: {} checks, {} FAIL, {} NOT_MEASURABLE — look verdict NOT CARRIED (Owner's eye)",
        results.len(),
        fails,
        nm
    );
    if fails > 0 {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}
