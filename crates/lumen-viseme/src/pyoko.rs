//! The converter: pyoko IR in, a 60 Hz morph-weight
//! track out — the same shipping shape as the Rhubarb
//! route's bake (`torogao-viseme-track/1`), so a pyoko
//! line and a Rhubarb line land in the runtime as the
//! same kind of document.
//!
//! ## The conversion law (normative for `torogao-pyoko/1`)
//!
//! - Input is a pyoko `AnimationIr` document, version 1
//!   (the offline export of pyoko 0.5.0, pin `137bc0ab`):
//!   fifteen named parameters, keyframes at 100 ticks
//!   per second. Validation is total — version, rate,
//!   parameter set, tick order, finiteness, and range are
//!   all checked, and every violation is a typed `TP-`
//!   failure, never a substitution or a clamp.
//! - The IR's keyframes are a thinning of the dense
//!   100 Hz signal: pyoko's exporter keeps a keyframe
//!   wherever linear interpolation between its neighbours
//!   would otherwise exceed the export tolerance
//!   (0.012 in normalized units at the CLI default). The
//!   reconstruction is therefore **linear interpolation
//!   between keyframes**, holding the last keyframe's
//!   values past its tick to the document's end. A
//!   converted value differs from pyoko's dense signal
//!   by at most the export tolerance, by construction.
//! - Sampling is the estate's canonical 60 Hz bake law,
//!   shared with `torogao-viseme/1`: frame `f` takes the
//!   reconstructed signal at `t = f / 60` seconds; the
//!   frame count is `round(duration * 60)`; the duration
//!   is the IR document's or the caller's explicit one.
//! - Each frame's channel weights are the mapping
//!   table's (`torogao-pyoko-map/1`) weighted sum over
//!   the reconstructed parameters. In `/1` every
//!   non-zero weight is 1.0, so carried channels are
//!   exact carries of their source parameters.
//! - Emission mirrors the bake: `stepped` scalar keys, a
//!   key at frame 0 and wherever a channel's value
//!   changes; a channel that is zero on every frame gets
//!   no track. Parameters the table ledgers as unmapped
//!   are counted and named in the conversion report —
//!   never dropped silently.
//! - Same IR in, byte-identical track out.

use crate::bake::{ChannelTrack, GroupDocument, ProvenanceDocument, ScalarKey, TrackDocument};
use crate::cue::TIMELINE_SECONDS_MAX;
use crate::error::{VisemeError, VisemeResult};
use crate::pyoko_map::{PYOKO_CHANNELS, PYOKO_PARAMETERS, PyokoMap};
use serde::Deserialize;

/// The IR document version this converter reads.
const IR_VERSION: u32 = 1;

/// The IR tick rate this converter reads.
const IR_TICKS_PER_SECOND: u32 = 100;

/// Most frames a conversion may produce: the timeline
/// limit at 60 Hz (shared with the bake).
const FRAMES_MAX: u32 = 2_160_000;

/// Slack on the parameter range check: pyoko clamps its
/// unit parameters to [0, 1] itself, so anything beyond
/// a hair past the bound is doctored input, not signal.
const RANGE_SLACK: f64 = 1e-6;

/// A parsed, validated pyoko IR document. Keyframe
/// values are stored resolved into canonical parameter
/// order (`PYOKO_PARAMETERS`), whatever order the
/// document named them in.
#[derive(Debug, Clone, PartialEq)]
pub struct IrDocument {
    source_seconds: f64,
    duration_seconds: f64,
    /// (tick, values in canonical parameter order).
    keyframes: Vec<(u64, Vec<f64>)>,
}

#[derive(Deserialize)]
struct IrFile {
    version: u32,
    ticks_per_second: u32,
    source_seconds: f64,
    duration_seconds: f64,
    parameters: Vec<String>,
    keyframes: Vec<IrKeyframe>,
}

#[derive(Deserialize)]
struct IrKeyframe {
    tick: u64,
    values: Vec<f64>,
}

/// The lower bound of a parameter's legal range:
/// head pitch/yaw are signed, the rest are unit values
/// (mirrors pyoko's `Parameter::min`).
fn parameter_min(name: &str) -> f64 {
    match name {
        "head_pitch" | "head_yaw" => -1.0,
        _ => 0.0,
    }
}

