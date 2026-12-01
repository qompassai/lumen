//! The Item 14B trial: one estate artefact set exported
//! both ways, with the files and loss reports as evidence.
//!
//! - **XDTS:** a fixture clip's exposure timing (two
//!   columns, one planted mark) exported as a bundle
//!   (file, loss report, rate sidecar), parsed back
//!   through the independent conformance reader, the
//!   recovered table checked against the source, and
//!   the exact rate recovered from the sidecar.
//! - **OCA:** a vector level authored as data (a cat head
//!   in five strokes, one with a width profile) plus a
//!   paint layer rendered from that level through the
//!   estate's own vector renderer, alpha lock planted.
//!
//! Usage: `cargo run -p lumen-interchange --example
//! trial_export -- <out-dir>` (default: a `trial-out`
//! directory under the system temp dir). Prints the
//! loss reports and every file's SHA-256.

use std::io::Cursor;
use std::path::PathBuf;

use lumen_interchange::oca::{OcaBlend, OcaFrame, OcaLayer, OcaMedia, OcaScene, export_oca};
use lumen_interchange::timesheet::timesheet_from_clip_document;
use lumen_interchange::xdts::{XdtsOptions, export_xdts_bundle};
use lumen_interchange::xdts_sidecar::{parse_xdts_with_sidecar, sidecar_path_for};
use lumen_vector::VectorLevel;
use lumen_vector::canonical::sha256_hex;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out_dir = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("lumen-interchange-trial"));
    std::fs::create_dir_all(&out_dir)?;

    // ---- XDTS: the fixture clip's timing ----
    let clip: serde_json::Value = serde_json::json!({
        "name": "trial-cut",
        "rate": {"num": 24, "den": 1},
        "range": {"start": 0, "end": 23},
        "exposure": [
            {"column": "cat", "cells": [
                {"asset": "level-a", "start": 0, "end": 9, "mark": "hold"},
                {"asset": "level-b", "start": 10, "end": 23}
            ]},
            {"column": "plate", "cells": [
                {"asset": "plate-a", "start": 0, "end": 23}
            ]}
        ]
    });
    let sheet = timesheet_from_clip_document(&clip)?;
    let options = XdtsOptions {
        cut: Some("7".to_string()),
        scene: Some("12".to_string()),
        ..XdtsOptions::default()
    };
    let export = export_xdts_bundle(&sheet, &options)?;
    let export_again = export_xdts_bundle(&sheet, &options)?;
    assert_eq!(export, export_again, "twin XDTS exports differ");
    let xdts_text = &export.text;
    let xdts_report = &export.report;
    // Read back through the pairing-aware reader: the
    // sidecar's hashes verify and the exact rate is
    // recovered from it.
    let read = parse_xdts_with_sidecar(xdts_text, Some(&export.sidecar.to_json()))?;
    assert_eq!(read.rate, Some((sheet.rate_num, sheet.rate_den)));
    let parsed = &read.sheet;
    for (track_index, track) in sheet.tracks.iter().enumerate() {
        for frame in sheet.range_start..=sheet.range_end {
            let expected = sheet.resolve(track, frame).map(str::to_string);
            let got = &parsed.table[track_index][(frame - sheet.range_start) as usize];
            assert_eq!(*got, expected, "round trip differs at frame {frame}");
        }
    }
    let xdts_path = out_dir.join("trial-cut.xdts");
    export.write_to(&xdts_path)?;
    let xdts_loss_path = out_dir.join("trial-cut.xdts.loss.json");
    let xdts_sidecar_path = sidecar_path_for(&xdts_path);
    println!("== XDTS ==");
    println!("round-trip through the independent parse: table identical");
    println!(
        "rate recovered from the sidecar: {}/{}",
        sheet.rate_num, sheet.rate_den
    );
    println!("twin export byte-identical: yes");
    print!("{}", xdts_report.to_text());
    println!(
        "{} sha256 {}",
        xdts_path.display(),
        sha256_hex(xdts_text.as_bytes())
    );
    println!(
        "{} sha256 {}",
        xdts_sidecar_path.display(),
        sha256_hex(format!("{}\n", export.sidecar.to_json()).as_bytes())
    );

    // ---- OCA: one vector level + one paint layer ----
    let level_a = cat_level("cat-a", 0.0)?;
    let level_b = cat_level("cat-b", 6.0)?;
    let (width, height) = (320_u32, 240_u32);
    let frame = lumen_vector::render(&level_a, width, height, [0.0, 0.0, 0.0, 0.0])?;
    let image = image::RgbaImage::from_raw(frame.width(), frame.height(), frame.pixels().to_vec())
        .ok_or("render buffer size mismatch")?;
    let mut png_bytes: Vec<u8> = Vec::new();
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut Cursor::new(&mut png_bytes), image::ImageFormat::Png)?;

    let scene = OcaScene {
        name: "trial-shot".to_string(),
        width,
        height,
        rate_num: 24,
        rate_den: 1,
        range_start: 0,
        range_end: 23,
        background: [0.0, 0.0, 0.0, 0.0],
        layers: vec![
            OcaLayer {
                name: "paint".to_string(),
                opacity: 1.0,
                blend: OcaBlend::Multiply,
                visible: true,
                lock_alpha: true, // planted: OCA has no alpha lock
                frames: vec![OcaFrame {
                    start: 0,
                    duration: 24,
                    media: OcaMedia::Png {
                        bytes: png_bytes,
                        width,
                        height,
                    },
                }],
            },
            OcaLayer {
                name: "cat".to_string(),
                opacity: 1.0,
                blend: OcaBlend::Normal,
                visible: true,
                lock_alpha: false,
                frames: vec![
                    OcaFrame {
                        start: 0,
                        duration: 10,
                        media: OcaMedia::Vector(level_a),
                    },
                    OcaFrame {
                        start: 10,
                        duration: 14,
                        media: OcaMedia::Vector(level_b),
                    },
                ],
            },
        ],
    };
    let export = export_oca(&scene)?;
    let export_again = export_oca(&scene)?;
    assert_eq!(export.files, export_again.files, "twin OCA exports differ");
    export.write_to(&out_dir)?;
    let oca_loss_path = out_dir.join("trial-shot.oca.loss.json");
    std::fs::write(&oca_loss_path, format!("{}\n", export.report.to_json()))?;
    println!("== OCA ==");
    println!("twin export byte-identical: yes");
    print!("{}", export.report.to_text());
    for (path, bytes) in &export.files {
        println!("{} sha256 {}", path, sha256_hex(bytes));
    }
    println!(
        "loss reports: {}, {}",
        xdts_loss_path.display(),
        oca_loss_path.display()
    );
    Ok(())
}

