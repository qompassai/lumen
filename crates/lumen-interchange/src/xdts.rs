//! The XDTS writer: a [`Timesheet`] projected into the
//! eXchange Digital Time Sheet format.
//!
//! Format of record: "XDTS File Format", CELSYS / Toei
//! Animation, version 10 (2022-12-06) — a signature line
//! (`exchangeDigitalTimeSheet Save Data`) followed by one
//! JSON document. The mapping:
//!
//! - One time table, named for the clip.
//! - `duration` = the clip range's length in frames.
//! - The exposure tracks become the cell field's tracks,
//!   in document order; `trackNo` counts from 0, and per
//!   the spec's note track 0 is the bottom layer, so the
//!   first exposure column is the bottom column.
//! - A track's cells become change points: one frame
//!   entry per cell, at `cell.start - range_start`,
//!   carrying the asset id as the cell value. Frames with
//!   no entry continue the previous instruction — that is
//!   the format's own hold semantics, so a hold costs one
//!   entry, exactly as it does in the exposure model.
//! - Each track closes with a `SYMBOL_NULL_CELL` entry at
//!   `frame == duration`, the sheet terminator the
//!   format's reference writers emit.
//!
//! What does not map, and is therefore reported (never
//! silently dropped):
//!
//! - The frame rate. XDTS carries frame counts only —
//!   there is no rate field anywhere in the version-10
//!   schema. The rate is *carried* instead: every export
//!   brings a rate sidecar (`crate::xdts_sidecar`,
//!   format `lumen-interchange-xdts-sidecar/1`) holding
//!   the exact rate, hash-bound to the export's bytes.
//!   The loss report keeps its frame-rate entry with the
//!   carried disposition, naming the sidecar as the
//!   carrier (Owner ruling 2026-12-01, walk #1).
//! - Cell marks. The cell field's value vocabulary is
//!   cell numbers and the four `SYMBOL_*` instructions;
//!   a free-text mark has no home. Each distinct mark is
//!   reported with its occurrence count.
//!
//! Two sources are refused outright, because any emission
//! would misstate the timing: an asset id equal to one of
//! the reserved `SYMBOL_*` instruction strings (a reader
//! would take it as the instruction, not a cell), and a
//! cut/scene number that is not 1–4 digits (the schema's
//! pattern for the header).
//!
//! The reserved-symbol refusal has one explicit opt-in
//! (Owner ruling 2026-12-01, walk #2, as amended):
//! [`XdtsOptions::allow_symbol_rename`]. With it, a
//! colliding asset id is renamed by prefixing `CELL_`
//! (so `SYMBOL_TICK_1` exports as `CELL_SYMBOL_TICK_1`)
//! — a name that can never itself be a reserved string,
//! since every reserved string opens with `SYMBOL_`.
//! Every rename is a loss-report entry naming the
//! original and replacement ids. The flag's known cost,
//! stated plainly: a read-back of such an export yields
//! the *renamed* ids; the original id survives only in
//! the loss report. The default path refuses, and its
//! round-trip identity is untouched. If the renamed id
//! would collide with another asset id in the document,
//! the export still refuses (`INT-XDTS-RENAME-COLLISION`)
//! — the flag never manufactures an ambiguity.
//!
//! The JSON body is written in the estate's canonical
//! byte form, so a fixed source exports byte-identically.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{Map, Value};

use lumen_vector::canonical::to_canonical_json;

use crate::report::LossReport;
use crate::timesheet::Timesheet;
use crate::xdts_sidecar::{XdtsSidecar, sidecar_path_for};
use crate::{InterchangeError, InterchangeResult};

/// The signature line every XDTS file opens with.
pub const XDTS_SIGNATURE: &str = "exchangeDigitalTimeSheet Save Data";
/// The XDTS version this writer emits (spec version 10,
/// 2022-12-06).
pub const XDTS_VERSION: u64 = 10;
/// The empty-cell instruction: a track's terminator, and
/// the value a reader resolves to "nothing exposed".
pub const SYMBOL_NULL_CELL: &str = "SYMBOL_NULL_CELL";
/// The continuation instruction (dialog/camerawork
/// fields; the parser honours it in every field).
pub const SYMBOL_HYPHEN: &str = "SYMBOL_HYPHEN";
/// The inbetween instruction (cell field).
pub const SYMBOL_TICK_1: &str = "SYMBOL_TICK_1";
/// The reverse-sheet instruction (cell field).
pub const SYMBOL_TICK_2: &str = "SYMBOL_TICK_2";

const RESERVED_SYMBOLS: [&str; 4] = [
    SYMBOL_NULL_CELL,
    SYMBOL_HYPHEN,
    SYMBOL_TICK_1,
    SYMBOL_TICK_2,
];

