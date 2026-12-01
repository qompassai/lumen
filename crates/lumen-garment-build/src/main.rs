//! lumen-garment-build — the G-W1 foundry builder's code surface (lumen side, generic seeds only).
//!
//! Subcommands:
//!   draft   inputs -> garment-draft/1 JSON
//!   build   inputs -> garment GLB + garment-draft/1 +
//!           garment-fit-report/1 in an output directory
//!   verify  a built GLB against its fit report
//!   hash    a JSON document's freeze (dialect A or B)
//!
//! Inputs are always verified: the resolved document and the
//! body document against their freezes of record, the body
//! document's identity against the resolved document, the
//! body GLB by S0 census + skeleton presence.

use std::collections::HashMap;
use std::process::ExitCode;

use serde_json::Value;
use lumen_garment_build::body::BodySurface;
use lumen_garment_build::build::{self, Thresholds};
use lumen_garment_build::canonical::{freeze_a, freeze_b, parse_exact, sha256_hex};
use lumen_garment_build::draft::Draft;
use lumen_garment_build::inputs::{
    load_constants, load_unpinned, verify_freeze, AnchorsDoc, BodyDoc, ResolvedDoc,
};
use lumen_garment_build::{GwbError, GwbResult};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("lumen-garment-build: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> GwbResult<()> {
    let (cmd, rest) = args
        .split_first()
        .ok_or_else(|| GwbError::field("usage: lumen-garment-build <draft|build|verify|hash> [options]".into()))?;
    let opts = parse_opts(rest);
    match cmd.as_str() {
        "draft" => cmd_draft(&opts),
        "build" => cmd_build(&opts),
        "verify" => cmd_verify(&opts),
        "hash" => cmd_hash(&opts),
        other => Err(GwbError::field(format!("unknown subcommand `{other}`"))),
    }
}

