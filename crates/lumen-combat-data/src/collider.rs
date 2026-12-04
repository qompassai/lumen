//! `collider-set/1` — named hitbox preset sets.
//!
//! The `DBColliderSet` / `HitboxPreset` pattern (Pure Onyx, MEASURED):
//! an attack's hit windows name presets; the presets live here as
//! bounded lists of primitive shapes in milli fixed-point space, so
//! the geometry an attack uses is data the record references, never
//! code.

use crate::doc::Obj;
use crate::error::CombatError;
use crate::json::{self, Value};
use crate::model::Milli;

/// The format name carried in every collider-set document.
pub const FORMAT: &str = "collider-set/1";

const CTX: &str = "collider-set/1";

/// Maximum presets in one set.
pub const MAX_PRESETS: usize = 64;
/// Maximum shapes in one preset.
pub const MAX_SHAPES_PER_PRESET: usize = 16;

/// A 3D point/vector in milli units.
pub type Vec3Milli = [Milli; 3];

/// One primitive collider shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Box {
        center: Vec3Milli,
        half_extents: Vec3Milli,
    },
    Sphere {
        center: Vec3Milli,
        radius: Milli,
    },
    Capsule {
        a: Vec3Milli,
        b: Vec3Milli,
        radius: Milli,
    },
}

/// One named hitbox preset: a bounded list of shapes that are live
/// together while a window naming this preset is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HitboxPreset {
    pub id: String,
    pub shapes: Vec<Shape>,
}

/// One `collider-set/1` document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColliderSet {
    pub id: String,
    pub presets: Vec<HitboxPreset>,
}

impl ColliderSet {
    /// Look up a preset by id.
    #[must_use]
    pub fn preset(&self, id: &str) -> Option<&HitboxPreset> {
        self.presets.iter().find(|p| p.id == id)
    }
}

/// Parse and validate a `collider-set/1` document.
/// # Errors
///
/// Returns a [`CombatError`] naming the first refusal.
pub fn parse_collider_set(text: &str) -> Result<ColliderSet, CombatError> {
    let value = json::parse(text)?;
    let mut obj = Obj::new(CTX, &value)?;
    obj.check_format(FORMAT)?;
    let id = obj.req_id("id")?;
    let items = obj.req_array("presets")?;
    obj.finish()?;
    if items.is_empty() {
        return Err(CombatError::EmptyList { field: "presets" });
    }
    if items.len() > MAX_PRESETS {
        return Err(CombatError::TooManyEntries {
            field: "presets",
            count: items.len(),
            max: MAX_PRESETS,
        });
    }
    let mut presets: Vec<HitboxPreset> = Vec::new();
    for item in &items {
        let preset = parse_preset(item)?;
        if presets.iter().any(|p: &HitboxPreset| p.id == preset.id) {
            return Err(CombatError::DuplicatePresetId { preset: preset.id });
        }
        presets.push(preset);
    }
    Ok(ColliderSet { id, presets })
}

fn parse_preset(value: &Value) -> Result<HitboxPreset, CombatError> {
    let mut obj = Obj::new("collider-set/1.presets[]", value)?;
    let id = obj.req_id("id")?;
    let items = obj.req_array("shapes")?;
    obj.finish()?;
    if items.is_empty() {
        return Err(CombatError::PresetHasNoShapes { preset: id });
    }
    if items.len() > MAX_SHAPES_PER_PRESET {
        return Err(CombatError::TooManyEntries {
            field: "shapes",
            count: items.len(),
            max: MAX_SHAPES_PER_PRESET,
        });
    }
    let mut shapes = Vec::new();
    for item in &items {
        shapes.push(parse_shape(&id, item)?);
    }
    Ok(HitboxPreset { id, shapes })
}