/// Caller-supplied header numbers for the XDTS `header`
/// object. Both are optional; the header is emitted only
/// when at least one is present.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct XdtsOptions {
    /// Cut number, 1–4 digits (the schema's pattern).
    pub cut: Option<String>,
    /// Scene number, 1–4 digits (the schema's pattern).
    pub scene: Option<String>,
    /// Opt-in rename path for asset ids that collide
    /// with a reserved `SYMBOL_*` instruction string.
    /// Default `false`: such an id refuses the export
    /// (`INT-XDTS-RESERVED`). When `true`, the id is
    /// renamed by the deterministic `CELL_` prefix
    /// scheme (see the module docs) and each rename is
    /// reported; a rename that would collide with
    /// another asset id in the document still refuses
    /// (`INT-XDTS-RENAME-COLLISION`).
    pub allow_symbol_rename: bool,
}

/// The deterministic rename for a reserved-symbol asset
/// id: the `CELL_` prefix. The output can never be a
/// reserved string (every reserved string opens with
/// `SYMBOL_`), and the prefixing is injective, so two
/// distinct reserved ids never rename to the same name.
fn renamed_symbol(asset: &str) -> String {
    format!("CELL_{asset}")
}

fn header_number(value: &str, field: &str) -> InterchangeResult<()> {
    let valid = !value.is_empty() && value.len() <= 4 && value.bytes().all(|b| b.is_ascii_digit());
    if valid {
        Ok(())
    } else {
        Err(InterchangeError::new(
            "INT-XDTS-HEADER",
            format!("XDTS {field} number {value:?} is not 1-4 digits, the schema's pattern"),
        ))
    }
}

/// Exports a timesheet as XDTS text, with its loss
/// report. The text is the complete file: signature
/// line, canonical JSON body, trailing newline.
pub fn export_xdts(
    sheet: &Timesheet,
    options: &XdtsOptions,
) -> InterchangeResult<(String, LossReport)> {
    let mut report = LossReport::new();

    // The rate has no XDTS field; the rate sidecar
    // carries it beside the export, so the report entry
    // names the carrier rather than recording a bare
    // loss (Owner ruling 2026-12-01, walk #1).
    report.add_carried(
        "xdts",
        "frame-rate",
        format!(
            "rate {}/{} frames per second has no XDTS field; \
             the timesheet carries frame counts only — carried by the \
             rate sidecar (lumen-interchange-xdts-sidecar/1) written \
             beside the export",
            sheet.rate_num, sheet.rate_den
        ),
        1,
    );

    // Every asset id in the document, for the rename
    // path's collision check: a renamed id must not
    // land on a name another cell already carries.
    let all_asset_ids: BTreeSet<&str> = sheet
        .tracks
        .iter()
        .flat_map(|track| track.cells.iter().map(|cell| cell.asset.as_str()))
        .collect();

    let mut header = Map::new();
    if let Some(cut) = &options.cut {
        header_number(cut, "cut")?;
        header.insert("cut".to_string(), Value::String(cut.clone()));
    }
    if let Some(scene) = &options.scene {
        header_number(scene, "scene")?;
        header.insert("scene".to_string(), Value::String(scene.clone()));
    }

    let duration = sheet.duration();
    let mut names: Vec<Value> = Vec::with_capacity(sheet.tracks.len());
    let mut tracks: Vec<Value> = Vec::with_capacity(sheet.tracks.len());
    for (track_no, track) in sheet.tracks.iter().enumerate() {
        names.push(Value::String(track.column.clone()));
        let mut frames: Vec<Value> = Vec::with_capacity(track.cells.len() + 1);
        for cell in &track.cells {
            // The value actually written: the asset id
            // itself, or — only under the explicit
            // opt-in — its deterministic rename.
            let written: String = if RESERVED_SYMBOLS.contains(&cell.asset.as_str()) {
                if !options.allow_symbol_rename {
                    return Err(InterchangeError::new(
                        "INT-XDTS-RESERVED",
                        format!(
                            "asset id {:?} in column {:?} is a reserved XDTS instruction \
                             string; written verbatim it would read as the instruction, \
                             not as a cell",
                            cell.asset, track.column
                        ),
                    ));
                }
                let renamed = renamed_symbol(&cell.asset);
                if all_asset_ids.contains(renamed.as_str()) {
                    return Err(InterchangeError::new(
                        "INT-XDTS-RENAME-COLLISION",
                        format!(
                            "asset id {:?} in column {:?} would rename to {:?}, \
                             which another asset in the document already carries; \
                             the rename never manufactures an ambiguity",
                            cell.asset, track.column, renamed
                        ),
                    ));
                }
                report.add(
                    "xdts",
                    "symbol-rename",
                    format!(
                        "asset id {:?} renamed to {:?} (a reserved XDTS \
                         instruction string; the original survives only here)",
                        cell.asset, renamed
                    ),
                    1,
                );
                renamed
            } else {
                cell.asset.clone()
            };
            if let Some(mark) = &cell.mark {
                report.add(
                    "xdts",
                    "cell-mark",
                    format!("mark {mark:?} (first in column {:?})", track.column),
                    1,
                );
            }
            frames.push(frame_entry(cell.start - sheet.range_start, &written));
            report.record_mapped("xdts.cell", 1);
        }
        frames.push(frame_entry(duration, SYMBOL_NULL_CELL));
        let mut track_object = Map::new();
        track_object.insert("frames".to_string(), Value::Array(frames));
        track_object.insert("trackNo".to_string(), Value::from(track_no as u64));
        tracks.push(Value::Object(track_object));
        report.record_mapped("xdts.track", 1);
    }

    let mut field = Map::new();
    field.insert("fieldId".to_string(), Value::from(0_u64));
    field.insert("tracks".to_string(), Value::Array(tracks));
    let mut header_entry = Map::new();
    header_entry.insert("fieldId".to_string(), Value::from(0_u64));
    header_entry.insert("names".to_string(), Value::Array(names));
    let mut table = Map::new();
    table.insert("duration".to_string(), Value::from(duration as u64));
    table.insert(
        "fields".to_string(),
        Value::Array(vec![Value::Object(field)]),
    );
    table.insert("name".to_string(), Value::String(sheet.name.clone()));
    table.insert(
        "timeTableHeaders".to_string(),
        Value::Array(vec![Value::Object(header_entry)]),
    );

    let mut root = Map::new();
    if !header.is_empty() {
        root.insert("header".to_string(), Value::Object(header));
    }
    root.insert(
        "timeTables".to_string(),
        Value::Array(vec![Value::Object(table)]),
    );
    root.insert("version".to_string(), Value::from(XDTS_VERSION));

    let text = format!(
        "{XDTS_SIGNATURE}\n{}\n",
        to_canonical_json(&Value::Object(root))
    );
    Ok((text, report))
}