/// Parses and validates an IR document. Every law is
/// checked; nothing is repaired or defaulted.
pub fn parse_ir(bytes: &[u8]) -> VisemeResult<IrDocument> {
    let file: IrFile = serde_json::from_slice(bytes).map_err(|err| {
        VisemeError::new(
            "TP-IR-MALFORMED",
            format!("IR document does not parse: {err}"),
        )
    })?;
    validate_ir(&file)?;
    // Resolve the document's parameter order onto the
    // canonical order once; the rest of the converter
    // reads canonical indices only.
    let order: Vec<usize> = PYOKO_PARAMETERS
        .iter()
        .map(|name| {
            file.parameters
                .iter()
                .position(|candidate| candidate == name)
                .expect("validated: every canonical parameter is present")
        })
        .collect();
    let keyframes = file
        .keyframes
        .iter()
        .map(|keyframe| {
            (
                keyframe.tick,
                order.iter().map(|&index| keyframe.values[index]).collect(),
            )
        })
        .collect();
    Ok(IrDocument {
        source_seconds: file.source_seconds,
        duration_seconds: file.duration_seconds,
        keyframes,
    })
}

fn validate_ir(file: &IrFile) -> VisemeResult<()> {
    if file.version != IR_VERSION {
        return Err(VisemeError::new(
            "TP-IR-UNSUPPORTED-VERSION",
            format!("IR version {} is not {IR_VERSION}", file.version),
        ));
    }
    if file.ticks_per_second != IR_TICKS_PER_SECOND {
        return Err(VisemeError::new(
            "TP-IR-UNSUPPORTED-RATE",
            format!(
                "IR tick rate {} is not {IR_TICKS_PER_SECOND}",
                file.ticks_per_second
            ),
        ));
    }
    if !file.source_seconds.is_finite() || file.source_seconds < 0.0 {
        return Err(VisemeError::new(
            "TP-IR-MALFORMED",
            format!(
                "source_seconds {} is not a finite non-negative time",
                file.source_seconds
            ),
        ));
    }
    if !file.duration_seconds.is_finite()
        || file.duration_seconds <= 0.0
        || file.duration_seconds > TIMELINE_SECONDS_MAX
    {
        return Err(VisemeError::new(
            "TP-IR-MALFORMED",
            format!(
                "duration_seconds {} is not a finite time in (0, {TIMELINE_SECONDS_MAX}]",
                file.duration_seconds
            ),
        ));
    }
    if file.parameters.len() != PYOKO_PARAMETERS.len() {
        return Err(VisemeError::new(
            "TP-IR-MALFORMED",
            format!(
                "IR names {} parameters, expected {}",
                file.parameters.len(),
                PYOKO_PARAMETERS.len()
            ),
        ));
    }
    for name in &file.parameters {
        if !PYOKO_PARAMETERS.contains(&name.as_str()) {
            return Err(VisemeError::new(
                "TP-IR-UNMAPPED-PARAMETER",
                format!("parameter {name:?} is not one of pyoko's canonical fifteen"),
            ));
        }
    }
    for name in PYOKO_PARAMETERS {
        if !file.parameters.iter().any(|candidate| candidate == name) {
            return Err(VisemeError::new(
                "TP-IR-MALFORMED",
                format!("canonical parameter {name:?} is missing from the IR"),
            ));
        }
    }
    if file.keyframes.is_empty() {
        return Err(VisemeError::new(
            "TP-IR-MALFORMED",
            "IR carries no keyframes",
        ));
    }
    let last_tick_max = (file.duration_seconds * f64::from(IR_TICKS_PER_SECOND)).round() as u64;
    let mut previous: Option<u64> = None;
    for keyframe in &file.keyframes {
        if keyframe.values.len() != PYOKO_PARAMETERS.len() {
            return Err(VisemeError::new(
                "TP-IR-MALFORMED",
                format!(
                    "keyframe at tick {} carries {} values, expected {}",
                    keyframe.tick,
                    keyframe.values.len(),
                    PYOKO_PARAMETERS.len()
                ),
            ));
        }
        match previous {
            None if keyframe.tick != 0 => {
                return Err(VisemeError::new(
                    "TP-IR-MALFORMED",
                    format!("first keyframe is at tick {}, not tick 0", keyframe.tick),
                ));
            }
            Some(prev) if keyframe.tick <= prev => {
                return Err(VisemeError::new(
                    "TP-IR-MALFORMED",
                    format!(
                        "keyframe ticks are not strictly increasing: {prev} then {}",
                        keyframe.tick
                    ),
                ));
            }
            _ => {}
        }
        if keyframe.tick > last_tick_max {
            return Err(VisemeError::new(
                "TP-IR-MALFORMED",
                format!(
                    "keyframe tick {} lies past the document duration ({} ticks)",
                    keyframe.tick, last_tick_max
                ),
            ));
        }
        for (index, value) in keyframe.values.iter().enumerate() {
            let name = &file.parameters[index];
            if !value.is_finite() {
                return Err(VisemeError::new(
                    "TP-IR-NONFINITE",
                    format!(
                        "parameter {name:?} at tick {} is {value}, not a finite value",
                        keyframe.tick
                    ),
                ));
            }
            let min = parameter_min(name);
            if *value < min - RANGE_SLACK || *value > 1.0 + RANGE_SLACK {
                return Err(VisemeError::new(
                    "TP-IR-OUT-OF-RANGE",
                    format!(
                        "parameter {name:?} at tick {} is {value}, outside [{min}, 1]",
                        keyframe.tick
                    ),
                ));
            }
        }
        previous = Some(keyframe.tick);
    }
    Ok(())
}

