//! partfit — by-hand surface for lumen-partfit.
//!
//! Usage:
//!   partfit <source.png> <part.png> [more parts...] [--cap 0.10]
//!           [--landmarks <file>]
//!
//! Prints one row per part: recovered scale, rotation (degrees),
//! translation, and the measured residual. The landmarks file, if
//! given, routes the named parts through the landmark least-squares
//! fit instead of the pixel fit; its lines are:
//!
//!   <part-file-name> <px>,<py>:<sx>,<sy> [<px>,<py>:<sx>,<sy> ...]
//!
//! with (px,py) a point in the part image and (sx,sy) the matching
//! point in the source illustration. Exit status is non-zero if any
//! part fails to fit; the failure is printed, never hidden.

use lumen_partfit::{Rgba, Similarity, fit, fit_landmarks, landmark_residual};
use std::collections::HashMap;
use std::process::ExitCode;

fn load(path: &str) -> Result<Rgba, String> {
    let img = image::open(path)
        .map_err(|e| format!("{path}: {e}"))?
        .to_rgba8();
    let (w, h) = img.dimensions();
    let pixels = img
        .pixels()
        .map(|p| [p[0], p[1], p[2], p[3]])
        .collect::<Vec<_>>();
    Ok(Rgba {
        width: w,
        height: h,
        pixels,
    })
}

/// Landmark correspondences by part name: (part point, source
/// point) pairs.
type LandmarkMap = HashMap<String, Vec<([f64; 2], [f64; 2])>>;

fn parse_landmarks(text: &str) -> Result<LandmarkMap, String> {
    let mut map = HashMap::new();
    for (lineno, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.split_whitespace();
        let name = fields
            .next()
            .ok_or_else(|| format!("landmarks line {}: empty", lineno + 1))?;
        let mut pairs = Vec::new();
        for field in fields {
            let (p, q) = field
                .split_once(':')
                .ok_or_else(|| format!("landmarks line {}: bad pair '{field}'", lineno + 1))?;
            let parse = |s: &str| -> Result<[f64; 2], String> {
                let (x, y) = s
                    .split_once(',')
                    .ok_or_else(|| format!("landmarks line {}: bad point '{s}'", lineno + 1))?;
                Ok([
                    x.parse().map_err(|_| format!("bad number '{x}'"))?,
                    y.parse().map_err(|_| format!("bad number '{y}'"))?,
                ])
            };
            pairs.push((parse(p)?, parse(q)?));
        }
        map.insert(name.to_string(), pairs);
    }
    Ok(map)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut positional: Vec<String> = Vec::new();
    let mut cap = 0.10f64;
    let mut landmarks_path: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--cap" => {
                i += 1;
                cap = args.get(i).and_then(|v| v.parse().ok()).unwrap_or(-1.0);
                if cap <= 0.0 {
                    eprintln!("--cap needs a positive number");
                    return ExitCode::FAILURE;
                }
            }
            "--landmarks" => {
                i += 1;
                landmarks_path = args.get(i).cloned();
                if landmarks_path.is_none() {
                    eprintln!("--landmarks needs a file path");
                    return ExitCode::FAILURE;
                }
            }
            other => positional.push(other.to_string()),
        }
        i += 1;
    }
    if positional.len() < 2 {
        eprintln!(
            "usage: partfit <source.png> <part.png> [more parts...] [--cap 0.10] [--landmarks <file>]"
        );
        return ExitCode::FAILURE;
    }
    let landmarks = match &landmarks_path {
        Some(path) => match std::fs::read_to_string(path) {
            Ok(text) => match parse_landmarks(&text) {
                Ok(m) => m,
                Err(e) => {
                    eprintln!("{e}");
                    return ExitCode::FAILURE;
                }
            },
            Err(e) => {
                eprintln!("{path}: {e}");
                return ExitCode::FAILURE;
            }
        },
        None => HashMap::new(),
    };
    let source = match load(&positional[0]) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    println!(
        "{:<24} {:>7} {:>9} {:>9} {:>9} {:>12}  route",
        "part", "scale", "rot_deg", "tx", "ty", "residual"
    );
    let mut failed = false;
    for part_path in &positional[1..] {
        let name = part_path.rsplit('/').next().unwrap_or(part_path);
        let part = match load(part_path) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("{e}");
                failed = true;
                continue;
            }
        };
        if let Some(pairs) = landmarks.get(name) {
            match fit_landmarks(pairs) {
                Ok(t) => print_row(name, &t, landmark_residual(&t, pairs), "landmarks"),
                Err(e) => {
                    eprintln!("{name}: {e}");
                    failed = true;
                }
            }
            continue;
        }
        match fit(&source, &part, cap) {
            Ok(report) => print_row(name, &report.transform, report.residual, "fft+descent"),
            Err(e) => {
                eprintln!("{name}: {e}");
                failed = true;
            }
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn print_row(name: &str, t: &Similarity, residual: f64, route: &str) {
    println!(
        "{:<24} {:>7.4} {:>9.3} {:>9.2} {:>9.2} {:>12.6}  {}",
        name,
        t.scale,
        t.rotation.to_degrees(),
        t.tx,
        t.ty,
        residual,
        route
    );
}
