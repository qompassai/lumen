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
//! 9. **Rate sidecar (XDTS).** Every export bundle's
//!    sidecar round-trips: the pairing-aware reader
//!    verifies both hashes and recovers the source's
//!    exact rate; twin bundles are byte-identical in
//!    file, report, and sidecar.
//! 10. **Sidecar tamper and swap.** A sidecar whose
//!     rate was edited after writing, and a sidecar
//!     belonging to a different export, both refuse as
//!     mismatches; a missing sidecar reads with the
//!     rate unknown, never refused.
//! 11. **Carried disposition.** The loss report's
//!     frame-rate entry carries the carried disposition
//!     naming the sidecar; the cell-mark entry stays a
//!     plain loss.
//! 12. **Symbol-rename opt-in (XDTS).** By default a
//!     reserved `SYMBOL_*` asset id refuses (gate 4);
//!     under `allow_symbol_rename` it exports under its
//!     `CELL_` rename, the rename is reported, a
//!     read-back yields the renamed id, and a rename
//!     that would collide with an existing id still
//!     refuses.
//! 13. **Duplicate-name enumeration (OCA).** A scene
//!     with two distinct duplicated layer names refuses
//!     once, naming both groups with their layer
//!     indices.
//! 14. **Mixed-media enumeration (OCA).** A scene with
//!     two mixed-media layers refuses once, naming each
//!     layer with the frame ranges of each media kind.
//! 15. **Quantified width profile (OCA).** A planted
//!     width profile's loss entry carries the profile's
//!     min, mean, and max; the exported SVG still
//!     carries the peak width.
//! 16. **Bundle meta (OCA).** Every bundle carries the
//!     estate meta file; the reader verifies its
//!     document hash before surfacing it, a tampered
//!     meta refuses, and a bundle without one reads
//!     with no meta surfaced.
//! 17. **Upstream validation (OCA).** The scene census
//!     is a public authoring-time check: a valid scene
//!     passes it, a scene with duplicated layer names
//!     refuses there — the same code and enumeration
//!     the export gives, with no export attempted —
//!     and a manifest naming a layer twice refuses
//!     while the document is being read.

use lumen_interchange::InterchangeResult;
use lumen_interchange::oca::{
    OcaBlend, OcaFrame, OcaLayer, OcaMedia, OcaScene, export_oca, read_oca_meta,
    scene_from_manifest, validate_scene,
};
use lumen_interchange::report::LossDisposition;
use lumen_interchange::timesheet::timesheet_from_clip_document;
use lumen_interchange::xdts::{XdtsOptions, export_xdts, export_xdts_bundle};
use lumen_interchange::xdts_parse::parse_xdts;
use lumen_interchange::xdts_sidecar::parse_xdts_with_sidecar;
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

fn ntsc_clip() -> Value {
    serde_json::json!({
        "name": "ntsc-cut",
        "rate": {"num": 24000, "den": 1001},
        "range": {"start": 0, "end": 23},
        "exposure": [
            {"column": "cat", "cells": [
                {"asset": "level-a", "start": 0, "end": 23}
            ]}
        ]
    })
}

#[test]
fn xdts_sidecar_round_trip_recovers_the_exact_rate() {
    let sheet = timesheet_from_clip_document(&ntsc_clip()).expect("censused");
    let export = export_xdts_bundle(&sheet, &XdtsOptions::default()).expect("exports");
    assert_eq!(export.sidecar.rate_num, 24000);
    assert_eq!(export.sidecar.rate_den, 1001);
    let read = parse_xdts_with_sidecar(&export.text, Some(&export.sidecar.to_json()))
        .expect("the paired read verifies");
    assert_eq!(read.rate, Some((24000, 1001)));
    assert_eq!(read.sheet.name, "ntsc-cut");
    assert_eq!(read.sheet.duration, 24);
}

#[test]
fn xdts_bundle_twin_export_is_byte_identical() {
    let sheet = timesheet_from_clip_document(&fixture_clip()).expect("censused");
    let first = export_xdts_bundle(&sheet, &XdtsOptions::default()).expect("exports");
    let second = export_xdts_bundle(&sheet, &XdtsOptions::default()).expect("exports");
    assert_eq!(first.text, second.text);
    assert_eq!(first.report.to_json(), second.report.to_json());
    assert_eq!(first.sidecar.to_json(), second.sidecar.to_json());
}

