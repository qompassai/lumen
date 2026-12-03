//! lumen-garment-build — the G-W1 foundry builder's code surface (lumen side, generic seeds only).
//!
//! Subcommands:
//!   draft   inputs -> garment-draft/1 JSON
//!   build   inputs -> garment GLB + garment-draft/1 +
//!           garment-fit-report/1 in an output directory
//!   verify  a built GLB against its fit report
//!   check   a built GLB against the authoring-spec
//!           acceptance bars (U1/G3/M1)
//!   hash    a JSON document's freeze (dialect A or B)
//!
//! Inputs are always verified: the resolved document and the
//! body document against their freezes of record, the body
//! document's identity against the resolved document, the
//! body GLB by S0 census + skeleton presence.
//!
//! The CLI surface is clap-derived (the lumen repo's CLI
//! convention, as in the main `lumen` binary): unknown
//! options are refused by name and every subcommand carries
//! `--help`. Subcommand names, option names, and defaults
//! are the surface of record — scripts and the T-G6
//! cross-implementation gate invoke exactly these.
//!
//! Options, enumerated (all are `--long <value>`):
//!
//! Shared input options (`draft` and `build`):
//!   --resolved <path>         resolved-garment/1 document (required)
//!   --resolved-freeze <hex>   the resolved document's freeze of record (required)
//!   --body <path>             body-parameters/1 document (required)
//!   --body-freeze <hex>       body freeze pin; must agree with the
//!                             resolved document's body reference
//!   --body-glb <path>         body surface GLB (required)
//!   --body-meshes <a,b,...>   restrict the body surface to these
//!                             mesh names (comma-separated)
//!   --anchors <path>          garment-anchors/1 adapter document
//!   --anchors-freeze <hex>    the anchors document's freeze; without
//!                             it the anchors load unpinned
//!
//! `draft` adds:
//!   --out <path>              where the garment-draft/1 JSON is written (required)
//!
//! `build` adds:
//!   --out-dir <dir>           output directory for garment.glb,
//!                             garment-draft.json, garment-fit-report.json (required)
//!   --station-bar <metres>    station-check bar (default 0.040)
//!   --thresholds-note <text>  fit-report thresholds note (default:
//!                             the §3.9 measured-distribution note)
//!   --candidates <a,b,...>    candidate body documents for the
//!                             best-match margin evidence (comma-separated)
//!   --from-draft <path>       build from an existing garment-draft/1
//!                             instead of drafting
//!   --output <sewn|pieces>    output form (default sewn): one
//!                             welded mesh, or one mesh per panel
//!                             with state variants as separate
//!                             meshes (clothing-harvest surface)
//!   --materials <path>        garment-materials/1 document
//!                             resolving styles to textures
//!   --no-uv                   suppress TEXCOORD_0 generation
//!                             (planted-control surface)
//!
//! `verify` takes:
//!   --glb <path>              built garment GLB (required)
//!   --report <path>           its garment-fit-report/1 (required)
//!
//! `check` takes:
//!   --glb <path>              built garment GLB (required)
//!   --materials <path>        garment-materials/1 document; when
//!                             given, bar M1 is checked too
//!
//! `hash` takes:
//!   --file <path>             JSON document to freeze (required)
//!   --dialect <a|b>           freeze dialect (default a)

use std::collections::HashMap;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use lumen_garment_build::body::BodySurface;
use lumen_garment_build::build::{self, Thresholds};
use lumen_garment_build::canonical::{freeze_a, freeze_b, parse_exact, sha256_hex};
use lumen_garment_build::draft::Draft;
use lumen_garment_build::inputs::{
    load_constants, load_unpinned, verify_freeze, AnchorsDoc, BodyDoc, MaterialsDoc,
    ResolvedDoc,
};
use lumen_garment_build::{GwbError, GwbResult};
use serde_json::{json, Value};

