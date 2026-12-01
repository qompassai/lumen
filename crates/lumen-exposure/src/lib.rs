//! The exposure-sheet track model (OpenToonz adaptation,
//! Item 1; Owner ruling 2026-12-01).
//!
//! An exposure track is the discrete half of a motion clip:
//! where continuous channels carry curves, an exposure track
//! carries *cells* — an asset id exposed over an inclusive
//! frame span (its hold). A scene's columns are tracks; each
//! track tiles its clip's frame range exactly, so at every
//! frame precisely one asset per column is exposed. Timing is
//! data: a hold is a first-class cell, not an interpolation
//! accident.
//!
//! This crate is the shared core for the mechanism. It is
//! deliberately self-contained — it knows the track model,
//! the freeze census, per-frame resolution, and how the
//! tracks ride inside a motion-clip document as its
//! `exposure` section — and it depends on neither engine.
//! lumen bundles it through `lumen-engine`; torogao bundles
//! it through its own clip core; each app stands alone.
//!
//! The census is the freeze-time gate: a track whose cells
//! leave a frame uncovered (a gap), cover a frame twice (an
//! overlap), leave the clip range, or arrive out of order is
//! a typed refusal carrying the clip format's `TG-CLIP-*`
//! vocabulary. Nothing is repaired or clamped here.

#![forbid(unsafe_code)]

use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Maximum exposure tracks in one clip document.
pub const EXPOSURE_TRACKS_MAX: usize = 64;
/// Maximum cells in one exposure track.
pub const CELLS_PER_TRACK_MAX: usize = 36_000;
/// Maximum column / asset / mark length, in bytes (the clip
/// format's name bound).
pub const NAME_BYTES_MAX: usize = 128;

/// One cell of an exposure track: `asset` is exposed on every
/// frame in `start..=end`. `mark` is the optional cell mark
/// (the xsheet's annotation column: "hold", "note", …).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExposureCell {
    /// The exposed asset id.
    pub asset: String,
    /// First frame of the hold (inclusive).
    pub start: i64,
    /// Last frame of the hold (inclusive).
    pub end: i64,
    /// The cell mark, when the cell carries one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mark: Option<String>,
}

/// One exposure track: a named column of cells tiling the
/// clip range in order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExposureTrack {
    /// The column name (a level/object column of the sheet).
    pub column: String,
    /// Cells in frame order, tiling the clip range exactly.
    pub cells: Vec<ExposureCell>,
}

/// A typed refusal from the exposure census: a stable
/// `TG-CLIP-` code plus a human message, in the clip format's
/// vocabulary so a host validator can carry it through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExposureError {
    code: &'static str,
    message: String,
}

impl ExposureError {
    fn new(code: &'static str, message: impl Into<String>) -> ExposureError {
        ExposureError {
            code,
            message: message.into(),
        }
    }

    /// The stable machine-readable code (for example
    /// `TG-CLIP-EXPOSURE-GAP`).
    pub fn code(&self) -> &'static str {
        self.code
    }

    /// The human-readable explanation.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for ExposureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ExposureError {}

/// The result type every exposure operation returns.
pub type ExposureResult<T> = Result<T, ExposureError>;