fn parse_shape(preset: &str, value: &Value) -> Result<Shape, CombatError> {
    let mut obj = Obj::new("collider-set/1.shapes[]", value)?;
    let kind = obj.req_string("kind")?;
    let shape = match kind.as_str() {
        "box" => {
            let center = parse_vec3(&mut obj, "center_milli")?;
            let half_extents = parse_vec3(&mut obj, "half_extents_milli")?;
            for (field, v) in half_extents.iter().enumerate() {
                if v.0 <= 0 {
                    return Err(CombatError::NonPositiveExtent {
                        preset: preset.to_owned(),
                        field: [
                            "half_extents_milli[0]",
                            "half_extents_milli[1]",
                            "half_extents_milli[2]",
                        ][field],
                        value: v.0,
                    });
                }
            }
            Shape::Box {
                center,
                half_extents,
            }
        }
        "sphere" => {
            let center = parse_vec3(&mut obj, "center_milli")?;
            let radius = obj.req_milli("radius_milli")?;
            if radius.0 <= 0 {
                return Err(CombatError::NonPositiveExtent {
                    preset: preset.to_owned(),
                    field: "radius_milli",
                    value: radius.0,
                });
            }
            Shape::Sphere { center, radius }
        }
        "capsule" => {
            let a = parse_vec3(&mut obj, "a_milli")?;
            let b = parse_vec3(&mut obj, "b_milli")?;
            let radius = obj.req_milli("radius_milli")?;
            if radius.0 <= 0 {
                return Err(CombatError::NonPositiveExtent {
                    preset: preset.to_owned(),
                    field: "radius_milli",
                    value: radius.0,
                });
            }
            Shape::Capsule { a, b, radius }
        }
        _ => {
            return Err(CombatError::UnknownEnumValue {
                field: "kind",
                value: kind,
            });
        }
    };
    obj.finish()?;
    Ok(shape)
}

fn parse_vec3(obj: &mut Obj, field: &'static str) -> Result<Vec3Milli, CombatError> {
    let items = obj.req_array(field)?;
    if items.len() != 3 {
        return Err(CombatError::WrongType {
            context: CTX,
            field,
            expected: "array of exactly 3 integers",
        });
    }
    let mut out = [Milli::ZERO; 3];
    for (i, item) in items.iter().enumerate() {
        let n = item.as_int().ok_or(CombatError::WrongType {
            context: CTX,
            field,
            expected: "array of exactly 3 integers",
        })?;
        out[i] = Milli(i32::try_from(n).map_err(|_| CombatError::ValueOutOfRange {
            field,
            value: n,
            min: i64::from(i32::MIN),
            max: i64::from(i32::MAX),
        })?);
    }
    Ok(out)
}

/// Serialise a collider set in canonical form.
#[must_use]
pub fn serialize_collider_set(set: &ColliderSet) -> String {
    json::write(&collider_set_value(set))
}

/// The canonical JSON value of a collider set.
#[must_use]
pub fn collider_set_value(set: &ColliderSet) -> Value {
    Value::Object(vec![
        ("format".into(), Value::Str(FORMAT.to_owned())),
        ("id".into(), Value::Str(set.id.clone())),
        (
            "presets".into(),
            Value::Array(
                set.presets
                    .iter()
                    .map(|p| {
                        Value::Object(vec![
                            ("id".into(), Value::Str(p.id.clone())),
                            (
                                "shapes".into(),
                                Value::Array(p.shapes.iter().map(shape_value).collect()),
                            ),
                        ])
                    })
                    .collect(),
            ),
        ),
    ])
}

fn vec3_value(v: Vec3Milli) -> Value {
    Value::Array(v.iter().map(|m| Value::Int(i64::from(m.0))).collect())
}

fn shape_value(shape: &Shape) -> Value {
    match *shape {
        Shape::Box {
            center,
            half_extents,
        } => Value::Object(vec![
            ("kind".into(), Value::Str("box".into())),
            ("center_milli".into(), vec3_value(center)),
            ("half_extents_milli".into(), vec3_value(half_extents)),
        ]),
        Shape::Sphere { center, radius } => Value::Object(vec![
            ("kind".into(), Value::Str("sphere".into())),
            ("center_milli".into(), vec3_value(center)),
            ("radius_milli".into(), Value::Int(i64::from(radius.0))),
        ]),
        Shape::Capsule { a, b, radius } => Value::Object(vec![
            ("kind".into(), Value::Str("capsule".into())),
            ("a_milli".into(), vec3_value(a)),
            ("b_milli".into(), vec3_value(b)),
            ("radius_milli".into(), Value::Int(i64::from(radius.0))),
        ]),
    }
}