#[derive(Parser)]
#[command(
    name = "lumen-garment-build",
    version,
    about = "G-W1 garment foundry builder (lumen side, generic seeds only)"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Draft a resolved garment template onto a body surface:
    /// inputs -> garment-draft/1 JSON.
    Draft {
        #[command(flatten)]
        inputs: InputArgs,
        /// Where the garment-draft/1 JSON is written.
        #[arg(long)]
        out: String,
    },
    /// Build a fitted garment: inputs -> garment GLB +
    /// garment-draft/1 + garment-fit-report/1 in an output directory.
    Build {
        #[command(flatten)]
        inputs: InputArgs,
        /// Output directory for garment.glb, garment-draft.json,
        /// garment-fit-report.json.
        #[arg(long)]
        out_dir: String,
        /// Station-check bar, in metres.
        #[arg(long, default_value = "0.040")]
        station_bar: f64,
        /// Fit-report thresholds note.
        #[arg(long)]
        thresholds_note: Option<String>,
        /// Candidate body documents for the best-match margin
        /// evidence (comma-separated paths).
        #[arg(long)]
        candidates: Option<String>,
        /// Build from an existing garment-draft/1 instead of drafting.
        #[arg(long)]
        from_draft: Option<String>,
        /// Output form: `sewn` (one welded mesh, the form of
        /// record) or `pieces` (one mesh per panel, state
        /// variants as separate meshes).
        #[arg(long, default_value = "sewn")]
        output: String,
        /// garment-materials/1 document resolving material
        /// styles to textures at export.
        #[arg(long)]
        materials: Option<String>,
        /// Suppress TEXCOORD_0 generation (planted-control
        /// surface: the output must fail `check`).
        #[arg(long)]
        no_uv: bool,
    },
    /// Check a built GLB against the authoring-spec
    /// acceptance bars (U1/G3/M1, and G4 with --body-glb).
    Check {
        /// Built garment GLB.
        #[arg(long)]
        glb: String,
        /// garment-materials/1 document; when given, bar M1
        /// (material resolution) is checked too.
        #[arg(long)]
        materials: Option<String>,
        /// Body surface GLB; when given, bar G4 (the
        /// densified census) is checked too.
        #[arg(long)]
        body_glb: Option<String>,
        /// Restrict the body surface to these mesh names
        /// (comma-separated); only meaningful with
        /// --body-glb.
        #[arg(long)]
        body_meshes: Option<String>,
    },
    /// Verify a built GLB against its fit report.
    Verify {
        /// Built garment GLB.
        #[arg(long)]
        glb: String,
        /// Its garment-fit-report/1.
        #[arg(long)]
        report: String,
    },
    /// Print a JSON document's freeze (dialect A or B).
    Hash {
        /// JSON document to freeze.
        #[arg(long)]
        file: String,
        /// Freeze dialect.
        #[arg(long, default_value = "a")]
        dialect: String,
    },
}

