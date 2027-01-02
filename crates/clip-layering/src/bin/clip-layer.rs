//! `clip-layer` — the CLI surface of the layering crate.
//!
//! Usage:
//!   clip-layer layer <in.npz> <out.npz> --params <params.json>
//!   clip-layer layer-dir <in_dir> <out_dir> --params <params.json>
//!       --manifest <manifest.jsonl>
//!
//! `layer-dir` processes every `.npz` in the input directory in
//! sorted order, clip for clip. A clip the surface refuses is
//! written as its unmodified bytes and recorded in the manifest
//! as `refused` with the refusal's code — counted and named,
//! never dropped silently. Exit status is 0 when the run itself
//! completed (refusals are data, recorded per clip); 2 when the
//! surface could not run at all (bad params, unreadable input).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clip_layering::layer::{layer_clip, sha256_hex};
use clip_layering::params::parse_params;

fn fail(message: &str) -> ExitCode {
    eprintln!("clip-layer: {message}");
    ExitCode::from(2)
}

fn load_params(path: &Path) -> Result<clip_layering::params::Params, String> {
    let bytes =
        std::fs::read(path).map_err(|e| format!("params {} do not read: {e}", path.display()))?;
    parse_params(&bytes).map_err(|e| e.to_string())
}

fn layer_one(
    input: &Path,
    output: &Path,
    params: &clip_layering::params::Params,
) -> Result<serde_json::Value, String> {
    let bytes = std::fs::read(input)
        .map_err(|e| format!("input {} does not read: {e}", input.display()))?;
    let source_sha = sha256_hex(&bytes);
    match layer_clip(&bytes, params, &source_sha) {
        Ok(outcome) => {
            std::fs::write(output, &outcome.bytes)
                .map_err(|e| format!("output {} does not write: {e}", output.display()))?;
            Ok(serde_json::json!({
                "status": if outcome.passthrough { "passthrough" } else { "layered" },
                "layered_channels": outcome.layered_channels,
                "source_sha256": source_sha,
                "output_sha256": sha256_hex(&outcome.bytes),
            }))
        }
        Err(e) => {
            // Refused: the unmodified artefact is written so the
            // output population stays clip-for-clip identical to
            // the input population; the refusal is the manifest's
            // record of why it carries no layer.
            std::fs::write(output, &bytes)
                .map_err(|e2| format!("output {} does not write: {e2}", output.display()))?;
            Ok(serde_json::json!({
                "status": "refused",
                "layered_channels": [],
                "source_sha256": source_sha,
                "output_sha256": source_sha,
                "error": {"code": e.code, "message": e.message},
            }))
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut positional: Vec<String> = Vec::new();
    let mut params_path: Option<PathBuf> = None;
    let mut manifest_path: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--params" => {
                i += 1;
                params_path = args.get(i).map(PathBuf::from);
            }
            "--manifest" => {
                i += 1;
                manifest_path = args.get(i).map(PathBuf::from);
            }
            other => positional.push(other.to_string()),
        }
        i += 1;
    }
    let Some(cmd) = positional.first().cloned() else {
        return fail("usage: clip-layer <layer|layer-dir> ... --params <params.json>");
    };
    let Some(params_path) = params_path else {
        return fail("--params <params.json> is required");
    };
    let params = match load_params(&params_path) {
        Ok(p) => p,
        Err(e) => return fail(&e),
    };
    match cmd.as_str() {
        "layer" => {
            if positional.len() != 3 {
                return fail("usage: clip-layer layer <in.npz> <out.npz> --params <params.json>");
            }
            match layer_one(
                Path::new(&positional[1]),
                Path::new(&positional[2]),
                &params,
            ) {
                Ok(row) => {
                    println!("{row}");
                    ExitCode::SUCCESS
                }
                Err(e) => fail(&e),
            }
        }
        "layer-dir" => {
            if positional.len() != 3 {
                return fail(
                    "usage: clip-layer layer-dir <in_dir> <out_dir> --params <params.json> --manifest <manifest.jsonl>",
                );
            }
            let in_dir = Path::new(&positional[1]);
            let out_dir = Path::new(&positional[2]);
            if let Err(e) = std::fs::create_dir_all(out_dir) {
                return fail(&format!("output dir does not create: {e}"));
            }
            let mut files: Vec<PathBuf> = match std::fs::read_dir(in_dir) {
                Ok(rd) => rd
                    .filter_map(|e| e.ok().map(|e| e.path()))
                    .filter(|p| p.extension().map(|x| x == "npz").unwrap_or(false))
                    .collect(),
                Err(e) => return fail(&format!("input dir does not read: {e}")),
            };
            files.sort();
            let mut rows: Vec<String> = Vec::with_capacity(files.len());
            let (mut layered, mut passthrough, mut refused) = (0usize, 0usize, 0usize);
            for f in &files {
                let name = f.file_name().unwrap().to_string_lossy().into_owned();
                let out_path = out_dir.join(&name);
                match layer_one(f, &out_path, &params) {
                    Ok(mut row) => {
                        match row["status"].as_str() {
                            Some("layered") => layered += 1,
                            Some("passthrough") => passthrough += 1,
                            _ => refused += 1,
                        }
                        row["file"] = serde_json::Value::String(name);
                        rows.push(row.to_string());
                    }
                    Err(e) => return fail(&e),
                }
            }
            if let Some(mp) = &manifest_path
                && let Err(e) = std::fs::write(mp, rows.join("\n") + "\n")
            {
                return fail(&format!("manifest does not write: {e}"));
            }
            println!(
                "{}",
                serde_json::json!({
                    "files": files.len(), "layered": layered,
                    "passthrough": passthrough, "refused": refused,
                    "params_sha256": params.sha256,
                })
            );
            ExitCode::SUCCESS
        }
        other => fail(&format!("unknown command {other:?}")),
    }
}