#[test]
fn xdts_sidecar_tamper_and_swap_are_refused() {
    let sheet = timesheet_from_clip_document(&ntsc_clip()).expect("censused");
    let export = export_xdts_bundle(&sheet, &XdtsOptions::default()).expect("exports");

    // Tamper: the rate edited after writing breaks the
    // sidecar's own integrity hash.
    let tampered = export
        .sidecar
        .to_json()
        .replace("\"num\":24000", "\"num\":24");
    assert_ne!(tampered, export.sidecar.to_json());
    let error = parse_xdts_with_sidecar(&export.text, Some(&tampered))
        .expect_err("a tampered sidecar refuses");
    assert_eq!(error.code, "INT-XDTS-SIDECAR-MISMATCH");

    // Swap: another export's internally-valid sidecar
    // does not belong to this document.
    let other_sheet = timesheet_from_clip_document(&fixture_clip()).expect("censused");
    let other = export_xdts_bundle(&other_sheet, &XdtsOptions::default()).expect("exports");
    let error = parse_xdts_with_sidecar(&export.text, Some(&other.sidecar.to_json()))
        .expect_err("a foreign sidecar refuses");
    assert_eq!(error.code, "INT-XDTS-SIDECAR-MISMATCH");
}

#[test]
fn xdts_missing_sidecar_reads_with_rate_unknown() {
    let sheet = timesheet_from_clip_document(&fixture_clip()).expect("censused");
    let (text, _) = export_xdts(&sheet, &XdtsOptions::default()).expect("exports");
    let read = parse_xdts_with_sidecar(&text, None).expect("a legacy export still reads");
    assert_eq!(read.rate, None);
    assert_eq!(read.sheet.name, sheet.name);
}

#[test]
fn xdts_frame_rate_entry_is_carried_not_lost() {
    let sheet = timesheet_from_clip_document(&fixture_clip()).expect("censused");
    let (_, report) = export_xdts(&sheet, &XdtsOptions::default()).expect("exports");
    let rate = report
        .entries()
        .iter()
        .find(|e| e.construct == "frame-rate")
        .expect("the frame rate entry is kept");
    assert_eq!(rate.disposition, LossDisposition::CarriedBySidecar);
    assert!(rate.detail.contains("sidecar"), "{}", rate.detail);
    let mark = report
        .entries()
        .iter()
        .find(|e| e.construct == "cell-mark")
        .expect("the planted mark is still reported");
    assert_eq!(mark.disposition, LossDisposition::Lost);
    assert!(
        report
            .to_json()
            .contains("\"disposition\":\"carried-by-sidecar\"")
            || report.to_json().contains("carried-by-sidecar")
    );
    assert!(
        report.to_text().contains("carried: [xdts] frame-rate"),
        "{}",
        report.to_text()
    );
}

#[test]
fn xdts_symbol_rename_opt_in_round_trips_the_renamed_id() {
    let doc = serde_json::json!({
        "name": "renamed",
        "rate": {"num": 24, "den": 1},
        "range": {"start": 0, "end": 3},
        "exposure": [
            {"column": "cat", "cells": [
                {"asset": "SYMBOL_HYPHEN", "start": 0, "end": 3}
            ]}
        ]
    });
    let sheet = timesheet_from_clip_document(&doc).expect("censused");
    let options = XdtsOptions {
        allow_symbol_rename: true,
        ..XdtsOptions::default()
    };
    let (text, report) = export_xdts(&sheet, &options).expect("exports under the flag");
    let entry = report
        .entries()
        .iter()
        .find(|e| e.construct == "symbol-rename")
        .expect("the rename is reported");
    assert!(entry.detail.contains("SYMBOL_HYPHEN"), "{}", entry.detail);
    assert!(
        entry.detail.contains("CELL_SYMBOL_HYPHEN"),
        "{}",
        entry.detail
    );
    // The flag's known cost, stated in the docs: the
    // read-back yields the renamed id.
    let parsed = parse_xdts(&text).expect("the export parses");
    assert_eq!(parsed.table[0][0], Some("CELL_SYMBOL_HYPHEN".to_string()));
    // Twin export under the flag is byte-identical.
    let (again, _) = export_xdts(&sheet, &options).expect("exports");
    assert_eq!(text, again);
}

