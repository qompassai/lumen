//! The timesheet model: the timing half of a motion-clip
//! document, read for export.
//!
//! The source of record is the clip document's `exposure`
//! section as the exposure track model defines it (Item 1,
//! `lumen-exposure`): tracks are named columns; a track's
//! cells — an asset id exposed over an inclusive frame
//! span, with an optional mark — tile the clip range
//! exactly. This module reads that section with the same
//! field names and the same census (exact tiling, in
//! order, inside the range), so a document the exposure
//! census would refuse is refused here too, in this
//! crate's `INT-` vocabulary. It is implemented against
//! the document form, not against the exposure crate: at
//! the time of this lane the exposure crate had not yet
//! landed on lumen main, and the two readers agree by
//! construction on the shared document contract.
//!
//! The clip header fields the timesheet needs — `name`,
//! `rate` (`num`/`den`), `range` (`start`/`end`) — are
//! read from the same document. The rest of the clip
//! (channels, face, modules) is not timing data and is
//! outside this projection entirely.

use serde_json::Value;

use crate::{InterchangeError, InterchangeResult};

/// Maximum exposure tracks in one clip document (the
/// exposure model's bound).
pub const TRACKS_MAX: usize = 64;
/// Maximum cells in one exposure track (the exposure
/// model's bound).
pub const CELLS_PER_TRACK_MAX: usize = 36_000;
/// Maximum column / asset / mark length in bytes (the
/// clip format's name bound).
pub const NAME_BYTES_MAX: usize = 128;

/// One cell: `asset` exposed on every frame in
/// `start..=end`, with an optional mark.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimesheetCell {
    /// The exposed asset id.
    pub asset: String,
    /// First frame of the hold (inclusive).
    pub start: i64,
    /// Last frame of the hold (inclusive).
    pub end: i64,
    /// The cell mark, when the cell carries one.
    pub mark: Option<String>,
}

/// One track: a named column of cells tiling the clip
/// range in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimesheetTrack {
    /// The column name.
    pub column: String,
    /// Cells in frame order.
    pub cells: Vec<TimesheetCell>,
}

/// A clip's timing, read for export: header fields plus
/// the exposure tracks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Timesheet {
    /// The clip's name.
    pub name: String,
    /// Frame-rate numerator.
    pub rate_num: u64,
    /// Frame-rate denominator.
    pub rate_den: u64,
    /// First frame of the clip range.
    pub range_start: i64,
    /// Last frame of the clip range (inclusive).
    pub range_end: i64,
    /// Exposure tracks, in document order.
    pub tracks: Vec<TimesheetTrack>,
}

impl Timesheet {
    /// The clip range's length in frames.
    pub fn duration(&self) -> i64 {
        self.range_end - self.range_start + 1
    }

    /// The asset a track exposes at `frame`, or `None`
    /// when the frame is outside the track's coverage.
    pub fn resolve<'a>(&self, track: &'a TimesheetTrack, frame: i64) -> Option<&'a str> {
        let index = track
            .cells
            .partition_point(|cell| cell.start <= frame)
            .checked_sub(1)?;
        let cell = &track.cells[index];
        if frame <= cell.end {
            Some(cell.asset.as_str())
        } else {
            None
        }
    }
}

fn shape(message: impl Into<String>) -> InterchangeError {
    InterchangeError::new("INT-EXP-SHAPE", message)
}

/// Reads and censuses the timing of a motion-clip
/// document. A document with no `exposure` field carries
/// no tracks — the section is optional and its absence
/// is not an error.
pub fn timesheet_from_clip_document(doc: &Value) -> InterchangeResult<Timesheet> {
    let root = doc
        .as_object()
        .ok_or_else(|| InterchangeError::new("INT-CLIP-SHAPE", "clip document is not an object"))?;
    let name = match root.get("name") {
        Some(Value::String(text)) if !text.is_empty() => text.clone(),
        _ => {
            return Err(InterchangeError::new(
                "INT-CLIP-SHAPE",
                "clip document name is missing or not a non-empty string",
            ));
        }
    };
    let rate = root
        .get("rate")
        .and_then(Value::as_object)
        .ok_or_else(|| InterchangeError::new("INT-CLIP-SHAPE", "clip document rate is missing"))?;
    let rate_num = positive_u64(rate, "num", "rate")?;
    let rate_den = positive_u64(rate, "den", "rate")?;
    let range = root
        .get("range")
        .and_then(Value::as_object)
        .ok_or_else(|| InterchangeError::new("INT-CLIP-SHAPE", "clip document range is missing"))?;
    let range_start = document_frame(range, "start", "range")?;
    let range_end = document_frame(range, "end", "range")?;
    if range_start < 0 || range_end < range_start {
        return Err(InterchangeError::new(
            "INT-CLIP-RANGE",
            format!("clip range {range_start}..={range_end} is empty or negative"),
        ));
    }
    let tracks = match root.get("exposure") {
        None => Vec::new(),
        Some(section) => {
            let raw_tracks = section
                .as_array()
                .ok_or_else(|| shape("exposure is not an array"))?;
            let mut tracks = Vec::with_capacity(raw_tracks.len());
            for (index, raw_track) in raw_tracks.iter().enumerate() {
                tracks.push(track_from_value(raw_track, index)?);
            }
            tracks
        }
    };
    census(&tracks, range_start, range_end)?;
    Ok(Timesheet {
        name,
        rate_num,
        rate_den,
        range_start,
        range_end,
        tracks,
    })
}