impl IrDocument {
    /// The source audio's duration, as the IR states it.
    pub fn source_seconds(&self) -> f64 {
        self.source_seconds
    }

    /// The IR document's own duration (source plus the
    /// exporter's tail).
    pub fn duration_seconds(&self) -> f64 {
        self.duration_seconds
    }

    /// Keyframes carried by the document.
    pub fn keyframes(&self) -> usize {
        self.keyframes.len()
    }

    /// The reconstructed dense signal at `tick_f` (a
    /// fractional 100 Hz tick position): linear
    /// interpolation between the bracketing keyframes,
    /// holding the last keyframe's values past its tick.
    /// Values are in canonical parameter order.
    fn sample(&self, tick_f: f64) -> Vec<f64> {
        let frames = &self.keyframes;
        if tick_f <= 0.0 {
            return frames[0].1.clone();
        }
        // Keyframes are strictly increasing (validated):
        // find the last one at or before tick_f.
        let index = frames.partition_point(|(tick, _)| (*tick as f64) <= tick_f) - 1;
        let (tick_a, values_a) = &frames[index];
        if index + 1 == frames.len() || tick_f <= *tick_a as f64 {
            return values_a.clone();
        }
        let (tick_b, values_b) = &frames[index + 1];
        let mix = (tick_f - *tick_a as f64) / (*tick_b - *tick_a) as f64;
        values_a
            .iter()
            .zip(values_b.iter())
            .map(|(a, b)| a + (b - a) * mix)
            .collect()
    }
}

/// What a conversion did, in numbers — including the
/// parameters that were *not* carried, by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConvertReport {
    /// Keyframes consumed from the IR.
    pub keyframes_in: usize,
    /// Frames in the converted track.
    pub frames: u32,
    /// Channel tracks emitted.
    pub tracks_emitted: usize,
    /// Parameters with no governed home (from the map's
    /// ledger), named in canonical order.
    pub parameters_unmapped: Vec<String>,
}

/// A converted track: the canonical JSON document plus
/// the report of how it was made.
#[derive(Debug, Clone, PartialEq)]
pub struct ConvertedTrack {
    /// Frames in the track (also stated in the document).
    pub frames: u32,
    /// The conversion's counts.
    pub report: ConvertReport,
    json: String,
}

impl ConvertedTrack {
    /// The canonical JSON document. Byte-identical for
    /// identical inputs, by the same serialization law
    /// as the bake.
    pub fn to_json(&self) -> &str {
        &self.json
    }
}

