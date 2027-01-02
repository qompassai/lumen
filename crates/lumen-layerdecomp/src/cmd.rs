//! The command core shared by the CLI bin and the line-driven
//! TUI bin: every operation either surface can do goes through
//! [`run`] with the same result. Output is plain `key value`
//! lines (the tree's precedent-bin form). Exit codes: 0 = pass,
//! 1 = named refusal / gate fail, 2 = usage.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::compile::{compile, load_manifest, validate_spec_full, verify_package};
use crate::completion::{ingest_completion, plan_completion, run_local_qwen};
use crate::export::export_lumen;
use crate::import::{import_layersplit, import_seethrough};
#[allow(unused_imports)]
use crate::spec::LayerClass as LC;
use crate::spec::{Completion, LayerClass, LayerSpec, MeshSpec, Op, Shape, SourceSpec, Spec};
use crate::{Error, Img, SPEC_FORMAT, sha256_hex};

pub const USAGE: &str = "\
usage:
  lumen-layerdecomp init <image.png> <spec.json>
  lumen-layerdecomp validate <spec.json>
  lumen-layerdecomp inspect <spec.json|layerset-dir>
  lumen-layerdecomp compile <spec.json> <out-dir>
  lumen-layerdecomp plan-completion <pkg> <source.png>
  lumen-layerdecomp run-completion <pkg> <source.png> <layer> --driver <edit-local.py> [--seed N]
  lumen-layerdecomp ingest-completion <pkg> <source.png> <layer> <return.png>
  lumen-layerdecomp verify <pkg> <source.png>
  lumen-layerdecomp export <pkg> <out-dir> [--ppu N]
  lumen-layerdecomp import-layersplit <dir> <out-dir>
  lumen-layerdecomp import-seethrough <dir> <out-dir>";

fn usage_err(out: &mut dyn Write) -> u8 {
    let _ = writeln!(out, "{USAGE}");
    2
}

fn refused(out: &mut dyn Write, e: &Error) -> u8 {
    let _ = writeln!(out, "REFUSED {}: {e}", e.name());
    1
}

/// Run one command line (argv without the program name).
pub fn run(args: &[String], out: &mut dyn Write) -> u8 {
    if args.is_empty() {
        return usage_err(out);
    }
    let verb = args[0].as_str();
    let rest = &args[1..];
    match verb {
        "init" => cmd_init(rest, out),
        "validate" => cmd_validate(rest, out),
        "inspect" => cmd_inspect(rest, out),
        "compile" => cmd_compile(rest, out),
        "plan-completion" => cmd_plan(rest, out),
        "run-completion" => cmd_run_completion(rest, out),
        "ingest-completion" => cmd_ingest(rest, out),
        "verify" => cmd_verify(rest, out),
        "export" => cmd_export(rest, out),
        "import-layersplit" => cmd_import(rest, out),
        "import-seethrough" => cmd_import_seethrough(rest, out),
        _ => usage_err(out),
    }
}

fn need<'a>(rest: &'a [String], n: usize, out: &mut dyn Write) -> Option<&'a [String]> {
    if rest.len() < n {
        usage_err(out);
        None
    } else {
        Some(rest)
    }
}

fn flag(rest: &[String], name: &str) -> Option<String> {
    rest.iter()
        .position(|a| a == name)
        .and_then(|i| rest.get(i + 1))
        .cloned()
}

fn cmd_init(rest: &[String], out: &mut dyn Write) -> u8 {
    let Some(a) = need(rest, 2, out) else {
        return 2;
    };
    let image_path = PathBuf::from(&a[0]);
    let img = match Img::load(&image_path) {
        Ok(i) => i,
        Err(e) => return refused(out, &e),
    };
    let bytes = match std::fs::read(&image_path) {
        Ok(b) => b,
        Err(e) => return refused(out, &crate::io_err("read image", e)),
    };
    let stem = image_path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "model".to_string());
    let name: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let spec = Spec {
        format: SPEC_FORMAT.to_string(),
        name,
        source: SourceSpec {
            path: image_path
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default(),
            sha256: sha256_hex(&bytes),
            width: img.w,
            height: img.h,
        },
        travel_px: 0,
        feather_px: 2,
        draft: false,
        identity_zones: Vec::new(),
        ignore: Vec::new(),
        layers: vec![LayerSpec {
            id: "plate".to_string(),
            group: "background".to_string(),
            class: LayerClass::Plate,
            footprint: vec![Shape::Rect {
                op: Op::Add,
                x: 0.0,
                y: 0.0,
                w: img.w as f64,
                h: img.h as f64,
            }],
            footprint_mask: None,
            alpha_shapes: None,
            alpha_mask: None,
            observed_add: None,
            observed_subtract: None,
            completion: Completion::None,
            margin_px: 0,
            swap_set: None,
            mesh: MeshSpec {
                cell_px: 16,
                pivot: [img.w as f64 / 2.0, img.h as f64 / 2.0],
            },
            prompt: None,
            route: None,
            fallback_reason: None,
            consent_ref: None,
        }],
    };
    let json = match serde_json::to_string_pretty(&spec) {
        Ok(j) => j,
        Err(e) => return refused(out, &crate::json_err("serialise spec", e)),
    };
    if let Err(e) = std::fs::write(&a[1], json).map_err(|e| crate::io_err("write spec", e)) {
        return refused(out, &e);
    }
    let _ = writeln!(out, "INIT OK spec={} canvas={}x{}", a[1], img.w, img.h);
    0
}