#[test]
fn xdts_symbol_rename_collision_still_refuses() {
    let doc = serde_json::json!({
        "name": "colliding",
        "rate": {"num": 24, "den": 1},
        "range": {"start": 0, "end": 3},
        "exposure": [
            {"column": "cat", "cells": [
                {"asset": "SYMBOL_HYPHEN", "start": 0, "end": 1},
                {"asset": "CELL_SYMBOL_HYPHEN", "start": 2, "end": 3}
            ]}
        ]
    });
    let sheet = timesheet_from_clip_document(&doc).expect("censused");
    let options = XdtsOptions {
        allow_symbol_rename: true,
        ..XdtsOptions::default()
    };
    let error = export_xdts(&sheet, &options)
        .expect_err("the rename target is already an asset id in the document");
    assert_eq!(error.code, "INT-XDTS-RENAME-COLLISION");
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
    // The export itself is complete: document + both
    // media + the bundle meta file.
    assert_eq!(export.files.len(), 4);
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
fn oca_duplicate_names_are_all_named_in_one_refusal() {
    let mut scene = fixture_scene();
    let paint = scene.layers[0].clone();
    let ink = scene.layers[1].clone();
    scene.layers.push(paint);
    scene.layers.push(ink);
    // Names, in order: paint, ink, paint, ink — two
    // distinct collision groups.
    let error = export_oca(&scene).expect_err("duplicated names refuse");
    assert_eq!(error.code, "INT-OCA-DUP-LAYER");
    assert!(
        error.message.contains("\"paint\" on layers 0, 2"),
        "{}",
        error.message
    );
    assert!(
        error.message.contains("\"ink\" on layers 1, 3"),
        "{}",
        error.message
    );
    // A clean document still exports.
    assert!(export_oca(&fixture_scene()).is_ok());
}

#[test]
fn oca_mixed_media_layers_are_named_with_their_splits() {
    let mixed = |name: &str, first: OcaMedia, second: OcaMedia| OcaLayer {
        name: name.to_string(),
        opacity: 1.0,
        blend: OcaBlend::Normal,
        visible: true,
        lock_alpha: false,
        frames: vec![
            OcaFrame {
                start: 0,
                duration: 12,
                media: first,
            },
            OcaFrame {
                start: 12,
                duration: 12,
                media: second,
            },
        ],
    };
    let png = || OcaMedia::Png {
        bytes: tiny_png(64, 64),
        width: 64,
        height: 64,
    };
    let scene = OcaScene {
        name: "mixed-shot".to_string(),
        width: 64,
        height: 64,
        rate_num: 24,
        rate_den: 1,
        range_start: 0,
        range_end: 23,
        background: [0.0, 0.0, 0.0, 0.0],
        layers: vec![
            mixed("ink", OcaMedia::Vector(profiled_level()), png()),
            mixed("wash", png(), OcaMedia::Vector(profiled_level())),
        ],
    };
    let error = export_oca(&scene).expect_err("mixed layers refuse");
    assert_eq!(error.code, "INT-OCA-MIXED-MEDIA");
    assert!(
        error
            .message
            .contains("\"ink\" (vector frames 0..=11; paint frames 12..=23)"),
        "{}",
        error.message
    );
    assert!(
        error
            .message
            .contains("\"wash\" (vector frames 12..=23; paint frames 0..=11)"),
        "{}",
        error.message
    );
    // A clean document still exports.
    assert!(export_oca(&fixture_scene()).is_ok());
}

#[test]
fn oca_width_profile_loss_is_quantified() {
    // A planted ramp profile: widths 1, 3, 5, 3, 1 —
    // min 1, mean 13/5, max 5, hand-computed.
    let level = VectorLevel::parse(
        r#"{
          "format": "lumen-vector-level/1",
          "name": "ramp",
          "canvas": {"width": 64.0, "height": 64.0},
          "palette": [{"id": "ink", "color": [0.1, 0.1, 0.1, 1.0]}],
          "strokes": [
            {"style": "ink", "kind": "stroke", "closed": false,
             "points": [[4.0, 4.0], [20.0, 4.0], [36.0, 4.0], [52.0, 4.0], [60.0, 4.0]],
             "controls": [[[12.0, 4.0], [16.0, 4.0]], [[28.0, 4.0], [32.0, 4.0]],
                          [[44.0, 4.0], [48.0, 4.0]], [[56.0, 4.0], [58.0, 4.0]]],
             "widths": [1.0, 3.0, 5.0, 3.0, 1.0]}
          ]
        }"#,
    )
    .expect("level parses");
    let mut scene = fixture_scene();
    scene.layers[1].frames[0].media = OcaMedia::Vector(level);
    let export = export_oca(&scene).expect("exports");
    let entry = export
        .report
        .entries()
        .iter()
        .find(|e| e.construct == "stroke-width-profile")
        .expect("the profile loss is reported");
    assert_eq!(entry.count, 1);
    assert!(entry.detail.contains("min 1.0"), "{}", entry.detail);
    assert!(entry.detail.contains("max 5.0"), "{}", entry.detail);
    let expected_mean = lumen_vector::canonical::fmt_f64(13.0 / 5.0);
    assert!(
        entry.detail.contains(&format!("mean {expected_mean}")),
        "{}",
        entry.detail
    );
    // The exported width is still the peak: the SVG
    // media carries stroke-width 5.0.
    let svg = export
        .files
        .iter()
        .find(|(path, _)| path.ends_with(".svg"))
        .expect("svg media");
    let svg_text = String::from_utf8(svg.1.clone()).expect("svg is text");
    assert!(svg_text.contains("stroke-width=\"5.0\""), "{svg_text}");
}

