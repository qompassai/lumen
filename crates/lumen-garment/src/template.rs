//! The template formats: `garment-template/1`,
//! `hair-template/1`, and their binding input
//! `body-parameters/1`.
//!
//! A template is parametric pattern data, not a mesh: panels
//! and hair geometry are expressed as measurements *relative
//! to a body* (see [`Measurement`]), so one template serves
//! every character whose body carries the quantities it
//! references. The binding ([`resolve`]) is a pure function
//! from (template, body, assignment) to a resolved document
//! of concrete metre values; same inputs give byte-identical
//! output.
//!
//! Documents are field-strict: an unknown field anywhere is
//! a refusal, never ignored. All refusals are typed
//! ([`GarmentError`]) with a stable `GTM-*` code naming the
//! offending field, id, or quantity.

use std::collections::BTreeMap;
use std::fmt;

use serde_json::{Map, Value};

use crate::canonical::{sha256_hex, to_canonical_json};

/// Maximum document size accepted by any parser in this crate.
pub const MAX_DOC_BYTES: usize = 4 * 1024 * 1024;
/// Maximum panels in one garment template.
pub const MAX_PANELS: usize = 256;
/// Maximum declared parameters in one template.
pub const MAX_PARAMETERS: usize = 64;
/// Maximum material slots in one garment template.
pub const MAX_MATERIALS: usize = 64;
/// Maximum id length in bytes (the estate's style-id bound).
pub const MAX_ID_BYTES: usize = 64;

/// The closed body-quantity vocabulary. A template may
/// reference body quantities only by these names; anything
/// else is `GTM-BODY-UNKNOWN`.
pub const BODY_QUANTITIES: &[&str] = &[
    "height",
    "circumference:neck",
    "circumference:bust",
    "circumference:underbust",
    "circumference:waist",
    "circumference:hip",
    "circumference:thigh",
    "circumference:calf",
    "circumference:ankle",
    "circumference:upper_arm",
    "circumference:forearm",
    "circumference:wrist",
    "length:torso",
    "length:leg",
    "length:upper_leg",
    "length:lower_leg",
    "length:arm",
    "length:upper_arm",
    "length:lower_arm",
    "width:shoulder",
    "width:hip",
    "head:circumference",
    "head:height",
];

/// Circumference quantities only: the legal panel anchors.
pub const CIRCUMFERENCE_QUANTITIES: &[&str] = &[
    "circumference:neck",
    "circumference:bust",
    "circumference:underbust",
    "circumference:waist",
    "circumference:hip",
    "circumference:thigh",
    "circumference:calf",
    "circumference:ankle",
    "circumference:upper_arm",
    "circumference:forearm",
    "circumference:wrist",
    "head:circumference",
];

fn is_body_quantity(name: &str) -> bool {
    BODY_QUANTITIES.contains(&name)
}

fn is_circumference(name: &str) -> bool {
    CIRCUMFERENCE_QUANTITIES.contains(&name)
}

/// A typed refusal. `code` is a stable `GTM-*` string; the
/// message names the offending field, id, or quantity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GarmentError {
    pub code: &'static str,
    pub message: String,
}

impl GarmentError {
    pub(crate) fn new(code: &'static str, message: String) -> Self {
        GarmentError { code, message }
    }
}

impl fmt::Display for GarmentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for GarmentError {}

pub type GarmentResult<T> = Result<T, GarmentError>;

fn err_parse(msg: impl Into<String>) -> GarmentError {
    GarmentError::new("GTM-PARSE", msg.into())
}
fn err_field(msg: impl Into<String>) -> GarmentError {
    GarmentError::new("GTM-FIELD", msg.into())
}
fn err_bound(msg: impl Into<String>) -> GarmentError {
    GarmentError::new("GTM-BOUND", msg.into())
}

// ----------------------------------------------------------------
// Parsing helpers (field-strict over serde_json::Value)
// ----------------------------------------------------------------

fn parse_document(text: &str) -> GarmentResult<Value> {
    if text.len() > MAX_DOC_BYTES {
        return Err(err_parse(format!(
            "document is {} bytes, over the {MAX_DOC_BYTES} bound",
            text.len()
        )));
    }
    serde_json::from_str(text).map_err(|e| err_parse(format!("malformed JSON: {e}")))
}

fn as_object<'a>(value: &'a Value, ctx: &str) -> GarmentResult<&'a Map<String, Value>> {
    value
        .as_object()
        .ok_or_else(|| err_parse(format!("{ctx}: expected an object")))
}

fn check_fields(map: &Map<String, Value>, allowed: &[&str], ctx: &str) -> GarmentResult<()> {
    let mut keys: Vec<&String> = map.keys().collect();
    keys.sort();
    for key in keys {
        if !allowed.contains(&key.as_str()) {
            return Err(err_field(format!("{ctx}: unknown field `{key}`")));
        }
    }
    Ok(())
}

fn req<'a>(map: &'a Map<String, Value>, field: &str, ctx: &str) -> GarmentResult<&'a Value> {
    map.get(field)
        .ok_or_else(|| err_parse(format!("{ctx}: missing required field `{field}`")))
}

fn req_string(map: &Map<String, Value>, field: &str, ctx: &str) -> GarmentResult<String> {
    req(map, field, ctx)?
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| err_parse(format!("{ctx}: field `{field}` must be a string")))
}

fn opt_string(map: &Map<String, Value>, field: &str, ctx: &str) -> GarmentResult<Option<String>> {
    match map.get(field) {
        None => Ok(None),
        Some(v) => v
            .as_str()
            .map(|s| Some(s.to_string()))
            .ok_or_else(|| err_parse(format!("{ctx}: field `{field}` must be a string"))),
    }
}

