//! The mapping between mesh-avatar-studio's own runtime
//! parameter names and the estate's standard ids
//! (`estate-faceparams/1`). Mesh-avatar's head pose sliders work
//! in degrees, which is also the Cubism convention the estate
//! ids carry, so pose converts one-to-one; openness and blush
//! are 0..1 on both sides.

use crate::error::RigError;
use crate::eval::Params;

/// One row of the mapping table. `mesh_range` and
/// `estate_range` are the value ranges on each side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParamMapping {
    pub mesh_name: &'static str,
    pub estate_id: &'static str,
    pub mesh_range: (f64, f64),
    pub estate_range: (f64, f64),
}

/// The mapping table. Combined mesh-avatar values that fan out
/// to a left/right estate pair (`eyeOpen`, `browY`) are handled
/// by the converters below, not by single rows.
pub const MAPPINGS: &[ParamMapping] = &[
    ParamMapping {
        mesh_name: "eyeOpenL",
        estate_id: "ParamEyeLOpen",
        mesh_range: (0.0, 1.0),
        estate_range: (0.0, 1.0),
    },
    ParamMapping {
        mesh_name: "eyeOpenR",
        estate_id: "ParamEyeROpen",
        mesh_range: (0.0, 1.0),
        estate_range: (0.0, 1.0),
    },
    ParamMapping {
        mesh_name: "eyeSmileL",
        estate_id: "ParamEyeLSmile",
        mesh_range: (0.0, 1.0),
        estate_range: (0.0, 1.0),
    },
    ParamMapping {
        mesh_name: "eyeSmileR",
        estate_id: "ParamEyeRSmile",
        mesh_range: (0.0, 1.0),
        estate_range: (0.0, 1.0),
    },
    ParamMapping {
        mesh_name: "browYL",
        estate_id: "ParamBrowLY",
        mesh_range: (-1.0, 1.0),
        estate_range: (-1.0, 1.0),
    },
    ParamMapping {
        mesh_name: "browYR",
        estate_id: "ParamBrowRY",
        mesh_range: (-1.0, 1.0),
        estate_range: (-1.0, 1.0),
    },
    ParamMapping {
        mesh_name: "mouthOpen",
        estate_id: "ParamMouthOpenY",
        mesh_range: (0.0, 1.0),
        estate_range: (0.0, 1.0),
    },
    ParamMapping {
        mesh_name: "mouthForm",
        estate_id: "ParamMouthForm",
        mesh_range: (-1.0, 1.0),
        estate_range: (-1.0, 1.0),
    },
    ParamMapping {
        mesh_name: "gazeX",
        estate_id: "ParamEyeBallX",
        mesh_range: (-1.0, 1.0),
        estate_range: (-1.0, 1.0),
    },
    ParamMapping {
        mesh_name: "gazeY",
        estate_id: "ParamEyeBallY",
        mesh_range: (-1.0, 1.0),
        estate_range: (-1.0, 1.0),
    },
    ParamMapping {
        mesh_name: "yaw",
        estate_id: "ParamAngleX",
        mesh_range: (-30.0, 30.0),
        estate_range: (-30.0, 30.0),
    },
    ParamMapping {
        mesh_name: "pitch",
        estate_id: "ParamAngleY",
        mesh_range: (-30.0, 30.0),
        estate_range: (-30.0, 30.0),
    },
    ParamMapping {
        mesh_name: "roll",
        estate_id: "ParamAngleZ",
        mesh_range: (-30.0, 30.0),
        estate_range: (-30.0, 30.0),
    },
    ParamMapping {
        mesh_name: "blush",
        estate_id: "ParamCheek",
        mesh_range: (0.0, 1.0),
        estate_range: (0.0, 1.0),
    },
    ParamMapping {
        mesh_name: "breath",
        estate_id: "ParamBreath",
        mesh_range: (0.0, 1.0),
        estate_range: (0.0, 1.0),
    },
    ParamMapping {
        mesh_name: "bodyYaw",
        estate_id: "ParamBodyAngleX",
        mesh_range: (-10.0, 10.0),
        estate_range: (-10.0, 10.0),
    },
    ParamMapping {
        mesh_name: "bodyRoll",
        estate_id: "ParamBodyAngleZ",
        mesh_range: (-10.0, 10.0),
        estate_range: (-10.0, 10.0),
    },
];

fn scale(value: f64, from: (f64, f64), to: (f64, f64)) -> f64 {
    to.0 + (value - from.0) * (to.1 - to.0) / (from.1 - from.0)
}

fn check(name: &str, value: f64, range: (f64, f64)) -> Result<(), RigError> {
    if !value.is_finite() || value < range.0 || value > range.1 {
        return Err(RigError::ParamOutOfRange {
            id: name.into(),
            value,
            min: range.0,
            max: range.1,
        });
    }
    Ok(())
}

/// Convert mesh-avatar runtime values into an estate [`Params`]
/// set. The combined names `eyeOpen` and `browY` set both sides;
/// per-side names set one. Unknown names and out-of-range values
/// are refused by name.
pub fn mesh_to_estate(values: &[(String, f64)]) -> Result<Params, RigError> {
    let mut prm = Params::neutral();
    for (name, value) in values {
        match name.as_str() {
            "eyeOpen" => {
                check(name, *value, (0.0, 1.0))?;
                prm.eye_open_l = *value as f32;
                prm.eye_open_r = *value as f32;
            }
            "browY" => {
                check(name, *value, (-1.0, 1.0))?;
                prm.brow_l_y = *value as f32;
                prm.brow_r_y = *value as f32;
            }
            _ => {
                let row = MAPPINGS
                    .iter()
                    .find(|m| m.mesh_name == name)
                    .ok_or_else(|| RigError::UnknownParameter(name.clone()))?;
                check(name, *value, row.mesh_range)?;
                let v = scale(*value, row.mesh_range, row.estate_range);
                prm.set(row.estate_id, v as f32);
            }
        }
    }
    Ok(prm)
}

/// Convert an estate [`Params`] set into mesh-avatar runtime
/// values, in table order. When both sides of a combined name
/// agree, the combined name is emitted as well (`eyeOpen`,
/// `browY`).
pub fn estate_to_mesh(prm: &Params) -> Result<Vec<(String, f64)>, RigError> {
    let mut out = Vec::with_capacity(MAPPINGS.len() + 2);
    for row in MAPPINGS {
        if row.mesh_name == "browYL" || row.mesh_name == "browYR" {
            continue; // brow converts through the combined check below
        }
        let v = prm
            .get(row.estate_id)
            .ok_or_else(|| RigError::UnknownParameter(row.estate_id.into()))?
            as f64;
        out.push((
            row.mesh_name.into(),
            scale(v, row.estate_range, row.mesh_range),
        ));
    }
    out.push(("browYL".into(), prm.brow_l_y as f64));
    out.push(("browYR".into(), prm.brow_r_y as f64));
    if prm.brow_l_y == prm.brow_r_y {
        out.push(("browY".into(), prm.brow_l_y as f64));
    }
    if prm.eye_open_l == prm.eye_open_r {
        out.push(("eyeOpen".into(), prm.eye_open_l as f64));
    }
    Ok(out)
}
