//! lumen-pen3-eval: CLI for `posed-envelope/3` frozen artefacts
//! (SPEC.md in this crate). Commands:
//!   info    <artefact-dir>
//!   eval    <artefact-dir> <x0>..<x8> <out.f64le>
//!   sweep   <artefact-dir> <grid.txt> <out.f64le>
//!   verify  <artefact-dir> <garment.glb> <delta_sha256>
//! Refusals print `CODE: message` to stderr and exit 2;
//! usage errors exit 64.

use lumen_rig_core::pen3::{hex, replay_hash, verify_pins, Pen3Artefact, Pen3Error};
use std::env;
use std::fs;
use std::path::Path;
use std::process::exit;

fn refuse(e: &Pen3Error) -> ! {
    eprintln!("{e}");
    exit(2);
}

fn load(dir: &str) -> Pen3Artefact {
    Pen3Artefact::load(Path::new(dir)).unwrap_or_else(|e| refuse(&e))
}

fn write_f64le(path: &str, data: &[f64]) {
    let mut buf = Vec::with_capacity(data.len() * 8);
    for v in data {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    fs::write(path, buf).unwrap_or_else(|e| {
        refuse(&Pen3Error::Io(format!("cannot write {path}: {e}")))
    });
}

fn parse_f64(s: &str, what: &str) -> f64 {
    s.parse().unwrap_or_else(|_| {
        refuse(&Pen3Error::Format(format!("{what} not a number: {s}")))
    })
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        eprintln!("usage: lumen-pen3-eval <info|eval|sweep|verify> ...");
        exit(64);
    }
    match args[1].as_str() {
        "info" => {
            if args.len() != 3 {
                eprintln!("usage: lumen-pen3-eval info <artefact-dir>");
                exit(64);
            }
            let a = load(&args[2]);
            println!(
                "posed-envelope/3 artefact: R={} verts, k={} basis fields, \
                 hidden={}, inputs={}, feature_dim={}",
                a.region_verts, a.k, a.hidden, a.n_inputs, a.feature_dim
            );
        }
        "eval" => {
            if args.len() != 13 {
                eprintln!("usage: lumen-pen3-eval eval <artefact-dir> <x0>..<x8> <out.f64le>");
                exit(64);
            }
            let a = load(&args[2]);
            let mut x = [0.0f64; 9];
            for i in 0..9 {
                x[i] = parse_f64(&args[3 + i], "pose input");
            }
            let out = a.evaluate(&x).unwrap_or_else(|e| refuse(&e));
            write_f64le(&args[12], &out);
            println!("wrote {} deltas ({} verts)", out.len(), a.region_verts);
        }
        "sweep" => {
            if args.len() != 5 {
                eprintln!("usage: lumen-pen3-eval sweep <artefact-dir> <grid.txt> <out.f64le>");
                exit(64);
            }
            let a = load(&args[2]);
            let grid = fs::read_to_string(&args[3]).unwrap_or_else(|e| {
                refuse(&Pen3Error::Io(format!("cannot read grid: {e}")))
            });
            let mut fields: Vec<f64> = Vec::new();
            let mut weights_per_frame: Vec<Vec<f64>> = Vec::new();
            for (ln, line) in grid.lines().enumerate() {
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                let parts: Vec<&str> = line.split_whitespace().collect();
                if parts.len() != 9 {
                    refuse(&Pen3Error::Format(format!(
                        "grid line {} has {} values, expected 9",
                        ln + 1,
                        parts.len()
                    )));
                }
                let mut x = [0.0f64; 9];
                for i in 0..9 {
                    x[i] = parse_f64(parts[i], "grid value");
                }
                let w = a.weights(&x).unwrap_or_else(|e| refuse(&e));
                fields.extend_from_slice(&a.blend(&w));
                weights_per_frame.push(w);
            }
            write_f64le(&args[4], &fields);
            println!(
                "swept {} poses x {} verts; replay_sha256 {}",
                weights_per_frame.len(),
                a.region_verts,
                hex(&replay_hash(&weights_per_frame))
            );
        }
        "verify" => {
            if args.len() != 5 {
                eprintln!(
                    "usage: lumen-pen3-eval verify <artefact-dir> <garment.glb> <delta_sha256>"
                );
                exit(64);
            }
            let garment = fs::read(&args[3]).unwrap_or_else(|e| {
                refuse(&Pen3Error::Io(format!(
                    "cannot read garment {}: {e}",
                    args[3]
                )))
            });
            verify_pins(Path::new(&args[2]), &garment, &args[4])
                .unwrap_or_else(|e| refuse(&e));
            println!("pins verified: garment, base field, payloads");
        }
        other => {
            eprintln!("unknown subcommand {other}");
            exit(64);
        }
    }
}
