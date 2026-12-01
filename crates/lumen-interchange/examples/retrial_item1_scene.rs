//! The Item 14B re-trial on Item 1's real artefact
//! (Owner ruling 2026-12-01, Item 14B walk #7): the
//! held-composition scene Item 1's trial restaged
//! through the exposure track — clip "exposure-test",
//! rate 60/1, range 0..=120, column "head-cel" holding
//! cel-01 [0,39], cel-05 [40,79], cel-09 [80,120], as
//! authored in `crates/lumen-engine/tests/exposure.rs`
//! — exported through this crate and read back.
//!
//! The cross-check's question is the document contract
//! between the two crates: `lumen-exposure`'s clip
//! document, read by `lumen-interchange`'s independent
//! reader. XDTS carries the timing natively, so its
//! half is a full round-trip: bundle export (file,
//! loss report, rate sidecar), then the pairing-aware
//! read, the recovered table checked per frame over
//! all 121 frames and the exact rate recovered from
//! the sidecar.
//!
//! OCA's input is a layer scene, not a clip document,
//! so its half projects the same holds as one layer's
//! frames (cel-01 for 40, cel-05 for 40, cel-09 for
//! 41) and verifies the exported document's timing
//! structure — rate, range, frame numbers, durations —
//! plus the bundle meta. The cels are cells of a
//! sprite atlas that exists in the tree as a name
//! only (`sprites/mannequin.png`, no media file), so
//! each cel's media is a deterministic stand-in PNG
//! (a flat 64×64 frame, one grey per cel): the timing
//! is the artefact under cross-check, not the pixels,
//! and the stand-in is named as one wherever its
//! hashes are pinned.
//!
//! Usage: `cargo run -p lumen-interchange --example
//! retrial_item1_scene -- <out-dir>` (default: a
//! `lumen-interchange-retrial` directory under the
//! system temp dir). Prints every file's SHA-256.

use std::io::Cursor;
use std::path::PathBuf;

use lumen_interchange::oca::{
    OcaBlend, OcaFrame, OcaLayer, OcaMedia, OcaScene, export_oca, read_oca_meta,
};
use lumen_interchange::timesheet::timesheet_from_clip_document;
use lumen_interchange::xdts::{XdtsOptions, export_xdts_bundle};
use lumen_interchange::xdts_sidecar::parse_xdts_with_sidecar;
use lumen_vector::canonical::sha256_hex;

/// Item 1's exposure-route clip document, byte-for-byte
/// the shape its trial authors (rig hash and filler
/// channel included; the interchange reader reads the
/// timing fields and ignores the rest).
fn item1_clip() -> serde_json::Value {
    serde_json::json!({
        "format": "torogao-motion-clip/2",
        "name": "exposure-test",
        "rig": "28bcc7fe9d1a0821b2da1b988f62a6cc675857db5c819bc5bd9f1ddbbf4ec2a7",
        "rate": {"num": 60, "den": 1},
        "range": {"start": 0, "end": 120},
        "loop": null,
        "channels": [{
            "target": {"kind": "joint", "name": "root", "property": "translation"},
            "keys": [
                {"frame": 0, "value": [0.0, 0.0, 0.0], "interp": "step"},
                {"frame": 120, "value": [0.0, 0.0, 0.0], "interp": "step"}
            ]
        }],
        "op_log": [{"seq": 0, "actor": "agent", "session": "test", "op": "author"}],
        "exposure": [{
            "column": "head-cel",
            "cells": [
                {"asset": "cel-01", "start": 0, "end": 39},
                {"asset": "cel-05", "start": 40, "end": 79},
                {"asset": "cel-09", "start": 80, "end": 120}
            ]
        }]
    })
}

