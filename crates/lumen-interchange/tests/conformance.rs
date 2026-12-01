//! The interchange conformance gates — the verifier
//! clause's controls, run against the public API only:
//!
//! 1. **Independent-parse round-trip.** A fixture clip
//!    with known timing exports to XDTS; the file is read
//!    back through the independent conformance parser
//!    (written from the spec, not from the writer), and
//!    the recovered per-frame table must equal the source
//!    timesheet's table exactly.
//! 2. **Planted-loss control (XDTS).** The fixture's
//!    planted mark — a construct XDTS cannot express —
//!    must appear in the loss report, with the frame rate
//!    beside it. A report missing either is a failed gate.
//! 3. **Twin-export byte-identity (XDTS).** The same
//!    source exported twice is byte-identical, file and
//!    report.
//! 4. **Reserved-symbol refusal.** An asset id equal to
//!    a reserved `SYMBOL_*` instruction string is refused,
//!    never emitted.
//! 5. **Census refusal.** A gapped exposure track is
//!    refused at read time.
//! 6. **Planted-loss control (OCA).** A paint layer with
//!    its alpha locked and a vector level with a
//!    non-constant width profile must both appear in the
//!    OCA loss report.
//! 7. **Twin-export byte-identity (OCA).** The same
//!    scene exported twice produces identical file sets.
//! 8. **OCA census refusals.** Overlapping frames and
//!    duplicate layer names are refused.

use lumen_interchange::oca::{OcaBlend, OcaFrame, OcaLayer, OcaMedia, OcaScene, export_oca};
use lumen_interchange::timesheet::timesheet_from_clip_document;
use lumen_interchange::xdts::{XdtsOptions, export_xdts};
use lumen_interchange::xdts_parse::parse_xdts;
use lumen_vector::VectorLevel;
use serde_json::Value;

fn fixture_clip() -> Value {
    serde_json::json!({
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
    })
}

#[test]
fn xdts_round_trip_through_the_independent_parse() {
    let sheet = timesheet_from_clip_document(&fixture_clip()).expect("censused");
    let (text, _) = export_xdts(&sheet, &XdtsOptions::default()).expect("exports");
    let parsed = parse_xdts(&text).expect("the export parses under the independent reader");
    assert_eq!(parsed.name, sheet.name);
    assert_eq!(parsed.duration, sheet.duration());
    assert_eq!(parsed.columns.len(), sheet.tracks.len());
    for (track_index, track) in sheet.tracks.iter().enumerate() {
        assert_eq!(parsed.columns[track_index], track.column);
        for frame in sheet.range_start..=sheet.range_end {
            let expected = sheet.resolve(track, frame).map(str::to_string);
            let got = &parsed.table[track_index][(frame - sheet.range_start) as usize];
            assert_eq!(*got, expected, "track {} frame {}", track.column, frame);
        }
    }
}

#[test]
fn xdts_planted_losses_appear_in_the_report() {
    let sheet = timesheet_from_clip_document(&fixture_clip()).expect("censused");
    let (_, report) = export_xdts(&sheet, &XdtsOptions::default()).expect("exports");
    let mark = report
        .entries()
        .iter()
        .find(|e| e.construct == "cell-mark")
        .expect("the planted mark is reported");
    assert!(mark.detail.contains("hold"), "{}", mark.detail);
    assert_eq!(mark.count, 1);
    let rate = report
        .entries()
        .iter()
        .find(|e| e.construct == "frame-rate")
        .expect("the frame rate is reported — XDTS has no rate field");
    assert!(rate.detail.contains("24/1"), "{}", rate.detail);
}

#[test]
fn xdts_twin_export_is_byte_identical() {
    let sheet = timesheet_from_clip_document(&fixture_clip()).expect("censused");
    let (first, first_report) = export_xdts(&sheet, &XdtsOptions::default()).expect("exports");
    let (second, second_report) = export_xdts(&sheet, &XdtsOptions::default()).expect("exports");
    assert_eq!(first, second);
    assert_eq!(first_report.to_json(), second_report.to_json());
}

#[test]
fn xdts_reserved_symbol_asset_is_refused() {
    let doc = serde_json::json!({
        "name": "bad",
        "rate": {"num": 24, "den": 1},
        "range": {"start": 0, "end": 3},
        "exposure": [
            {"column": "cat", "cells": [
                {"asset": "SYMBOL_NULL_CELL", "start": 0, "end": 3}
            ]}
        ]
    });
    let sheet = timesheet_from_clip_document(&doc).expect("censused");
    let error = export_xdts(&sheet, &XdtsOptions::default())
        .expect_err("a reserved instruction string as an asset id is refused");
    assert_eq!(error.code, "INT-XDTS-RESERVED");
}

