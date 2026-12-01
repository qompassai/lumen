//! The XDTS conformance reader: an XDTS file read back
//! to a per-frame timing table, written from the format
//! specification (CELSYS / Toei Animation, version 10,
//! 2022-12-06) independently of the writer in `xdts`.
//!
//! Its purpose is verification: the gates round-trip an
//! export through this parse and compare the recovered
//! table against the source timesheet, so a writer defect
//! cannot hide behind the writer's own data structures.
//! It builds no estate artefact and imports nothing into
//! the estate — export remains the commissioned scope.
//!
//! Read semantics, per the spec: a track lists change
//! points; a frame with no entry continues the previous
//! instruction; `SYMBOL_HYPHEN` continues it explicitly;
//! `SYMBOL_NULL_CELL` is the empty cell (×) and, at
//! `frame == duration`, the sheet terminator. Only the
//! cell field (fieldId 0) is read — dialog and camerawork
//! fields are not timing data for this projection.

use serde_json::Value;

use crate::xdts::{SYMBOL_HYPHEN, SYMBOL_NULL_CELL, XDTS_SIGNATURE};
use crate::{InterchangeError, InterchangeResult};

/// A parsed XDTS time table: the sheet's name and
/// duration, its column names in track order, and the
/// per-frame cell values — `table[track][frame]`, with
/// `None` where the cell is empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedTimesheet {
    /// The time table's name.
    pub name: String,
    /// The sheet's total frames.
    pub duration: i64,
    /// Column names, in trackNo order.
    pub columns: Vec<String>,
    /// Per-frame cell values: tracks × frames.
    pub table: Vec<Vec<Option<String>>>,
}

fn parse_error(message: impl Into<String>) -> InterchangeError {
    InterchangeError::new("INT-XDTS-PARSE", message)
}

/// Parses XDTS text into a per-frame timing table.
pub fn parse_xdts(text: &str) -> InterchangeResult<ParsedTimesheet> {
    let mut lines = text.lines();
    let signature = lines.next().unwrap_or("");
    if signature != XDTS_SIGNATURE {
        return Err(parse_error(format!(
            "first line is {signature:?}, not the XDTS signature"
        )));
    }
    let body: Value = serde_json::from_str(lines.collect::<Vec<_>>().join("\n").as_str())
        .map_err(|e| parse_error(format!("body is not JSON: {e}")))?;
    let version = body
        .get("version")
        .and_then(Value::as_u64)
        .ok_or_else(|| parse_error("version is missing or not an integer"))?;
    if version != 5 && version != 10 {
        return Err(parse_error(format!(
            "version {version} is not a published XDTS version (5 or 10)"
        )));
    }
    let tables = body
        .get("timeTables")
        .and_then(Value::as_array)
        .filter(|t| !t.is_empty())
        .ok_or_else(|| parse_error("timeTables is missing or empty"))?;
    let table = &tables[0];
    let name = table
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| parse_error("time table name is missing"))?
        .to_string();
    let duration = table
        .get("duration")
        .and_then(Value::as_i64)
        .filter(|d| *d >= 1)
        .ok_or_else(|| parse_error("duration is missing or under 1"))?;

    // Column names from the cell field's header entry.
    let headers = table
        .get("timeTableHeaders")
        .and_then(Value::as_array)
        .ok_or_else(|| parse_error("timeTableHeaders is missing"))?;
    let cell_header = headers
        .iter()
        .find(|h| h.get("fieldId").and_then(Value::as_i64) == Some(0))
        .ok_or_else(|| parse_error("no cell-field header (fieldId 0)"))?;
    let columns: Vec<String> = cell_header
        .get("names")
        .and_then(Value::as_array)
        .ok_or_else(|| parse_error("cell-field header names are missing"))?
        .iter()
        .map(|n| {
            n.as_str()
                .map(str::to_string)
                .ok_or_else(|| parse_error("a column name is not a string"))
        })
        .collect::<InterchangeResult<Vec<_>>>()?;

    let fields = table
        .get("fields")
        .and_then(Value::as_array)
        .ok_or_else(|| parse_error("fields is missing"))?;
    let cell_field = fields
        .iter()
        .find(|f| f.get("fieldId").and_then(Value::as_i64) == Some(0))
        .ok_or_else(|| parse_error("no cell field (fieldId 0)"))?;
    let raw_tracks = cell_field
        .get("tracks")
        .and_then(Value::as_array)
        .ok_or_else(|| parse_error("cell field tracks are missing"))?;

    let mut ordered: Vec<(i64, &Value)> = Vec::with_capacity(raw_tracks.len());
    for raw in raw_tracks {
        let track_no = raw
            .get("trackNo")
            .and_then(Value::as_i64)
            .ok_or_else(|| parse_error("a track is missing its trackNo"))?;
        ordered.push((track_no, raw));
    }
    ordered.sort_by_key(|(track_no, _)| *track_no);
    if ordered.len() != columns.len() {
        return Err(parse_error(format!(
            "{} tracks for {} named columns",
            ordered.len(),
            columns.len()
        )));
    }

    let mut table_out: Vec<Vec<Option<String>>> = Vec::with_capacity(ordered.len());
    for (_, raw) in &ordered {
        table_out.push(expand_track(raw, duration)?);
    }
    Ok(ParsedTimesheet {
        name,
        duration,
        columns,
        table: table_out,
    })
}

