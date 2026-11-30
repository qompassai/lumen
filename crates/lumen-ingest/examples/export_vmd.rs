//! Exports a frozen `torogao-motion-clip/2` document to VMD.
//!
//! Usage: `export_vmd <clip.json> <mapping.json|registered> <out.vmd> <out-record.json>`
//!
//! The clip is validated by the canonical parser (freeze
//! verification included); the export refuses unmapped
//! channels by name and reports per-channel measured
//! deviations in the record it writes beside the VMD.

use std::process::ExitCode;

use lumen_engine::canonical::to_canonical_json;
use lumen_engine::clip::parse_clip;
use lumen_ingest::export::{ExportMapping, export_vmd};
use lumen_ingest::vmd::SjisNames;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 5 {
        eprintln!(
            "usage: export_vmd <clip.json> <mapping.json|registered> <out.vmd> <out-record.json>"
        );
        return ExitCode::from(2);
    }
    match run(&args) {
        Ok(summary) => {
            println!("{summary}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("export refused: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<String, Box<dyn std::error::Error>> {
    let clip_bytes = std::fs::read(&args[1])?;
    let clip = parse_clip(&clip_bytes)?;
    let mapping = if args[2] == "registered" {
        ExportMapping::registered_mixamo_to_mmd()?
    } else {
        ExportMapping::parse(&std::fs::read(&args[2])?)?
    };
    let names = SjisNames::registered()?;
    let outcome = export_vmd(&clip, &mapping, &names)?;
    std::fs::write(&args[3], &outcome.vmd)?;
    std::fs::write(&args[4], to_canonical_json(&outcome.record))?;
    let mut summary = format!(
        "exported {} -> {} ({} bytes, sha256 {})\nrecord: {}\nchannels:",
        clip.name,
        args[3],
        outcome.vmd.len(),
        outcome.vmd_sha256,
        args[4]
    );
    for channel in &outcome.channels {
        summary.push_str(&format!(
            "\n  {} -> {} : {} keys, max deviation {:.5}, stamp shift {:.4} s{}",
            channel.source,
            channel.target,
            channel.emitted_keys,
            channel.max_deviation,
            channel.max_stamp_shift_s,
            match channel.step_smear_max {
                Some(smear) => format!(", step smear {smear:.5}"),
                None => String::new(),
            } + &match channel.grid_residual_max {
                Some(residual) => format!(", grid residual {residual:.5}"),
                None => String::new(),
            }
        ));
    }
    for loss in &outcome.losses {
        summary.push_str(&format!("\n  LOSS {}: {}", loss.subject, loss.loss));
    }
    Ok(summary)
}
