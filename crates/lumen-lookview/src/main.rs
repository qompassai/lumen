//! lumen-lookview — hand surface for the diagnostic look viewport.
//!
//! Usage:
//!   lumen-lookview looks
//!   lumen-lookview render --fixture a --look cel [--time 0.5] [--speed 0.25]
//!                          [--size 256] [--outline] --out frame.bmp
//!   lumen-lookview render --mesh asset.json --look uv-checker --out frame.bmp
//!   lumen-lookview compare --fixtures a,b,c --look pbr [--time 0.5]
//!                          [--speed 1.0] [--size 256] --out compare.bmp
//!
//! A mesh JSON file carries {"positions": [[x,y,z],...], "normals": [...],
//! "uvs": [[u,v],...], "indices": [...], "clip": {"name": "...", "fps": 8,
//! "frames": [[[x,y,z],...], ...]}} — the clip is optional.

use lumen_lookview::{Candidate, Clip, Look, Mesh, RenderOpts, compare, fixture, render_at};
use std::process::ExitCode;

fn arg(args: &[String], key: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == key).map(|w| w[1].clone())
}

fn parse_f32(args: &[String], key: &str, default: f32) -> Result<f32, String> {
    match arg(args, key) {
        Some(v) => v
            .parse::<f32>()
            .map_err(|_| format!("{key}: '{v}' is not a number")),
        None => Ok(default),
    }
}

fn opts_from(args: &[String]) -> Result<RenderOpts, String> {
    let look = match arg(args, "--look") {
        Some(s) => Look::parse(&s).map_err(|e| e.to_string())?,
        None => Look::Pbr,
    };
    let size = match arg(args, "--size") {
        Some(v) => v
            .parse::<u32>()
            .map_err(|_| format!("--size: '{v}' is not a number"))?,
        None => 256,
    };
    Ok(RenderOpts {
        width: size,
        height: size,
        look,
        outline: args.iter().any(|a| a == "--outline"),
    })
}

fn vec3s(v: &serde_json::Value, what: &str) -> Result<Vec<[f32; 3]>, String> {
    let arr = v
        .as_array()
        .ok_or_else(|| format!("{what}: expected an array"))?;
    let mut out = Vec::with_capacity(arr.len());
    for (i, p) in arr.iter().enumerate() {
        let c = p
            .as_array()
            .ok_or_else(|| format!("{what}[{i}]: expected [x, y, z]"))?;
        if c.len() != 3 {
            return Err(format!("{what}[{i}]: expected 3 components"));
        }
        let mut v3 = [0.0f32; 3];
        for (k, comp) in c.iter().enumerate() {
            v3[k] = comp
                .as_f64()
                .ok_or_else(|| format!("{what}[{i}][{k}]: not a number"))?
                as f32;
        }
        out.push(v3);
    }
    Ok(out)
}

fn load_mesh(path: &str) -> Result<(Mesh, Option<Clip>), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("read {path}: {e}"))?;
    let root: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("parse {path}: {e}"))?;
    let positions = vec3s(&root["positions"], "positions")?;
    let normals = vec3s(&root["normals"], "normals")?;
    let uv_arr = root["uvs"]
        .as_array()
        .ok_or_else(|| "uvs: expected an array".to_string())?;
    let mut uvs = Vec::with_capacity(uv_arr.len());
    for (i, p) in uv_arr.iter().enumerate() {
        let c = p
            .as_array()
            .ok_or_else(|| format!("uvs[{i}]: expected [u, v]"))?;
        if c.len() != 2 {
            return Err(format!("uvs[{i}]: expected 2 components"));
        }
        uvs.push([
            c[0].as_f64()
                .ok_or_else(|| format!("uvs[{i}][0]: not a number"))? as f32,
            c[1].as_f64()
                .ok_or_else(|| format!("uvs[{i}][1]: not a number"))? as f32,
        ]);
    }
    let idx_arr = root["indices"]
        .as_array()
        .ok_or_else(|| "indices: expected an array".to_string())?;
    let mut indices = Vec::with_capacity(idx_arr.len());
    for (i, v) in idx_arr.iter().enumerate() {
        indices.push(
            v.as_u64()
                .ok_or_else(|| format!("indices[{i}]: not an unsigned integer"))?
                as u32,
        );
    }
    let mesh = Mesh {
        positions,
        normals,
        uvs,
        indices,
    };
    let clip = if root.get("clip").is_some() && !root["clip"].is_null() {
        let c = &root["clip"];
        let frames_v = c["frames"]
            .as_array()
            .ok_or_else(|| "clip.frames: expected an array".to_string())?;
        let mut frames = Vec::with_capacity(frames_v.len());
        for (i, fr) in frames_v.iter().enumerate() {
            frames.push(vec3s(fr, &format!("clip.frames[{i}]"))?);
        }
        Some(Clip {
            name: c["name"].as_str().unwrap_or("clip").to_string(),
            fps: c["fps"]
                .as_f64()
                .ok_or_else(|| "clip.fps: not a number".to_string())? as f32,
            frames,
        })
    } else {
        None
    };
    Ok((mesh, clip))
}