fn positive_u64(
    object: &serde_json::Map<String, Value>,
    field: &str,
    context: &str,
) -> InterchangeResult<u64> {
    match object.get(field).and_then(Value::as_u64) {
        Some(value) if value > 0 => Ok(value),
        _ => Err(InterchangeError::new(
            "INT-CLIP-SHAPE",
            format!("clip document {context} {field} is missing or not a positive integer"),
        )),
    }
}

/// Reads an integer frame from a document object. A float
/// frame — even an integral one — is refused: time is
/// integer frames, the clip format's founding rule.
fn document_frame(
    object: &serde_json::Map<String, Value>,
    field: &str,
    context: &str,
) -> InterchangeResult<i64> {
    match object.get(field) {
        Some(value) => {
            if let Some(frame) = value.as_i64() {
                Ok(frame)
            } else if let Some(frame) = value.as_u64() {
                i64::try_from(frame).map_err(|_| {
                    shape(format!("{context} {field} exceeds the integer frame range"))
                })
            } else {
                Err(shape(format!("{context} {field} is not an integer frame")))
            }
        }
        None => Err(shape(format!("{context} {field} is missing"))),
    }
}

fn track_from_value(raw: &Value, index: usize) -> InterchangeResult<TimesheetTrack> {
    let context = format!("exposure track {index}");
    let object = raw
        .as_object()
        .ok_or_else(|| shape(format!("{context} is not an object")))?;
    let column = match object.get("column") {
        Some(Value::String(text)) => text.clone(),
        _ => {
            return Err(shape(format!(
                "{context} column is missing or not a string"
            )));
        }
    };
    let raw_cells = match object.get("cells") {
        Some(Value::Array(items)) => items,
        _ => return Err(shape(format!("{context} cells is missing or not an array"))),
    };
    let mut cells = Vec::with_capacity(raw_cells.len());
    for (cell_index, raw_cell) in raw_cells.iter().enumerate() {
        cells.push(cell_from_value(raw_cell, &context, cell_index)?);
    }
    Ok(TimesheetTrack { column, cells })
}

fn cell_from_value(
    raw: &Value,
    track_context: &str,
    index: usize,
) -> InterchangeResult<TimesheetCell> {
    let context = format!("{track_context} cell {index}");
    let object = raw
        .as_object()
        .ok_or_else(|| shape(format!("{context} is not an object")))?;
    let asset = match object.get("asset") {
        Some(Value::String(text)) => text.clone(),
        _ => return Err(shape(format!("{context} asset is missing or not a string"))),
    };
    let start = document_frame(object, "start", &context)?;
    let end = document_frame(object, "end", &context)?;
    let mark = match object.get("mark") {
        None => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(_) => return Err(shape(format!("{context} mark is not a string"))),
    };
    Ok(TimesheetCell {
        asset,
        start,
        end,
        mark,
    })
}