/// A flat 64×64 PNG, one grey per cel — the named
/// media stand-in (see the module docs).
fn cel_png(grey: u8) -> Vec<u8> {
    let image = image::RgbaImage::from_pixel(64, 64, image::Rgba([grey, grey, grey, 255]));
    let mut bytes: Vec<u8> = Vec::new();
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .expect("png encodes");
    bytes
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out_dir = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("lumen-interchange-retrial"));
    std::fs::create_dir_all(&out_dir)?;

    let clip = item1_clip();
    let sheet = timesheet_from_clip_document(&clip)?;
    assert_eq!(sheet.tracks.len(), 1, "one exposure column");
    assert_eq!(sheet.duration(), 121, "range 0..=120");

    // ---- XDTS: bundle export + pairing-aware read ----
    let export = export_xdts_bundle(&sheet, &XdtsOptions::default())?;
    let export_again = export_xdts_bundle(&sheet, &XdtsOptions::default())?;
    assert_eq!(export, export_again, "twin XDTS exports differ");
    let xdts_path = out_dir.join("exposure-test.xdts");
    export.write_to(&xdts_path)?;
    let sidecar_text = std::fs::read_to_string(lumen_interchange::xdts_sidecar::sidecar_path_for(
        &xdts_path,
    ))?;
    let read = parse_xdts_with_sidecar(&export.text, Some(&sidecar_text))?;
    assert_eq!(read.rate, Some((60, 1)), "the sidecar recovers 60/1");
    for frame in sheet.range_start..=sheet.range_end {
        let expected = sheet.resolve(&sheet.tracks[0], frame).map(str::to_string);
        let got = &read.sheet.table[0][(frame - sheet.range_start) as usize];
        assert_eq!(*got, expected, "round trip differs at frame {frame}");
    }
    println!("== XDTS (Item 1 scene) ==");
    println!("round-trip through the independent parse: table identical over 121 frames");
    println!("rate recovered from the sidecar: 60/1");
    println!("twin export byte-identical: yes");
    print!("{}", export.report.to_text());
    println!(
        "{} sha256 {}",
        xdts_path.display(),
        sha256_hex(export.text.as_bytes())
    );
    println!(
        "{} sha256 {}",
        lumen_interchange::xdts_sidecar::sidecar_path_for(&xdts_path).display(),
        sha256_hex(sidecar_text.as_bytes())
    );
    println!(
        "{} sha256 {}",
        out_dir.join("exposure-test.xdts.loss.json").display(),
        sha256_hex(format!("{}\n", export.report.to_json()).as_bytes())
    );

    // ---- OCA: the same holds as one layer's frames ----
    let cel_media = |grey: u8| OcaMedia::Png {
        bytes: cel_png(grey),
        width: 64,
        height: 64,
    };
    let scene = OcaScene {
        name: "exposure-test".to_string(),
        width: 64,
        height: 64,
        rate_num: 60,
        rate_den: 1,
        range_start: 0,
        range_end: 120,
        background: [0.0, 0.0, 0.0, 0.0],
        layers: vec![OcaLayer {
            name: "head-cel".to_string(),
            opacity: 1.0,
            blend: OcaBlend::Normal,
            visible: true,
            lock_alpha: false,
            frames: vec![
                OcaFrame {
                    start: 0,
                    duration: 40,
                    media: cel_media(64),
                },
                OcaFrame {
                    start: 40,
                    duration: 40,
                    media: cel_media(128),
                },
                OcaFrame {
                    start: 80,
                    duration: 41,
                    media: cel_media(192),
                },
            ],
        }],
    };
    let oca = export_oca(&scene)?;
    let oca_again = export_oca(&scene)?;
    assert_eq!(oca.files, oca_again.files, "twin OCA exports differ");
    oca.write_to(&out_dir)?;
    // Verify the exported document's timing structure
    // against the scene's holds, mechanically.
    let document = oca
        .files
        .iter()
        .find(|(path, _)| path.ends_with(".oca"))
        .expect("document file");
    let doc: serde_json::Value = serde_json::from_slice(&document.1)?;
    assert_eq!(doc["frameRate"], serde_json::json!(60.0));
    assert_eq!(doc["startTime"], serde_json::json!(0));
    assert_eq!(doc["endTime"], serde_json::json!(121));
    let frames = &doc["layers"][0]["frames"];
    let holds: [(i64, i64); 3] = [(0, 40), (40, 40), (80, 41)];
    for (index, (start, duration)) in holds.iter().enumerate() {
        assert_eq!(frames[index]["frameNumber"], serde_json::json!(start));
        assert_eq!(frames[index]["duration"], serde_json::json!(duration));
    }
    let meta = read_oca_meta(&oca.files)?.expect("the bundle meta verifies");
    assert_eq!(meta.document_sha256, sha256_hex(&document.1));
    let oca_loss_path = out_dir.join("exposure-test.oca.loss.json");
    std::fs::write(&oca_loss_path, format!("{}\n", oca.report.to_json()))?;
    println!("== OCA (Item 1 scene) ==");
    println!(
        "document timing structure: rate 60, range 0..121 (exclusive), holds 40/40/41 — identical"
    );
    println!("bundle meta verified against the document: yes");
    println!("twin export byte-identical: yes");
    print!("{}", oca.report.to_text());
    for (path, bytes) in &oca.files {
        println!("{} sha256 {}", path, sha256_hex(bytes));
    }
    println!(
        "{} sha256 {}",
        oca_loss_path.display(),
        sha256_hex(format!("{}\n", oca.report.to_json()).as_bytes())
    );
    Ok(())
}