/// The input options shared by `draft` and `build`.
#[derive(Args)]
struct InputArgs {
    /// Resolved-garment/1 document.
    #[arg(long)]
    resolved: String,
    /// The resolved document's freeze of record.
    #[arg(long)]
    resolved_freeze: String,
    /// Body-parameters/1 document.
    #[arg(long)]
    body: String,
    /// Body freeze pin; must agree with the resolved
    /// document's body reference.
    #[arg(long)]
    body_freeze: Option<String>,
    /// Body surface GLB.
    #[arg(long)]
    body_glb: String,
    /// Restrict the body surface to these mesh names
    /// (comma-separated).
    #[arg(long)]
    body_meshes: Option<String>,
    /// Garment-anchors/1 adapter document.
    #[arg(long)]
    anchors: Option<String>,
    /// The anchors document's freeze; without it the anchors
    /// load unpinned.
    #[arg(long)]
    anchors_freeze: Option<String>,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("lumen-garment-build: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> GwbResult<()> {
    match cli.command {
        Command::Draft { inputs, out } => cmd_draft(&inputs, &out),
        Command::Build {
            inputs,
            out_dir,
            station_bar,
            thresholds_note,
            candidates,
            from_draft,
            output,
            materials,
            no_uv,
        } => cmd_build(
            &inputs,
            &out_dir,
            station_bar,
            thresholds_note,
            candidates,
            from_draft,
            &output,
            materials,
            no_uv,
        ),
        Command::Check { glb, materials, body_glb, body_meshes } => {
            cmd_check(&glb, materials, body_glb, body_meshes)
        }
        Command::Verify { glb, report } => cmd_verify(&glb, &report),
        Command::Hash { file, dialect } => cmd_hash(&file, &dialect),
    }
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

fn load_inputs(opts: &InputArgs) -> GwbResult<Inputs> {
    let constants = load_constants()?;
    let resolved_text = read_text(&opts.resolved)?;
    let resolved = ResolvedDoc::parse(verify_freeze(
        &resolved_text,
        &opts.resolved_freeze,
        "resolved document",
    )?)?;
    let body_text = read_text(&opts.body)?;
    // The body document's freeze of record is the one the
    // resolved document carries; an explicit --body-freeze
    // must agree with it.
    if let Some(pinned) = &opts.body_freeze {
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
    let anchors = match &opts.anchors {
        Some(path) => {
            let text = read_text(path)?;
            let loaded = match &opts.anchors_freeze {
                Some(f) => verify_freeze(&text, f, "anchors document")?,
                None => load_unpinned(&text)?,
            };
            Some(AnchorsDoc::parse(loaded)?)
        }
        None => None,
    };
    let glb_bytes = read_file(&opts.body_glb)?;
    let body_meshes: Option<Vec<String>> = opts
        .body_meshes
        .as_ref()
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

fn cmd_draft(opts: &InputArgs, out: &str) -> GwbResult<()> {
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
    let text = lumen_garment_build::canonical::to_canonical_a(&doc);
    std::fs::write(out, text).map_err(|e| GwbError::field(format!("write {out}: {e}")))?;
    println!("draft freeze: {}", freeze_a(&doc));
    println!("wrote {out}");
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn cmd_build(
    opts: &InputArgs,
    out_dir: &str,
    station_bar: f64,
    thresholds_note: Option<String>,
    candidates: Option<String>,
    from_draft: Option<String>,
    output: &str,
    materials: Option<String>,
    no_uv: bool,
) -> GwbResult<()> {
    let inputs = load_inputs(opts)?;
    std::fs::create_dir_all(out_dir)
        .map_err(|e| GwbError::field(format!("create {out_dir}: {e}")))?;
    let thresholds = Thresholds {
        station_bar_m: station_bar,
        note: thresholds_note.unwrap_or_else(|| {
            "bars are the design's §3.9 bars with the station-check bar re-derived \
             from the tranche's measured residual distribution (record §4); \
             thresholds_from_measured_distribution flips when the DESIGN §3.9 \
             amendment lands"
                .to_string()
        }),
    };
    // Candidate body documents for the best-match margin
    // evidence (recorded, not gated in this tranche).
    if let Some(list) = &candidates {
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
    let draft_override = match &from_draft {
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
    // Clothing-harvest surface (AUTHORING-SPEC §4):
    // output form, material resolution, UV generation.
    let materials_doc = match &materials {
        Some(path) => {
            let text = read_text(path)?;
            Some(MaterialsDoc::parse(load_unpinned(&text)?)?)
        }
        None => None,
    };
    let form = match output {
        "sewn" => build::OutputForm::Sewn,
        "pieces" => build::OutputForm::Pieces,
        other => {
            return Err(GwbError::field(format!(
                "unknown --output form `{other}` (sewn|pieces)"
            )));
        }
    };
    let options = build::BuildOptions {
        form,
        materials: materials_doc,
        uv: !no_uv,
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
        &options,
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

/// The authoring-spec acceptance bars as a standalone
/// check (clothing-harvest AUTHORING-SPEC §4):
///   U1  every primitive carries TEXCOORD_0
///   G3  every primitive whose material declares a
///       normal map carries TANGENT
///   M1  with --materials: every GLB material resolves
///       in the document and carries baseColorTexture
///   G4  with --body-glb: the densified census (every
///       triangle sampled at its edge midpoints and
///       centroid, signed PER SHELL -- a sample counts
///       only when it reads inside a named body shell)
///       reads worst-sample >= 0, with the negative-sample
///       count always reported beside the vertex census.
///       The merged-soup M0 and union ray-parity readings
///       print as diagnostics, never as the verdict.
///       Without --body-glb the bar is reported NOT RUN,
///       never silently passed.
/// A clean result is meaningful only with its planted
/// controls in the same session (the verifier clause):
/// pre-change outputs and --no-uv builds must FAIL.
fn cmd_check(
    glb_path: &str,
    materials: Option<String>,
    body_glb: Option<String>,
    body_meshes: Option<String>,
) -> GwbResult<()> {
    let bytes = read_file(glb_path)?;
    let doc = lumen_garment_build::mesh::glb::GlbDocument::parse(&bytes)
        .map_err(|e| GwbError::field(format!("GLB parse: {e}")))?;
    let materials_doc = match &materials {
        Some(path) => {
            let text = read_text(path)?;
            Some(MaterialsDoc::parse(load_unpinned(&text)?)?)
        }
        None => None,
    };
    let materials_json = doc
        .json
        .get("materials")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let meshes = doc
        .json
        .get("meshes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut failures: Vec<String> = Vec::new();
    for (mi, mesh) in meshes.iter().enumerate() {
        let name = mesh.get("name").and_then(Value::as_str).unwrap_or("");
        let prims = mesh
            .get("primitives")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut verts = 0usize;
        for (pi, prim) in prims.iter().enumerate() {
            let attrs = prim.get("attributes").cloned().unwrap_or(json!({}));
            if attrs.get("TEXCOORD_0").is_none() {
                failures.push(format!(
                    "GWB-CHECK-UV: mesh {mi} (`{name}`) primitive {pi} lacks \
                     TEXCOORD_0 (bar U1)"
                ));
            }
            let mat_idx = prim
                .get("material")
                .and_then(Value::as_u64)
                .unwrap_or(0) as usize;
            let has_normal = materials_json
                .get(mat_idx)
                .and_then(|m| m.get("normalTexture"))
                .is_some();
            if has_normal && attrs.get("TANGENT").is_none() {
                failures.push(format!(
                    "GWB-CHECK-TANGENT: mesh {mi} (`{name}`) primitive {pi}: \
                     material declares a normal map but the primitive \
                     lacks TANGENT (bar G3)"
                ));
            }
            if let Some(pos) = attrs.get("POSITION").and_then(Value::as_u64) {
                verts += doc.accessor_count(pos as usize).unwrap_or(0);
            }
        }
        println!("check: mesh {mi} `{name}`: {verts} vertices");
    }
    if let Some(mdoc) = &materials_doc {
        for (mi, m) in materials_json.iter().enumerate() {
            let style = m.get("name").and_then(Value::as_str).unwrap_or("");
            match mdoc.style(style) {
                Some(ms) if ms.albedo.is_some() => {
                    let has_tex = m
                        .get("pbrMetallicRoughness")
                        .and_then(|p| p.get("baseColorTexture"))
                        .is_some();
                    if !has_tex {
                        failures.push(format!(
                            "GWB-CHECK-MATERIAL: material {mi} (`{style}`) \
                             resolves in the materials document but carries \
                             no baseColorTexture (bar M1)"
                        ));
                    }
                }
                _ => failures.push(format!(
                    "GWB-CHECK-MATERIAL: material {mi} (`{style}`) does not \
                     resolve with an albedo in the materials document \
                     (bar M1)"
                )),
            }
        }
    }
    // Bar G4 (densified census, AUTHORING-SPEC §2): with
    // --body-glb, the garment's surface -- not just its
    // vertices -- is censused against the body PER SHELL:
    // a sample counts only when it reads inside a named
    // body shell, and the shell is named in the report.
    // The merged-soup M0 and union ray-parity readings
    // print below as diagnostics, never as the verdict.
    if let Some(body_path) = &body_glb {
        let body_bytes = read_file(body_path)?;
        let body_mesh_list: Option<Vec<String>> = body_meshes
            .as_ref()
            .map(|s| s.split(',').map(|x| x.trim().to_string()).collect());
        let body = BodySurface::load(&body_bytes, body_mesh_list.as_deref())?;
        let (verts, tris) = garment_triangles(&doc)?;
        let census = build::densified_census(&verts, &tris, &body);
        let shell_suffix = |s: &Option<String>| match s {
            Some(name) => format!(" (shell `{name}`)"),
            None => String::new(),
        };
        println!(
            "check: vertex census (per-shell): {} vertices, {} negative, worst {:+.3} mm{}",
            verts.len(),
            census.vertex_negative,
            census.vertex_worst_m * 1000.0,
            shell_suffix(&census.vertex_worst_shell)
        );
        println!(
            "check: densified census (bar G4, per-shell): {} samples, {} negative, worst {:+.3} mm{}",
            census.samples,
            census.negative,
            census.worst_m * 1000.0,
            shell_suffix(&census.worst_shell)
        );
        if !census.shell_negatives.is_empty() {
            let parts: Vec<String> = census
                .shell_negatives
                .iter()
                .map(|(name, n)| format!("{name} {n}"))
                .collect();
            println!(
                "check: densified per-shell negatives: {}",
                parts.join(", ")
            );
        }
        println!(
            "check: diagnostic (merged-soup M0, not the verdict): {} samples, {} negative, worst {:+.3} mm",
            census.samples,
            census.m0_negative,
            census.m0_worst_m * 1000.0
        );
        match census.union_worst_m {
            Some(w) => println!(
                "check: diagnostic (union ray-parity, not the verdict): {} samples inside, worst {:+.3} mm",
                census.union_negative,
                w * 1000.0
            ),
            None => println!(
                "check: diagnostic (union ray-parity, not the verdict): 0 samples inside"
            ),
        }
        if census.worst_m < 0.0 {
            failures.push(format!(
                "GWB-CHECK-DENSIFIED: densified census worst {:+.3} mm{} over {} samples \
                 ({} negative) against body GLB {} (bar G4)",
                census.worst_m * 1000.0,
                shell_suffix(&census.worst_shell),
                census.samples,
                census.negative,
                body.file_sha256
            ));

        }
    } else {
        println!("check: bar G4 (densified census) NOT RUN -- no --body-glb given");
    }
    if failures.is_empty() {
        println!("check: PASS ({} meshes)", meshes.len());
        Ok(())
    } else {
        for f in &failures {
            eprintln!("check: FAIL {f}");
        }
        Err(GwbError::new(
            "GWB-CHECK",
            format!("{} acceptance check(s) failed", failures.len()),
        ))
    }
}


fn cmd_verify(glb_path: &str, report_path: &str) -> GwbResult<()> {
    let bytes = read_file(glb_path)?;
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
    let report_text = read_text(report_path)?;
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

fn cmd_hash(file: &str, dialect: &str) -> GwbResult<()> {
    let text = read_text(file)?;
    let freeze = match dialect {
        "a" => freeze_a(&parse_exact(&text)?),
        "b" => {
            let value: Value =
                serde_json::from_str(&text).map_err(|e| GwbError::field(format!("parse: {e}")))?;
            freeze_b(&value)
        }
        other => return Err(GwbError::field(format!("unknown dialect `{other}`"))),
    };
    println!("{freeze}");
    Ok(())
}

/// Garment triangles in world space for the densified
/// census (bar G4): every primitive of every mesh, with
/// positions taken through the node world transforms --
/// the same treatment BodySurface::load gives the body.
/// Vertices are deduplicated by exact position so the
/// vertex census counts the garment's unique vertices
/// (builder GLBs share one POSITION accessor across
/// primitives).
fn garment_triangles(
    doc: &lumen_garment_build::mesh::glb::GlbDocument,
) -> GwbResult<(Vec<[f32; 3]>, Vec<[[f32; 3]; 3]>)> {
    use lumen_garment_build::mesh::geom;
    let parts = geom::extract_parts(doc)
        .map_err(|e| GwbError::field(format!("garment part extract: {e}")))?;
    let node_world = geom::node_world_transforms(doc)
        .map_err(|e| GwbError::field(format!("garment node transforms: {e}")))?;
    let nodes = doc
        .json
        .get("nodes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut mesh_world: HashMap<usize, [f32; 16]> = HashMap::new();
    for (ni, node) in nodes.iter().enumerate() {
        if let Some(mesh_idx) = node.get("mesh").and_then(Value::as_u64) {
            if let Some(info) = node_world.get(ni) {
                mesh_world.entry(mesh_idx as usize).or_insert(info.world);
            }
        }
    }
    const IDENTITY16: [f32; 16] = [
        1.0, 0.0, 0.0, 0.0, //
        0.0, 1.0, 0.0, 0.0, //
        0.0, 0.0, 1.0, 0.0, //
        0.0, 0.0, 0.0, 1.0,
    ];
    let mut verts: Vec<[f32; 3]> = Vec::new();
    let mut seen: HashMap<(u32, u32, u32), usize> = HashMap::new();
    let mut tris: Vec<[[f32; 3]; 3]> = Vec::new();
    for part in &parts {
        let world = mesh_world
            .get(&part.mesh_index)
            .copied()
            .unwrap_or(IDENTITY16);
        let wp: Vec<[f32; 3]> = part
            .data
            .positions
            .iter()
            .map(|p| geom::transform_point(&world, *p))
            .collect();
        for p in &wp {
            let key = (p[0].to_bits(), p[1].to_bits(), p[2].to_bits());
            if !seen.contains_key(&key) {
                seen.insert(key, verts.len());
                verts.push(*p);
            }
        }
        for tri in part.data.indices.chunks_exact(3) {
            tris.push([
                wp[tri[0] as usize],
                wp[tri[1] as usize],
                wp[tri[2] as usize],
            ]);
        }
    }
    Ok((verts, tris))
}
