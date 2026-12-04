//! `state-templates/1` — the reusable actor-state template library.
//!
//! MEC-6's measured vocabulary (Pure Onyx's `ActorState` roster:
//! leash idle, engagement-zone movement, nudge, turning, launched /
//! knocked-down / getting-up, short/long stun, defend, death) carried
//! as *parameterised data profiles*, not per-actor code and not
//! per-character bespoke records (AP-1). Each template kind declares
//! its parameter set — name, default, inclusive range — and a template
//! instance is an id, a kind, and parameter overrides; parsing
//! materialises every parameter to its effective value, so the
//! canonical form of a template is fully explicit.

use crate::doc::Obj;
use crate::error::CombatError;
use crate::json::{self, Value};

/// The format name carried in every state-template library document.
pub const FORMAT: &str = "state-templates/1";

const CTX: &str = "state-templates/1";

/// Maximum templates in one library.
pub const MAX_TEMPLATES: usize = 256;

/// The closed set of actor-state template kinds (MEC-6 vocabulary).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateKind {
    LeashIdle,
    Engage,
    MoveToEngagementZone,
    Nudge,
    Turning,
    ShortStun,
    LongStun,
    Launched,
    KnockedDown,
    GettingUp,
    Defend,
    Death,
    Attack,
}

impl StateKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LeashIdle => "leash_idle",
            Self::Engage => "engage",
            Self::MoveToEngagementZone => "move_to_engagement_zone",
            Self::Nudge => "nudge",
            Self::Turning => "turning",
            Self::ShortStun => "short_stun",
            Self::LongStun => "long_stun",
            Self::Launched => "launched",
            Self::KnockedDown => "knocked_down",
            Self::GettingUp => "getting_up",
            Self::Defend => "defend",
            Self::Death => "death",
            Self::Attack => "attack",
        }
    }

    /// Every kind, in canonical order.
    pub const ALL: [StateKind; 13] = [
        Self::LeashIdle,
        Self::Engage,
        Self::MoveToEngagementZone,
        Self::Nudge,
        Self::Turning,
        Self::ShortStun,
        Self::LongStun,
        Self::Launched,
        Self::KnockedDown,
        Self::GettingUp,
        Self::Defend,
        Self::Death,
        Self::Attack,
    ];

    /// The parameter specification for this kind: `(name, default,
    /// min, max)` in canonical order. Distances are milli-units,
    /// durations are frames at the owning actor's clip rate.
    #[must_use]
    pub fn param_spec(self) -> &'static [(&'static str, i64, i64, i64)] {
        match self {
            Self::LeashIdle => &[
                ("leash_radius_milli", 4000, 0, 100_000),
                ("idle_min_frames", 240, 0, 36_000),
                ("idle_max_frames", 480, 0, 36_000),
            ],
            Self::Engage => &[
                ("engagement_radius_milli", 6000, 0, 100_000),
                ("move_speed_milli", 1000, 0, 100_000),
            ],
            Self::MoveToEngagementZone => &[
                ("zone_radius_milli", 3000, 0, 100_000),
                ("arrive_tolerance_milli", 250, 0, 10_000),
            ],
            Self::Nudge => &[
                ("nudge_distance_milli", 500, 0, 10_000),
                ("nudge_frames", 12, 1, 600),
            ],
            Self::Turning => &[("turn_frames", 18, 1, 600)],
            Self::ShortStun => &[("duration_frames", 30, 1, 3600)],
            Self::LongStun => &[("duration_frames", 90, 1, 7200)],
            Self::Launched => &[
                ("air_frames", 36, 1, 3600),
                ("gravity_milli", 1000, 0, 100_000),
            ],
            Self::KnockedDown => &[("down_frames", 48, 1, 7200), ("getup_frames", 24, 1, 3600)],
            Self::GettingUp => &[
                ("getup_frames", 24, 1, 3600),
                ("invulnerable_frames", 12, 0, 3600),
            ],
            Self::Defend => &[
                ("guard_frames", 20, 1, 3600),
                ("guard_recovery_frames", 12, 0, 3600),
            ],
            Self::Death => &[("death_frames", 60, 1, 7200)],
            Self::Attack => &[
                ("windup_scale_milli", 1000, 1, 100_000),
                ("recovery_scale_milli", 1000, 1, 100_000),
            ],
        }
    }
}

/// One state template: an id, a kind, and its *effective* parameters
/// (defaults materialised at parse time), in the kind's canonical
/// parameter order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateTemplate {
    pub id: String,
    pub kind: StateKind,
    pub params: Vec<(&'static str, i64)>,
}

impl StateTemplate {
    /// Effective value of one parameter.
    #[must_use]
    pub fn param(&self, name: &str) -> Option<i64> {
        self.params
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| *v)
    }
}

/// One `state-templates/1` library document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateTemplateLibrary {
    pub templates: Vec<StateTemplate>,
}

impl StateTemplateLibrary {
    /// Look up a template by id.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&StateTemplate> {
        self.templates.iter().find(|t| t.id == id)
    }
}

