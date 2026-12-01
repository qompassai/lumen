//! garment-cat — the catalogue tooling CLI.
//!
//! Usage:
//!   garment-cat <catalogue-dir> list
//!   garment-cat <catalogue-dir> get <id>
//!   garment-cat <catalogue-dir> validate
//!   garment-cat <catalogue-dir> census
//!   garment-cat <catalogue-dir> resolve <id> <body.json> [assignment.json]
//!   garment-cat hash <document.json>
//!
//! Refusals print `GTM-*: ...` to stderr and exit 2; usage
//! errors exit 1. All document output is canonical JSON.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use lumen_garment::{Body, Catalogue, resolve, sha256_hex, to_canonical_json};
use serde_json::{Map, Value};

fn fail(code: u8, msg: &str) -> ExitCode {
    eprintln!("{msg}");
    ExitCode::from(code)
}

fn read(path: &Path) -> Result<String, ExitCode> {
    std::fs::read_to_string(path)
        .map_err(|e| fail(2, &format!("cannot read {}: {e}", path.display())))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        return fail(
            1,
            "usage: garment-cat <catalogue-dir> list|get <id>|validate|census|\
             resolve <id> <body.json> [assignment.json]; or garment-cat hash <document.json>",
        );
    }
    if args[1] == "hash" {
        let text = match read(Path::new(&args[2])) {
            Ok(t) => t,
            Err(code) => return code,
        };
        let value: Value = match serde_json::from_str(&text) {
            Ok(v) => v,
            Err(e) => return fail(2, &format!("GTM-PARSE: malformed JSON: {e}")),
        };
        println!("{}", sha256_hex(to_canonical_json(&value).as_bytes()));
        return ExitCode::SUCCESS;
    }
    let dir = PathBuf::from(&args[1]);
    let catalogue = match Catalogue::open(&dir) {
        Ok(c) => c,
        Err(e) => return fail(2, &e.to_string()),
    };
    match args[2].as_str() {
        "list" => {
            for entry in catalogue.entries() {
                println!("{}\t{}\t{}", entry.id, entry.kind, entry.sha256);
            }
            ExitCode::SUCCESS
        }
        "get" => {
            if args.len() < 4 {
                return fail(1, "usage: garment-cat <dir> get <id>");
            }
            match catalogue.get(&args[3]) {
                Ok(template) => {
                    println!("{}", to_canonical_json(&template.to_value()));
                    ExitCode::SUCCESS
                }
                Err(e) => fail(2, &e.to_string()),
            }
        }
        "validate" | "census" => match catalogue.freeze_census() {
            Ok(census) => {
                println!(
                    "entries={} garments={} hair={}",
                    census.entries, census.garments, census.hair
                );
                for style_id in &census.style_ids {
                    println!("style-ref\t{style_id}");
                }
                ExitCode::SUCCESS
            }
            Err(e) => fail(2, &e.to_string()),
        },
        "resolve" => {
            if args.len() < 5 {
                return fail(
                    1,
                    "usage: garment-cat <dir> resolve <id> <body.json> [assignment.json]",
                );
            }
            let template = match catalogue.get(&args[3]) {
                Ok(t) => t,
                Err(e) => return fail(2, &e.to_string()),
            };
            let body_text = match read(Path::new(&args[4])) {
                Ok(t) => t,
                Err(code) => return code,
            };
            let body = match Body::parse(&body_text) {
                Ok(b) => b,
                Err(e) => return fail(2, &e.to_string()),
            };
            let mut assignment = Map::new();
            if args.len() > 5 {
                let text = match read(Path::new(&args[5])) {
                    Ok(t) => t,
                    Err(code) => return code,
                };
                let value: Value = match serde_json::from_str(&text) {
                    Ok(v) => v,
                    Err(e) => return fail(2, &format!("GTM-PARSE: malformed JSON: {e}")),
                };
                match value {
                    Value::Object(map) => assignment = map,
                    _ => return fail(2, "GTM-PARSE: assignment must be a JSON object"),
                }
            }
            match resolve(&template, &body, &assignment) {
                Ok(resolved) => {
                    println!("{}", to_canonical_json(&resolved));
                    ExitCode::SUCCESS
                }
                Err(e) => fail(2, &e.to_string()),
            }
        }
        other => fail(1, &format!("unknown command `{other}`")),
    }
}