/// One complete XDTS export: the file text, its loss
/// report, and its rate sidecar. The bundle is the
/// export of record — an XDTS file without its sidecar
/// is an incomplete export, so the three travel
/// together and [`XdtsExport::write_to`] writes them
/// as one operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XdtsExport {
    /// The complete XDTS file text.
    pub text: String,
    /// The export's loss report.
    pub report: LossReport,
    /// The rate sidecar bound to `text`'s exact bytes.
    pub sidecar: XdtsSidecar,
}

impl XdtsExport {
    /// Writes the export to `xdts_path`: the XDTS file,
    /// its `<path>.loss.json` report, and its
    /// `<path>.sidecar.json` sidecar, in that order —
    /// the sidecar last, so a present sidecar certifies
    /// a complete export. Any write failure is a typed
    /// error (`INT-XDTS-IO`): the export is failed,
    /// never silently partial.
    pub fn write_to(&self, xdts_path: &Path) -> InterchangeResult<()> {
        write_file(xdts_path, self.text.as_bytes())?;
        let mut loss_name = xdts_path.as_os_str().to_os_string();
        loss_name.push(".loss.json");
        let loss_path = std::path::PathBuf::from(loss_name);
        let mut loss_text = self.report.to_json();
        loss_text.push('\n');
        write_file(&loss_path, loss_text.as_bytes())?;
        let mut sidecar_text = self.sidecar.to_json();
        sidecar_text.push('\n');
        write_file(&sidecar_path_for(xdts_path), sidecar_text.as_bytes())?;
        Ok(())
    }
}

fn write_file(path: &Path, bytes: &[u8]) -> InterchangeResult<()> {
    std::fs::write(path, bytes).map_err(|e| {
        InterchangeError::new("INT-XDTS-IO", format!("writing {}: {e}", path.display()))
    })
}

/// Exports a timesheet as a complete [`XdtsExport`]
/// bundle: text, loss report, and the rate sidecar
/// bound to the text.
pub fn export_xdts_bundle(
    sheet: &Timesheet,
    options: &XdtsOptions,
) -> InterchangeResult<XdtsExport> {
    let (text, report) = export_xdts(sheet, options)?;
    let sidecar = XdtsSidecar::for_export(sheet, &text);
    Ok(XdtsExport {
        text,
        report,
        sidecar,
    })
}