fn frame_of(seconds: f64, frames: u32) -> u32 {
    debug_assert!(seconds.is_finite() && seconds >= 0.0);
    let rounded = (seconds * 60.0).round();
    if rounded <= 0.0 {
        0
    } else if rounded >= f64::from(frames) {
        frames
    } else {
        rounded as u32
    }
}

fn check_duration(duration_seconds: f64) -> VisemeResult<()> {
    if !duration_seconds.is_finite() || duration_seconds <= 0.0 {
        return Err(VisemeError::new(
            "TP-DURATION-INVALID",
            format!("duration {duration_seconds}s is not a positive finite time"),
        ));
    }
    if duration_seconds > TIMELINE_SECONDS_MAX {
        return Err(VisemeError::new(
            "TP-DURATION-INVALID",
            format!(
                "duration {duration_seconds}s exceeds the timeline limit {TIMELINE_SECONDS_MAX}s"
            ),
        ));
    }
    Ok(())
}

/// Converts a validated IR document into a 60 Hz track
/// document. `source_sha256` is the hex SHA-256 of the
/// IR file the document came from, carried into the
/// track's provenance (motion-clip spec §6).
/// `duration_seconds` is the caller's explicit duration
/// when known; absent one, the IR document's own
/// duration is used.
pub fn convert(
    ir: &IrDocument,
    map: &PyokoMap,
    source_sha256: &str,
    duration_seconds: Option<f64>,
) -> VisemeResult<ConvertedTrack> {
    let duration = duration_seconds.unwrap_or(ir.duration_seconds);
    check_duration(duration)?;
    let frames = frame_of(duration, FRAMES_MAX);
    if frames == 0 {
        return Err(VisemeError::new(
            "TP-DURATION-INVALID",
            format!("duration {duration}s rounds to zero frames at 60 Hz"),
        ));
    }

    // Sample the reconstructed signal once per frame,
    // then resolve every channel off the sampled grid.
    let mut samples: Vec<Vec<f64>> = Vec::with_capacity(frames as usize);
    for frame in 0..frames {
        let tick_f = f64::from(frame) * f64::from(IR_TICKS_PER_SECOND) / 60.0;
        samples.push(ir.sample(tick_f));
    }
    let mut grid: Vec<Vec<f64>> = Vec::with_capacity(PYOKO_CHANNELS.len());
    for channel_index in 0..PYOKO_CHANNELS.len() {
        let mut column = Vec::with_capacity(frames as usize);
        for values in &samples {
            let mut total = 0.0f64;
            for (parameter_index, value) in values.iter().enumerate() {
                total += map.weights(parameter_index)[channel_index] * value;
            }
            column.push(total);
        }
        grid.push(column);
    }

    let mut tracks: Vec<ChannelTrack> = Vec::new();
    for (channel_index, channel) in PYOKO_CHANNELS.into_iter().enumerate() {
        let mut keys: Vec<ScalarKey> = Vec::new();
        let mut previous: Option<f64> = None;
        for (frame, value) in grid[channel_index].iter().enumerate() {
            if previous != Some(*value) {
                keys.push(ScalarKey {
                    frame: frame as u32,
                    value: *value,
                    interpolation: "stepped",
                });
                previous = Some(*value);
            }
        }
        if keys.iter().any(|key| key.value != 0.0) {
            tracks.push(ChannelTrack { channel, keys });
        }
    }

    let report = ConvertReport {
        keyframes_in: ir.keyframes(),
        frames,
        tracks_emitted: tracks.len(),
        parameters_unmapped: map.unmapped().to_vec(),
    };
    let document = TrackDocument {
        format: crate::bake::TRACK_FORMAT,
        frames,
        group: GroupDocument {
            kind: "face",
            tracks,
        },
        provenance: ProvenanceDocument {
            group: "face",
            source_class: "converted",
            converter: crate::PYOKO_CONVERTER_ID,
            converter_version: crate::PYOKO_CONVERTER_VERSION,
            source_sha256: source_sha256.to_string(),
        },
    };
    let mut json = serde_json::to_string_pretty(&document).map_err(|err| {
        VisemeError::new(
            "TP-CONVERT-FAILED",
            format!("track serialization failed: {err}"),
        )
    })?;
    json.push('\n');
    Ok(ConvertedTrack {
        frames,
        report,
        json,
    })
}