/// The census over one track against the clip range:
/// cells in order, every span non-empty and inside the
/// range, tiling `range_start..=range_end` exactly.
pub fn census_track(
    track: &TimesheetTrack,
    range_start: i64,
    range_end: i64,
) -> InterchangeResult<()> {
    let context = format!("exposure track {:?}", track.column);
    if track.column.is_empty() || track.column.len() > NAME_BYTES_MAX {
        return Err(shape(format!(
            "{context} column name is empty or over {NAME_BYTES_MAX} bytes"
        )));
    }
    if track.cells.is_empty() {
        return Err(InterchangeError::new(
            "INT-EXP-EMPTY",
            format!("{context} carries no cells"),
        ));
    }
    if track.cells.len() > CELLS_PER_TRACK_MAX {
        return Err(InterchangeError::new(
            "INT-EXP-TOO-MANY",
            format!(
                "{context} carries {} cells, over the {CELLS_PER_TRACK_MAX} limit",
                track.cells.len()
            ),
        ));
    }
    let mut expected_start = range_start;
    for (index, cell) in track.cells.iter().enumerate() {
        let cell_context = format!("{context} cell {index}");
        if cell.asset.is_empty() || cell.asset.len() > NAME_BYTES_MAX {
            return Err(shape(format!(
                "{cell_context} asset id is empty or over {NAME_BYTES_MAX} bytes"
            )));
        }
        if let Some(mark) = &cell.mark
            && (mark.is_empty() || mark.len() > NAME_BYTES_MAX)
        {
            return Err(shape(format!(
                "{cell_context} mark is empty or over {NAME_BYTES_MAX} bytes"
            )));
        }
        if cell.end < cell.start {
            return Err(InterchangeError::new(
                "INT-EXP-ORDER",
                format!("{cell_context} span {}..={} is empty", cell.start, cell.end),
            ));
        }
        if cell.start < range_start || cell.end > range_end {
            return Err(InterchangeError::new(
                "INT-EXP-RANGE",
                format!(
                    "{cell_context} span {}..={} leaves the clip range \
                     {range_start}..={range_end}",
                    cell.start, cell.end
                ),
            ));
        }
        if cell.start < expected_start {
            return Err(InterchangeError::new(
                "INT-EXP-OVERLAP",
                format!(
                    "{cell_context} opens at frame {}, overlapping the previous \
                     cell which covers through {}",
                    cell.start,
                    expected_start - 1
                ),
            ));
        }
        if cell.start > expected_start {
            return Err(InterchangeError::new(
                "INT-EXP-GAP",
                format!(
                    "{cell_context} opens at frame {}, leaving frame {} uncovered",
                    cell.start, expected_start
                ),
            ));
        }
        expected_start = cell.end + 1;
    }
    if expected_start != range_end + 1 {
        return Err(InterchangeError::new(
            "INT-EXP-GAP",
            format!(
                "{context} coverage ends at frame {}, leaving frame {} uncovered",
                expected_start - 1,
                expected_start
            ),
        ));
    }
    Ok(())
}

/// The census over a document's whole exposure section.
pub fn census(
    tracks: &[TimesheetTrack],
    range_start: i64,
    range_end: i64,
) -> InterchangeResult<()> {
    if tracks.len() > TRACKS_MAX {
        return Err(InterchangeError::new(
            "INT-EXP-TOO-MANY",
            format!(
                "{} exposure tracks, over the {TRACKS_MAX} limit",
                tracks.len()
            ),
        ));
    }
    for (index, track) in tracks.iter().enumerate() {
        if tracks[..index]
            .iter()
            .any(|earlier| earlier.column == track.column)
        {
            return Err(InterchangeError::new(
                "INT-EXP-DUP-COLUMN",
                format!("exposure column {:?} is used twice", track.column),
            ));
        }
        census_track(track, range_start, range_end)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip_doc() -> Value {
        serde_json::json!({
            "name": "cut-1",
            "rate": {"num": 24, "den": 1},
            "range": {"start": 0, "end": 23},
            "exposure": [
                {"column": "body", "cells": [
                    {"asset": "a", "start": 0, "end": 9},
                    {"asset": "b", "start": 10, "end": 23, "mark": "hold"}
                ]}
            ]
        })
    }

    #[test]
    fn reads_a_censused_document() {
        let sheet = timesheet_from_clip_document(&clip_doc()).expect("reads");
        assert_eq!(sheet.name, "cut-1");
        assert_eq!(sheet.duration(), 24);
        assert_eq!(sheet.tracks.len(), 1);
        assert_eq!(sheet.resolve(&sheet.tracks[0], 12), Some("b"));
    }

    #[test]
    fn a_document_without_exposure_reads_as_no_tracks() {
        let doc = serde_json::json!({
            "name": "cut-2",
            "rate": {"num": 30, "den": 1},
            "range": {"start": 5, "end": 8}
        });
        let sheet = timesheet_from_clip_document(&doc).expect("reads");
        assert!(sheet.tracks.is_empty());
        assert_eq!(sheet.duration(), 4);
    }

    #[test]
    fn a_gap_is_refused() {
        let mut doc = clip_doc();
        doc["exposure"][0]["cells"][1]["start"] = Value::from(11);
        let error = timesheet_from_clip_document(&doc).expect_err("frame 10 uncovered");
        assert_eq!(error.code, "INT-EXP-GAP");
    }

    #[test]
    fn a_float_frame_is_refused() {
        let mut doc = clip_doc();
        doc["exposure"][0]["cells"][0]["end"] = serde_json::json!(9.0);
        let error = timesheet_from_clip_document(&doc).expect_err("float frame");
        assert_eq!(error.code, "INT-EXP-SHAPE");
    }
}