fn cmd_validate(rest: &[String], out: &mut dyn Write) -> u8 {
    let Some(a) = need(rest, 1, out) else {
        return 2;
    };
    let path = Path::new(&a[0]);
    let (spec, _) = match Spec::load(path) {
        Ok(s) => s,
        Err(e) => return refused(out, &e),
    };
    let dir = Spec::dir_of(path);
    match validate_spec_full(&spec, &dir) {
        Ok(_) => {
            let _ = writeln!(
                out,
                "VALIDATE PASS format={} layers={}",
                spec.format,
                spec.layers.len()
            );
            0
        }
        Err(e) => refused(out, &e),
    }
}

fn cmd_inspect(rest: &[String], out: &mut dyn Write) -> u8 {
    let Some(a) = need(rest, 1, out) else {
        return 2;
    };
    let path = Path::new(&a[0]);
    if path.is_dir() {
        match load_manifest(path) {
            Ok(m) => {
                let _ = writeln!(
                    out,
                    "PACKAGE {} name={} canvas={}x{} pages={}",
                    m.format,
                    m.name,
                    m.canvas[0],
                    m.canvas[1],
                    m.atlas_pages.len()
                );
                for l in &m.layers {
                    let _ = writeln!(
                        out,
                        "layer {} group={} class={} state={} source_px={} extension_px={} route_px={} incomplete_px={}",
                        l.id,
                        l.group,
                        l.class,
                        l.completion_state,
                        l.provenance.source,
                        l.provenance.extension,
                        l.provenance.route,
                        l.incomplete_px
                    );
                }
                0
            }
            Err(e) => refused(out, &e),
        }
    } else {
        match Spec::load(path) {
            Ok((spec, _)) => {
                let _ = writeln!(
                    out,
                    "SPEC {} name={} draft={} layers={}",
                    spec.format,
                    spec.name,
                    spec.draft,
                    spec.layers.len()
                );
                for l in &spec.layers {
                    let _ = writeln!(
                        out,
                        "layer {} group={} class={} completion={}",
                        l.id,
                        l.group,
                        match l.class {
                            LC::Identity => "identity",
                            LC::Standard => "standard",
                            LC::Plate => "plate",
                        },
                        match l.completion {
                            Completion::None => "none",
                            Completion::Routed => "routed",
                            Completion::Extend => "extend",
                        }
                    );
                }
                0
            }
            Err(e) => refused(out, &e),
        }
    }
}

fn cmd_compile(rest: &[String], out: &mut dyn Write) -> u8 {
    let Some(a) = need(rest, 2, out) else {
        return 2;
    };
    match compile(Path::new(&a[0]), Path::new(&a[1])) {
        Ok(report) => {
            print_report(out, &report);
            let _ = writeln!(out, "COMPILE PASS package={}", a[1]);
            0
        }
        Err(e) => refused(out, &e),
    }
}

fn cmd_plan(rest: &[String], out: &mut dyn Write) -> u8 {
    let Some(a) = need(rest, 2, out) else {
        return 2;
    };
    match plan_completion(Path::new(&a[0]), Path::new(&a[1])) {
        Ok(packets) => {
            for p in &packets {
                let _ = writeln!(
                    out,
                    "packet layer={} route={} eligible_px={} excluded_px={} mask={}",
                    p.layer, p.route, p.eligible_px, p.excluded_px, p.mask_file
                );
            }
            let _ = writeln!(out, "PLAN PASS packets={}", packets.len());
            0
        }
        Err(e) => refused(out, &e),
    }
}

