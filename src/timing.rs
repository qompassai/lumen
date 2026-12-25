//! Shot timing: the frame-accounting instruments (anime-studio
//! intake Phase 3 landing, 2026-12-25).
//!
//! Production workflow adapted from anime-studio by seeconever (MIT).
//!
//! The timing law of the production workflow, as data. A shot is a
//! list of hold spans — one drawing held for `frames` frames from
//! `from_frame` — and two legs decide whether the table is sound:
//! the arithmetic leg (spans tile the shot exactly: contiguous from
//! frame 0, sum equal to the shot's frame count) and the vocabulary
//! leg (a span carrying a role lasts as long as the hold vocabulary
//! says that gesture lasts). `shot_timing_check` (MCP) /
//! `lumen shot-timing check` (CLI) runs both legs and returns the
//! findings as data; `shot_timing_preset` expands a named canonical
//! timing (HIT_34, BLINK, TALK_THREES) into its segment table, the
//! preset numbers standing as visible constants below.
//!
//! Pure functions: no I/O, no clock, no randomness — the same input
//! yields the same report. Malformed input is refused by name
//! (`E_TIMING_*`); a well-formed table that breaks a leg is a FAIL
//! verdict in the report, not a refusal.
//!
//! Bounds (refused, never truncated): at most `MAX_SPANS` spans per
//! shot; a shot is at most `MAX_SHOT_SECONDS` seconds at the given
//! fps; every span lasts at least one frame.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Format tag of the check report this module emits.
pub const TIMING_REPORT_FORMAT: &str = "shot-timing-report/1";
/// Format tag of the preset expansion this module emits.
pub const TIMING_PRESET_FORMAT: &str = "shot-timing-preset/1";

/// Most hold spans one shot may declare.
pub const MAX_SPANS: usize = 4096;
/// Longest shot the instruments account, in seconds at the
/// request's fps (the workflow bound: 10 minutes of frames).
pub const MAX_SHOT_SECONDS: u32 = 600;

/// The hold vocabulary: role name to (min, max) frames at any fps.
/// Numbers are the workflow's, unchanged: a wind-up gathers, a smear
/// is a single transitional drawing (two at most), an impact lasts
/// one or two frames only, a freeze after a hit holds while the
/// camera may shake, and a settle lets hair and cloth stop last.
const VOCABULARY: &[(&str, u32, u32)] = &[
    ("wind-up", 6, 10),
    ("smear", 1, 2),
    ("impact", 1, 2),
    ("freeze", 4, 8),
    ("settle", 8, 14),
];

fn role_bounds(role: &str) -> Option<(u32, u32)> {
    VOCABULARY
        .iter()
        .find(|(name, _, _)| *name == role)
        .map(|(_, min, max)| (*min, *max))
}

fn vocabulary_names() -> String {
    VOCABULARY
        .iter()
        .map(|(name, _, _)| *name)
        .collect::<Vec<_>>()
        .join(", ")
}

// ---------------------------------------------------------------------------
// Requests
// ---------------------------------------------------------------------------

/// One hold span: `drawing` held for `frames` frames starting at
/// `from_frame`. `role` optionally names the span's gesture in the
/// hold vocabulary; a role-less span is plain acting and only the
/// arithmetic leg judges it.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct HoldSpan {
    /// Drawing number the span holds.
    pub drawing: u32,
    /// First frame of the span, counted from the shot's frame 0.
    pub from_frame: u32,
    /// Frames the drawing is held; at least 1.
    pub frames: u32,
    /// Vocabulary role: wind-up, smear, impact, freeze, or settle.
    pub role: Option<String>,
}

/// Request for `shot_timing_check`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ShotTimingCheckReq {
    /// Frames per second the shot is timed at; at least 1.
    pub fps: u32,
    /// The shot's total frame count; the spans must sum to it.
    pub shot_frames: u32,
    /// The shot's hold spans, in frame order.
    pub spans: Vec<HoldSpan>,
}

