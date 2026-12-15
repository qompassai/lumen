//! FBX census tool (FBX rung, drei-parity census gap 2):
//! reads each FBX file named on the command line with the
//! native reader and prints the `lumen-ingest-fbx-record/1`
//! census document, or the named refusal.
//!
//! With `--scene`, also prints a compact scene dump (node
//! rest positions, per-mesh statistics, cluster bones and
//! weight counts, animation curve tallies) — the reader side
//! of the lane's differential gate against the pinned
//! Blender build's import census.
//!
//! Usage: fbx_census [--scene] <file.fbx> [more files...]

use std::process::ExitCode;

use lumen_ingest::fbx::read_fbx;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let scene_dump = args.iter().any(|a| a == "--scene");
    let paths: Vec<&String> = args.iter().filter(|a| *a != "--scene").collect();
    if paths.is_empty() {
        eprintln!("usage: fbx_census [--scene] <file.fbx> [more files...]");
        return ExitCode::from(2);
    }
    let mut status = ExitCode::SUCCESS;
    for path in paths {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                println!("{path}\tIO\t{e}");
                status = ExitCode::FAILURE;
                continue;
            }
        };
        match read_fbx(&bytes) {
            Ok(read) => {
                println!("{path}\tOK");
                println!(
                    "{}",
                    serde_json::to_string_pretty(&read.census.to_value()).unwrap()
                );
                if scene_dump {
                    let scene = &read.scene;
                    for (i, n) in scene.nodes.iter().enumerate() {
                        println!(
                            "NODE\t{i}\t{}\t{}\tparent={:?}\trest={:?}",
                            n.name, n.class, n.parent, n.rest_world_position
                        );
                    }
                    for (i, g) in scene.geometries.iter().enumerate() {
                        println!(
                            "MESH\t{i}\t{}\tverts={}\tpolys={}\ttris={}",
                            g.name,
                            g.vertices.len(),
                            g.polygons,
                            g.indices.len()
                        );
                    }
                    for skin in &scene.skins {
                        for cluster in &skin.clusters {
                            let bone = cluster
                                .bone
                                .map(|b| scene.nodes[b].name.as_str())
                                .unwrap_or("<none>");
                            println!(
                                "CLUSTER\tgeo={}\tbone={}\tweights={}\tnonzero={}",
                                skin.geometry,
                                bone,
                                cluster.weights.len(),
                                cluster.weights.iter().filter(|w| **w > 0.0).count()
                            );
                        }
                    }
                    for stack in &scene.animations {
                        for layer in &stack.layers {
                            for curve in &layer.curves {
                                let target = curve
                                    .target
                                    .map(|t| scene.nodes[t].name.as_str())
                                    .unwrap_or("<none>");
                                println!(
                                    "CURVE\tstack={}\ttarget={}\tprop={}\tcomp={}\tkeys={}",
                                    stack.name,
                                    target,
                                    curve.property,
                                    curve.component,
                                    curve.times.len()
                                );
                            }
                        }
                    }
                }
            }
            Err(e) => {
                println!("{path}\tREFUSED\t{e}");
                status = ExitCode::FAILURE;
            }
        }
    }
    status
}