fn cmd_run_completion(rest: &[String], out: &mut dyn Write) -> u8 {
    let Some(a) = need(rest, 3, out) else {
        return 2;
    };
    let Some(driver) = flag(rest, "--driver") else {
        return usage_err(out);
    };
    let seed: u32 = flag(rest, "--seed")
        .and_then(|s| s.parse().ok())
        .unwrap_or(2701);
    match run_local_qwen(
        Path::new(&driver),
        Path::new(&a[0]),
        Path::new(&a[1]),
        &a[2],
        seed,
    ) {
        Ok(returned) => {
            let _ = writeln!(out, "ROUTE OK return={}", returned.display());
            match ingest_completion(Path::new(&a[0]), Path::new(&a[1]), &a[2], &returned) {
                Ok(r) => {
                    print_receipt(out, &r);
                    0
                }
                Err(e) => refused(out, &e),
            }
        }
        Err(e) => refused(out, &e),
    }
}

fn cmd_ingest(rest: &[String], out: &mut dyn Write) -> u8 {
    let Some(a) = need(rest, 4, out) else {
        return 2;
    };
    match ingest_completion(Path::new(&a[0]), Path::new(&a[1]), &a[2], Path::new(&a[3])) {
        Ok(r) => {
            print_receipt(out, &r);
            0
        }
        Err(e) => refused(out, &e),
    }
}

fn print_receipt(out: &mut dyn Write, r: &crate::completion::Receipt) {
    let _ = writeln!(
        out,
        "INGEST PASS layer={} accepted_px={} discarded_outside_mask_changed_px={} rest_diff_px={}",
        r.layer, r.accepted_px, r.discarded_outside_mask_changed_px, r.rest_diff_px
    );
}

fn cmd_verify(rest: &[String], out: &mut dyn Write) -> u8 {
    let Some(a) = need(rest, 2, out) else {
        return 2;
    };
    match verify_package(Path::new(&a[0]), Path::new(&a[1])) {
        Ok(report) => {
            print_report(out, &report);
            if report.pass {
                let _ = writeln!(out, "VERIFY PASS");
                0
            } else {
                let _ = writeln!(out, "VERIFY FAIL");
                1
            }
        }
        Err(e) => refused(out, &e),
    }
}

fn print_report(out: &mut dyn Write, r: &crate::compile::Report) {
    let _ = writeln!(
        out,
        "source_fidelity checked={} mismatches={}",
        r.source_fidelity.checked, r.source_fidelity.bad
    );
    let _ = writeln!(
        out,
        "recomposite claimed={} unclaimed={} exact={} within1={} pass={}",
        r.recomposite.claimed,
        r.recomposite.unclaimed,
        r.recomposite.exact,
        r.recomposite.within1,
        r.recomposite.pass
    );
    let _ = writeln!(
        out,
        "confinement identity_layer_bad_px={} identity_zone_bad_px={} route_visible_at_rest={} pass={}",
        r.confinement.identity_layer_bad_px,
        r.confinement.identity_zone_bad_px,
        r.confinement.route_visible_at_rest,
        r.confinement.pass
    );
    let _ = writeln!(
        out,
        "mesh_atlas bad_indices={} degenerate={} uv_outside={} atlas_mismatch_px={} pass={}",
        r.mesh_atlas.bad_indices,
        r.mesh_atlas.degenerate_triangles,
        r.mesh_atlas.uv_outside_rect,
        r.mesh_atlas.atlas_mismatch_px,
        r.mesh_atlas.pass
    );
}

fn cmd_export(rest: &[String], out: &mut dyn Write) -> u8 {
    let Some(a) = need(rest, 2, out) else {
        return 2;
    };
    let ppu: f32 = flag(rest, "--ppu")
        .and_then(|s| s.parse().ok())
        .unwrap_or(100.0);
    match export_lumen(Path::new(&a[0]), Path::new(&a[1]), ppu) {
        Ok(file) => {
            let _ = writeln!(out, "EXPORT PASS spec={} ppu={ppu}", file);
            0
        }
        Err(e) => refused(out, &e),
    }
}

fn cmd_import(rest: &[String], out: &mut dyn Write) -> u8 {
    let Some(a) = need(rest, 2, out) else {
        return 2;
    };
    match import_layersplit(Path::new(&a[0]), Path::new(&a[1])) {
        Ok(spec_path) => {
            let _ = writeln!(out, "IMPORT PASS draft_spec={}", spec_path.display());
            0
        }
        Err(e) => refused(out, &e),
    }
}

fn cmd_import_seethrough(rest: &[String], out: &mut dyn Write) -> u8 {
    let Some(a) = need(rest, 2, out) else {
        return 2;
    };
    match import_seethrough(Path::new(&a[0]), Path::new(&a[1])) {
        Ok(spec_path) => {
            let _ = writeln!(out, "IMPORT PASS draft_spec={}", spec_path.display());
            0
        }
        Err(e) => refused(out, &e),
    }
}