fn req_f64(map: &Map<String, Value>, field: &str, ctx: &str) -> GarmentResult<f64> {
    let v = req(map, field, ctx)?
        .as_f64()
        .ok_or_else(|| err_parse(format!("{ctx}: field `{field}` must be a number")))?;
    if !v.is_finite() {
        return Err(err_bound(format!("{ctx}: field `{field}` must be finite")));
    }
    Ok(v)
}

fn opt_f64(map: &Map<String, Value>, field: &str, ctx: &str) -> GarmentResult<Option<f64>> {
    match map.get(field) {
        None => Ok(None),
        Some(v) => {
            let n = v
                .as_f64()
                .ok_or_else(|| err_parse(format!("{ctx}: field `{field}` must be a number")))?;
            if !n.is_finite() {
                return Err(err_bound(format!("{ctx}: field `{field}` must be finite")));
            }
            Ok(Some(n))
        }
    }
}

fn req_u64(map: &Map<String, Value>, field: &str, ctx: &str) -> GarmentResult<u64> {
    req(map, field, ctx)?.as_u64().ok_or_else(|| {
        err_parse(format!(
            "{ctx}: field `{field}` must be an unsigned integer"
        ))
    })
}

fn check_id(id: &str, ctx: &str) -> GarmentResult<()> {
    if id.is_empty() || id.len() > MAX_ID_BYTES {
        return Err(GarmentError::new(
            "GTM-ID",
            format!("{ctx}: id `{id}` is empty or over {MAX_ID_BYTES} bytes"),
        ));
    }
    let mut chars = id.chars();
    let first = chars.next().expect("non-empty checked above");
    if !first.is_ascii_alphanumeric() {
        return Err(GarmentError::new(
            "GTM-ID",
            format!("{ctx}: id `{id}` must start with an alphanumeric"),
        ));
    }
    if !id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
    {
        return Err(GarmentError::new(
            "GTM-ID",
            format!("{ctx}: id `{id}` carries a character outside [A-Za-z0-9._-]"),
        ));
    }
    Ok(())
}

fn check_param_name(name: &str, ctx: &str) -> GarmentResult<()> {
    let mut chars = name.chars();
    let ok = match chars.next() {
        Some(c) => {
            c.is_ascii_lowercase()
                && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        }
        None => false,
    };
    if !ok {
        return Err(GarmentError::new(
            "GTM-ID",
            format!("{ctx}: parameter name `{name}` must match [a-z][a-z0-9_]*"),
        ));
    }
    Ok(())
}

// ----------------------------------------------------------------
// Provenance
// ----------------------------------------------------------------

/// Where a template came from. `derived-from-canon` requires
/// `source` to name the canon artefact.
#[derive(Debug, Clone, PartialEq)]
pub struct Provenance {
    pub class: String,
    pub source: String,
    pub note: Option<String>,
}

fn parse_provenance(map: &Map<String, Value>, ctx: &str) -> GarmentResult<Provenance> {
    let raw = req(map, "provenance", ctx)?;
    let obj = as_object(raw, &format!("{ctx}.provenance"))?;
    check_fields(
        obj,
        &["class", "source", "note"],
        &format!("{ctx}.provenance"),
    )?;
    let class = req_string(obj, "class", &format!("{ctx}.provenance"))?;
    if class != "authored" && class != "derived-from-canon" {
        return Err(err_bound(format!(
            "{ctx}.provenance: class `{class}` is not authored | derived-from-canon"
        )));
    }
    let source = req_string(obj, "source", &format!("{ctx}.provenance"))?;
    if source.is_empty() {
        return Err(err_bound(format!(
            "{ctx}.provenance: source must name the drafting basis or canon artefact"
        )));
    }
    let note = opt_string(obj, "note", &format!("{ctx}.provenance"))?;
    Ok(Provenance {
        class,
        source,
        note,
    })
}

fn provenance_to_value(p: &Provenance) -> Value {
    let mut obj = Map::new();
    obj.insert("class".into(), Value::String(p.class.clone()));
    obj.insert("source".into(), Value::String(p.source.clone()));
    if let Some(note) = &p.note {
        obj.insert("note".into(), Value::String(note.clone()));
    }
    Value::Object(obj)
}

// ----------------------------------------------------------------
// Parameters
// ----------------------------------------------------------------

/// A bounded fit knob. All values are ratios in `[0, 1]` in
/// `/1`; `min <= default <= max` is required.
#[derive(Debug, Clone, PartialEq)]
pub struct Parameter {
    pub name: String,
    pub default: f64,
    pub min: f64,
    pub max: f64,
}

fn parse_parameters(raw: &Value, ctx: &str) -> GarmentResult<Vec<Parameter>> {
    let arr = raw
        .as_array()
        .ok_or_else(|| err_parse(format!("{ctx}: field `parameters` must be an array")))?;
    if arr.len() > MAX_PARAMETERS {
        return Err(err_bound(format!(
            "{ctx}: {} parameters, over the {MAX_PARAMETERS} bound",
            arr.len()
        )));
    }
    let mut out = Vec::new();
    for (i, item) in arr.iter().enumerate() {
        let ictx = format!("{ctx}.parameters[{i}]");
        let obj = as_object(item, &ictx)?;
        check_fields(obj, &["name", "default", "min", "max"], &ictx)?;
        let name = req_string(obj, "name", &ictx)?;
        check_param_name(&name, &ictx)?;
        if out.iter().any(|p: &Parameter| p.name == name) {
            return Err(GarmentError::new(
                "GTM-ID",
                format!("{ictx}: duplicate parameter name `{name}`"),
            ));
        }
        let default = req_f64(obj, "default", &ictx)?;
        let min = req_f64(obj, "min", &ictx)?;
        let max = req_f64(obj, "max", &ictx)?;
        for (label, v) in [("default", default), ("min", min), ("max", max)] {
            if !(0.0..=1.0).contains(&v) {
                return Err(err_bound(format!(
                    "{ictx}: parameter `{name}` {label} {v} is outside [0, 1]"
                )));
            }
        }
        if !(min <= default && default <= max) {
            return Err(err_bound(format!(
                "{ictx}: parameter `{name}` must satisfy min <= default <= max \
                 (min {min}, default {default}, max {max})"
            )));
        }
        out.push(Parameter {
            name,
            default,
            min,
            max,
        });
    }
    Ok(out)
}