/// Parse and validate a `state-templates/1` document.
/// # Errors
///
/// Returns a [`CombatError`] naming the first refusal.
pub fn parse_library(text: &str) -> Result<StateTemplateLibrary, CombatError> {
    let value = json::parse(text)?;
    let mut obj = Obj::new(CTX, &value)?;
    obj.check_format(FORMAT)?;
    let items = obj.req_array("templates")?;
    obj.finish()?;
    if items.is_empty() {
        return Err(CombatError::EmptyList { field: "templates" });
    }
    if items.len() > MAX_TEMPLATES {
        return Err(CombatError::TooManyEntries {
            field: "templates",
            count: items.len(),
            max: MAX_TEMPLATES,
        });
    }
    let mut templates: Vec<StateTemplate> = Vec::new();
    for item in &items {
        let template = parse_template(item)?;
        if templates
            .iter()
            .any(|t: &StateTemplate| t.id == template.id)
        {
            return Err(CombatError::DuplicateTemplateId {
                template: template.id,
            });
        }
        templates.push(template);
    }
    Ok(StateTemplateLibrary { templates })
}

fn parse_template(value: &Value) -> Result<StateTemplate, CombatError> {
    let mut obj = Obj::new("state-templates/1.templates[]", value)?;
    let id = obj.req_id("id")?;
    let kind = obj.req_enum("kind", parse_kind)?;
    let param_items = obj.req_array("params")?;
    obj.finish()?;

    let spec = kind.param_spec();
    let mut overrides: Vec<(String, i64)> = Vec::new();
    for item in &param_items {
        let mut pobj = Obj::new("state-templates/1.params[]", item)?;
        let name = pobj.req_string("name")?;
        let raw = pobj.take("value").ok_or(CombatError::MissingField {
            context: "state-templates/1.params[]",
            field: "value",
        })?;
        let value = raw.as_int().ok_or(CombatError::WrongType {
            context: "state-templates/1.params[]",
            field: "value",
            expected: "integer",
        })?;
        pobj.finish()?;
        if overrides.iter().any(|(n, _)| *n == name) {
            return Err(CombatError::DuplicateListEntry {
                field: "params",
                value: name,
            });
        }
        overrides.push((name, value));
    }

    let mut params: Vec<(&'static str, i64)> = Vec::new();
    for &(name, default, min, max) in spec {
        let value = overrides
            .iter()
            .find(|(n, _)| n == name)
            .map_or(default, |(_, v)| *v);
        if !(min..=max).contains(&value) {
            return Err(CombatError::TemplateParamOutOfRange {
                template: id.clone(),
                param: name,
                value,
                min,
                max,
            });
        }
        params.push((name, value));
    }
    for (name, _) in &overrides {
        if !spec.iter().any(|(n, _, _, _)| n == name) {
            return Err(CombatError::UnknownTemplateParam {
                template: id,
                param: name.clone(),
            });
        }
    }
    Ok(StateTemplate { id, kind, params })
}

fn parse_kind(raw: &str) -> Option<StateKind> {
    StateKind::ALL.iter().copied().find(|k| k.as_str() == raw)
}

/// Serialise a library in canonical form (all parameters explicit).
#[must_use]
pub fn serialize_library(library: &StateTemplateLibrary) -> String {
    json::write(&library_value(library))
}

/// The canonical JSON value of a library.
#[must_use]
pub fn library_value(library: &StateTemplateLibrary) -> Value {
    Value::Object(vec![
        ("format".into(), Value::Str(FORMAT.to_owned())),
        (
            "templates".into(),
            Value::Array(
                library
                    .templates
                    .iter()
                    .map(|t| {
                        Value::Object(vec![
                            ("id".into(), Value::Str(t.id.clone())),
                            ("kind".into(), Value::Str(t.kind.as_str().to_owned())),
                            (
                                "params".into(),
                                Value::Array(
                                    t.params
                                        .iter()
                                        .map(|(name, value)| {
                                            Value::Object(vec![
                                                ("name".into(), Value::Str((*name).to_owned())),
                                                ("value".into(), Value::Int(*value)),
                                            ])
                                        })
                                        .collect(),
                                ),
                            ),
                        ])
                    })
                    .collect(),
            ),
        ),
    ])
}

/// The built-in library document: one template per kind at its
/// measured/default parameters. This is the library the packs' ADAPT
/// verdicts name — reusable templates, no per-character records.
pub const BUILTIN_LIBRARY_JSON: &str = include_str!("builtin_templates.json");

/// Parse the built-in library. Infallible in practice (the document is
/// a crate constant, gate-tested); returns the parse error rather than
/// panicking if the constant is ever corrupted.
/// # Errors
///
/// Returns a [`CombatError`] if the built-in document ever fails to parse (a crate defect, gate-tested).
pub fn builtin_library() -> Result<StateTemplateLibrary, CombatError> {
    parse_library(BUILTIN_LIBRARY_JSON)
}