fn frame_entry(frame: i64, value: &str) -> Value {
    let mut data = Map::new();
    data.insert("id".to_string(), Value::from(0_u64));
    data.insert(
        "values".to_string(),
        Value::Array(vec![Value::String(value.to_string())]),
    );
    let mut entry = Map::new();
    entry.insert("data".to_string(), Value::Array(vec![Value::Object(data)]));
    entry.insert("frame".to_string(), Value::from(frame));
    Value::Object(entry)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timesheet::timesheet_from_clip_document;

    fn sheet() -> Timesheet {
        let doc = serde_json::json!({
            "name": "cut-1",
            "rate": {"num": 24, "den": 1},
            "range": {"start": 10, "end": 33},
            "exposure": [
                {"column": "body", "cells": [
                    {"asset": "a", "start": 10, "end": 19},
                    {"asset": "b", "start": 20, "end": 33}
                ]}
            ]
        });
        timesheet_from_clip_document(&doc).expect("censused")
    }

    #[test]
    fn export_shape_matches_the_spec() {
        let (text, report) = export_xdts(&sheet(), &XdtsOptions::default()).expect("exports");
        assert!(text.starts_with("exchangeDigitalTimeSheet Save Data\n"));
        let body: Value =
            serde_json::from_str(text.lines().nth(1).expect("body line")).expect("json");
        assert_eq!(body["version"], Value::from(10_u64));
        let table = &body["timeTables"][0];
        assert_eq!(table["duration"], Value::from(24_u64));
        assert_eq!(
            table["timeTableHeaders"][0]["names"][0],
            Value::from("body")
        );
        let frames = &table["fields"][0]["tracks"][0]["frames"];
        // Frames are sheet-relative: the clip range opens at 10.
        assert_eq!(frames[0]["frame"], Value::from(0_i64));
        assert_eq!(frames[1]["frame"], Value::from(10_i64));
        assert_eq!(
            frames[2]["data"][0]["values"][0],
            Value::from(SYMBOL_NULL_CELL)
        );
        assert_eq!(frames[2]["frame"], Value::from(24_i64));
        assert!(!report.is_lossless(), "the rate is always reported");
    }

    #[test]
    fn a_reserved_asset_id_is_refused() {
        let doc = serde_json::json!({
            "name": "cut-x",
            "rate": {"num": 24, "den": 1},
            "range": {"start": 0, "end": 3},
            "exposure": [
                {"column": "body", "cells": [
                    {"asset": "SYMBOL_HYPHEN", "start": 0, "end": 3}
                ]}
            ]
        });
        let sheet = timesheet_from_clip_document(&doc).expect("censused");
        let error = export_xdts(&sheet, &XdtsOptions::default()).expect_err("reserved");
        assert_eq!(error.code, "INT-XDTS-RESERVED");
    }

    fn reserved_sheet(extra_asset: Option<&str>) -> Timesheet {
        let mut cells = vec![serde_json::json!(
            {"asset": "SYMBOL_TICK_1", "start": 0, "end": 3}
        )];
        if let Some(extra) = extra_asset {
            cells = vec![
                serde_json::json!({"asset": "SYMBOL_TICK_1", "start": 0, "end": 1}),
                serde_json::json!({"asset": extra, "start": 2, "end": 3}),
            ];
        }
        let doc = serde_json::json!({
            "name": "cut-r",
            "rate": {"num": 24, "den": 1},
            "range": {"start": 0, "end": 3},
            "exposure": [
                {"column": "body", "cells": cells}
            ]
        });
        timesheet_from_clip_document(&doc).expect("censused")
    }

    #[test]
    fn the_rename_opt_in_exports_the_renamed_id_and_reports_it() {
        let options = XdtsOptions {
            allow_symbol_rename: true,
            ..XdtsOptions::default()
        };
        let (text, report) = export_xdts(&reserved_sheet(None), &options).expect("exports");
        assert!(text.contains("CELL_SYMBOL_TICK_1"), "{text}");
        let entry = report
            .entries()
            .iter()
            .find(|e| e.construct == "symbol-rename")
            .expect("the rename is reported");
        assert!(entry.detail.contains("SYMBOL_TICK_1"), "{}", entry.detail);
        assert!(
            entry.detail.contains("CELL_SYMBOL_TICK_1"),
            "{}",
            entry.detail
        );
        // Twin export under the flag is byte-identical.
        let (again, _) = export_xdts(&reserved_sheet(None), &options).expect("exports");
        assert_eq!(text, again);
    }

    #[test]
    fn a_rename_that_would_collide_still_refuses() {
        let options = XdtsOptions {
            allow_symbol_rename: true,
            ..XdtsOptions::default()
        };
        let error = export_xdts(&reserved_sheet(Some("CELL_SYMBOL_TICK_1")), &options)
            .expect_err("the rename target is already carried");
        assert_eq!(error.code, "INT-XDTS-RENAME-COLLISION");
    }

    #[test]
    fn a_bad_header_number_is_refused() {
        let options = XdtsOptions {
            cut: Some("12a".to_string()),
            scene: None,
            allow_symbol_rename: false,
        };
        let error = export_xdts(&sheet(), &options).expect_err("bad cut");
        assert_eq!(error.code, "INT-XDTS-HEADER");
    }
}