#[test]
fn a_gapped_track_is_refused_at_read_time() {
    let doc = serde_json::json!({
        "name": "gapped",
        "rate": {"num": 24, "den": 1},
        "range": {"start": 0, "end": 23},
        "exposure": [
            {"column": "cat", "cells": [
                {"asset": "level-a", "start": 0, "end": 9},
                {"asset": "level-b", "start": 11, "end": 23}
            ]}
        ]
    });
    let error = timesheet_from_clip_document(&doc).expect_err("frame 10 is uncovered");
    assert_eq!(error.code, "INT-EXP-GAP");
}

fn profiled_level() -> VectorLevel {
    VectorLevel::parse(
        r#"{
          "format": "lumen-vector-level/1",
          "name": "profiled",
          "canvas": {"width": 64.0, "height": 64.0},
          "palette": [{"id": "ink", "color": [0.1, 0.1, 0.1, 1.0]}],
          "strokes": [
            {"style": "ink", "kind": "stroke", "closed": false,
             "points": [[8.0, 8.0], [56.0, 56.0]],
             "controls": [[[24.0, 8.0], [40.0, 56.0]]],
             "widths": [2.0, 7.0]}
          ]
        }"#,
    )
    .expect("level parses")
}

fn tiny_png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = vec![137, 80, 78, 71, 13, 10, 26, 10];
    bytes.extend_from_slice(&13_u32.to_be_bytes());
    bytes.extend_from_slice(b"IHDR");
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes.extend_from_slice(&height.to_be_bytes());
    bytes.extend_from_slice(&[8, 6, 0, 0, 0]);
    bytes.extend_from_slice(&[0, 0, 0, 0]);
    bytes
}

fn fixture_scene() -> OcaScene {
    OcaScene {
        name: "trial-shot".to_string(),
        width: 64,
        height: 64,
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
                lock_alpha: true, // planted loss: no OCA alpha lock
                frames: vec![OcaFrame {
                    start: 0,
                    duration: 24,
                    media: OcaMedia::Png {
                        bytes: tiny_png(64, 64),
                        width: 64,
                        height: 64,
                    },
                }],
            },
            OcaLayer {
                name: "ink".to_string(),
                opacity: 0.5,
                blend: OcaBlend::Normal,
                visible: true,
                lock_alpha: false,
                frames: vec![OcaFrame {
                    start: 0,
                    duration: 24,
                    media: OcaMedia::Vector(profiled_level()),
                }],
            },
        ],
    }
}

#[test]
fn oca_planted_losses_appear_in_the_report() {
    let export = export_oca(&fixture_scene()).expect("exports");
    let lock = export
        .report
        .entries()
        .iter()
        .find(|e| e.construct == "lock-alpha")
        .expect("the planted alpha lock is reported");
    assert!(lock.detail.contains("paint"), "{}", lock.detail);
    let profile = export
        .report
        .entries()
        .iter()
        .find(|e| e.construct == "stroke-width-profile")
        .expect("the planted width profile is reported");
    assert_eq!(profile.count, 1);
    export
        .report
        .entries()
        .iter()
        .find(|e| e.construct == "palette-style-indirection")
        .expect("the palette indirection is reported");
    // The export itself is complete: document + both media.
    assert_eq!(export.files.len(), 3);
    let doc_bytes = &export
        .files
        .iter()
        .find(|(p, _)| p.ends_with(".oca"))
        .expect("document file")
        .1;
    let doc: Value = serde_json::from_slice(doc_bytes).expect("document is JSON");
    assert_eq!(doc["ocaVersion"], Value::from("1.3.0"));
    // Layers bottom-to-top: paint below ink, as input.
    assert_eq!(doc["layers"][0]["name"], Value::from("paint"));
    assert_eq!(doc["layers"][0]["blendingMode"], Value::from("multiply"));
    assert_eq!(doc["layers"][1]["type"], Value::from("vectorlayer"));
}

#[test]
fn oca_twin_export_is_byte_identical() {
    let first = export_oca(&fixture_scene()).expect("exports");
    let second = export_oca(&fixture_scene()).expect("exports");
    assert_eq!(first.folder_name, second.folder_name);
    assert_eq!(first.files, second.files);
    assert_eq!(first.report.to_json(), second.report.to_json());
}

#[test]
fn oca_overlaps_and_duplicate_names_are_refused() {
    let mut overlapped = fixture_scene();
    overlapped.layers[0].frames.push(OcaFrame {
        start: 6,
        duration: 2,
        media: OcaMedia::Png {
            bytes: tiny_png(64, 64),
            width: 64,
            height: 64,
        },
    });
    let error = export_oca(&overlapped).expect_err("overlap refused");
    assert_eq!(error.code, "INT-OCA-OVERLAP");

    let mut duplicated = fixture_scene();
    duplicated.layers[1].name = "paint".to_string();
    let error = export_oca(&duplicated).expect_err("duplicate refused");
    assert_eq!(error.code, "INT-OCA-DUP-LAYER");
}