fn parameters_to_value(params: &[Parameter]) -> Value {
    Value::Array(
        params
            .iter()
            .map(|p| {
                serde_json::json!({
                    "name": p.name, "default": p.default, "min": p.min, "max": p.max,
                })
            })
            .collect(),
    )
}

/// Effective parameter values: defaults overridden by a
/// validated assignment.
fn effective_parameters(
    params: &[Parameter],
    assignment: &Map<String, Value>,
    ctx: &str,
) -> GarmentResult<BTreeMap<String, f64>> {
    let mut effective: BTreeMap<String, f64> = BTreeMap::new();
    for p in params {
        effective.insert(p.name.clone(), p.default);
    }
    let mut names: Vec<&String> = assignment.keys().collect();
    names.sort();
    for name in names {
        let declared = params.iter().find(|p| &p.name == name);
        let declared = match declared {
            Some(d) => d,
            None => {
                return Err(GarmentError::new(
                    "GTM-PARAM-UNKNOWN",
                    format!("{ctx}: assignment names undeclared parameter `{name}`"),
                ));
            }
        };
        let value = assignment[name]
            .as_f64()
            .ok_or_else(|| err_parse(format!("{ctx}: assignment `{name}` must be a number")))?;
        if !value.is_finite() || value < declared.min || value > declared.max {
            return Err(GarmentError::new(
                "GTM-PARAM-RANGE",
                format!(
                    "{ctx}: assignment `{name}` = {value} is outside its declared \
                     range [{}, {}]",
                    declared.min, declared.max
                ),
            ));
        }
        effective.insert(name.clone(), value);
    }
    Ok(effective)
}

// ----------------------------------------------------------------
// Measurements
// ----------------------------------------------------------------