/// Request for `shot_timing_preset`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ShotTimingPresetReq {
    /// Preset name: HIT_34, BLINK, or TALK_THREES.
    pub name: String,
}

// ---------------------------------------------------------------------------
// Reports
// ---------------------------------------------------------------------------

/// One vocabulary finding: a role-carrying span against its bounds.
#[derive(Debug, Serialize)]
pub struct VocabularyFinding {
    /// Index of the span in the request's span list.
    pub span: usize,
    /// Drawing the span holds.
    pub drawing: u32,
    /// The span's vocabulary role.
    pub role: String,
    /// Frames the span lasts.
    pub frames: u32,
    /// Shortest lawful life for the role.
    pub min_frames: u32,
    /// Longest lawful life for the role.
    pub max_frames: u32,
    /// Whether the span's length is inside the bounds.
    pub pass: bool,
}

/// The `shot_timing_check` report: both legs, with the numbers.
#[derive(Debug, Serialize)]
pub struct TimingReport {
    /// Format tag: `shot-timing-report/1`.
    pub format: &'static str,
    /// `PASS` when both legs pass, else `FAIL`.
    pub verdict: &'static str,
    /// Frames per second, echoed from the request.
    pub fps: u32,
    /// The shot's declared frame count, echoed from the request.
    pub shot_frames: u32,
    /// Number of spans checked.
    pub span_count: usize,
    /// Sum of all span lengths.
    pub span_sum: u64,
    /// Arithmetic leg: every span starts where the previous ended.
    pub arithmetic_contiguous: bool,
    /// Arithmetic leg: the span sum equals the shot frame count.
    pub arithmetic_sum_matches: bool,
    /// Arithmetic leg verdict.
    pub arithmetic_pass: bool,
    /// One finding per role-carrying span, in span order.
    pub vocabulary: Vec<VocabularyFinding>,
    /// Vocabulary leg verdict (vacuously true with no roles).
    pub vocabulary_pass: bool,
}

/// One segment of a preset expansion.
#[derive(Debug, Serialize)]
pub struct PresetSegment {
    /// Segment role in the preset's own terms.
    pub role: &'static str,
    /// First frame of the segment within the preset.
    pub from_frame: u32,
    /// Frames the segment lasts.
    pub frames: u32,
}

/// The `shot_timing_preset` report: the named timing as a table.
#[derive(Debug, Serialize)]
pub struct PresetReport {
    /// Format tag: `shot-timing-preset/1`.
    pub format: &'static str,
    /// The preset's name, echoed from the request.
    pub name: String,
    /// Segments in order, tiling from frame 0.
    pub segments: Vec<PresetSegment>,
    /// Total frames the preset spans.
    pub total_frames: u32,
}

// ---------------------------------------------------------------------------
// Presets (the numbers are the workflow's canonical timings)
// ---------------------------------------------------------------------------

/// The canonical hit, 34 frames: gather, one smear drawing, the
/// impact itself, the freeze, then debris and settle.
pub const HIT_34_SEGMENTS: &[(&str, u32)] = &[
    ("wind-up", 8),
    ("smear", 1),
    ("impact", 2),
    ("freeze", 6),
    ("debris-settle", 17),
];

/// A blink: close, shut, open.
pub const BLINK_SEGMENTS: &[(&str, u32)] = &[("close", 2), ("shut", 2), ("open", 3)];

/// Calm talk: the three mouth states (closed / half / open), each
/// held three frames — the mouth cycle runs on threes.
pub const TALK_THREES_SEGMENTS: &[(&str, u32)] = &[("closed", 3), ("half", 3), ("open", 3)];

/// Preset names this module expands, for refusal messages.
pub const PRESET_NAMES: &[&str] = &["HIT_34", "BLINK", "TALK_THREES"];

