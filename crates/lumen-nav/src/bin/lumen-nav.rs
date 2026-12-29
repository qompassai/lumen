//! lumen-nav CLI — the crate's wired surface (factory CLI idiom):
//! build a navmesh from an OBJ mesh, dump it as text, and run path
//! queries against it. Operations: `build-navmesh`, `path-query`,
//! `dump`.

#![forbid(unsafe_code)]

use clap::{Parser, Subcommand};
use lumen_nav::generate::RegionMethod;
use lumen_nav::query::build_from_mesh;
use lumen_nav::{Config, TriMesh, V3};
use std::process::ExitCode;

#[derive(Parser)]
#[command(name = "lumen-nav", about = "Clean-room navmesh build + query (lumen)")]
struct Cli {
    #[command(subcommand)]
    op: Op,
}

#[derive(Subcommand)]
enum Op {
    /// Build a navmesh from an OBJ file and print the text dump.
    BuildNavmesh {
        /// Input OBJ path.
        obj: String,
        /// Cell size in x/z.
        #[arg(long, default_value_t = 0.3)]
        cell_size: f32,
        /// Agent radius.
        #[arg(long, default_value_t = 0.6)]
        radius: f32,
        /// Region method: watershed or monotone.
        #[arg(long, default_value = "watershed")]
        method: String,
        /// Tile size (0 = single tile).
        #[arg(long, default_value_t = 0.0)]
        tile_size: f32,
    },
    /// Build a navmesh and print the straight path between two points.
    PathQuery {
        /// Input OBJ path.
        obj: String,
        /// Start point "x,y,z".
        #[arg(long)]
        from: String,
        /// Goal point "x,y,z".
        #[arg(long)]
        to: String,
        /// Cell size in x/z.
        #[arg(long, default_value_t = 0.3)]
        cell_size: f32,
        /// Agent radius.
        #[arg(long, default_value_t = 0.6)]
        radius: f32,
    },
    /// Alias of build-navmesh with default settings.
    Dump {
        /// Input OBJ path.
        obj: String,
    },
}

fn parse_point(s: &str) -> Result<V3, String> {
    let parts: Vec<f32> = s
        .split(',')
        .map(|p| {
            p.trim()
                .parse::<f32>()
                .map_err(|_| format!("bad point: {s}"))
        })
        .collect::<Result<_, _>>()?;
    if parts.len() != 3 {
        return Err(format!("point needs exactly 3 components: {s}"));
    }
    Ok([parts[0], parts[1], parts[2]])
}

/// Minimal OBJ reader: `v` positions and `f` faces (fan-triangulated).
fn load_obj(path: &str) -> Result<TriMesh, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("read {path}: {e}"))?;
    if text.len() > 256 * 1024 * 1024 {
        return Err("OBJ over the 256 MiB input cap".to_string());
    }
    let mut verts: Vec<V3> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    for (ln, line) in text.lines().enumerate() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("v ") {
            let f: Vec<f32> = rest
                .split_whitespace()
                .take(3)
                .map(|p| {
                    p.parse()
                        .map_err(|_| format!("bad vertex at line {}", ln + 1))
                })
                .collect::<Result<_, _>>()?;
            if f.len() != 3 {
                return Err(format!("vertex needs 3 components at line {}", ln + 1));
            }
            verts.push([f[0], f[1], f[2]]);
        } else if let Some(rest) = line.strip_prefix("f ") {
            let mut face: Vec<u32> = Vec::new();
            for tok in rest.split_whitespace() {
                let head = tok.split('/').next().unwrap_or("");
                let n: i64 = head
                    .parse()
                    .map_err(|_| format!("bad face at line {}", ln + 1))?;
                let idx = if n > 0 { n - 1 } else { verts.len() as i64 + n };
                if idx < 0 || idx as usize >= verts.len() {
                    return Err(format!("face index out of range at line {}", ln + 1));
                }
                face.push(idx as u32);
            }
            if face.len() < 3 {
                return Err(format!("face needs 3+ vertices at line {}", ln + 1));
            }
            for k in 1..face.len() - 1 {
                indices.extend_from_slice(&[face[0], face[k], face[k + 1]]);
            }
        }
    }
    Ok(TriMesh { verts, indices })
}

fn run() -> Result<(), String> {
    let cli = Cli::parse();
    let (obj, cfg, method) = match &cli.op {
        Op::BuildNavmesh {
            obj,
            cell_size,
            radius,
            method,
            tile_size,
        } => {
            let m = match method.as_str() {
                "watershed" => RegionMethod::Watershed,
                "monotone" => RegionMethod::Monotone,
                other => return Err(format!("unknown region method: {other}")),
            };
            (
                obj.clone(),
                Config {
                    cell_size: *cell_size,
                    walkable_radius: *radius,
                    tile_size: *tile_size,
                    ..Config::default()
                },
                m,
            )
        }
        Op::PathQuery {
            obj,
            cell_size,
            radius,
            ..
        } => (
            obj.clone(),
            Config {
                cell_size: *cell_size,
                walkable_radius: *radius,
                ..Config::default()
            },
            RegionMethod::Watershed,
        ),
        Op::Dump { obj } => (obj.clone(), Config::default(), RegionMethod::Watershed),
    };
    let mesh = load_obj(&obj)?;
    let nav = build_from_mesh(&mesh, &cfg, method).map_err(|e| e.to_string())?;
    match &cli.op {
        Op::PathQuery { from, to, .. } => {
            let a = parse_point(from)?;
            let b = parse_point(to)?;
            match nav.find_straight_path(a, b) {
                Some(path) => {
                    println!("path {} points", path.len());
                    let mut cost = 0.0f32;
                    for w in path.windows(2) {
                        cost += ((w[1][0] - w[0][0]).powi(2)
                            + (w[1][1] - w[0][1]).powi(2)
                            + (w[1][2] - w[0][2]).powi(2))
                        .sqrt();
                    }
                    println!("cost {cost:.4}");
                    for p in &path {
                        println!("wp {:.4} {:.4} {:.4}", p[0], p[1], p[2]);
                    }
                }
                None => return Err("no path found".to_string()),
            }
        }
        _ => print!("{}", nav.dump()),
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("lumen-nav: {e}");
            ExitCode::FAILURE
        }
    }
}
