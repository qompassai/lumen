//! `lumen-autorig` CLI — the by-hand surface of the crate
//! (the library is the code surface; neither is a stub).
//!
//! Usage:
//!   lumen-autorig rig <in.glb|in.obj> <out.glb>
//!   lumen-autorig census <rigged.glb>

use lumen_autorig::census::census_weights;
use lumen_autorig::skeleton::JOINT_DEFS;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(|s| s.as_str()) {
        Some("rig") if args.len() == 4 => cmd_rig(&args[2], &args[3]),
        Some("census") if args.len() == 3 => cmd_census(&args[2]),
        _ => {
            eprintln!(
                "usage:\n  lumen-autorig rig <in.glb|in.obj> <out.glb>\n  lumen-autorig census <rigged.glb>"
            );
            ExitCode::from(2)
        }
    }
}

fn cmd_rig(input: &str, output: &str) -> ExitCode {
    let in_path = std::path::Path::new(input);
    let bytes = match std::fs::read(in_path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("lumen-autorig: read {input}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mesh = match lumen_autorig::mesh::load_mesh(in_path, &bytes) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("lumen-autorig: {e}");
            return ExitCode::FAILURE;
        }
    };
    match lumen_autorig::rig_to_glb(&mesh) {
        Ok((rigged, glb)) => {
            if let Err(e) = std::fs::write(output, &glb) {
                eprintln!("lumen-autorig: write {output}: {e}");
                return ExitCode::FAILURE;
            }
            let c = census_weights(&rigged.weights);
            println!(
                "rigged {} vertices (scale {:.4}) -> {} ({} bytes)",
                rigged.mesh.vertex_count(),
                rigged.scale_applied,
                output,
                glb.len()
            );
            // ground-contact certificate, per clip, on this mesh
            for clip in &rigged.clips {
                let min_y = lumen_autorig::clips::clip_foot_min_y(
                    &rigged.mesh,
                    &rigged.skeleton,
                    &rigged.weights,
                    clip,
                );
                println!("clip {}: foot-region min y {:.6} m", clip.name, min_y);
            }
            print_census(&c);
            if c.passes() {
                ExitCode::SUCCESS
            } else {
                eprintln!("lumen-autorig: census gate FAILED on constructed rig");
                ExitCode::FAILURE
            }
        }
        Err(e) => {
            eprintln!("lumen-autorig: {e}");
            ExitCode::FAILURE
        }
    }
}

fn cmd_census(input: &str) -> ExitCode {
    let bytes = match std::fs::read(input) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("lumen-autorig: read {input}: {e}");
            return ExitCode::FAILURE;
        }
    };
    match lumen_autorig::glb::read_rigged(&bytes) {
        Ok(read) => {
            let expected: Vec<String> = JOINT_DEFS.iter().map(|(n, _)| n.to_string()).collect();
            let c = census_weights(&read.weights);
            println!(
                "joints: {} (expected {})",
                read.joint_names.len(),
                expected.len()
            );
            if read.joint_names != expected {
                println!("joint set: MISMATCH vs standard skeleton");
                println!("  read:     {:?}", read.joint_names);
                println!("  expected: {:?}", expected);
            } else {
                println!("joint set: matches standard skeleton");
            }
            println!("animations: {:?}", read.animation_names);
            print_census(&c);
            if c.passes() && read.joint_names == expected {
                ExitCode::SUCCESS
            } else {
                eprintln!("lumen-autorig: census gate FAILED");
                ExitCode::FAILURE
            }
        }
        Err(e) => {
            eprintln!("lumen-autorig: {e}");
            ExitCode::FAILURE
        }
    }
}

fn print_census(c: &lumen_autorig::census::Census) {
    println!(
        "vertices: {}  zero-weight: {}  bad-sum: {}  over-influence: {}",
        c.vertices, c.zero_weight_vertices, c.bad_sum_vertices, c.over_influence_vertices
    );
    let (hl, hr) = c.hand_mass();
    println!("hand mass: left {hl:.2}  right {hr:.2}");
    let names: Vec<&str> = JOINT_DEFS.iter().map(|(n, _)| *n).collect();
    let mut parts: Vec<String> = Vec::new();
    for j in 1..names.len() {
        parts.push(format!("{}={:.1}", names[j], c.bone_mass[j]));
    }
    println!("bone mass: {}", parts.join(" "));
    if c.massless_deform_bones.is_empty() {
        println!("massless deform bones: none");
    } else {
        let bad: Vec<&str> = c.massless_deform_bones.iter().map(|&j| names[j]).collect();
        println!("massless deform bones: {:?}", bad);
    }
    println!("census: {}", if c.passes() { "PASS" } else { "FAIL" });
}