fn parse_opts(args: &[String]) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if let Some(key) = a.strip_prefix("--") {
            if i + 1 < args.len() && !args[i + 1].starts_with("--") {
                out.insert(key.to_string(), args[i + 1].clone());
                i += 2;
            } else {
                out.insert(key.to_string(), "true".to_string());
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

fn req(opts: &HashMap<String, String>, key: &str) -> GwbResult<String> {
    opts.get(key)
        .cloned()
        .ok_or_else(|| GwbError::field(format!("missing required option --{key}")))
}

fn read_file(path: &str) -> GwbResult<Vec<u8>> {
    std::fs::read(path).map_err(|e| GwbError::field(format!("read {path}: {e}")))
}

fn read_text(path: &str) -> GwbResult<String> {
    let bytes = read_file(path)?;
    String::from_utf8(bytes).map_err(|_| GwbError::field(format!("{path}: not UTF-8")))
}

struct Inputs {
    resolved: ResolvedDoc,
    body_doc: BodyDoc,
    anchors: Option<AnchorsDoc>,
    body: BodySurface,
    constants: lumen_garment_build::inputs::Constants,
}

fn load_inputs(opts: &HashMap<String, String>) -> GwbResult<Inputs> {
    let constants = load_constants()?;
    let resolved_text = read_text(&req(opts, "resolved")?)?;
    let resolved_freeze = req(opts, "resolved-freeze")?;
    let resolved = ResolvedDoc::parse(verify_freeze(
        &resolved_text,
        &resolved_freeze,
        "resolved document",
    )?)?;
    let body_text = read_text(&req(opts, "body")?)?;
    // The body document's freeze of record is the one the
    // resolved document carries; an explicit --body-freeze
    // must agree with it.
    if let Some(pinned) = opts.get("body-freeze") {
        if *pinned != resolved.body_freeze {
            return Err(GwbError::freeze(format!(
                "--body-freeze {pinned} disagrees with the resolved document's body \
                 reference {}",
                resolved.body_freeze
            )));
        }
    }
    let body_doc = BodyDoc::parse(verify_freeze(
        &body_text,
        &resolved.body_freeze,
        "body document",
    )?)?;
    let anchors = match opts.get("anchors") {
        Some(path) => {
            let text = read_text(path)?;
            let loaded = match opts.get("anchors-freeze") {
                Some(f) => verify_freeze(&text, f, "anchors document")?,
                None => load_unpinned(&text)?,
            };
            Some(AnchorsDoc::parse(loaded)?)
        }
        None => None,
    };
    let glb_bytes = read_file(&req(opts, "body-glb")?)?;
    let body_meshes: Option<Vec<String>> = opts
        .get("body-meshes")
        .map(|s| s.split(',').map(|x| x.trim().to_string()).collect());
    let body = BodySurface::load(&glb_bytes, body_meshes.as_deref())?;
    Ok(Inputs {
        resolved,
        body_doc,
        anchors,
        body,
        constants,
    })
}

fn cmd_draft(opts: &HashMap<String, String>) -> GwbResult<()> {
    let inputs = load_inputs(opts)?;
    let draft = lumen_garment_build::draft::draft(
        &inputs.resolved,
        &inputs.body_doc,
        inputs.anchors.as_ref(),
        &inputs.body,
        &inputs.constants,
    )?;
    let doc = draft.to_doc(
        &inputs.resolved,
        &inputs.body_doc,
        &inputs.body.file_sha256,
        inputs.anchors.as_ref().map(|a| a.loaded.freeze.as_str()),
        &inputs.constants,
    );
    let out = req(opts, "out")?;
    let text = lumen_garment_build::canonical::to_canonical_a(&doc);
    std::fs::write(&out, text)
        .map_err(|e| GwbError::field(format!("write {out}: {e}")))?;
    println!("draft freeze: {}", freeze_a(&doc));
    println!("wrote {out}");
    Ok(())
}

fn cmd_build(opts: &HashMap<String, String>) -> GwbResult<()> {
    let inputs = load_inputs(opts)?;
    let out_dir = req(opts, "out-dir")?;
    std::fs::create_dir_all(&out_dir)
        .map_err(|e| GwbError::field(format!("create {out_dir}: {e}")))?;
    let station_bar: f64 = opts
        .get("station-bar")
        .map(|s| s.parse())
        .transpose()
        .map_err(|_| GwbError::field("--station-bar must be a number".into()))?
        .unwrap_or(0.040);
    let thresholds = Thresholds {
        station_bar_m: station_bar,
        note: opts
            .get("thresholds-note")
            .cloned()
            .unwrap_or_else(|| {
                "bars are the design's §3.9 bars with the station-check bar re-derived \
                 from the tranche's measured residual distribution (record §4); \
                 thresholds_from_measured_distribution flips when the DESIGN §3.9 \
                 amendment lands"
                    .to_string()
            }),
    };
    // Candidate body documents for the best-match margin
    // evidence (recorded, not gated in this tranche).
    if let Some(list) = opts.get("candidates") {
        for path in list.split(',') {
            let text = read_text(path.trim())?;
            if let Ok(doc) = BodyDoc::parse(load_unpinned(&text)?) {
                let residuals = build::station_residuals(&inputs.body, &doc);
                let worst = residuals
                    .iter()
                    .map(|(_, _, _, r)| *r)
                    .fold(0.0f64, f64::max);
                println!(
                    "candidate {}: {} stations, worst residual {:.4} m",
                    doc.id,
                    residuals.len(),
                    worst
                );
                for (station, doc_m, measured_m, residual) in &residuals {
                    println!(
                        "  {station}: doc {doc_m:.4} measured {measured_m:.4} residual {residual:.4}"
                    );
                }
            }
        }
    }
    let draft_override = match opts.get("from-draft") {
        Some(path) => {
            let text = read_text(path)?;
            let doc = parse_exact(&text)?;
            let recorded = doc
                .get("inputs")
                .and_then(|i| i.get("body_glb_sha256"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if recorded != inputs.body.file_sha256 {
                return Err(GwbError::freeze(format!(
                    "draft was drafted against body GLB {recorded}, not the provided {}",
                    inputs.body.file_sha256
                )));
            }
            Some(Draft::from_doc(&doc)?)
        }
        None => None,
    };
    let mut report_sink: Option<Value> = None;
    let result = build::build(
        &inputs.resolved,
        &inputs.body_doc,
        inputs.anchors.as_ref(),
        &inputs.body,
        &inputs.constants,
        &thresholds,
        draft_override,
        &mut report_sink,
    );
    match result {
        Ok(output) => {
            let glb_path = format!("{out_dir}/garment.glb");
            std::fs::write(&glb_path, &output.glb_bytes)
                .map_err(|e| GwbError::field(format!("write {glb_path}: {e}")))?;
            let draft_path = format!("{out_dir}/garment-draft.json");
            std::fs::write(
                &draft_path,
                lumen_garment_build::canonical::to_canonical_a(&output.draft_doc),
            )
            .map_err(|e| GwbError::field(format!("write {draft_path}: {e}")))?;
            let report_path = format!("{out_dir}/garment-fit-report.json");
            std::fs::write(
                &report_path,
                lumen_garment_build::canonical::to_canonical_a(&output.report_doc),
            )
            .map_err(|e| GwbError::field(format!("write {report_path}: {e}")))?;
            println!("glb sha256: {}", sha256_hex(&output.glb_bytes));
            println!("draft freeze: {}", output.draft_freeze);
            println!("report freeze: {}", output.report_freeze);
            println!("wrote {glb_path}, {draft_path}, {report_path}");
            Ok(())
        }
        Err(e) => {
            if let Some(report) = &report_sink {
                let report_path = format!("{out_dir}/garment-fit-report.json");
                let _ = std::fs::write(
                    &report_path,
                    lumen_garment_build::canonical::to_canonical_a(report),
                );
                eprintln!("partial fit report written to {report_path}");
            }
            Err(e)
        }
    }
}

fn cmd_verify(opts: &HashMap<String, String>) -> GwbResult<()> {
    let glb_path = req(opts, "glb")?;
    let bytes = read_file(&glb_path)?;
    let doc = lumen_garment_build::mesh::glb::GlbDocument::parse(&bytes)
        .map_err(|e| GwbError::field(format!("GLB parse: {e}")))?;
    let embedded = doc
        .json
        .get("extras")
        .and_then(|e| e.get("garment-build"))
        .and_then(|g| g.get("fit_report_freeze"))
        .and_then(Value::as_str)
        .ok_or_else(|| GwbError::field("GLB carries no garment-build fit_report_freeze".into()))?
        .to_string();
    let report_text = read_text(&req(opts, "report")?)?;
    let report = parse_exact(&report_text)?;
    let report_freeze = freeze_a(&report);
    if report_freeze != embedded {
        return Err(GwbError::freeze(format!(
            "report freeze {report_freeze} != GLB-embedded {embedded}"
        )));
    }
    let meshes = doc
        .json
        .get("meshes")
        .and_then(Value::as_array)
        .map(|m| m.len())
        .unwrap_or(0);
    let skins = doc
        .json
        .get("skins")
        .and_then(Value::as_array)
        .map(|s| s.len())
        .unwrap_or(0);
    println!("verify: report freeze matches GLB manifest extras");
    println!("verify: meshes {meshes}, skins {skins}");
    println!("verify: glb sha256 {}", sha256_hex(&bytes));
    Ok(())
}

fn cmd_hash(opts: &HashMap<String, String>) -> GwbResult<()> {
    let text = read_text(&req(opts, "file")?)?;
    let dialect = opts.get("dialect").map(|s| s.as_str()).unwrap_or("a");
    let freeze = match dialect {
        "a" => freeze_a(&parse_exact(&text)?),
        "b" => {
            let value: Value = serde_json::from_str(&text)
                .map_err(|e| GwbError::field(format!("parse: {e}")))?;
            freeze_b(&value)
        }
        other => return Err(GwbError::field(format!("unknown dialect `{other}`"))),
    };
    println!("{freeze}");
    Ok(())
}
