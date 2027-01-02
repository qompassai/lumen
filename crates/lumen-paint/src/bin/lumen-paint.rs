//! lumen-paint CLI — the by-hand face of the lumen-paint/1 op-log.
//!
//! Verbs:
//!   brushes                                  list the 11 standard brushes as JSON
//!   spec --brush N --seed S --colour R,G,B,A --from X,Y --to X,Y --canvas W,H
//!                                            write a one-stroke op-log (canonical bytes)
//!   hash <spec.json>                         print the freeze hash
//!   steps <spec.json>                        print the walked step count of op 0
//!   render <spec.json> <out.png> [--density K]
//!                                            replay the log to a PNG

use lumen_paint::brush::standard_brush;
use lumen_paint::oplog::OpLog;
use lumen_paint::path::PathPiece;
use lumen_paint::spec::StrokeSpec;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(out) => {
            if !out.is_empty() {
                println!("{out}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("lumen-paint: {e}");
            ExitCode::FAILURE
        }
    }
}

fn arg<'a>(args: &'a [String], name: &str) -> Result<&'a str, String> {
    args.windows(2)
        .find(|w| w[0] == name)
        .map(|w| w[1].as_str())
        .ok_or_else(|| format!("missing {name}"))
}

fn parse_pair(s: &str) -> Result<[f64; 2], String> {
    let mut it = s.split(',');
    let x: f64 = it.next().and_then(|v| v.parse().ok()).ok_or("bad pair")?;
    let y: f64 = it.next().and_then(|v| v.parse().ok()).ok_or("bad pair")?;
    Ok([x, y])
}

fn run(args: &[String]) -> Result<String, String> {
    let verb = args.first().map(|s| s.as_str()).ok_or("no verb")?;
    match verb {
        "brushes" => {
            let rows = lumen_paint::standard_brushes();
            serde_json::to_string(&rows).map_err(|e| e.to_string())
        }
        "spec" => {
            let brush_name = arg(args, "--brush")?;
            let brush = standard_brush(brush_name)
                .ok_or_else(|| format!("unknown standard brush: {brush_name}"))?;
            let seed: u64 = arg(args, "--seed")?.parse().map_err(|_| "bad --seed")?;
            let colour_s = arg(args, "--colour")?;
            let mut ci = colour_s.split(',');
            let mut colour = [0u8; 4];
            for c in &mut colour {
                *c = ci
                    .next()
                    .and_then(|v| v.parse().ok())
                    .ok_or("bad --colour")?;
            }
            let from = parse_pair(arg(args, "--from")?)?;
            let to = parse_pair(arg(args, "--to")?)?;
            let canvas = parse_pair(arg(args, "--canvas")?)?;
            let stroke = StrokeSpec::new(seed, colour, brush, vec![PathPiece::line(from, to)]);
            let mut log = OpLog::new(canvas[0] as u32, canvas[1] as u32);
            log.push_stroke(stroke);
            let bytes = log.canonical_bytes().map_err(|e| e.to_string())?;
            String::from_utf8(bytes).map_err(|e| e.to_string())
        }
        "hash" => {
            let bytes = std::fs::read(&args[1]).map_err(|e| e.to_string())?;
            let log = OpLog::parse(&bytes).map_err(|e| e.to_string())?;
            log.freeze_hash().map_err(|e| e.to_string())
        }
        "steps" => {
            let bytes = std::fs::read(&args[1]).map_err(|e| e.to_string())?;
            let log = OpLog::parse(&bytes).map_err(|e| e.to_string())?;
            match &log.ops[0] {
                lumen_paint::oplog::Op::Stroke(s) => {
                    let steps =
                        lumen_paint::render::generate_steps(s).map_err(|e| e.to_string())?;
                    Ok(format!("{}", steps.len()))
                }
            }
        }
        "render" => {
            let bytes = std::fs::read(&args[1]).map_err(|e| e.to_string())?;
            let log = OpLog::parse(&bytes).map_err(|e| e.to_string())?;
            let density: u32 = arg(args, "--density")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(1);
            let canvas = log.render(density).map_err(|e| e.to_string())?;
            let png = canvas.to_png().map_err(|e| e.to_string())?;
            std::fs::write(&args[2], png).map_err(|e| e.to_string())?;
            Ok(canvas.hash())
        }
        other => Err(format!("unknown verb: {other}")),
    }
}
