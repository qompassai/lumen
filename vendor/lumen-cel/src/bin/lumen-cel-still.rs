//! lumen-cel-still — the hand surface of the cel
//! capability: render one frozen scene under one frozen
//! spec, and judge the frame by the section-9 census.
//!
//! Usage:
//!   lumen-cel-still --scene SCENE.json --spec SPEC.json --out FRAME.png
//!                   [--census REPORT.json] [--no-hull]
//!
//! The scene and spec are the named-field documents of
//! `lumen-cel-scene/1` and `lumen-cel-spec/1` — the same
//! files the code surface consumes. A summary is printed
//! as JSON on stdout. Exit codes: 0 = rendered and the
//! census PASSES; 2 = rendered but the census FAILS (the
//! frame is still written — a failed frame is evidence,
//! not an absence); 1 = usage, IO, or validation refusal
//! (nothing is rendered).

#![forbid(unsafe_code)]

use std::process::ExitCode;

use lumen_cel::census::{SegmentSpec, census_frame, census_frame_segmented};
use lumen_cel::render::{RenderOptions, render};
use lumen_cel::scene::CelScene;
use lumen_cel::spec::CelSpec;

struct Args {
    scene: String,
    spec: String,
    out: String,
    census: Option<String>,
    segments: Option<String>,
    hull: bool,
}

fn parse_args(argv: &[String]) -> Result<Args, String> {
    let mut scene = None;
    let mut spec = None;
    let mut out = None;
    let mut census = None;
    let mut segments = None;
    let mut hull = true;
    let mut i = 0;
    while i < argv.len() {
        let arg = &argv[i];
        let take = |i: &mut usize| -> Result<String, String> {
            *i += 1;
            argv.get(*i)
                .cloned()
                .ok_or_else(|| format!("{arg} wants a value"))
        };
        match arg.as_str() {
            "--scene" => scene = Some(take(&mut i)?),
            "--spec" => spec = Some(take(&mut i)?),
            "--out" => out = Some(take(&mut i)?),
            "--census" => census = Some(take(&mut i)?),
            "--segments" => segments = Some(take(&mut i)?),
            "--no-hull" => hull = false,
            "--help" | "-h" => {
                return Err("usage".to_string());
            }
            other => return Err(format!("unknown argument {other:?}")),
        }
        i += 1;
    }
    Ok(Args {
        scene: scene.ok_or("missing --scene")?,
        spec: spec.ok_or("missing --spec")?,
        out: out.ok_or("missing --out")?,
        census,
        segments,
        hull,
    })
}

fn run() -> Result<i32, String> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let args = parse_args(&argv).map_err(|e| {
        if e == "usage" {
            "usage: lumen-cel-still --scene SCENE.json --spec SPEC.json --out FRAME.png [--census REPORT.json] [--no-hull]".to_string()
        } else {
            e
        }
    })?;

    let spec_text = std::fs::read_to_string(&args.spec)
        .map_err(|e| format!("spec {} does not read: {e}", args.spec))?;
    let spec = CelSpec::parse(&spec_text).map_err(|e| e.to_string())?;
    let scene_text = std::fs::read_to_string(&args.scene)
        .map_err(|e| format!("scene {} does not read: {e}", args.scene))?;
    let scene = CelScene::parse(&scene_text, spec.materials.len()).map_err(|e| e.to_string())?;

    let options = RenderOptions {
        hull: args.hull,
        ..RenderOptions::default()
    };
    let frame = render(&scene, &spec, &options).map_err(|e| e.to_string())?;
    let png = frame.to_png().map_err(|e| e.to_string())?;
    std::fs::write(&args.out, &png).map_err(|e| format!("out {} does not write: {e}", args.out))?;

    // With --segments SEGMENTS.json (a list of
    // {"name": ..., "materials": [...]}) the Phase 1 segmented
    // census judges the frame; without it the original
    // section-9 census does, unchanged.
    if let Some(seg_path) = &args.segments {
        let seg_text = std::fs::read_to_string(seg_path)
            .map_err(|e| format!("segments {seg_path} does not read: {e}"))?;
        let segs: Vec<SegmentSpec> = serde_json::from_str(&seg_text)
            .map_err(|e| format!("segments {seg_path} does not parse: {e}"))?;
        let report = census_frame_segmented(&frame, &spec, scene.background, &segs);
        if let Some(path) = &args.census {
            let text = serde_json::to_string_pretty(&report)
                .map_err(|e| format!("census report does not serialise: {e}"))?;
            std::fs::write(path, text).map_err(|e| format!("census {path} does not write: {e}"))?;
        }
        let summary = serde_json::json!({
            "out": args.out,
            "width": frame.width,
            "height": frame.height,
            "frame_sha256": frame.sha256_hex(),
            "hull": args.hull,
            "census_segmented": report,
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&summary).expect("summary serialises")
        );
        return Ok(if report.pass { 0 } else { 2 });
    }
    let report = census_frame(&frame, &spec, scene.background);
    if let Some(path) = &args.census {
        let text = serde_json::to_string_pretty(&report)
            .map_err(|e| format!("census report does not serialise: {e}"))?;
        std::fs::write(path, text).map_err(|e| format!("census {path} does not write: {e}"))?;
    }
    let summary = serde_json::json!({
        "out": args.out,
        "width": frame.width,
        "height": frame.height,
        "frame_sha256": frame.sha256_hex(),
        "hull": args.hull,
        "census": report,
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&summary).expect("summary serialises")
    );
    Ok(if report.pass { 0 } else { 2 })
}

fn main() -> ExitCode {
    match run() {
        Ok(0) => ExitCode::SUCCESS,
        Ok(_) => ExitCode::from(2),
        Err(e) => {
            eprintln!("lumen-cel-still: {e}");
            ExitCode::FAILURE
        }
    }
}