/// Expands one track's change points into per-frame
/// values over `0..duration`.
fn expand_track(raw: &Value, duration: i64) -> InterchangeResult<Vec<Option<String>>> {
    let frames = raw
        .get("frames")
        .and_then(Value::as_array)
        .ok_or_else(|| parse_error("a track is missing its frames"))?;
    // Change points in file order; a later entry at the
    // same frame supersedes an earlier one.
    let mut points: Vec<(i64, String)> = Vec::with_capacity(frames.len());
    for entry in frames {
        let frame = entry
            .get("frame")
            .and_then(Value::as_i64)
            .filter(|f| *f >= 0)
            .ok_or_else(|| parse_error("a frame entry has no valid frame number"))?;
        let data = entry
            .get("data")
            .and_then(Value::as_array)
            .and_then(|d| d.first())
            .ok_or_else(|| parse_error("a frame entry has no data"))?;
        let id = data.get("id").and_then(Value::as_i64);
        if id != Some(0) {
            return Err(parse_error(format!(
                "instruction id {id:?} is not 0, the only published instruction"
            )));
        }
        let value = data
            .get("values")
            .and_then(Value::as_array)
            .and_then(|v| v.first())
            .and_then(Value::as_str)
            .ok_or_else(|| parse_error("a frame entry has no value string"))?
            .to_string();
        if frame >= duration && value != SYMBOL_NULL_CELL {
            return Err(parse_error(format!(
                "change point at frame {frame}, at or past the sheet duration \
                 {duration}, is not the SYMBOL_NULL_CELL terminator"
            )));
        }
        points.push((frame, value));
    }
    points.sort_by_key(|(frame, _)| *frame);

    let mut out: Vec<Option<String>> = Vec::with_capacity(duration as usize);
    let mut current: Option<String> = None;
    let mut point_index = 0;
    for frame in 0..duration {
        while point_index < points.len() && points[point_index].0 == frame {
            let value = &points[point_index].1;
            if value == SYMBOL_HYPHEN {
                // Explicit continuation: keep `current`.
            } else if value == SYMBOL_NULL_CELL {
                current = None;
            } else {
                current = Some(value.clone());
            }
            point_index += 1;
        }
        out.push(current.clone());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timesheet::timesheet_from_clip_document;
    use crate::xdts::{XdtsOptions, export_xdts};

    #[test]
    fn round_trip_recovers_the_source_table() {
        let doc = serde_json::json!({
            "name": "cut-9",
            "rate": {"num": 24, "den": 1},
            "range": {"start": 0, "end": 23},
            "exposure": [
                {"column": "body", "cells": [
                    {"asset": "a", "start": 0, "end": 9},
                    {"asset": "b", "start": 10, "end": 23}
                ]},
                {"column": "fx", "cells": [
                    {"asset": "glow", "start": 0, "end": 23}
                ]}
            ]
        });
        let sheet = timesheet_from_clip_document(&doc).expect("censused");
        let (text, _) = export_xdts(&sheet, &XdtsOptions::default()).expect("exports");
        let parsed = parse_xdts(&text).expect("parses");
        assert_eq!(parsed.name, "cut-9");
        assert_eq!(parsed.duration, 24);
        assert_eq!(parsed.columns, vec!["body".to_string(), "fx".to_string()]);
        for (track_index, track) in sheet.tracks.iter().enumerate() {
            for frame in sheet.range_start..=sheet.range_end {
                let expected = sheet.resolve(track, frame).map(str::to_string);
                let got = &parsed.table[track_index][(frame - sheet.range_start) as usize];
                assert_eq!(*got, expected, "track {track_index} frame {frame}");
            }
        }
    }

    #[test]
    fn a_foreign_dense_sheet_parses() {
        // A hand-written sheet in the wild's dense style:
        // explicit hyphens and a mid-sheet empty cell.
        let text = concat!(
            "exchangeDigitalTimeSheet Save Data\n",
            "{\"version\":5,\"timeTables\":[{\"duration\":4,\"name\":\"wild\",",
            "\"timeTableHeaders\":[{\"fieldId\":0,\"names\":[\"A\"]}],",
            "\"fields\":[{\"fieldId\":0,\"tracks\":[{\"trackNo\":0,\"frames\":[",
            "{\"frame\":0,\"data\":[{\"id\":0,\"values\":[\"1\"]}]},",
            "{\"frame\":1,\"data\":[{\"id\":0,\"values\":[\"SYMBOL_HYPHEN\"]}]},",
            "{\"frame\":2,\"data\":[{\"id\":0,\"values\":[\"SYMBOL_NULL_CELL\"]}]},",
            "{\"frame\":3,\"data\":[{\"id\":0,\"values\":[\"2\"]}]},",
            "{\"frame\":4,\"data\":[{\"id\":0,\"values\":[\"SYMBOL_NULL_CELL\"]}]}",
            "]}]}]}]}"
        );
        let parsed = parse_xdts(text).expect("parses");
        assert_eq!(
            parsed.table[0],
            vec![
                Some("1".to_string()),
                Some("1".to_string()),
                None,
                Some("2".to_string())
            ]
        );
    }

    #[test]
    fn a_bad_signature_is_refused() {
        let error = parse_xdts("not a timesheet\n{}").expect_err("bad signature");
        assert_eq!(error.code, "INT-XDTS-PARSE");
    }
}