fn run() -> Result<String, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(|s| s.as_str()).unwrap_or("");
    match cmd {
        "looks" => Ok(Look::all()
            .iter()
            .map(|l| l.name())
            .collect::<Vec<_>>()
            .join("\n")),
        "render" => {
            let opts = opts_from(&args)?;
            let time = parse_f32(&args, "--time", 0.0)?;
            let speed = parse_f32(&args, "--speed", 1.0)?;
            let out = arg(&args, "--out").ok_or("--out is required")?;
            let img = if let Some(name) = arg(&args, "--fixture") {
                let (mesh, clip) = fixture(&name).map_err(|e| e.to_string())?;
                render_at(&mesh, Some(&clip), time, speed, &opts).map_err(|e| e.to_string())?
            } else if let Some(path) = arg(&args, "--mesh") {
                let (mesh, clip) = load_mesh(&path)?;
                render_at(&mesh, clip.as_ref(), time, speed, &opts).map_err(|e| e.to_string())?
            } else {
                return Err("render needs --fixture <a|b|c|d> or --mesh <file.json>".to_string());
            };
            std::fs::write(&out, img.to_bmp()).map_err(|e| format!("write {out}: {e}"))?;
            Ok(format!(
                "wrote {out}: {}x{} look={} covered={}px",
                img.width,
                img.height,
                opts.look.name(),
                img.covered_pixels()
            ))
        }
        "compare" => {
            let opts = opts_from(&args)?;
            let time = parse_f32(&args, "--time", 0.0)?;
            let speed = parse_f32(&args, "--speed", 1.0)?;
            let out = arg(&args, "--out").ok_or("--out is required")?;
            let names = arg(&args, "--fixtures").ok_or("compare needs --fixtures a,b[,c[,d]]")?;
            let mut owned = Vec::new();
            for name in names.split(',') {
                owned.push(fixture(name.trim()).map_err(|e| e.to_string())?);
            }
            let cands: Vec<Candidate<'_>> = owned
                .iter()
                .map(|(m, c)| Candidate {
                    mesh: m,
                    clip: Some(c),
                })
                .collect();
            let img = compare(&cands, time, speed, &opts).map_err(|e| e.to_string())?;
            std::fs::write(&out, img.to_bmp()).map_err(|e| format!("write {out}: {e}"))?;
            Ok(format!(
                "wrote {out}: {}x{} look={} candidates={} time={} speed={}",
                img.width,
                img.height,
                opts.look.name(),
                owned.len(),
                time,
                speed
            ))
        }
        _ => Err("usage: lumen-lookview <looks|render|compare> [options]".to_string()),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(msg) => {
            println!("{msg}");
            ExitCode::SUCCESS
        }
        Err(msg) => {
            eprintln!("lumen-lookview: {msg}");
            ExitCode::FAILURE
        }
    }
}
