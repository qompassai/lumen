//! Reports whether a motion-clip document passes the
//! canonical parser, and if so its channel census.
//!
//! Usage: `try_parse <clip.json>`

use std::process::ExitCode;

use lumen_engine::clip::parse_clip;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 2 {
        eprintln!("usage: try_parse <clip.json>");
        return ExitCode::from(2);
    }
    let bytes = match std::fs::read(&args[1]) {
        Ok(bytes) => bytes,
        Err(error) => {
            println!("READ-ERROR {error}");
            return ExitCode::FAILURE;
        }
    };
    match parse_clip(&bytes) {
        Ok(clip) => {
            let joints = clip.channels.iter().filter(|c| c.kind == "joint").count();
            let morphs = clip.channels.iter().filter(|c| c.kind == "morph").count();
            let params = clip
                .channels
                .iter()
                .filter(|c| c.kind == "parameter")
                .count();
            println!(
                "OK name={} rate={}/{} range={}..{} joints={} morphs={} params={}",
                clip.name,
                clip.rate_num,
                clip.rate_den,
                clip.range_start,
                clip.range_end,
                joints,
                morphs,
                params
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("ERR {}: {}", error.code(), error.message());
            ExitCode::FAILURE
        }
    }
}