/// A length expressed relative to a body, or a constant.
/// Resolution: `value = body_quantity * scale + offset_m`.
#[derive(Debug, Clone, PartialEq)]
pub enum Measurement {
    Const {
        const_m: f64,
    },
    Body {
        quantity: String,
        scale: Scale,
        offset_m: f64,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Scale {
    Literal(f64),
    Param(String),
}

fn parse_measurement(raw: &Value, params: &[Parameter], ctx: &str) -> GarmentResult<Measurement> {
    let obj = as_object(raw, ctx)?;
    check_fields(
        obj,
        &["body", "const_m", "scale", "scale_param", "offset_m"],
        ctx,
    )?;
    let has_body = obj.contains_key("body");
    let has_const = obj.contains_key("const_m");
    if has_body == has_const {
        return Err(err_parse(format!(
            "{ctx}: a measurement carries exactly one of `body` / `const_m`"
        )));
    }
    if has_const {
        if obj.contains_key("scale")
            || obj.contains_key("scale_param")
            || obj.contains_key("offset_m")
        {
            return Err(err_field(format!(
                "{ctx}: a const measurement carries no scale/offset fields"
            )));
        }
        let const_m = req_f64(obj, "const_m", ctx)?;
        if !(0.0 < const_m && const_m <= 4.0) {
            return Err(err_bound(format!(
                "{ctx}: const_m {const_m} is outside (0, 4]"
            )));
        }
        return Ok(Measurement::Const { const_m });
    }
    let quantity = req_string(obj, "body", ctx)?;
    if !is_body_quantity(&quantity) {
        return Err(GarmentError::new(
            "GTM-BODY-UNKNOWN",
            format!("{ctx}: body quantity `{quantity}` is outside the vocabulary"),
        ));
    }
    let has_scale = obj.contains_key("scale");
    let has_scale_param = obj.contains_key("scale_param");
    if has_scale == has_scale_param {
        return Err(err_parse(format!(
            "{ctx}: a body measurement carries exactly one of `scale` / `scale_param`"
        )));
    }
    let scale = if has_scale {
        let v = req_f64(obj, "scale", ctx)?;
        if !(0.0..=4.0).contains(&v) {
            return Err(err_bound(format!("{ctx}: scale {v} is outside [0, 4]")));
        }
        Scale::Literal(v)
    } else {
        let name = req_string(obj, "scale_param", ctx)?;
        if !params.iter().any(|p| p.name == name) {
            return Err(GarmentError::new(
                "GTM-PARAM-UNKNOWN",
                format!("{ctx}: scale_param names undeclared parameter `{name}`"),
            ));
        }
        Scale::Param(name)
    };
    let offset_m = opt_f64(obj, "offset_m", ctx)?.unwrap_or(0.0);
    if !(-1.0..=1.0).contains(&offset_m) {
        return Err(err_bound(format!(
            "{ctx}: offset_m {offset_m} is outside [-1, 1]"
        )));
    }
    Ok(Measurement::Body {
        quantity,
        scale,
        offset_m,
    })
}

fn measurement_to_value(m: &Measurement) -> Value {
    match m {
        Measurement::Const { const_m } => serde_json::json!({ "const_m": const_m }),
        Measurement::Body {
            quantity,
            scale,
            offset_m,
        } => {
            let mut obj = Map::new();
            obj.insert("body".into(), Value::String(quantity.clone()));
            match scale {
                Scale::Literal(v) => {
                    obj.insert("scale".into(), serde_json::json!(v));
                }
                Scale::Param(name) => {
                    obj.insert("scale_param".into(), Value::String(name.clone()));
                }
            }
            if *offset_m != 0.0 {
                obj.insert("offset_m".into(), serde_json::json!(offset_m));
            }
            Value::Object(obj)
        }
    }
}

fn resolve_measurement(
    m: &Measurement,
    body: &Body,
    effective: &BTreeMap<String, f64>,
    ctx: &str,
) -> GarmentResult<f64> {
    let value = match m {
        Measurement::Const { const_m } => *const_m,
        Measurement::Body {
            quantity,
            scale,
            offset_m,
        } => {
            let base = body.quantities.get(quantity).ok_or_else(|| {
                GarmentError::new(
                    "GTM-BODY-MISSING",
                    format!(
                        "{ctx}: body `{}` does not carry quantity `{quantity}`",
                        body.id
                    ),
                )
            })?;
            let s = match scale {
                Scale::Literal(v) => *v,
                Scale::Param(name) => effective[name],
            };
            base * s + offset_m
        }
    };
    if value <= 0.0 || !value.is_finite() {
        return Err(GarmentError::new(
            "GTM-RESOLVE-NONPOS",
            format!("{ctx}: measurement resolves to {value} m, not a positive length"),
        ));
    }
    Ok(value)
}

// ----------------------------------------------------------------
// Body
// ----------------------------------------------------------------

/// The binding's second input: a body's quantities, in
/// metres, keyed by the closed vocabulary.
#[derive(Debug, Clone, PartialEq)]
pub struct Body {
    pub id: String,
    pub quantities: BTreeMap<String, f64>,
    pub station_z: BTreeMap<String, f64>,
    pub provenance: Option<Provenance>,
    value: Value,
}

impl Body {
    pub fn parse(text: &str) -> GarmentResult<Body> {
        let value = parse_document(text)?;
        Body::from_value(&value)
    }

    pub fn from_value(value: &Value) -> GarmentResult<Body> {
        let ctx = "body-parameters";
        let obj = as_object(value, ctx)?;
        check_fields(
            obj,
            &["format", "id", "quantities", "station_z", "provenance"],
            ctx,
        )?;
        let format = req_string(obj, "format", ctx)?;
        if format != "body-parameters/1" {
            return Err(GarmentError::new(
                "GTM-FORMAT",
                format!("body: format `{format}` is not body-parameters/1"),
            ));
        }
        let id = req_string(obj, "id", ctx)?;
        check_id(&id, ctx)?;
        let qraw = req(obj, "quantities", ctx)?;
        let qobj = as_object(qraw, "body.quantities")?;
        if qobj.is_empty() {
            return Err(err_bound(
                "body.quantities: a body carries at least one quantity",
            ));
        }
        let mut quantities = BTreeMap::new();
        let mut names: Vec<&String> = qobj.keys().collect();
        names.sort();
        for name in names {
            if !is_body_quantity(name) {
                return Err(GarmentError::new(
                    "GTM-BODY-UNKNOWN",
                    format!("body.quantities: quantity `{name}` is outside the vocabulary"),
                ));
            }
            let v = qobj[name]
                .as_f64()
                .ok_or_else(|| err_parse(format!("body.quantities.{name}: must be a number")))?;
            if !v.is_finite() || !(0.0 < v && v <= 4.0) {
                return Err(err_bound(format!(
                    "body.quantities.{name}: {v} is outside (0, 4] metres"
                )));
            }
            quantities.insert(name.clone(), v);
        }
        let mut station_z = BTreeMap::new();
        if let Some(zraw) = obj.get("station_z") {
            let zobj = as_object(zraw, "body.station_z")?;
            let mut znames: Vec<&String> = zobj.keys().collect();
            znames.sort();
            for name in znames {
                if !is_circumference(name) {
                    return Err(GarmentError::new(
                        "GTM-BODY-UNKNOWN",
                        format!("body.station_z: `{name}` is not a circumference station"),
                    ));
                }
                let v = zobj[name]
                    .as_f64()
                    .ok_or_else(|| err_parse(format!("body.station_z.{name}: must be a number")))?;
                if !v.is_finite() || !(0.0..=4.0).contains(&v) {
                    return Err(err_bound(format!(
                        "body.station_z.{name}: {v} is outside [0, 4] metres"
                    )));
                }
                station_z.insert(name.clone(), v);
            }
        }
        let provenance = if obj.contains_key("provenance") {
            Some(parse_provenance(obj, ctx)?)
        } else {
            None
        };
        Ok(Body {
            id,
            quantities,
            station_z,
            provenance,
            value: value.clone(),
        })
    }

    /// Canonical freeze hash of the body document.
    pub fn freeze_sha256(&self) -> String {
        sha256_hex(to_canonical_json(&self.value).as_bytes())
    }

    pub fn to_value(&self) -> Value {
        self.value.clone()
    }
}

// ----------------------------------------------------------------
// Garment template
// ----------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct Panel {
    pub name: String,
    pub anchor_station: String,
    pub anchor_offset_m: f64,
    pub span: PanelSpan,
    pub height: Measurement,
    pub material: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PanelSpan {
    Width(Measurement),
    Circumference(Measurement),
}

#[derive(Debug, Clone, PartialEq)]
pub struct MaterialSlot {
    pub slot: String,
    pub style: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GarmentTemplate {
    pub id: String,
    pub version: u64,
    pub kind: String,
    pub provenance: Provenance,
    pub parameters: Vec<Parameter>,
    pub panels: Vec<Panel>,
    pub materials: Vec<MaterialSlot>,
    pub coverage: BTreeMap<String, f64>,
    value: Value,
}

const COVERAGE_REGIONS: &[&str] = &["torso", "hip", "upper_leg", "leg", "arm"];

fn parse_garment(value: &Value) -> GarmentResult<GarmentTemplate> {
    let ctx = "garment-template";
    let obj = as_object(value, ctx)?;
    check_fields(
        obj,
        &[
            "format",
            "id",
            "version",
            "kind",
            "provenance",
            "parameters",
            "panels",
            "materials",
            "coverage",
        ],
        ctx,
    )?;
    let id = req_string(obj, "id", ctx)?;
    check_id(&id, ctx)?;
    let version = req_u64(obj, "version", ctx)?;
    if version < 1 {
        return Err(err_bound(format!("{ctx}: version must be >= 1")));
    }
    let kind = req_string(obj, "kind", ctx)?;
    if !["garment", "undergarment", "outfit"].contains(&kind.as_str()) {
        return Err(err_bound(format!(
            "{ctx}: kind `{kind}` is not garment | undergarment | outfit"
        )));
    }
    let provenance = parse_provenance(obj, ctx)?;
    let parameters = parse_parameters(req(obj, "parameters", ctx)?, ctx)?;

    let materials_raw = req(obj, "materials", ctx)?;
    let materials_arr = materials_raw
        .as_array()
        .ok_or_else(|| err_parse(format!("{ctx}: field `materials` must be an array")))?;
    if materials_arr.is_empty() || materials_arr.len() > MAX_MATERIALS {
        return Err(err_bound(format!(
            "{ctx}: materials count {} is outside [1, {MAX_MATERIALS}]",
            materials_arr.len()
        )));
    }
    let mut materials = Vec::new();
    for (i, item) in materials_arr.iter().enumerate() {
        let ictx = format!("{ctx}.materials[{i}]");
        let mobj = as_object(item, &ictx)?;
        check_fields(mobj, &["slot", "style"], &ictx)?;
        let slot = req_string(mobj, "slot", &ictx)?;
        check_param_name(&slot, &ictx)?;
        if materials.iter().any(|m: &MaterialSlot| m.slot == slot) {
            return Err(GarmentError::new(
                "GTM-ID",
                format!("{ictx}: duplicate material slot `{slot}`"),
            ));
        }
        let style = req_string(mobj, "style", &ictx)?;
        check_id(&style, &ictx)?;
        materials.push(MaterialSlot { slot, style });
    }

    let panels_raw = req(obj, "panels", ctx)?;
    let panels_arr = panels_raw
        .as_array()
        .ok_or_else(|| err_parse(format!("{ctx}: field `panels` must be an array")))?;
    if panels_arr.is_empty() || panels_arr.len() > MAX_PANELS {
        return Err(err_bound(format!(
            "{ctx}: panels count {} is outside [1, {MAX_PANELS}]",
            panels_arr.len()
        )));
    }
    let mut panels = Vec::new();
    for (i, item) in panels_arr.iter().enumerate() {
        let ictx = format!("{ctx}.panels[{i}]");
        let pobj = as_object(item, &ictx)?;
        check_fields(
            pobj,
            &[
                "name",
                "anchor_station",
                "anchor_offset_m",
                "width",
                "circumference",
                "height",
                "material",
            ],
            &ictx,
        )?;
        let name = req_string(pobj, "name", &ictx)?;
        check_param_name(&name, &ictx)?;
        if panels.iter().any(|p: &Panel| p.name == name) {
            return Err(GarmentError::new(
                "GTM-ID",
                format!("{ictx}: duplicate panel name `{name}`"),
            ));
        }
        let anchor_station = req_string(pobj, "anchor_station", &ictx)?;
        if !is_circumference(&anchor_station) {
            return Err(GarmentError::new(
                "GTM-BODY-UNKNOWN",
                format!("{ictx}: anchor_station `{anchor_station}` is not a circumference station"),
            ));
        }
        let anchor_offset_m = opt_f64(pobj, "anchor_offset_m", &ictx)?.unwrap_or(0.0);
        if !(-0.5..=0.5).contains(&anchor_offset_m) {
            return Err(err_bound(format!(
                "{ictx}: anchor_offset_m {anchor_offset_m} is outside [-0.5, 0.5]"
            )));
        }
        let has_width = pobj.contains_key("width");
        let has_circ = pobj.contains_key("circumference");
        if has_width == has_circ {
            return Err(err_parse(format!(
                "{ictx}: a panel carries exactly one of `width` / `circumference`"
            )));
        }
        let span = if has_width {
            PanelSpan::Width(parse_measurement(
                req(pobj, "width", &ictx)?,
                &parameters,
                &format!("{ictx}.width"),
            )?)
        } else {
            PanelSpan::Circumference(parse_measurement(
                req(pobj, "circumference", &ictx)?,
                &parameters,
                &format!("{ictx}.circumference"),
            )?)
        };
        // Station-binding law for skirt panels (E2E-4 cure,
        // 2026-12-01; mirrored from torogao-garment and
        // boudoir's garment reader, the format's other
        // implementations): a skirt is anchored at its top
        // station and the builder's anchor-ring law drafts
        // the anchor ring to the panel's circumference, so
        // a skirt circumference bound to a different
        // station's quantity is drafted at that quantity's
        // ratio against the anchor loop (Prima's F3 skirt
        // bound hip x1.02 at the waist and was refused
        // GWB-FIT at ease 1.758). A skirt's circumference
        // must derive from the quantity at its anchor
        // station; the flare to the hip is the loft's.
        // Other panel kinds keep the general binding
        // (waistbands, fractional panels, trousers and
        // arm-sized sleeves size from another station).
        if name.to_lowercase().contains("skirt") {
            if let PanelSpan::Circumference(Measurement::Body { quantity, .. }) = &span {
                if quantity != &anchor_station {
                    return Err(GarmentError::new(
                        "GTM-STATION-BIND",
                        format!(
                            "{ictx}: skirt panel `{name}` binds its circumference to \
                             `{quantity}` but is anchored at `{anchor_station}`; a \
                             skirt's circumference must derive from its anchor \
                             station's quantity (the loft supplies the flare)"
                        ),
                    ));
                }
            }
        }
        let height = parse_measurement(
            req(pobj, "height", &ictx)?,
            &parameters,
            &format!("{ictx}.height"),
        )?;
        let material = req_string(pobj, "material", &ictx)?;
        if !materials.iter().any(|m| m.slot == material) {
            return Err(GarmentError::new(
                "GTM-MATERIAL-UNKNOWN",
                format!("{ictx}: material slot `{material}` is not declared in materials"),
            ));
        }
        panels.push(Panel {
            name,
            anchor_station,
            anchor_offset_m,
            span,
            height,
            material,
        });
    }

    let coverage_raw = req(obj, "coverage", ctx)?;
    let coverage_obj = as_object(coverage_raw, &format!("{ctx}.coverage"))?;
    check_fields(coverage_obj, COVERAGE_REGIONS, &format!("{ctx}.coverage"))?;
    let mut coverage = BTreeMap::new();
    for (region, v) in coverage_obj {
        let ratio = v
            .as_f64()
            .ok_or_else(|| err_parse(format!("{ctx}.coverage.{region}: must be a number")))?;
        if !ratio.is_finite() || !(0.0..=1.0).contains(&ratio) {
            return Err(err_bound(format!(
                "{ctx}.coverage.{region}: {ratio} is outside [0, 1]"
            )));
        }
        coverage.insert(region.clone(), ratio);
    }

    Ok(GarmentTemplate {
        id,
        version,
        kind,
        provenance,
        parameters,
        panels,
        materials,
        coverage,
        value: value.clone(),
    })
}

// ----------------------------------------------------------------
// Hair template
// ----------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct PullResponse {
    pub displacement: Option<Measurement>,
    pub settle_s: Option<f64>,
    pub overshoot: Option<bool>,
    pub residual_disorder: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HairTemplate {
    pub id: String,
    pub version: u64,
    pub provenance: Provenance,
    pub parameters: Vec<Parameter>,
    pub hem: Measurement,
    pub volume_scale: f64,
    pub parting: String,
    pub colour_main: String,
    pub colour_accent: Option<String>,
    pub pull: Option<PullResponse>,
    value: Value,
}

fn parse_hair(value: &Value) -> GarmentResult<HairTemplate> {
    let ctx = "hair-template";
    let obj = as_object(value, ctx)?;
    check_fields(
        obj,
        &[
            "format",
            "id",
            "version",
            "provenance",
            "parameters",
            "hem",
            "volume_scale",
            "parting",
            "colour",
            "physics",
        ],
        ctx,
    )?;
    let id = req_string(obj, "id", ctx)?;
    check_id(&id, ctx)?;
    let version = req_u64(obj, "version", ctx)?;
    if version < 1 {
        return Err(err_bound(format!("{ctx}: version must be >= 1")));
    }
    let provenance = parse_provenance(obj, ctx)?;
    let parameters = parse_parameters(req(obj, "parameters", ctx)?, ctx)?;
    let hem = parse_measurement(req(obj, "hem", ctx)?, &parameters, &format!("{ctx}.hem"))?;
    let volume_scale = req_f64(obj, "volume_scale", ctx)?;
    if !(0.25..=3.0).contains(&volume_scale) {
        return Err(err_bound(format!(
            "{ctx}: volume_scale {volume_scale} is outside [0.25, 3]"
        )));
    }
    let parting = req_string(obj, "parting", ctx)?;
    if !["left", "right", "centre", "none"].contains(&parting.as_str()) {
        return Err(err_bound(format!(
            "{ctx}: parting `{parting}` is not left | right | centre | none"
        )));
    }
    let colour_raw = req(obj, "colour", ctx)?;
    let colour = as_object(colour_raw, &format!("{ctx}.colour"))?;
    check_fields(colour, &["main", "accent"], &format!("{ctx}.colour"))?;
    let colour_main = req_string(colour, "main", &format!("{ctx}.colour"))?;
    check_id(&colour_main, &format!("{ctx}.colour"))?;
    let colour_accent = opt_string(colour, "accent", &format!("{ctx}.colour"))?;
    if let Some(accent) = &colour_accent {
        check_id(accent, &format!("{ctx}.colour"))?;
    }
    let mut pull = None;
    if let Some(physics_raw) = obj.get("physics") {
        let physics = as_object(physics_raw, &format!("{ctx}.physics"))?;
        check_fields(physics, &["pull"], &format!("{ctx}.physics"))?;
        if let Some(pull_raw) = physics.get("pull") {
            let pctx = format!("{ctx}.physics.pull");
            let pobj = as_object(pull_raw, &pctx)?;
            check_fields(
                pobj,
                &["displacement", "settle_s", "overshoot", "residual_disorder"],
                &pctx,
            )?;
            let displacement = match pobj.get("displacement") {
                None => None,
                Some(raw) => Some(parse_measurement(
                    raw,
                    &parameters,
                    &format!("{pctx}.displacement"),
                )?),
            };
            let settle_s = opt_f64(pobj, "settle_s", &pctx)?;
            if let Some(s) = settle_s
                && !(0.0..=10.0).contains(&s)
            {
                return Err(err_bound(format!(
                    "{pctx}: settle_s {s} is outside [0, 10]"
                )));
            }
            let overshoot = match pobj.get("overshoot") {
                None => None,
                Some(v) => Some(
                    v.as_bool()
                        .ok_or_else(|| err_parse(format!("{pctx}: overshoot must be a boolean")))?,
                ),
            };
            let residual_disorder = opt_f64(pobj, "residual_disorder", &pctx)?;
            if let Some(r) = residual_disorder
                && !(0.0..=1.0).contains(&r)
            {
                return Err(err_bound(format!(
                    "{pctx}: residual_disorder {r} is outside [0, 1]"
                )));
            }
            pull = Some(PullResponse {
                displacement,
                settle_s,
                overshoot,
                residual_disorder,
            });
        }
    }
    Ok(HairTemplate {
        id,
        version,
        provenance,
        parameters,
        hem,
        volume_scale,
        parting,
        colour_main,
        colour_accent,
        pull,
        value: value.clone(),
    })
}

// ----------------------------------------------------------------
// Template (either kind)
// ----------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
pub enum Template {
    Garment(GarmentTemplate),
    Hair(HairTemplate),
}

impl Template {
    pub fn parse(text: &str) -> GarmentResult<Template> {
        let value = parse_document(text)?;
        Template::from_value(&value)
    }

    pub fn from_value(value: &Value) -> GarmentResult<Template> {
        let obj = as_object(value, "template")?;
        let format = req_string(obj, "format", "template")?;
        match format.as_str() {
            "garment-template/1" => Ok(Template::Garment(parse_garment(value)?)),
            "hair-template/1" => Ok(Template::Hair(parse_hair(value)?)),
            other => Err(GarmentError::new(
                "GTM-FORMAT",
                format!("format `{other}` is not garment-template/1 | hair-template/1"),
            )),
        }
    }

    pub fn id(&self) -> &str {
        match self {
            Template::Garment(g) => &g.id,
            Template::Hair(h) => &h.id,
        }
    }

    pub fn version(&self) -> u64 {
        match self {
            Template::Garment(g) => g.version,
            Template::Hair(h) => h.version,
        }
    }

    pub fn format(&self) -> &'static str {
        match self {
            Template::Garment(_) => "garment-template/1",
            Template::Hair(_) => "hair-template/1",
        }
    }

    pub fn parameters(&self) -> &[Parameter] {
        match self {
            Template::Garment(g) => &g.parameters,
            Template::Hair(h) => &h.parameters,
        }
    }

    pub fn provenance(&self) -> &Provenance {
        match self {
            Template::Garment(g) => &g.provenance,
            Template::Hair(h) => &h.provenance,
        }
    }

    /// The style-table ids this template references (material
    /// slots for garments, colour slots for hair). Reported by
    /// the freeze census as external references.
    pub fn style_ids(&self) -> Vec<String> {
        match self {
            Template::Garment(g) => g.materials.iter().map(|m| m.style.clone()).collect(),
            Template::Hair(h) => {
                let mut ids = vec![h.colour_main.clone()];
                if let Some(accent) = &h.colour_accent {
                    ids.push(accent.clone());
                }
                ids
            }
        }
    }

    /// Canonical freeze hash of the source document.
    pub fn freeze_sha256(&self) -> String {
        let value = match self {
            Template::Garment(g) => &g.value,
            Template::Hair(h) => &h.value,
        };
        sha256_hex(to_canonical_json(value).as_bytes())
    }

    pub fn to_value(&self) -> Value {
        match self {
            Template::Garment(g) => g.value.clone(),
            Template::Hair(h) => h.value.clone(),
        }
    }

    /// Rebuilds the document value from the parsed structure
    /// (the builder surface: code-authored data at exact
    /// precision, equal by construction to the parsed form).
    pub fn authored_value(&self) -> Value {
        match self {
            Template::Garment(g) => {
                let mut obj = Map::new();
                obj.insert("format".into(), Value::String("garment-template/1".into()));
                obj.insert("id".into(), Value::String(g.id.clone()));
                obj.insert("version".into(), serde_json::json!(g.version));
                obj.insert("kind".into(), Value::String(g.kind.clone()));
                obj.insert("provenance".into(), provenance_to_value(&g.provenance));
                obj.insert("parameters".into(), parameters_to_value(&g.parameters));
                obj.insert(
                    "panels".into(),
                    Value::Array(
                        g.panels
                            .iter()
                            .map(|p| {
                                let mut po = Map::new();
                                po.insert("name".into(), Value::String(p.name.clone()));
                                po.insert(
                                    "anchor_station".into(),
                                    Value::String(p.anchor_station.clone()),
                                );
                                if p.anchor_offset_m != 0.0 {
                                    po.insert(
                                        "anchor_offset_m".into(),
                                        serde_json::json!(p.anchor_offset_m),
                                    );
                                }
                                match &p.span {
                                    PanelSpan::Width(m) => {
                                        po.insert("width".into(), measurement_to_value(m));
                                    }
                                    PanelSpan::Circumference(m) => {
                                        po.insert("circumference".into(), measurement_to_value(m));
                                    }
                                }
                                po.insert("height".into(), measurement_to_value(&p.height));
                                po.insert("material".into(), Value::String(p.material.clone()));
                                Value::Object(po)
                            })
                            .collect(),
                    ),
                );
                obj.insert(
                    "materials".into(),
                    Value::Array(
                        g.materials
                            .iter()
                            .map(|m| serde_json::json!({ "slot": m.slot, "style": m.style }))
                            .collect(),
                    ),
                );
                obj.insert(
                    "coverage".into(),
                    Value::Object(
                        g.coverage
                            .iter()
                            .map(|(k, v)| (k.clone(), serde_json::json!(v)))
                            .collect(),
                    ),
                );
                Value::Object(obj)
            }
            Template::Hair(h) => {
                let mut obj = Map::new();
                obj.insert("format".into(), Value::String("hair-template/1".into()));
                obj.insert("id".into(), Value::String(h.id.clone()));
                obj.insert("version".into(), serde_json::json!(h.version));
                obj.insert("provenance".into(), provenance_to_value(&h.provenance));
                obj.insert("parameters".into(), parameters_to_value(&h.parameters));
                obj.insert("hem".into(), measurement_to_value(&h.hem));
                obj.insert("volume_scale".into(), serde_json::json!(h.volume_scale));
                obj.insert("parting".into(), Value::String(h.parting.clone()));
                let mut colour = Map::new();
                colour.insert("main".into(), Value::String(h.colour_main.clone()));
                if let Some(accent) = &h.colour_accent {
                    colour.insert("accent".into(), Value::String(accent.clone()));
                }
                obj.insert("colour".into(), Value::Object(colour));
                if let Some(pull) = &h.pull {
                    let mut po = Map::new();
                    if let Some(d) = &pull.displacement {
                        po.insert("displacement".into(), measurement_to_value(d));
                    }
                    if let Some(s) = pull.settle_s {
                        po.insert("settle_s".into(), serde_json::json!(s));
                    }
                    if let Some(o) = pull.overshoot {
                        po.insert("overshoot".into(), Value::Bool(o));
                    }
                    if let Some(r) = pull.residual_disorder {
                        po.insert("residual_disorder".into(), serde_json::json!(r));
                    }
                    let mut physics = Map::new();
                    physics.insert("pull".into(), Value::Object(po));
                    obj.insert("physics".into(), Value::Object(physics));
                }
                Value::Object(obj)
            }
        }
    }
}

// ----------------------------------------------------------------
// Binding
// ----------------------------------------------------------------

/// Binds a template to a body under an optional parameter
/// assignment, producing the resolved document
/// (`resolved-garment/1` / `resolved-hair/1`) as a value.
/// Pure: same inputs give byte-identical canonical output.
pub fn resolve(
    template: &Template,
    body: &Body,
    assignment: &Map<String, Value>,
) -> GarmentResult<Value> {
    let ctx = "resolve";
    let effective = effective_parameters(template.parameters(), assignment, ctx)?;
    let params_value = Value::Object(
        effective
            .iter()
            .map(|(k, v)| (k.clone(), serde_json::json!(v)))
            .collect(),
    );
    let template_ref = serde_json::json!({
        "format": template.format(),
        "id": template.id(),
        "version": template.version(),
        "sha256": template.freeze_sha256(),
    });
    let body_ref = serde_json::json!({
        "id": body.id,
        "sha256": body.freeze_sha256(),
    });
    match template {
        Template::Garment(g) => {
            let mut panels = Vec::new();
            for panel in &g.panels {
                let pctx = format!("resolve.panel `{}`", panel.name);
                let mut po = Map::new();
                po.insert("name".into(), Value::String(panel.name.clone()));
                po.insert(
                    "anchor_station".into(),
                    Value::String(panel.anchor_station.clone()),
                );
                po.insert(
                    "anchor_offset_m".into(),
                    serde_json::json!(panel.anchor_offset_m),
                );
                if let Some(z) = body.station_z.get(&panel.anchor_station) {
                    po.insert(
                        "anchor_z_m".into(),
                        serde_json::json!(z + panel.anchor_offset_m),
                    );
                }
                match &panel.span {
                    PanelSpan::Width(m) => {
                        po.insert(
                            "width_m".into(),
                            serde_json::json!(resolve_measurement(
                                m,
                                body,
                                &effective,
                                &format!("{pctx}.width")
                            )?),
                        );
                    }
                    PanelSpan::Circumference(m) => {
                        po.insert(
                            "circumference_m".into(),
                            serde_json::json!(resolve_measurement(
                                m,
                                body,
                                &effective,
                                &format!("{pctx}.circumference")
                            )?),
                        );
                    }
                }
                po.insert(
                    "height_m".into(),
                    serde_json::json!(resolve_measurement(
                        &panel.height,
                        body,
                        &effective,
                        &format!("{pctx}.height")
                    )?),
                );
                po.insert("material".into(), Value::String(panel.material.clone()));
                panels.push(Value::Object(po));
            }
            Ok(serde_json::json!({
                "format": "resolved-garment/1",
                "template": template_ref,
                "body": body_ref,
                "kind": g.kind,
                "parameters": params_value,
                "panels": panels,
                "materials": g.materials.iter()
                    .map(|m| serde_json::json!({ "slot": m.slot, "style": m.style }))
                    .collect::<Vec<_>>(),
                "coverage": Value::Object(
                    g.coverage
                        .iter()
                        .map(|(k, v)| (k.clone(), serde_json::json!(v)))
                        .collect(),
                ),
            }))
        }
        Template::Hair(h) => {
            let mut out = serde_json::json!({
                "format": "resolved-hair/1",
                "template": template_ref,
                "body": body_ref,
                "parameters": params_value,
                "hem_m": resolve_measurement(&h.hem, body, &effective, "resolve.hem")?,
                "volume_scale": h.volume_scale,
                "parting": h.parting,
            });
            let out_obj = out.as_object_mut().expect("object just built");
            let mut colour = Map::new();
            colour.insert("main".into(), Value::String(h.colour_main.clone()));
            if let Some(accent) = &h.colour_accent {
                colour.insert("accent".into(), Value::String(accent.clone()));
            }
            out_obj.insert("colour".into(), Value::Object(colour));
            if let Some(pull) = &h.pull {
                let mut po = Map::new();
                if let Some(d) = &pull.displacement {
                    po.insert(
                        "displacement_m".into(),
                        serde_json::json!(resolve_measurement(
                            d,
                            body,
                            &effective,
                            "resolve.physics.pull.displacement"
                        )?),
                    );
                }
                if let Some(s) = pull.settle_s {
                    po.insert("settle_s".into(), serde_json::json!(s));
                }
                if let Some(o) = pull.overshoot {
                    po.insert("overshoot".into(), Value::Bool(o));
                }
                if let Some(r) = pull.residual_disorder {
                    po.insert("residual_disorder".into(), serde_json::json!(r));
                }
                let mut physics = Map::new();
                physics.insert("pull".into(), Value::Object(po));
                out_obj.insert("physics".into(), Value::Object(physics));
            }
            Ok(out)
        }
    }
}
