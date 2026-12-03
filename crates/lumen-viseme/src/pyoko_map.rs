//! The pyoko→morph mapping table: `torogao-pyoko-map/1`.
//!
//! The table is data, not code: `data/pyoko-map-1.json`,
//! embedded in the crate and parsed at load. It assigns
//! every one of pyoko's fifteen canonical parameters a
//! weight for every Fac_ channel the converter emits —
//! all fifteen parameters, all nine channels, every cell
//! explicit. A row or cell missing from the data is a
//! load-time failure (`TP-MAP-INVALID`), never a silent
//! zero: the zeros in the shipped table are authored
//! zeros, and every parameter whose row is all zeros is
//! named in the table's `unmapped` ledger with the reason
//! it has no governed home. Amending a weight amends the
//! data file and bumps the map id; code never changes
//! for a retune.
//!
//! The converter's law is *carriage, not retargeting*:
//! every non-zero weight in `/1` is 1.0, so a carried
//! channel reproduces its source parameter exactly (up
//! to the bake's sampling law). Judgement mappings —
//! smile onto the lip corners, jaw onto the panel — are
//! retargeting, and live in the pyoko profile
//! (`data/pyoko-fac-profile-1.json`), not here.

use crate::error::{VisemeError, VisemeResult};
use serde::Deserialize;
use std::collections::BTreeMap;

/// pyoko's canonical parameters, in the upstream order
/// (`Parameter::NAMES` in pyoko 0.5.0): the order the IR
/// document's `parameters` array names and the order
/// each keyframe's `values` align to once resolved by
/// name.
pub const PYOKO_PARAMETERS: [&str; 15] = [
    "jaw_open",
    "lip_seal",
    "a",
    "i",
    "u",
    "e",
    "o",
    "smile",
    "brow_raise",
    "brow_furrow",
    "blink",
    "breath",
    "head_pitch",
    "head_yaw",
    "eye_wide",
];

/// The Fac_ channels the converter emits, alphabetical —
/// the order the converted track emits and the order
/// each mapping row's weights align to. A subset of the
/// governed `mmd-profile/1` vocabulary: the channels a
/// pyoko parameter carries onto by name.
pub const PYOKO_CHANNELS: [&str; 9] = [
    "Fac_Ebr_Angry",
    "Fac_Ebr_Up",
    "Fac_Eye_Close",
    "Fac_Eye_MidUp",
    "Fac_Mth_Aa",
    "Fac_Mth_Ee",
    "Fac_Mth_Ii",
    "Fac_Mth_Oo",
    "Fac_Mth_Uu",
];

/// The mapping table's id.
pub const PYOKO_MAP_ID: &str = "torogao-pyoko-map/1";

/// The shipped mapping data, embedded verbatim.
pub const PYOKO_MAP_JSON: &str = include_str!("../data/pyoko-map-1.json");

/// Hex SHA-256 of the canonical `torogao-pyoko-map/1`
/// data. The test suite asserts the embedded copy hashes
/// to this constant, so an edit to the data without a
/// deliberate constant update fails the suite.
pub const PYOKO_MAP_JSON_SHA256: &str =
    "f7988955b58e3f7753dbce15d3bfaf12dce8724ae63a67c2ce2ccb67ab2540c0";

#[derive(Deserialize)]
struct MapFile {
    channels: Vec<String>,
    id: String,
    parameters: BTreeMap<String, Vec<f64>>,
    unmapped: Vec<UnmappedEntry>,
}

#[derive(Deserialize)]
struct UnmappedEntry {
    parameter: String,
    reason: String,
}

/// A validated mapping table: one weight row per pyoko
/// parameter, each row aligned to `PYOKO_CHANNELS`, plus
/// the ledger of parameters with no governed home.
#[derive(Debug, Clone, PartialEq)]
pub struct PyokoMap {
    rows: Vec<Vec<f64>>,
    unmapped: Vec<String>,
}

impl PyokoMap {
    /// Loads and validates the shipped table.
    pub fn load() -> VisemeResult<PyokoMap> {
        Self::parse(PYOKO_MAP_JSON)
    }

