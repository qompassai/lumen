//! Interop with `estate-rig/1` (the estate's `.iki`-contract rig
//! format, VTuber grill item 7): the two formats share the
//! standard parameter vocabulary, so the overlap is the parameter
//! block. This module converts in both directions —
//! `estate-rig/1` `parameters[]` declarations and value sets ↔
//! this crate's [`Params`] — refusing unknown ids and
//! out-of-range values by name, so nothing is lost in either
//! direction. Geometry does not convert: `estate-rig/1` parts and
//! warps and `rig.json` ellipses are different rig shapes over
//! the same parameter contract, and that boundary is deliberate.

use serde::{Deserialize, Serialize};

use crate::error::RigError;
use crate::eval::Params;

/// One `estate-rig/1` `parameters[]` entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EstateParamDecl {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub min: f64,
    pub max: f64,
    pub default: f64,
}

/// The parameter declarations of the overlap set: every estate id
/// the mesh rig consumes, with the standard ranges and the
/// neutral-pose defaults. An `estate-rig/1` document carrying
/// these declarations drives the mesh rig without loss.
pub fn estate_parameter_decls() -> Vec<EstateParamDecl> {
    let neutral = Params::neutral();
    Params::IDS
        .iter()
        .map(|id| {
            let (min, max) = Params::range(id).unwrap();
            EstateParamDecl {
                id: (*id).into(),
                name: None,
                min: min as f64,
                max: max as f64,
                default: neutral.get(id).unwrap() as f64,
            }
        })
        .collect()
}

/// Build a [`Params`] set from `estate-rig/1` parameter values
/// (for example the `default`s of a `parameters[]` block, or one
/// expression's `parameters` map). Unknown ids and values outside
/// their declared range are refused by name — conversion is
/// lossless or it does not happen.
pub fn params_from_estate(values: &[(String, f64)]) -> Result<Params, RigError> {
    let mut prm = Params::neutral();
    for (id, value) in values {
        let (min, max) = Params::range(id).ok_or_else(|| RigError::UnknownParameter(id.clone()))?;
        if !value.is_finite() || *value < min as f64 || *value > max as f64 {
            return Err(RigError::ParamOutOfRange {
                id: id.clone(),
                value: *value,
                min: min as f64,
                max: max as f64,
            });
        }
        prm.set(id, *value as f32);
    }
    Ok(prm)
}

/// The estate value set of a [`Params`], in declaration order —
/// the exact inverse of [`params_from_estate`] for in-range
/// values.
pub fn estate_values_from_params(prm: &Params) -> Vec<(String, f64)> {
    Params::IDS
        .iter()
        .map(|id| ((*id).into(), prm.get(id).unwrap() as f64))
        .collect()
}

/// Read the `parameters[]` block of an `estate-rig/1` document
/// (given as parsed JSON) into declarations, checking each
/// declared range against the standard range of its id: a
/// declaration narrower than the standard range would lose
/// values, so it is refused by name.
pub fn decls_from_estate_doc(doc: &serde_json::Value) -> Result<Vec<EstateParamDecl>, RigError> {
    let arr = doc
        .get("parameters")
        .and_then(|v| v.as_array())
        .ok_or_else(|| RigError::Json("estate-rig/1: missing parameters[]".into()))?;
    let mut out = Vec::with_capacity(arr.len());
    for entry in arr {
        let decl: EstateParamDecl = serde_json::from_value(entry.clone())?;
        let (min, max) =
            Params::range(&decl.id).ok_or_else(|| RigError::UnknownParameter(decl.id.clone()))?;
        if decl.min > min as f64 || decl.max < max as f64 {
            return Err(RigError::ParamOutOfRange {
                id: decl.id.clone(),
                value: decl.default,
                min: decl.min,
                max: decl.max,
            });
        }
        if decl.default < decl.min || decl.default > decl.max {
            return Err(RigError::ParamOutOfRange {
                id: decl.id.clone(),
                value: decl.default,
                min: decl.min,
                max: decl.max,
            });
        }
        out.push(decl);
    }
    Ok(out)
}
