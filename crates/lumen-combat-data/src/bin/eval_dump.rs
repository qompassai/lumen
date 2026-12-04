//! `eval_dump` — determinism evidence tool.
//!
//! For each `attack/1` document named on the command line, prints the
//! full per-frame evaluation trace (frame, phase, live window
//! presets) and the trace's FNV-1a-64 hash. Running it twice over the
//! golden corpus and diffing the outputs is the mechanical
//! determinism twin-run gate.

use std::process::ExitCode;

use combat_data::{parse_attack, Phase};

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn main() -> ExitCode {
    let mut failed = false;
    for path in std::env::args().skip(1) {
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("{path}: read failed: {e}");
                failed = true;
                continue;
            }
        };
        let record = match parse_attack(&text) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("{path}: parse failed: {e}");
                failed = true;
                continue;
            }
        };
        let mut lines: Vec<String> = Vec::new();
        let total = record.total_frames();
        for frame in 0..=total {
            let phase: Phase = record.phase_at(frame);
            let presets: Vec<&str> = record
                .windows_at(frame)
                .map(|w| w.hitbox_preset.as_str())
                .collect();
            lines.push(format!(
                "{} f={} phase={} windows=[{}]",
                record.id,
                frame,
                phase.as_str(),
                presets.join(",")
            ));
        }
        let trace = lines.join("\n") + "\n";
        print!("{trace}");
        println!("{} fnv1a64={:016x}", record.id, fnv1a64(trace.as_bytes()));
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