    /// Parses and validates mapping data. Every law of
    /// the table is checked here; a violation is
    /// `TP-MAP-INVALID`, never a default.
    pub fn parse(text: &str) -> VisemeResult<PyokoMap> {
        let file: MapFile = serde_json::from_str(text).map_err(|err| {
            VisemeError::new(
                "TP-MAP-INVALID",
                format!("pyoko mapping data does not parse: {err}"),
            )
        })?;
        if file.id != PYOKO_MAP_ID {
            return Err(invalid(format!(
                "mapping id {:?} is not {PYOKO_MAP_ID}",
                file.id
            )));
        }
        if file.channels != PYOKO_CHANNELS {
            return Err(invalid(format!(
                "channel list {:?} is not the governed emitted set {PYOKO_CHANNELS:?}",
                file.channels
            )));
        }
        if file.parameters.len() != PYOKO_PARAMETERS.len() {
            return Err(invalid(format!(
                "table carries {} parameter rows, expected {}",
                file.parameters.len(),
                PYOKO_PARAMETERS.len()
            )));
        }
        let mut rows: Vec<Vec<f64>> = Vec::with_capacity(PYOKO_PARAMETERS.len());
        for name in PYOKO_PARAMETERS {
            let row = file
                .parameters
                .get(name)
                .ok_or_else(|| invalid(format!("parameter {name:?} has no row in the table")))?;
            if row.len() != PYOKO_CHANNELS.len() {
                return Err(invalid(format!(
                    "row for {name:?} carries {} weights, expected {}",
                    row.len(),
                    PYOKO_CHANNELS.len()
                )));
            }
            for (index, weight) in row.iter().enumerate() {
                if !weight.is_finite() || !(0.0..=1.0).contains(weight) {
                    return Err(invalid(format!(
                        "weight for {name:?} onto {} is {weight}, not a finite value in [0, 1]",
                        PYOKO_CHANNELS[index]
                    )));
                }
            }
            rows.push(row.clone());
        }
        // Every emitted channel must be driven by at
        // least one parameter: a channel nothing drives
        // is a dead entry in the governed set.
        for (index, channel) in PYOKO_CHANNELS.iter().enumerate() {
            if rows.iter().all(|row| row[index] == 0.0) {
                return Err(invalid(format!(
                    "channel {channel} is driven by no parameter"
                )));
            }
        }
        // The unmapped ledger must name exactly the
        // parameters whose rows are all zeros — both
        // directions: an unledgered silent zero and a
        // ledgered-but-driven parameter are both lies.
        let mut ledgered: Vec<&str> = Vec::new();
        for entry in &file.unmapped {
            if entry.reason.trim().is_empty() {
                return Err(invalid(format!(
                    "unmapped entry for {:?} carries no reason",
                    entry.parameter
                )));
            }
            if !PYOKO_PARAMETERS.contains(&entry.parameter.as_str()) {
                return Err(invalid(format!(
                    "unmapped entry names unknown parameter {:?}",
                    entry.parameter
                )));
            }
            if ledgered.contains(&entry.parameter.as_str()) {
                return Err(invalid(format!(
                    "unmapped entry for {:?} appears twice",
                    entry.parameter
                )));
            }
            ledgered.push(entry.parameter.as_str());
        }
        let mut unmapped: Vec<String> = Vec::new();
        for (index, name) in PYOKO_PARAMETERS.iter().enumerate() {
            let silent = rows[index].iter().all(|weight| *weight == 0.0);
            if silent != ledgered.contains(name) {
                return Err(invalid(format!(
                    "parameter {name:?} is {} but the ledger {} it",
                    if silent { "all zeros" } else { "driven" },
                    if silent { "omits" } else { "names" }
                )));
            }
            if silent {
                unmapped.push((*name).to_string());
            }
        }
        Ok(PyokoMap { rows, unmapped })
    }

    /// The weight row for the parameter at
    /// `parameter_index` in `PYOKO_PARAMETERS`,
    /// aligned to `PYOKO_CHANNELS`.
    pub fn weights(&self, parameter_index: usize) -> &[f64] {
        &self.rows[parameter_index]
    }

    /// The parameters with no governed Fac_ home, in
    /// canonical order — reported by every conversion,
    /// never dropped silently.
    pub fn unmapped(&self) -> &[String] {
        &self.unmapped
    }
}

fn invalid(message: String) -> VisemeError {
    VisemeError::new("TP-MAP-INVALID", message)
}

#[cfg(test)]
mod tests {
    use super::{PYOKO_MAP_JSON, PYOKO_MAP_JSON_SHA256, PyokoMap};
    use crate::sha256_hex;

    #[test]
    fn shipped_map_hashes_to_the_recorded_constant() {
        assert_eq!(sha256_hex(PYOKO_MAP_JSON.as_bytes()), PYOKO_MAP_JSON_SHA256);
    }

    #[test]
    fn shipped_map_loads() {
        let map = PyokoMap::load().expect("shipped map");
        assert_eq!(map.unmapped().len(), 6);
        assert!(map.unmapped().iter().any(|name| name == "jaw_open"));
    }

    #[test]
    fn missing_row_is_a_load_failure() {
        let doctored = PYOKO_MAP_JSON.replace("\"smile\":", "\"smirk\":");
        let err = PyokoMap::parse(&doctored).expect_err("renamed row must fail");
        assert_eq!(err.code(), "TP-MAP-INVALID");
    }

    #[test]
    fn unledgered_zero_row_is_a_load_failure() {
        // Planted control: zero the `a` row without
        // ledgering it — the table must refuse.
        let doctored = PYOKO_MAP_JSON.replace(
            "\"a\":[0.0,0.0,0.0,0.0,1.0,0.0,0.0,0.0,0.0]",
            "\"a\":[0.0,0.0,0.0,0.0,0.0,0.0,0.0,0.0,0.0]",
        );
        assert_ne!(doctored, PYOKO_MAP_JSON);
        let err = PyokoMap::parse(&doctored).expect_err("silent zero must fail");
        assert_eq!(err.code(), "TP-MAP-INVALID");
    }
}