/// A small cat head authored as level data: an outline
/// with a tapered (profiled) stroke, two ears, two eyes.
/// `lift` raises the eyes for the second held drawing.
fn cat_level(name: &str, lift: f64) -> Result<VectorLevel, Box<dyn std::error::Error>> {
    let text = format!(
        r#"{{
          "format": "lumen-vector-level/1",
          "name": "{name}",
          "canvas": {{"width": 320.0, "height": 240.0}},
          "palette": [
            {{"id": "ink", "color": [0.05, 0.05, 0.08, 1.0]}},
            {{"id": "face", "color": [0.98, 0.94, 0.88, 1.0]}}
          ],
          "strokes": [
            {{"style": "face", "kind": "fill", "closed": true,
              "points": [[160.0, 40.0], [260.0, 120.0], [160.0, 210.0], [60.0, 120.0]],
              "controls": [[[220.0, 40.0], [260.0, 70.0]], [[260.0, 180.0], [220.0, 210.0]],
                           [[100.0, 210.0], [60.0, 180.0]], [[60.0, 70.0], [100.0, 40.0]]]}},
            {{"style": "ink", "kind": "stroke", "closed": true,
              "points": [[160.0, 40.0], [260.0, 120.0], [160.0, 210.0], [60.0, 120.0]],
              "controls": [[[220.0, 40.0], [260.0, 70.0]], [[260.0, 180.0], [220.0, 210.0]],
                           [[100.0, 210.0], [60.0, 180.0]], [[60.0, 70.0], [100.0, 40.0]]],
              "widths": [3.0, 5.0, 3.0, 5.0]}},
            {{"style": "ink", "kind": "stroke", "closed": false,
              "points": [[70.0, 70.0], [95.0, 25.0], [120.0, 62.0]],
              "controls": [[[80.0, 45.0], [88.0, 32.0]], [[105.0, 32.0], [112.0, 48.0]]],
              "widths": [4.0, 4.0, 4.0]}},
            {{"style": "ink", "kind": "stroke", "closed": false,
              "points": [[120.0, {}], [160.0, {}]],
              "controls": [[[133.0, {}], [147.0, {}]]],
              "widths": [5.0, 5.0]}},
            {{"style": "ink", "kind": "stroke", "closed": false,
              "points": [[160.0, {}], [200.0, {}]],
              "controls": [[[173.0, {}], [187.0, {}]]],
              "widths": [5.0, 5.0]}}
          ]
        }}"#,
        118.0 - lift,
        118.0 - lift,
        112.0 - lift,
        112.0 - lift,
        118.0 - lift,
        118.0 - lift,
        112.0 - lift,
        112.0 - lift
    );
    Ok(VectorLevel::parse(&text)?)
}