#[test]
fn oca_bundle_meta_is_verified_and_tamper_refused() {
    let export = export_oca(&fixture_scene()).expect("exports");
    let meta = read_oca_meta(&export.files)
        .expect("the meta verifies")
        .expect("the meta is present");
    assert_eq!(meta.oca_version, "1.3.0");
    assert_eq!(meta.loss_report, "trial-shot.oca.loss.json");
    let document = export
        .files
        .iter()
        .find(|(path, _)| path.ends_with(".oca"))
        .expect("document file");
    assert_eq!(
        meta.document_sha256,
        lumen_vector::canonical::sha256_hex(&document.1)
    );

    // Planted tamper: one hex digit of the recorded
    // document hash flipped — the pairing refuses.
    let mut files = export.files.clone();
    let meta_slot = files
        .iter_mut()
        .find(|(path, _)| path.ends_with("lumen_meta.json"))
        .expect("meta file");
    let mut meta_text = String::from_utf8(meta_slot.1.clone()).expect("meta is text");
    let hash_at = meta_text.find(&meta.document_sha256).expect("hash present");
    let replacement = if meta.document_sha256.starts_with('0') {
        "1"
    } else {
        "0"
    };
    meta_text.replace_range(hash_at..hash_at + 1, replacement);
    meta_slot.1 = meta_text.into_bytes();
    let error = read_oca_meta(&files).expect_err("a tampered meta refuses");
    assert_eq!(error.code, "INT-OCA-META-MISMATCH");

    // Absence keeps today's behaviour: the bundle
    // reads, with no meta surfaced.
    let without: Vec<(String, Vec<u8>)> = export
        .files
        .iter()
        .filter(|(path, _)| !path.ends_with("lumen_meta.json"))
        .cloned()
        .collect();
    assert_eq!(read_oca_meta(&without).expect("reads"), None);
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

#[test]
fn oca_validate_scene_accepts_the_fixture_scene() {
    // The positive set: the walk's fixture scene passes
    // the authoring-time check as it stands.
    validate_scene(&fixture_scene()).expect("the fixture scene validates");
}

#[test]
fn oca_validate_scene_refuses_duplicate_names_without_export() {
    // The planted invalid document: two distinct
    // duplicated layer names (paint, ink, paint, ink).
    // The refusal must surface at validation time —
    // the same code, naming both collision groups,
    // that the export gives — with no export attempted.
    let mut scene = fixture_scene();
    let paint = scene.layers[0].clone();
    let ink = scene.layers[1].clone();
    scene.layers.push(paint);
    scene.layers.push(ink);
    let error = validate_scene(&scene).expect_err("duplicated names refuse at validation");
    assert_eq!(error.code, "INT-OCA-DUP-LAYER");
    assert!(
        error.message.contains("\"paint\" on layers 0, 2"),
        "{}",
        error.message
    );
    assert!(
        error.message.contains("\"ink\" on layers 1, 3"),
        "{}",
        error.message
    );
    // The export's refusal is unchanged by the new
    // surface: same code, same message, byte for byte.
    let export_error = export_oca(&scene).expect_err("duplicated names still refuse at export");
    assert_eq!(export_error.code, error.code);
    assert_eq!(export_error.message, error.message);
}

#[test]
fn oca_manifest_with_duplicate_names_refuses_at_read() {
    // The authoring surface in document form: a
    // manifest naming the same layer twice refuses
    // while the document is being built — before any
    // export exists to refuse it.
    let layer = serde_json::json!({
        "name": "paint",
        "opacity": 255,
        "blend": "Normal",
        "visible": true,
        "frames": [{"kind": "png", "media": "frame.png", "start": 0, "duration": 24}]
    });
    let document = serde_json::json!({
        "format": "lumen-interchange-oca/1",
        "name": "shot",
        "width": 64,
        "height": 64,
        "rate": {"num": 24, "den": 1},
        "range_start": 0,
        "range_end": 23,
        "layers": [layer.clone(), layer]
    });
    let mut read_media = |_: &str| -> InterchangeResult<Vec<u8>> { Ok(tiny_png(64, 64)) };
    let error = scene_from_manifest(&document, &mut read_media)
        .expect_err("a duplicated manifest layer refuses at read");
    assert_eq!(error.code, "INT-OCA-DUP-LAYER");
    assert!(
        error.message.contains("\"paint\" on layers 0, 1"),
        "{}",
        error.message
    );
}
