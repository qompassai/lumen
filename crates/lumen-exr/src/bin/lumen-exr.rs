//! lumen-exr CLI — the hand surface of the float mastering
//! output. The same named parameters the code surface takes
//! (`MasteringSettings`, `FrameMetadata`) are flags here; no
//! parameter exists in one surface that the other lacks.
//!
//! Commands:
//!
//! ```text
//! lumen-exr write --input <raw-f32le-rgba> --width W --height H
//!     --frame N --scene ID --freeze HASH
//!     [--depth half|float] [--compression zip|piz|none]
//!     --out <file.exr>
//! lumen-exr verify --input <file.exr>
//!     [--frame N] [--scene ID] [--freeze HASH]
//! ```
//!
//! `write` prints the SHA-256 of the written file. `verify`
//! reads the file back through the crate's numeric read-back
//! path, prints its dimensions, metadata, and settings, and
//! exits non-zero when an expectation does not match.

#![forbid(unsafe_code)]

use std::process::ExitCode;

use lumen_exr::{
    FloatDepth, FloatFrame, FrameMetadata, MasterCompression, MasteringSettings, read_frame,
    sha256_hex, write_frame,
};

fn usage() -> ! {
    eprintln!(
        "usage:\n  lumen-exr write --input <raw-f32le-rgba> --width W --height H --frame N \\\n      --scene ID --freeze HASH [--depth half|float] [--compression zip|piz|none] --out <file.exr>\n  lumen-exr verify --input <file.exr> [--frame N] [--scene ID] [--freeze HASH]"
    );
    std::process::exit(2);
}

fn flag(args: &[String], name: &str) -> Option<String> {
    args.windows(2)
        .find(|pair| pair[0] == name)
        .map(|pair| pair[1].clone())
}

fn required(args: &[String], name: &str) -> String {
    flag(args, name).unwrap_or_else(|| {
        eprintln!("missing required flag {name}");
        usage();
    })
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = args.first().map(String::as_str).unwrap_or("");
    match command {
        "write" => {
            let input = required(&args, "--input");
            let width: u32 = required(&args, "--width")
                .parse()
                .map_err(|_| "bad --width".to_string())?;
            let height: u32 = required(&args, "--height")
                .parse()
                .map_err(|_| "bad --height".to_string())?;
            let frame_number: u32 = required(&args, "--frame")
                .parse()
                .map_err(|_| "bad --frame".to_string())?;
            let metadata = FrameMetadata::new(
                frame_number,
                required(&args, "--scene"),
                required(&args, "--freeze"),
            )
            .map_err(|e| e.to_string())?;
            let settings = MasteringSettings {
                depth: FloatDepth::parse(flag(&args, "--depth").as_deref().unwrap_or("half"))
                    .map_err(|e| e.to_string())?,
                compression: MasterCompression::parse(
                    flag(&args, "--compression").as_deref().unwrap_or("zip"),
                )
                .map_err(|e| e.to_string())?,
            };
            let raw = std::fs::read(&input).map_err(|e| format!("read {input}: {e}"))?;
            let expected = (width as usize) * (height as usize) * 16;
            if raw.len() != expected {
                return Err(format!(
                    "input holds {} bytes, expected {expected} (f32le RGBA for {width}x{height})",
                    raw.len()
                ));
            }
            let mut pixels = Vec::with_capacity((width as usize) * (height as usize));
            for chunk in raw.as_chunks::<16>().0 {
                let mut px = [0.0f32; 4];
                for (slot, component) in px.iter_mut().zip(chunk.as_chunks::<4>().0) {
                    *slot = f32::from_le_bytes(*component);
                }
                pixels.push(px);
            }
            let frame = FloatFrame::new(width, height, pixels).map_err(|e| e.to_string())?;
            let bytes = write_frame(&frame, &metadata, &settings).map_err(|e| e.to_string())?;
            let out = required(&args, "--out");
            std::fs::write(&out, &bytes).map_err(|e| format!("write {out}: {e}"))?;
            println!("{}", sha256_hex(&bytes));
            Ok(())
        }
        "verify" => {
            let input = required(&args, "--input");
            let bytes = std::fs::read(&input).map_err(|e| format!("read {input}: {e}"))?;
            let back = read_frame(&bytes).map_err(|e| e.to_string())?;
            if let Some(want) = flag(&args, "--frame") {
                let want: u32 = want.parse().map_err(|_| "bad --frame".to_string())?;
                if back.metadata.frame_number != want {
                    return Err(format!(
                        "frame is {}, expected {want}",
                        back.metadata.frame_number
                    ));
                }
            }
            if let Some(want) = flag(&args, "--scene")
                && back.metadata.scene_id != want
            {
                return Err(format!(
                    "scene is {:?}, expected {want:?}",
                    back.metadata.scene_id
                ));
            }
            if let Some(want) = flag(&args, "--freeze")
                && back.metadata.freeze_hash != want
            {
                return Err(format!(
                    "freeze hash is {}, expected {want}",
                    back.metadata.freeze_hash
                ));
            }
            println!(
                "{}x{} frame={} scene={} freeze={} depth={} compression={} sha256={}",
                back.frame.width(),
                back.frame.height(),
                back.metadata.frame_number,
                back.metadata.scene_id,
                back.metadata.freeze_hash,
                back.settings.depth.name(),
                back.settings.compression.name(),
                sha256_hex(&bytes),
            );
            Ok(())
        }
        _ => usage(),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("lumen-exr: {error}");
            ExitCode::FAILURE
        }
    }
}