fn preset_segments(name: &str) -> Option<&'static [(&'static str, u32)]> {
    match name {
        "HIT_34" => Some(HIT_34_SEGMENTS),
        "BLINK" => Some(BLINK_SEGMENTS),
        "TALK_THREES" => Some(TALK_THREES_SEGMENTS),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// The instruments
// ---------------------------------------------------------------------------

/// Run both timing legs over a shot's hold-span table.
///
/// # Errors
/// Refuses by name (`E_TIMING_*`) when the request itself is
/// malformed: fps of 0, more than `MAX_SPANS` spans, a shot longer
/// than `MAX_SHOT_SECONDS` at the given fps, a zero-length span, or
/// a role outside the hold vocabulary.
pub fn check_timing(req: &ShotTimingCheckReq) -> Result<TimingReport, String> {
    if req.fps == 0 {
        return Err("E_TIMING_FPS: fps must be at least 1".to_string());
    }
    if req.spans.len() > MAX_SPANS {
        return Err(format!(
            "E_TIMING_SPAN_COUNT: {} spans exceeds the {MAX_SPANS}-span bound",
            req.spans.len()
        ));
    }
    let max_frames = u64::from(req.fps) * u64::from(MAX_SHOT_SECONDS);
    if req.shot_frames == 0 || u64::from(req.shot_frames) > max_frames {
        return Err(format!(
            "E_TIMING_SHOT_FRAMES: shot_frames {} outside 1..={max_frames} \
             ({MAX_SHOT_SECONDS} s at {} fps)",
            req.shot_frames, req.fps
        ));
    }
    let mut cursor: u64 = 0;
    let mut contiguous = true;
    let mut vocabulary: Vec<VocabularyFinding> = Vec::new();
    let mut vocabulary_pass = true;
    for (index, span) in req.spans.iter().enumerate() {
        if span.frames == 0 {
            return Err(format!(
                "E_TIMING_SPAN_FRAMES: span {index} (drawing {}) lasts 0 frames; \
                 a hold lasts at least 1",
                span.drawing
            ));
        }
        if u64::from(span.from_frame) != cursor {
            contiguous = false;
        }
        cursor += u64::from(span.frames);
        if let Some(role) = &span.role {
            let (min, max) = role_bounds(role).ok_or_else(|| {
                format!(
                    "E_TIMING_ROLE: unknown role {role:?} on span {index}; \
                     vocabulary: {}",
                    vocabulary_names()
                )
            })?;
            let pass = (min..=max).contains(&span.frames);
            vocabulary_pass = vocabulary_pass && pass;
            vocabulary.push(VocabularyFinding {
                span: index,
                drawing: span.drawing,
                role: role.clone(),
                frames: span.frames,
                min_frames: min,
                max_frames: max,
                pass,
            });
        }
    }
    let sum_matches = cursor == u64::from(req.shot_frames);
    let arithmetic_pass = contiguous && sum_matches;
    Ok(TimingReport {
        format: TIMING_REPORT_FORMAT,
        verdict: if arithmetic_pass && vocabulary_pass {
            "PASS"
        } else {
            "FAIL"
        },
        fps: req.fps,
        shot_frames: req.shot_frames,
        span_count: req.spans.len(),
        span_sum: cursor,
        arithmetic_contiguous: contiguous,
        arithmetic_sum_matches: sum_matches,
        arithmetic_pass,
        vocabulary,
        vocabulary_pass,
    })
}

/// Expand a named canonical timing into its segment table.
///
/// # Errors
/// Refuses by name (`E_TIMING_PRESET`) for an unknown preset name.
pub fn timing_preset(req: &ShotTimingPresetReq) -> Result<PresetReport, String> {
    let table = preset_segments(&req.name).ok_or_else(|| {
        format!(
            "E_TIMING_PRESET: unknown preset {:?}; known presets: {}",
            req.name,
            PRESET_NAMES.join(", ")
        )
    })?;
    let mut from_frame: u32 = 0;
    let mut segments: Vec<PresetSegment> = Vec::with_capacity(table.len());
    for (role, frames) in table {
        segments.push(PresetSegment {
            role,
            from_frame,
            frames: *frames,
        });
        from_frame += frames;
    }
    Ok(PresetReport {
        format: TIMING_PRESET_FORMAT,
        name: req.name.clone(),
        segments,
        total_frames: from_frame,
    })
}