#[cfg(test)]
mod tests {
    use super::{convert, parse_ir};
    use crate::pyoko_map::PyokoMap;

    fn ir_json(keyframes: &str) -> Vec<u8> {
        format!(
            "{{\"version\":1,\"ticks_per_second\":100,\"source_seconds\":1.0,\
             \"duration_seconds\":1.0,\"parameters\":[\"jaw_open\",\"lip_seal\",\"a\",\"i\",\"u\",\
             \"e\",\"o\",\"smile\",\"brow_raise\",\"brow_furrow\",\"blink\",\"breath\",\
             \"head_pitch\",\"head_yaw\",\"eye_wide\"],\"keyframes\":[{keyframes}]}}"
        )
        .into_bytes()
    }

    fn keyframe(tick: u64, a: f64) -> String {
        // Only `a` (canonical index 2) is non-zero.
        let mut values = [0.0f64; 15];
        values[2] = a;
        let rendered: Vec<String> = values.iter().map(|v| v.to_string()).collect();
        format!("{{\"tick\":{tick},\"values\":[{}]}}", rendered.join(","))
    }

    #[test]
    fn linear_reconstruction_is_the_law() {
        // `a` ramps 0 -> 1 over one second; at 60 Hz
        // frame 30 (t = 0.5) Fac_Mth_Aa must read 0.5.
        let bytes = ir_json(&format!("{},{}", keyframe(0, 0.0), keyframe(100, 1.0)));
        let ir = parse_ir(&bytes).expect("IR parses");
        let track = convert(&ir, &PyokoMap::load().expect("map"), "ab12", None).expect("convert");
        assert_eq!(track.frames, 60);
        let parsed: serde_json::Value =
            serde_json::from_str(track.to_json()).expect("track parses");
        let tracks = &parsed["group"]["tracks"];
        assert_eq!(tracks.as_array().map(Vec::len), Some(1));
        assert_eq!(tracks[0]["channel"], "Fac_Mth_Aa");
        let keys = tracks[0]["keys"].as_array().expect("keys");
        let at_30 = keys
            .iter()
            .find(|key| key["frame"] == 30)
            .expect("key at 30");
        assert!((at_30["value"].as_f64().expect("value") - 0.5).abs() < 1e-9);
        assert_eq!(parsed["provenance"]["converter"], "torogao-pyoko/1");
    }

    #[test]
    fn convert_is_byte_identical_across_runs() {
        let bytes = ir_json(&format!("{},{}", keyframe(0, 0.25), keyframe(100, 0.75)));
        let ir = parse_ir(&bytes).expect("IR parses");
        let map = PyokoMap::load().expect("map");
        let first = convert(&ir, &map, "ab12", None).expect("convert");
        let second = convert(&ir, &map, "ab12", None).expect("convert");
        assert_eq!(first.to_json(), second.to_json());
        assert_eq!(first.report.parameters_unmapped.len(), 6);
    }

    #[test]
    fn out_of_range_value_is_refused() {
        // Planted control: a doctored 1.7 in a unit
        // parameter is a typed refusal, never a clamp.
        let bytes = ir_json(&keyframe(0, 1.7));
        let err = parse_ir(&bytes).expect_err("1.7 must refuse");
        assert_eq!(err.code(), "TP-IR-OUT-OF-RANGE");
    }

    #[test]
    fn unknown_parameter_is_refused_by_name() {
        let text = String::from_utf8(ir_json(&keyframe(0, 0.5))).expect("utf8");
        let bytes = text.replace("\"smile\"", "\"smirk\"").into_bytes();
        let err = parse_ir(&bytes).expect_err("smirk must refuse");
        assert_eq!(err.code(), "TP-IR-UNMAPPED-PARAMETER");
    }

    #[test]
    fn unsorted_ticks_are_refused() {
        let bytes = ir_json(&format!("{},{}", keyframe(50, 0.5), keyframe(50, 0.6)));
        let err = parse_ir(&bytes).expect_err("first tick 50 must refuse");
        assert_eq!(err.code(), "TP-IR-MALFORMED");
    }
}