/// The census over one track against a clip range: cells in
/// order, every span non-empty and inside the range, and the
/// spans tiling `range_start..=range_end` exactly — the first
/// cell opens at `range_start`, each next cell opens the
/// frame after its predecessor closes, and the last cell
/// closes at `range_end`.
pub fn census_track(track: &ExposureTrack, range_start: i64, range_end: i64) -> ExposureResult<()> {
    let context = format!("exposure track {:?}", track.column);
    if track.column.is_empty() || track.column.len() > NAME_BYTES_MAX {
        return Err(ExposureError::new(
            "TG-CLIP-EXPOSURE-SHAPE",
            format!("{context} column name is empty or over {NAME_BYTES_MAX} bytes"),
        ));
    }
    if track.cells.is_empty() {
        return Err(ExposureError::new(
            "TG-CLIP-EXPOSURE-EMPTY",
            format!("{context} carries no cells"),
        ));
    }
    if track.cells.len() > CELLS_PER_TRACK_MAX {
        return Err(ExposureError::new(
            "TG-CLIP-EXPOSURE-TOO-MANY",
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
            return Err(ExposureError::new(
                "TG-CLIP-EXPOSURE-SHAPE",
                format!("{cell_context} asset id is empty or over {NAME_BYTES_MAX} bytes"),
            ));
        }
        if let Some(mark) = &cell.mark
            && (mark.is_empty() || mark.len() > NAME_BYTES_MAX)
        {
            return Err(ExposureError::new(
                "TG-CLIP-EXPOSURE-SHAPE",
                format!("{cell_context} mark is empty or over {NAME_BYTES_MAX} bytes"),
            ));
        }
        if cell.end < cell.start {
            return Err(ExposureError::new(
                "TG-CLIP-EXPOSURE-ORDER",
                format!("{cell_context} span {}..={} is empty", cell.start, cell.end),
            ));
        }
        if cell.start < range_start || cell.end > range_end {
            return Err(ExposureError::new(
                "TG-CLIP-EXPOSURE-RANGE",
                format!(
                    "{cell_context} span {}..={} leaves the clip range \
                     {range_start}..={range_end}",
                    cell.start, cell.end
                ),
            ));
        }
        if cell.start < expected_start {
            return Err(ExposureError::new(
                "TG-CLIP-EXPOSURE-OVERLAP",
                format!(
                    "{cell_context} opens at frame {}, overlapping the previous \
                     cell which covers through {}",
                    cell.start,
                    expected_start - 1
                ),
            ));
        }
        if cell.start > expected_start {
            return Err(ExposureError::new(
                "TG-CLIP-EXPOSURE-GAP",
                format!(
                    "{cell_context} opens at frame {}, leaving frame {} uncovered",
                    cell.start, expected_start
                ),
            ));
        }
        expected_start = cell.end + 1;
    }
    if expected_start != range_end + 1 {
        return Err(ExposureError::new(
            "TG-CLIP-EXPOSURE-GAP",
            format!(
                "{context} coverage ends at frame {}, leaving frame {} uncovered",
                expected_start - 1,
                expected_start
            ),
        ));
    }
    Ok(())
}

/// The census over a document's whole exposure section: the
/// track count bound, no duplicate columns, and every track
/// censused against the clip range.
pub fn census(tracks: &[ExposureTrack], range_start: i64, range_end: i64) -> ExposureResult<()> {
    if tracks.len() > EXPOSURE_TRACKS_MAX {
        return Err(ExposureError::new(
            "TG-CLIP-EXPOSURE-TOO-MANY",
            format!(
                "{} exposure tracks, over the {EXPOSURE_TRACKS_MAX} limit",
                tracks.len()
            ),
        ));
    }
    for (index, track) in tracks.iter().enumerate() {
        if tracks[..index]
            .iter()
            .any(|earlier| earlier.column == track.column)
        {
            return Err(ExposureError::new(
                "TG-CLIP-EXPOSURE-DUP-COLUMN",
                format!("exposure column {:?} is used twice", track.column),
            ));
        }
        census_track(track, range_start, range_end)?;
    }
    Ok(())
}

/// The asset a track exposes at `frame`, or `None` when the
/// frame is outside the track's coverage (a censused track
/// covers its whole clip range, so `None` means the frame is
/// outside that range).
pub fn resolve(track: &ExposureTrack, frame: i64) -> Option<&str> {
    // Cells tile in order; the covering cell is the last one
    // whose start is at or before the frame.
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

/// Reads and censuses the `exposure` section of a motion-clip
/// document against its clip range. A document with no
/// `exposure` field carries no tracks — the section is
/// optional and its absence is not an error.
pub fn tracks_from_document(
    doc: &Value,
    range_start: i64,
    range_end: i64,
) -> ExposureResult<Vec<ExposureTrack>> {
    let Some(section) = doc.get("exposure") else {
        return Ok(Vec::new());
    };
    let raw_tracks = section
        .as_array()
        .ok_or_else(|| ExposureError::new("TG-CLIP-EXPOSURE-SHAPE", "exposure is not an array"))?;
    let mut tracks = Vec::with_capacity(raw_tracks.len());
    for (index, raw_track) in raw_tracks.iter().enumerate() {
        tracks.push(track_from_value(raw_track, index)?);
    }
    census(&tracks, range_start, range_end)?;
    Ok(tracks)
}

fn track_from_value(raw: &Value, index: usize) -> ExposureResult<ExposureTrack> {
    let context = format!("exposure track {index}");
    let object = raw.as_object().ok_or_else(|| {
        ExposureError::new(
            "TG-CLIP-EXPOSURE-SHAPE",
            format!("{context} is not an object"),
        )
    })?;
    let column = match object.get("column") {
        Some(Value::String(text)) => text.clone(),
        _ => {
            return Err(ExposureError::new(
                "TG-CLIP-EXPOSURE-SHAPE",
                format!("{context} column is missing or not a string"),
            ));
        }
    };
    let raw_cells = match object.get("cells") {
        Some(Value::Array(items)) => items,
        _ => {
            return Err(ExposureError::new(
                "TG-CLIP-EXPOSURE-SHAPE",
                format!("{context} cells is missing or not an array"),
            ));
        }
    };
    let mut cells = Vec::with_capacity(raw_cells.len());
    for (cell_index, raw_cell) in raw_cells.iter().enumerate() {
        cells.push(cell_from_value(raw_cell, &context, cell_index)?);
    }
    Ok(ExposureTrack { column, cells })
}

fn cell_from_value(raw: &Value, track_context: &str, index: usize) -> ExposureResult<ExposureCell> {
    let context = format!("{track_context} cell {index}");
    let object = raw.as_object().ok_or_else(|| {
        ExposureError::new(
            "TG-CLIP-EXPOSURE-SHAPE",
            format!("{context} is not an object"),
        )
    })?;
    let asset = match object.get("asset") {
        Some(Value::String(text)) => text.clone(),
        _ => {
            return Err(ExposureError::new(
                "TG-CLIP-EXPOSURE-SHAPE",
                format!("{context} asset is missing or not a string"),
            ));
        }
    };
    let start = document_frame(object, "start", &context)?;
    let end = document_frame(object, "end", &context)?;
    let mark = match object.get("mark") {
        None => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(_) => {
            return Err(ExposureError::new(
                "TG-CLIP-EXPOSURE-SHAPE",
                format!("{context} mark is not a string"),
            ));
        }
    };
    Ok(ExposureCell {
        asset,
        start,
        end,
        mark,
    })
}

/// Reads an integer frame from a document object. A float
/// frame — even an integral one — is refused: time is integer
/// frames, the clip format's founding rule.
fn document_frame(
    object: &serde_json::Map<String, Value>,
    field: &str,
    context: &str,
) -> ExposureResult<i64> {
    match object.get(field) {
        Some(value) => {
            if let Some(frame) = value.as_i64() {
                Ok(frame)
            } else if let Some(frame) = value.as_u64() {
                i64::try_from(frame).map_err(|_| {
                    ExposureError::new(
                        "TG-CLIP-EXPOSURE-SHAPE",
                        format!("{context} {field} exceeds the integer frame range"),
                    )
                })
            } else {
                Err(ExposureError::new(
                    "TG-CLIP-EXPOSURE-SHAPE",
                    format!("{context} {field} is not an integer frame"),
                ))
            }
        }
        None => Err(ExposureError::new(
            "TG-CLIP-EXPOSURE-SHAPE",
            format!("{context} {field} is missing"),
        )),
    }
}

/// The document-section form of a track set: the value a host
/// writes under the document's `exposure` field. Keys are
/// emitted in the format's alphabetical habit; the host's
/// canonical writer decides the final byte order regardless.
pub fn tracks_to_value(tracks: &[ExposureTrack]) -> Value {
    let raw_tracks: Vec<Value> = tracks
        .iter()
        .map(|track| {
            let raw_cells: Vec<Value> = track
                .cells
                .iter()
                .map(|cell| {
                    let mut object = serde_json::Map::new();
                    object.insert("asset".to_string(), Value::String(cell.asset.clone()));
                    object.insert("end".to_string(), Value::from(cell.end));
                    if let Some(mark) = &cell.mark {
                        object.insert("mark".to_string(), Value::String(mark.clone()));
                    }
                    object.insert("start".to_string(), Value::from(cell.start));
                    Value::Object(object)
                })
                .collect();
            let mut object = serde_json::Map::new();
            object.insert("cells".to_string(), Value::Array(raw_cells));
            object.insert("column".to_string(), Value::String(track.column.clone()));
            Value::Object(object)
        })
        .collect();
    Value::Array(raw_tracks)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(asset: &str, start: i64, end: i64) -> ExposureCell {
        ExposureCell {
            asset: asset.to_string(),
            start,
            end,
            mark: None,
        }
    }

    fn track() -> ExposureTrack {
        ExposureTrack {
            column: "body".to_string(),
            cells: vec![cell("a", 0, 9), cell("b", 10, 24)],
        }
    }

    #[test]
    fn census_accepts_an_exact_tiling() {
        census_track(&track(), 0, 24).expect("tiles exactly");
        census(&[track()], 0, 24).expect("section censuses");
    }

    #[test]
    fn census_refuses_a_gap() {
        let mut bad = track();
        bad.cells[1].start = 11;
        let error = census_track(&bad, 0, 24).expect_err("frame 10 is uncovered");
        assert_eq!(error.code(), "TG-CLIP-EXPOSURE-GAP");
    }

    #[test]
    fn census_refuses_an_overlap() {
        let mut bad = track();
        bad.cells[1].start = 9;
        let error = census_track(&bad, 0, 24).expect_err("frame 9 is covered twice");
        assert_eq!(error.code(), "TG-CLIP-EXPOSURE-OVERLAP");
    }

    #[test]
    fn census_refuses_a_short_tail() {
        let mut bad = track();
        bad.cells[1].end = 23;
        let error = census_track(&bad, 0, 24).expect_err("frame 24 is uncovered");
        assert_eq!(error.code(), "TG-CLIP-EXPOSURE-GAP");
    }

    #[test]
    fn census_refuses_duplicate_columns() {
        let error = census(&[track(), track()], 0, 24).expect_err("column used twice");
        assert_eq!(error.code(), "TG-CLIP-EXPOSURE-DUP-COLUMN");
    }

    #[test]
    fn resolve_reads_the_covering_cell() {
        let track = track();
        assert_eq!(resolve(&track, 0), Some("a"));
        assert_eq!(resolve(&track, 9), Some("a"));
        assert_eq!(resolve(&track, 10), Some("b"));
        assert_eq!(resolve(&track, 24), Some("b"));
        assert_eq!(resolve(&track, 25), None);
        assert_eq!(resolve(&track, -1), None);
    }

    #[test]
    fn document_round_trip_preserves_tracks() {
        let tracks = vec![track()];
        let doc = serde_json::json!({"exposure": tracks_to_value(&tracks)});
        let read = tracks_from_document(&doc, 0, 24).expect("reads back");
        assert_eq!(read, tracks);
        let empty = tracks_from_document(&serde_json::json!({}), 0, 24).expect("no section");
        assert!(empty.is_empty());
    }
}
