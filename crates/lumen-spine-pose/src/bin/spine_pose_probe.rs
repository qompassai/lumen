//! Hand-usable surface for the Spine pose consumer: evaluate
//! one animation of a Spine JSON export at one time and print
//! every bone's world transform.
//!
//! Usage: spine-pose-probe <skeleton.json> <animation> <time>
//!
//! The code surface is the library (`read_json` +
//! `Evaluator::evaluate`); this binary is the same mechanism
//! driven by hand (dual-usability doctrine).

use std::process::ExitCode;

use lumen_spine_pose::{read_json, Evaluator};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 4 {
        eprintln!("usage: spine-pose-probe <skeleton.json> <animation> <time>");
        return ExitCode::from(2);
    }
    let text = match std::fs::read_to_string(&args[1]) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("read {}: {e}", args[1]);
            return ExitCode::FAILURE;
        }
    };
    let skel = match read_json(&text) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("parse: {e}");
            return ExitCode::FAILURE;
        }
    };
    let anim = match skel.animations.iter().find(|a| a.name == args[2]) {
        Some(a) => a,
        None => {
            eprintln!("no animation named {}", args[2]);
            return ExitCode::FAILURE;
        }
    };
    let t: f32 = match args[3].parse() {
        Ok(v) => v,
        Err(_) => {
            eprintln!("time must be a number");
            return ExitCode::from(2);
        }
    };
    let ev = Evaluator::new(&skel);
    let frame = ev.evaluate(anim, t);
    for (bone, world) in skel.bones.iter().zip(frame.world.iter()) {
        println!(
            "{}\t{:.4}\t{:.4}\t{:.4}",
            bone.name,
            world.tx,
            world.ty,
            world.rotation()
        );
    }
    ExitCode::SUCCESS
}
