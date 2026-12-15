//! `torogao-motion-scene/1` — scene-level composition over
//! `torogao-motion-state/1` (animation-parity AP-08a / AP-08b).
//!
//! A state set is single-rig and single-player. A scene is the
//! document that composes several of them under one clock:
//!
//! - one **shared scene clock** (every character steps exactly
//!   once per scene frame, in document order);
//! - one **shared parameter space** (scene parameters, bound by
//!   name to same-typed character parameters);
//! - **cross-character cues** (conditions over scene
//!   parameters and over any character's layer state, firing
//!   actions on any character);
//! - **whole-set override swap** (each character lists one or
//!   more swap-compatible state sets; a swap re-binds the
//!   running player without resetting clock or playheads —
//!   [`StatePlayer::swap_set`]).
//!
//! Document shape (registered in FORMATS.md):
//!
//! - `format`: the string `torogao-motion-scene/1`.
//! - `name`: scene name (at most 128 bytes).
//! - `rate`: rational `{num, den}`; every state set must match.
//! - `parameters`: `{name, type: float|bool|trigger, default?}`.
//! - `characters`: `{name, state_sets: [{name, sha256}...],
//!   bind?: [{scene, param}...]}` — the first state set is the
//!   one the character starts on; the rest are whole-set
//!   overrides. All of a character's sets must be
//!   swap-compatible (checked at load, so a swap never fails
//!   mid-run).
//! - `cues`: `{name, when, do: [action...]}`. `when` is one
//!   term or `{"all": [term...]}` (1..=8 terms, flat). Terms:
//!   `{"in_state": {character, layer, state}}`,
//!   `{"bool": p, "is": b}`, `{"trigger": p}`,
//!   `{"float": p, "op": op, "value": v}` (scene parameters).
//!   Actions: `{"trigger": {character, param}}`,
//!   `{"set": {character, param, value}}`,
//!   `{"select": {character, layer, state, clip}}`,
//!   `{"swap": {character, state_set}}`.
//! - `freeze`: `{sha256, compiler, band}`, the motion-clip/2
//!   rule (SHA-256 of the canonical document minus the block).
//!
//! Evaluator semantics, per scene frame, fixed order:
//! (1) scripted commands apply in script order; (2) every
//! binding pushes its scene parameter to the character
//! parameter (a pending scene trigger fires the bound
//! character trigger); (3) every cue's condition is evaluated
//! against the state *before* any cue acts — `in_state` reads
//! the state each layer is in or crossfading into as of the
//! end of the previous frame — then each cue whose condition
//! holds now and did not hold at the previous evaluation (a
//! rising edge; initially not holding) applies its actions in
//! order, cues in document order; (4) each character steps
//! once, in document order; (5) scene triggers clear. No float
//! time, wall clock, or RNG: a scripted run replays
//! bit-identically (the twin-run gate).

use std::collections::BTreeMap;
use std::fmt;

use serde_json::Value;

use crate::clip_seam::{ClipEngine, INPUT_BYTES_MAX};
use crate::motion_state::{FrameSample, ParamKind, StatePlayer, parse_state_set, trace_lines};

/// The format stamp; the one match site for the token.
pub const MOTION_SCENE_FORMAT: &str = "torogao-motion-scene/1";

/// Scene, character, parameter, and cue name byte ceiling.
pub const SCENE_NAME_BYTES_MAX: usize = 128;
/// Characters per scene (a scene, not a crowd sim).
pub const SCENE_CHARACTERS_MAX: usize = 8;
/// State sets per character (initial plus overrides).
pub const SCENE_STATE_SETS_MAX: usize = 8;
/// Scene parameters.
pub const SCENE_PARAMETERS_MAX: usize = 64;
/// Bindings per character.
pub const SCENE_BINDINGS_MAX: usize = 64;
/// Cues per scene.
pub const SCENE_CUES_MAX: usize = 256;
/// Actions per cue.
pub const SCENE_CUE_ACTIONS_MAX: usize = 16;
/// Terms in one `all` condition.
pub const SCENE_ALL_TERMS_MAX: usize = 8;
/// Frames one scripted run may evaluate (2^20: about 12 hours
/// at 24 fps; a bound, not a target).
pub const SCENE_FRAMES_MAX: u64 = 1 << 20;
/// Scripted commands in one run.
pub const SCENE_SCRIPT_COMMANDS_MAX: usize = 1 << 16;

/// A typed refusal from the scene layer: a stable code (the
/// scene's own `TG-SCENE-` codes, or a state layer `TG-STATE-`
/// code passed through) plus a human message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneError {
    code: String,
    message: String,
}

impl SceneError {
    fn new(code: impl Into<String>, message: impl Into<String>) -> SceneError {
        SceneError {
            code: code.into(),
            message: message.into(),
        }
    }

    /// The stable machine-readable code.
    pub fn code(&self) -> &str {
        &self.code
    }

    /// The human-readable explanation.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for SceneError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for SceneError {}

/// The result type every scene operation returns.
pub type SceneResult<T> = Result<T, SceneError>;

fn refuse<T>(code: &str, message: impl Into<String>) -> SceneResult<T> {
    Err(SceneError::new(code, message))
}

fn from_state(context: &str, error: crate::motion_state::StateError) -> SceneError {
    SceneError::new(error.code(), format!("{context}: {}", error.message()))
}

/// A scene parameter.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneParameter {
    /// Parameter name (unique in the scene).
    pub name: String,
    /// Its type (the state layer's parameter kinds).
    pub kind: ParamKind,
    /// Default for float parameters.
    pub default_float: f64,
    /// Default for bool parameters.
    pub default_bool: bool,
}

/// A state set named by name + freeze hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetRef {
    /// The state set's `name`.
    pub name: String,
    /// Its freeze hash.
    pub sha256: String,
}

/// A scene parameter bound to a character parameter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    /// The scene parameter.
    pub scene: String,
    /// The character's state-set parameter.
    pub param: String,
}

/// One character in the scene.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneCharacter {
    /// Character name (unique in the scene).
    pub name: String,
    /// Initial state set first, then whole-set overrides.
    pub state_sets: Vec<SetRef>,
    /// Scene → character parameter bindings.
    pub bindings: Vec<Binding>,
}

/// One cue-condition term.
#[derive(Debug, Clone, PartialEq)]
pub enum SceneTerm {
    /// A character's layer is in (or crossfading into) a state.
    InState {
        /// Character name.
        character: String,
        /// Layer name.
        layer: String,
        /// State name.
        state: String,
    },
    /// A scene bool parameter equals `is`.
    Bool {
        /// Scene parameter.
        param: String,
        /// Required value.
        is: bool,
    },
    /// A scene trigger is pending this frame.
    Trigger {
        /// Scene parameter.
        param: String,
    },
    /// A scene float parameter compares against a constant.
    Float {
        /// Scene parameter.
        param: String,
        /// Operator token (`<`, `<=`, `==`, `>=`, `>`, `!=`).
        op: String,
        /// Finite constant.
        value: f64,
    },
}

/// A value a `set` action writes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SetValue {
    /// For a float character parameter.
    Float(f64),
    /// For a bool character parameter.
    Bool(bool),
}

/// One cue action.
#[derive(Debug, Clone, PartialEq)]
pub enum CueAction {
    /// Fire a character trigger.
    Trigger {
        /// Character name.
        character: String,
        /// Its trigger parameter.
        param: String,
    },
    /// Set a character float or bool parameter.
    Set {
        /// Character name.
        character: String,
        /// Its parameter.
        param: String,
        /// The value.
        value: SetValue,
    },
    /// Select a motion-set member.
    Select {
        /// Character name.
        character: String,
        /// Layer name.
        layer: String,
        /// State name.
        state: String,
        /// Member clip name.
        clip: String,
    },
    /// Whole-set override swap.
    Swap {
        /// Character name.
        character: String,
        /// Target state-set name (one of the character's).
        state_set: String,
    },
}

/// One cue.
#[derive(Debug, Clone, PartialEq)]
pub struct Cue {
    /// Cue name (unique in the scene).
    pub name: String,
    /// Conjunction of terms (one term for a plain condition).
    pub when: Vec<SceneTerm>,
    /// Actions, applied in order on the rising edge.
    pub actions: Vec<CueAction>,
}

/// A parsed, validated `torogao-motion-scene/1` document.
#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    /// Scene name.
    pub name: String,
    /// Frame-rate numerator.
    pub rate_num: u64,
    /// Frame-rate denominator.
    pub rate_den: u64,
    /// Scene parameters, in document order.
    pub parameters: Vec<SceneParameter>,
    /// Characters, in document (stepping) order.
    pub characters: Vec<SceneCharacter>,
    /// Cues, in document order.
    pub cues: Vec<Cue>,
    /// The freeze hash, when frozen.
    pub freeze_sha256: Option<String>,
}

impl Scene {
    fn parameter(&self, name: &str) -> Option<&SceneParameter> {
        self.parameters.iter().find(|p| p.name == name)
    }

    fn character_index(&self, name: &str) -> Option<usize> {
        self.characters.iter().position(|c| c.name == name)
    }
}

// ---------------------------------------------------------------------
// Document parsing.
// ---------------------------------------------------------------------

/// Validates a scene document from its bytes (structure and
/// scene-internal references; references into state sets are
/// checked by [`ScenePlayer::load`]).
pub fn parse_scene(engine: &dyn ClipEngine, bytes: &[u8]) -> SceneResult<Scene> {
    if bytes.len() > INPUT_BYTES_MAX {
        return refuse(
            "TG-SCENE-TOO-LARGE",
            format!(
                "document is {} bytes, over the {INPUT_BYTES_MAX} byte limit",
                bytes.len()
            ),
        );
    }
    let doc: Value = serde_json::from_slice(bytes).map_err(|error| {
        SceneError::new(
            "TG-SCENE-NOT-JSON",
            format!("document is not JSON: {error}"),
        )
    })?;
    parse_scene_document(engine, &doc)
}

/// Freezes a working scene document: validates it and returns
/// it with a freeze block inserted. The input is not mutated.
pub fn freeze_scene_document(
    engine: &dyn ClipEngine,
    doc: &Value,
    compiler: &str,
    band: &str,
) -> SceneResult<Value> {
    let root = doc.as_object().ok_or_else(|| {
        SceneError::new("TG-SCENE-NOT-OBJECT", "the document root is not an object")
    })?;
    if root.contains_key("freeze") {
        return refuse(
            "TG-SCENE-ALREADY-FROZEN",
            "the document already carries a freeze block; edit a thawed copy",
        );
    }
    parse_scene_document(engine, doc)?;
    let mut frozen = doc.clone();
    let hash = engine.freeze_hash(&frozen);
    frozen.as_object_mut().expect("root checked above").insert(
        "freeze".to_string(),
        serde_json::json!({"band": band, "compiler": compiler, "sha256": hash}),
    );
    Ok(frozen)
}

fn is_hex_sha256(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn check_keys(
    obj: &serde_json::Map<String, Value>,
    allowed: &[&str],
    what: &str,
) -> SceneResult<()> {
    for key in obj.keys() {
        if !allowed.contains(&key.as_str()) {
            return refuse(
                "TG-SCENE-UNKNOWN-KEY",
                format!("{what} carries unknown key {key:?}"),
            );
        }
    }
    Ok(())
}

fn name_of(value: Option<&Value>, what: &str) -> SceneResult<String> {
    let name = match value.and_then(Value::as_str) {
        Some(name) => name,
        None => return refuse("TG-SCENE-NAME", format!("{what} carries no name string")),
    };
    if name.is_empty() || name.len() > SCENE_NAME_BYTES_MAX {
        return refuse(
            "TG-SCENE-NAME",
            format!(
                "{what} name is {} bytes; must be 1..={SCENE_NAME_BYTES_MAX}",
                name.len()
            ),
        );
    }
    Ok(name.to_string())
}

fn array_of<'a>(
    value: Option<&'a Value>,
    what: &str,
    max: usize,
    allow_empty: bool,
) -> SceneResult<&'a Vec<Value>> {
    let items = match value {
        Some(Value::Array(items)) => items,
        _ => return refuse("TG-SCENE-SHAPE", format!("{what} is not an array")),
    };
    if items.len() > max || (!allow_empty && items.is_empty()) {
        let floor = if allow_empty { 0 } else { 1 };
        return refuse(
            "TG-SCENE-COUNT",
            format!(
                "{what} has {} entries; must be {floor}..={max}",
                items.len()
            ),
        );
    }
    Ok(items)
}

fn object_of<'a>(value: &'a Value, what: &str) -> SceneResult<&'a serde_json::Map<String, Value>> {
    value
        .as_object()
        .ok_or_else(|| SceneError::new("TG-SCENE-SHAPE", format!("{what} is not an object")))
}

fn finite(value: Option<&Value>, what: &str) -> SceneResult<f64> {
    match value.and_then(Value::as_f64) {
        Some(v) if v.is_finite() => Ok(v),
        _ => refuse("TG-SCENE-VALUE", format!("{what} is not a finite number")),
    }
}

fn parse_scene_document(engine: &dyn ClipEngine, doc: &Value) -> SceneResult<Scene> {
    let root = object_of(doc, "the document root")?;
    check_keys(
        root,
        &[
            "format",
            "name",
            "rate",
            "parameters",
            "characters",
            "cues",
            "freeze",
        ],
        "the document",
    )?;
    match root.get("format").and_then(Value::as_str) {
        Some(token) if token == MOTION_SCENE_FORMAT => {}
        Some(token) => {
            return refuse(
                "TG-SCENE-FORMAT",
                format!("format is {token:?}, not {MOTION_SCENE_FORMAT:?}"),
            );
        }
        None => return refuse("TG-SCENE-FORMAT", "the document carries no format stamp"),
    }
    let name = name_of(root.get("name"), "the scene")?;
    let (rate_num, rate_den) = parse_rate(root.get("rate"))?;
    let parameters = parse_parameters(root.get("parameters"))?;
    let characters = parse_characters(root.get("characters"), &parameters)?;
    let cues = parse_cues(root.get("cues"), &parameters, &characters)?;
    let freeze_sha256 = parse_freeze(engine, doc, root.get("freeze"))?;
    Ok(Scene {
        name,
        rate_num,
        rate_den,
        parameters,
        characters,
        cues,
        freeze_sha256,
    })
}

fn parse_rate(value: Option<&Value>) -> SceneResult<(u64, u64)> {
    let rate = match value {
        Some(Value::Object(rate)) => rate,
        _ => return refuse("TG-SCENE-RATE", "the document carries no rational rate"),
    };
    check_keys(rate, &["num", "den"], "rate")?;
    match (
        rate.get("num").and_then(Value::as_u64),
        rate.get("den").and_then(Value::as_u64),
    ) {
        (Some(num), Some(den)) if num > 0 && den > 0 => Ok((num, den)),
        _ => refuse(
            "TG-SCENE-RATE",
            "rate must be {num, den} of positive integers",
        ),
    }
}

fn parse_parameters(value: Option<&Value>) -> SceneResult<Vec<SceneParameter>> {
    let items = array_of(value, "parameters", SCENE_PARAMETERS_MAX, true)?;
    let mut parameters: Vec<SceneParameter> = Vec::with_capacity(items.len());
    for item in items {
        let obj = object_of(item, "a parameter")?;
        check_keys(obj, &["name", "type", "default"], "a parameter")?;
        let name = name_of(obj.get("name"), "parameter")?;
        if parameters.iter().any(|p| p.name == name) {
            return refuse(
                "TG-SCENE-DUPLICATE",
                format!("parameter {name:?} is declared twice"),
            );
        }
        let mut parameter = SceneParameter {
            name,
            kind: ParamKind::Float,
            default_float: 0.0,
            default_bool: false,
        };
        match obj.get("type").and_then(Value::as_str) {
            Some("float") => {
                if obj.contains_key("default") {
                    parameter.default_float = finite(obj.get("default"), "a float default")?;
                }
            }
            Some("bool") => {
                parameter.kind = ParamKind::Bool;
                if let Some(default) = obj.get("default") {
                    parameter.default_bool = default.as_bool().ok_or_else(|| {
                        SceneError::new("TG-SCENE-VALUE", "a bool default is not true|false")
                    })?;
                }
            }
            Some("trigger") => {
                parameter.kind = ParamKind::Trigger;
                if obj.contains_key("default") {
                    return refuse("TG-SCENE-VALUE", "a trigger parameter takes no default");
                }
            }
            _ => {
                return refuse(
                    "TG-SCENE-PARAMETER",
                    format!(
                        "parameter {:?} type is not float|bool|trigger",
                        parameter.name
                    ),
                );
            }
        }
        parameters.push(parameter);
    }
    Ok(parameters)
}

fn parse_characters(
    value: Option<&Value>,
    parameters: &[SceneParameter],
) -> SceneResult<Vec<SceneCharacter>> {
    let items = array_of(value, "characters", SCENE_CHARACTERS_MAX, false)?;
    let mut characters: Vec<SceneCharacter> = Vec::with_capacity(items.len());
    for item in items {
        let obj = object_of(item, "a character")?;
        check_keys(obj, &["name", "state_sets", "bind"], "a character")?;
        let name = name_of(obj.get("name"), "character")?;
        if characters.iter().any(|c| c.name == name) {
            return refuse(
                "TG-SCENE-DUPLICATE",
                format!("character {name:?} is declared twice"),
            );
        }
        let mut state_sets: Vec<SetRef> = Vec::new();
        for entry in array_of(
            obj.get("state_sets"),
            "state_sets",
            SCENE_STATE_SETS_MAX,
            false,
        )? {
            let set_obj = object_of(entry, "a state-set reference")?;
            check_keys(set_obj, &["name", "sha256"], "a state-set reference")?;
            let set_name = name_of(set_obj.get("name"), "state set")?;
            let sha256 = match set_obj.get("sha256").and_then(Value::as_str) {
                Some(sha) if is_hex_sha256(sha) => sha.to_string(),
                _ => {
                    return refuse(
                        "TG-SCENE-SET-REF",
                        format!("state set {set_name:?} sha256 is not a lowercase hex hash"),
                    );
                }
            };
            if state_sets.iter().any(|s| s.name == set_name) {
                return refuse(
                    "TG-SCENE-DUPLICATE",
                    format!("character {name:?} lists state set {set_name:?} twice"),
                );
            }
            state_sets.push(SetRef {
                name: set_name,
                sha256,
            });
        }
        let bindings = parse_bindings(obj.get("bind"), parameters, &name)?;
        characters.push(SceneCharacter {
            name,
            state_sets,
            bindings,
        });
    }
    Ok(characters)
}

fn parse_bindings(
    value: Option<&Value>,
    parameters: &[SceneParameter],
    character: &str,
) -> SceneResult<Vec<Binding>> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let mut bindings: Vec<Binding> = Vec::new();
    for entry in array_of(Some(value), "bind", SCENE_BINDINGS_MAX, true)? {
        let obj = object_of(entry, "a binding")?;
        check_keys(obj, &["scene", "param"], "a binding")?;
        let scene = name_of(obj.get("scene"), "binding scene parameter")?;
        let param = name_of(obj.get("param"), "binding character parameter")?;
        if !parameters.iter().any(|p| p.name == scene) {
            return refuse(
                "TG-SCENE-UNKNOWN-PARAMETER",
                format!("character {character:?} binds undeclared scene parameter {scene:?}"),
            );
        }
        if bindings.iter().any(|b| b.param == param) {
            return refuse(
                "TG-SCENE-DUPLICATE",
                format!("character {character:?} binds parameter {param:?} twice"),
            );
        }
        bindings.push(Binding { scene, param });
    }
    Ok(bindings)
}

fn parse_cues(
    value: Option<&Value>,
    parameters: &[SceneParameter],
    characters: &[SceneCharacter],
) -> SceneResult<Vec<Cue>> {
    let Some(value) = value else {
        return Ok(Vec::new());
    };
    let mut cues: Vec<Cue> = Vec::new();
    for entry in array_of(Some(value), "cues", SCENE_CUES_MAX, true)? {
        let obj = object_of(entry, "a cue")?;
        check_keys(obj, &["name", "when", "do"], "a cue")?;
        let name = name_of(obj.get("name"), "cue")?;
        if cues.iter().any(|c| c.name == name) {
            return refuse(
                "TG-SCENE-DUPLICATE",
                format!("cue {name:?} is declared twice"),
            );
        }
        let when_value = obj
            .get("when")
            .ok_or_else(|| SceneError::new("TG-SCENE-CUE", format!("cue {name:?} has no when")))?;
        let when = parse_when(when_value, parameters, characters, &name)?;
        let mut actions = Vec::new();
        for action in array_of(obj.get("do"), "do", SCENE_CUE_ACTIONS_MAX, false)? {
            actions.push(parse_action(action, characters, &name)?);
        }
        cues.push(Cue {
            name,
            when,
            actions,
        });
    }
    Ok(cues)
}

fn parse_when(
    value: &Value,
    parameters: &[SceneParameter],
    characters: &[SceneCharacter],
    cue: &str,
) -> SceneResult<Vec<SceneTerm>> {
    let obj = object_of(value, "a cue condition")?;
    if let Some(all) = obj.get("all") {
        if obj.len() != 1 {
            return refuse(
                "TG-SCENE-CUE",
                format!("cue {cue:?}: `all` stands alone in its condition"),
            );
        }
        let mut terms = Vec::new();
        for term in array_of(Some(all), "all", SCENE_ALL_TERMS_MAX, false)? {
            terms.push(parse_term(term, parameters, characters, cue)?);
        }
        return Ok(terms);
    }
    Ok(vec![parse_term(value, parameters, characters, cue)?])
}

fn scene_param_of_kind(
    parameters: &[SceneParameter],
    name: &str,
    kind: ParamKind,
    cue: &str,
) -> SceneResult<()> {
    match parameters.iter().find(|p| p.name == name) {
        Some(p) if p.kind == kind => Ok(()),
        Some(_) => refuse(
            "TG-SCENE-PARAM-TYPE",
            format!("cue {cue:?}: scene parameter {name:?} is not a {kind:?} parameter"),
        ),
        None => refuse(
            "TG-SCENE-UNKNOWN-PARAMETER",
            format!("cue {cue:?}: scene parameter {name:?} is not declared"),
        ),
    }
}

fn known_character(characters: &[SceneCharacter], name: &str, cue: &str) -> SceneResult<()> {
    if characters.iter().any(|c| c.name == name) {
        return Ok(());
    }
    refuse(
        "TG-SCENE-UNKNOWN-CHARACTER",
        format!("cue {cue:?} names undeclared character {name:?}"),
    )
}

fn string_field(obj: &serde_json::Map<String, Value>, key: &str, cue: &str) -> SceneResult<String> {
    name_of(obj.get(key), &format!("cue {cue:?} {key}"))
}

fn parse_term(
    value: &Value,
    parameters: &[SceneParameter],
    characters: &[SceneCharacter],
    cue: &str,
) -> SceneResult<SceneTerm> {
    let obj = object_of(value, "a cue term")?;
    if let Some(inner) = obj.get("in_state") {
        check_keys(obj, &["in_state"], "an in_state term")?;
        let inner = object_of(inner, "in_state")?;
        check_keys(inner, &["character", "layer", "state"], "in_state")?;
        let character = string_field(inner, "character", cue)?;
        known_character(characters, &character, cue)?;
        return Ok(SceneTerm::InState {
            character,
            layer: string_field(inner, "layer", cue)?,
            state: string_field(inner, "state", cue)?,
        });
    }
    if obj.contains_key("bool") {
        check_keys(obj, &["bool", "is"], "a bool term")?;
        let param = string_field(obj, "bool", cue)?;
        scene_param_of_kind(parameters, &param, ParamKind::Bool, cue)?;
        let is = obj.get("is").and_then(Value::as_bool).ok_or_else(|| {
            SceneError::new(
                "TG-SCENE-CUE",
                format!("cue {cue:?}: bool term needs is: true|false"),
            )
        })?;
        return Ok(SceneTerm::Bool { param, is });
    }
    if obj.contains_key("trigger") {
        check_keys(obj, &["trigger"], "a trigger term")?;
        let param = string_field(obj, "trigger", cue)?;
        scene_param_of_kind(parameters, &param, ParamKind::Trigger, cue)?;
        return Ok(SceneTerm::Trigger { param });
    }
    if obj.contains_key("float") {
        check_keys(obj, &["float", "op", "value"], "a float term")?;
        let param = string_field(obj, "float", cue)?;
        scene_param_of_kind(parameters, &param, ParamKind::Float, cue)?;
        let op = match obj.get("op").and_then(Value::as_str) {
            Some(op @ ("<" | "<=" | "==" | ">=" | ">" | "!=")) => op.to_string(),
            _ => {
                return refuse(
                    "TG-SCENE-CUE",
                    format!("cue {cue:?}: float op is not one of < <= == >= > !="),
                );
            }
        };
        let value = finite(obj.get("value"), "a float term value")?;
        return Ok(SceneTerm::Float { param, op, value });
    }
    refuse(
        "TG-SCENE-CUE",
        format!("cue {cue:?}: a term is one of in_state, bool, trigger, float"),
    )
}

fn parse_action(value: &Value, characters: &[SceneCharacter], cue: &str) -> SceneResult<CueAction> {
    let obj = object_of(value, "a cue action")?;
    if obj.len() != 1 {
        return refuse(
            "TG-SCENE-ACTION",
            format!("cue {cue:?}: an action is an object with exactly one key"),
        );
    }
    let (kind, body) = obj.iter().next().expect("length checked above");
    let body = object_of(body, "an action body")?;
    let action = match kind.as_str() {
        "trigger" => {
            check_keys(body, &["character", "param"], "a trigger action")?;
            CueAction::Trigger {
                character: string_field(body, "character", cue)?,
                param: string_field(body, "param", cue)?,
            }
        }
        "set" => {
            check_keys(body, &["character", "param", "value"], "a set action")?;
            let value = match body.get("value") {
                Some(Value::Bool(b)) => SetValue::Bool(*b),
                other => SetValue::Float(finite(other, "a set action value")?),
            };
            CueAction::Set {
                character: string_field(body, "character", cue)?,
                param: string_field(body, "param", cue)?,
                value,
            }
        }
        "select" => {
            check_keys(
                body,
                &["character", "layer", "state", "clip"],
                "a select action",
            )?;
            CueAction::Select {
                character: string_field(body, "character", cue)?,
                layer: string_field(body, "layer", cue)?,
                state: string_field(body, "state", cue)?,
                clip: string_field(body, "clip", cue)?,
            }
        }
        "swap" => {
            check_keys(body, &["character", "state_set"], "a swap action")?;
            CueAction::Swap {
                character: string_field(body, "character", cue)?,
                state_set: string_field(body, "state_set", cue)?,
            }
        }
        other => {
            return refuse(
                "TG-SCENE-ACTION",
                format!("cue {cue:?}: unknown action {other:?}"),
            );
        }
    };
    let character = match &action {
        CueAction::Trigger { character, .. }
        | CueAction::Set { character, .. }
        | CueAction::Select { character, .. }
        | CueAction::Swap { character, .. } => character,
    };
    known_character(characters, character, cue)?;
    if let CueAction::Swap {
        character,
        state_set,
    } = &action
    {
        let owner = characters
            .iter()
            .find(|c| &c.name == character)
            .expect("checked above");
        if !owner.state_sets.iter().any(|s| &s.name == state_set) {
            return refuse(
                "TG-SCENE-SWAP-TARGET",
                format!("cue {cue:?}: character {character:?} lists no state set {state_set:?}"),
            );
        }
    }
    Ok(action)
}

fn parse_freeze(
    engine: &dyn ClipEngine,
    doc: &Value,
    value: Option<&Value>,
) -> SceneResult<Option<String>> {
    let freeze = match value {
        None => return Ok(None),
        Some(Value::Object(freeze)) => freeze,
        Some(_) => return refuse("TG-SCENE-FREEZE", "the freeze block is not an object"),
    };
    check_keys(freeze, &["sha256", "compiler", "band"], "the freeze block")?;
    let sha = freeze.get("sha256").and_then(Value::as_str);
    let compiler = freeze.get("compiler").and_then(Value::as_str);
    let band = freeze.get("band").and_then(Value::as_str);
    match (sha, compiler, band) {
        (Some(sha), Some(_), Some(_)) if is_hex_sha256(sha) => {
            if engine.freeze_hash(doc) != sha {
                return refuse(
                    "TG-SCENE-FREEZE-HASH",
                    "the freeze hash does not reproduce over the canonical document",
                );
            }
            Ok(Some(sha.to_string()))
        }
        _ => refuse(
            "TG-SCENE-FREEZE",
            "the freeze block must carry sha256, compiler, and band",
        ),
    }
}

// ---------------------------------------------------------------------
// The scene player.
// ---------------------------------------------------------------------

#[derive(Debug, Clone)]
struct SceneParamRt {
    float_value: f64,
    bool_value: bool,
    trigger_pending: bool,
}

/// One character's runtime: the live player, which set it is
/// on, and a freshly loaded template per listed set (a swap
/// hands a clone of the target template to
/// [`StatePlayer::swap_set`]).
#[derive(Debug, Clone)]
struct CharacterRt {
    player: StatePlayer,
    active_set: usize,
    templates: Vec<StatePlayer>,
}

/// One character's contribution to a scene frame.
#[derive(Debug, Clone, PartialEq)]
pub struct CharacterFrame {
    /// Character name.
    pub character: String,
    /// The state set it played this frame.
    pub state_set: String,
    /// The state layer's composed sample.
    pub sample: FrameSample,
}

/// One evaluated scene frame.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneFrame {
    /// Scene frame index (0-based).
    pub frame: u64,
    /// Cues that fired this frame, in document order.
    pub cues_fired: Vec<String>,
    /// Per-character samples, in document order.
    pub characters: Vec<CharacterFrame>,
}

/// The deterministic scene player. Construct with
/// [`ScenePlayer::load`], drive with the command methods, and
/// advance with [`ScenePlayer::step`].
#[derive(Debug, Clone)]
pub struct ScenePlayer {
    scene: Scene,
    params: Vec<SceneParamRt>,
    characters: Vec<CharacterRt>,
    cue_held: Vec<bool>,
    frame: u64,
}

impl ScenePlayer {
    /// Loads a scene. `state_set_documents` must supply every
    /// listed state set (frozen, name + freeze hash matching,
    /// scene rate); `clip_documents` must supply every clip any
    /// of them registers. Refuses here — never mid-run — an
    /// incompatible override set, a binding or cue that names
    /// a missing or mistyped character parameter, layer, state,
    /// or clip, and a cue `set` on a bound parameter.
    pub fn load(
        engine: &dyn ClipEngine,
        scene: Scene,
        state_set_documents: &[&[u8]],
        clip_documents: &[&[u8]],
    ) -> SceneResult<ScenePlayer> {
        let clips_by_name = index_clips(engine, clip_documents)?;
        let sets_by_name = index_state_sets(engine, &scene, state_set_documents)?;
        let mut characters = Vec::with_capacity(scene.characters.len());
        for character in &scene.characters {
            characters.push(load_character(
                engine,
                &scene,
                character,
                &sets_by_name,
                &clips_by_name,
            )?);
        }
        let player = ScenePlayer {
            params: scene
                .parameters
                .iter()
                .map(|p| SceneParamRt {
                    float_value: p.default_float,
                    bool_value: p.default_bool,
                    trigger_pending: false,
                })
                .collect(),
            cue_held: vec![false; scene.cues.len()],
            characters,
            scene,
            frame: 0,
        };
        player.check_references()?;
        Ok(player)
    }

    /// The scene being played.
    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    /// The next frame index [`step`](Self::step) will produce.
    pub fn frame(&self) -> u64 {
        self.frame
    }

    /// The name of the state set a character is currently on.
    pub fn active_set(&self, character: &str) -> Option<&str> {
        let index = self.scene.character_index(character)?;
        let rt = &self.characters[index];
        Some(
            self.scene.characters[index].state_sets[rt.active_set]
                .name
                .as_str(),
        )
    }

    fn param_index(&self, name: &str, kind: ParamKind) -> SceneResult<usize> {
        match self.scene.parameters.iter().position(|p| p.name == name) {
            Some(index) if self.scene.parameters[index].kind == kind => Ok(index),
            Some(_) => refuse(
                "TG-SCENE-PARAM-TYPE",
                format!("scene parameter {name:?} is not a {kind:?} parameter"),
            ),
            None => refuse(
                "TG-SCENE-UNKNOWN-PARAMETER",
                format!("scene parameter {name:?} is not declared"),
            ),
        }
    }

    /// Sets a scene float parameter (must be finite).
    pub fn set_float(&mut self, name: &str, value: f64) -> SceneResult<()> {
        if !value.is_finite() {
            return refuse(
                "TG-SCENE-VALUE",
                format!("scene parameter {name:?} cannot be set to a non-finite value"),
            );
        }
        let index = self.param_index(name, ParamKind::Float)?;
        self.params[index].float_value = value;
        Ok(())
    }

    /// Sets a scene bool parameter.
    pub fn set_bool(&mut self, name: &str, value: bool) -> SceneResult<()> {
        let index = self.param_index(name, ParamKind::Bool)?;
        self.params[index].bool_value = value;
        Ok(())
    }

    /// Fires a scene trigger for this frame.
    pub fn fire_trigger(&mut self, name: &str) -> SceneResult<()> {
        let index = self.param_index(name, ParamKind::Trigger)?;
        self.params[index].trigger_pending = true;
        Ok(())
    }

    /// Selects a motion-set member on a character's active set.
    pub fn select_clip(
        &mut self,
        character: &str,
        layer: &str,
        state: &str,
        clip: &str,
    ) -> SceneResult<()> {
        let index = self.character_index(character)?;
        self.characters[index]
            .player
            .select_clip(layer, state, clip)
            .map_err(|e| from_state(&format!("select on {character:?}"), e))
    }

    /// Whole-set override swap: re-binds a character's running
    /// player to another of its listed state sets. Swapping to
    /// the active set is a no-op.
    pub fn swap(&mut self, character: &str, state_set: &str) -> SceneResult<()> {
        let index = self.character_index(character)?;
        let target = match self.scene.characters[index]
            .state_sets
            .iter()
            .position(|s| s.name == state_set)
        {
            Some(target) => target,
            None => {
                return refuse(
                    "TG-SCENE-SWAP-TARGET",
                    format!("character {character:?} lists no state set {state_set:?}"),
                );
            }
        };
        let rt = &mut self.characters[index];
        if rt.active_set == target {
            return Ok(());
        }
        let incoming = rt.templates[target].clone();
        rt.player
            .swap_set(incoming)
            .map_err(|e| from_state(&format!("swap of {character:?}"), e))?;
        rt.active_set = target;
        Ok(())
    }

    fn character_index(&self, name: &str) -> SceneResult<usize> {
        self.scene.character_index(name).ok_or_else(|| {
            SceneError::new(
                "TG-SCENE-UNKNOWN-CHARACTER",
                format!("character {name:?} is not declared"),
            )
        })
    }

    /// Advances the scene by exactly one frame (the order the
    /// module documentation fixes). A cue action the state
    /// layer refuses returns its typed refusal; load-time
    /// checks make that unreachable for every action but a
    /// script-driven state the scene could not foresee.
    pub fn step(&mut self) -> SceneResult<SceneFrame> {
        self.push_bindings()?;
        let holds: Vec<bool> = self
            .scene
            .cues
            .iter()
            .map(|cue| cue.when.iter().all(|term| self.term_holds(term)))
            .collect();
        let mut cues_fired = Vec::new();
        for cue_index in 0..self.scene.cues.len() {
            let rising = holds[cue_index] && !self.cue_held[cue_index];
            self.cue_held[cue_index] = holds[cue_index];
            if !rising {
                continue;
            }
            let cue = self.scene.cues[cue_index].clone();
            for action in &cue.actions {
                self.apply(action).map_err(|e| {
                    SceneError::new(e.code(), format!("cue {:?}: {}", cue.name, e.message()))
                })?;
            }
            cues_fired.push(cue.name);
        }
        let mut frames = Vec::with_capacity(self.characters.len());
        for (index, rt) in self.characters.iter_mut().enumerate() {
            let sample = rt.player.step();
            frames.push(CharacterFrame {
                character: self.scene.characters[index].name.clone(),
                state_set: self.scene.characters[index].state_sets[rt.active_set]
                    .name
                    .clone(),
                sample,
            });
        }
        for param in &mut self.params {
            param.trigger_pending = false;
        }
        let frame = SceneFrame {
            frame: self.frame,
            cues_fired,
            characters: frames,
        };
        self.frame += 1;
        Ok(frame)
    }

    fn push_bindings(&mut self) -> SceneResult<()> {
        for (index, character) in self.scene.characters.iter().enumerate() {
            for binding in &character.bindings {
                let scene_index = self
                    .scene
                    .parameters
                    .iter()
                    .position(|p| p.name == binding.scene)
                    .expect("validated at parse");
                let value = &self.params[scene_index];
                let player = &mut self.characters[index].player;
                let result = match self.scene.parameters[scene_index].kind {
                    ParamKind::Float => player.set_float(&binding.param, value.float_value),
                    ParamKind::Bool => player.set_bool(&binding.param, value.bool_value),
                    ParamKind::Trigger if value.trigger_pending => {
                        player.fire_trigger(&binding.param)
                    }
                    ParamKind::Trigger => Ok(()),
                };
                result.map_err(|e| from_state(&format!("binding on {:?}", character.name), e))?;
            }
        }
        Ok(())
    }

    fn term_holds(&self, term: &SceneTerm) -> bool {
        let param = |name: &str| -> &SceneParamRt {
            let index = self
                .scene
                .parameters
                .iter()
                .position(|p| p.name == name)
                .expect("validated at parse");
            &self.params[index]
        };
        match term {
            SceneTerm::InState {
                character,
                layer,
                state,
            } => {
                let index = self.scene.character_index(character).expect("validated");
                self.characters[index].player.layer_state(layer) == Some(state.as_str())
            }
            SceneTerm::Bool { param: name, is } => param(name).bool_value == *is,
            SceneTerm::Trigger { param: name } => param(name).trigger_pending,
            SceneTerm::Float {
                param: name,
                op,
                value,
            } => compare(op, param(name).float_value, *value),
        }
    }

    fn apply(&mut self, action: &CueAction) -> SceneResult<()> {
        match action {
            CueAction::Trigger { character, param } => {
                let index = self.character_index(character)?;
                self.characters[index]
                    .player
                    .fire_trigger(param)
                    .map_err(|e| from_state(&format!("trigger on {character:?}"), e))
            }
            CueAction::Set {
                character,
                param,
                value,
            } => {
                let index = self.character_index(character)?;
                let player = &mut self.characters[index].player;
                let result = match value {
                    SetValue::Float(v) => player.set_float(param, *v),
                    SetValue::Bool(b) => player.set_bool(param, *b),
                };
                result.map_err(|e| from_state(&format!("set on {character:?}"), e))
            }
            CueAction::Select {
                character,
                layer,
                state,
                clip,
            } => self.select_clip(character, layer, state, clip),
            CueAction::Swap {
                character,
                state_set,
            } => self.swap(character, state_set),
        }
    }

    /// Load-time reference checks against the state sets.
    fn check_references(&self) -> SceneResult<()> {
        for (index, character) in self.scene.characters.iter().enumerate() {
            let set = self.characters[index].player.set();
            for binding in &character.bindings {
                let scene_kind = self
                    .scene
                    .parameter(&binding.scene)
                    .expect("validated")
                    .kind;
                match set.parameter(&binding.param) {
                    Some(p) if p.kind == scene_kind => {}
                    Some(_) => {
                        return refuse(
                            "TG-SCENE-BIND-TYPE",
                            format!(
                                "character {:?}: scene parameter {:?} and parameter {:?} differ in type",
                                character.name, binding.scene, binding.param
                            ),
                        );
                    }
                    None => {
                        return refuse(
                            "TG-SCENE-UNKNOWN-PARAMETER",
                            format!(
                                "character {:?} binds parameter {:?}, which its state set does not declare",
                                character.name, binding.param
                            ),
                        );
                    }
                }
            }
        }
        for cue in &self.scene.cues {
            for term in &cue.when {
                self.check_term(cue, term)?;
            }
            for action in &cue.actions {
                self.check_action(cue, action)?;
            }
        }
        Ok(())
    }

    fn check_term(&self, cue: &Cue, term: &SceneTerm) -> SceneResult<()> {
        let SceneTerm::InState {
            character,
            layer,
            state,
        } = term
        else {
            return Ok(());
        };
        let index = self.character_index(character)?;
        let set = self.characters[index].player.set();
        let known = set
            .layer(layer)
            .is_some_and(|l| l.states.iter().any(|s| &s.name == state));
        if known {
            return Ok(());
        }
        refuse(
            "TG-SCENE-UNKNOWN-STATE",
            format!(
                "cue {:?}: character {character:?} has no state {state:?} in layer {layer:?}",
                cue.name
            ),
        )
    }

    fn check_action(&self, cue: &Cue, action: &CueAction) -> SceneResult<()> {
        let (character, param, kind) = match action {
            CueAction::Trigger { character, param } => (character, param, ParamKind::Trigger),
            CueAction::Set {
                character,
                param,
                value,
            } => {
                let kind = match value {
                    SetValue::Float(_) => ParamKind::Float,
                    SetValue::Bool(_) => ParamKind::Bool,
                };
                (character, param, kind)
            }
            CueAction::Select {
                character,
                layer,
                state,
                clip,
            } => return self.check_select(cue, character, layer, state, clip),
            CueAction::Swap { .. } => return Ok(()),
        };
        let index = self.character_index(character)?;
        let declared = self.characters[index].player.set().parameter(param);
        match declared {
            Some(p) if p.kind == kind => {}
            _ => {
                return refuse(
                    "TG-SCENE-ACTION-PARAM",
                    format!(
                        "cue {:?}: character {character:?} declares no {kind:?} parameter {param:?}",
                        cue.name
                    ),
                );
            }
        }
        let bound = self.scene.characters[index]
            .bindings
            .iter()
            .any(|b| &b.param == param);
        if bound && kind != ParamKind::Trigger {
            return refuse(
                "TG-SCENE-BOUND-PARAM",
                format!(
                    "cue {:?}: parameter {param:?} of {character:?} is bound to the scene; a cue may not also set it",
                    cue.name
                ),
            );
        }
        Ok(())
    }

    /// A cue `select` must hold in every state set the
    /// character can be on, so a swap cannot strand it.
    fn check_select(
        &self,
        cue: &Cue,
        character: &str,
        layer: &str,
        state: &str,
        clip: &str,
    ) -> SceneResult<()> {
        let index = self.character_index(character)?;
        for template in &self.characters[index].templates {
            let mut probe = template.clone();
            probe.select_clip(layer, state, clip).map_err(|e| {
                SceneError::new(
                    "TG-SCENE-SELECT",
                    format!(
                        "cue {:?}: select on {character:?} does not hold in state set {:?}: {}",
                        cue.name,
                        template.set().name,
                        e.message()
                    ),
                )
            })?;
        }
        Ok(())
    }
}

fn compare(op: &str, lhs: f64, rhs: f64) -> bool {
    match op {
        "<" => lhs < rhs,
        "<=" => lhs <= rhs,
        "==" => lhs == rhs,
        ">=" => lhs >= rhs,
        ">" => lhs > rhs,
        "!=" => lhs != rhs,
        _ => unreachable!("op validated at parse"),
    }
}

/// Clip documents by their `name`, each validated once.
fn index_clips<'a>(
    engine: &dyn ClipEngine,
    clip_documents: &[&'a [u8]],
) -> SceneResult<BTreeMap<String, &'a [u8]>> {
    let mut by_name: BTreeMap<String, &'a [u8]> = BTreeMap::new();
    for bytes in clip_documents {
        let report = engine
            .inspect_clip(bytes)
            .map_err(|e| SceneError::new(e.code(), format!("clip refuses: {}", e.message())))?;
        if by_name.insert(report.name.clone(), bytes).is_some() {
            return refuse(
                "TG-SCENE-DUPLICATE",
                format!("clip {:?} is supplied twice", report.name),
            );
        }
    }
    Ok(by_name)
}

/// State-set documents by name, each matched to the scene's
/// references (frozen, hash-identical, scene rate).
fn index_state_sets<'a>(
    engine: &dyn ClipEngine,
    scene: &Scene,
    state_set_documents: &[&'a [u8]],
) -> SceneResult<BTreeMap<String, &'a [u8]>> {
    let mut by_name: BTreeMap<String, &'a [u8]> = BTreeMap::new();
    for bytes in state_set_documents {
        let set = parse_state_set(engine, bytes).map_err(|e| from_state("state set refuses", e))?;
        // Every reference to this name (characters may share a
        // set) must name this document's freeze hash.
        let references: Vec<&SetRef> = scene
            .characters
            .iter()
            .flat_map(|c| c.state_sets.iter())
            .filter(|r| r.name == set.name)
            .collect();
        if references.is_empty() {
            return refuse(
                "TG-SCENE-UNKNOWN-SET",
                format!(
                    "supplied state set {:?} is not referenced by the scene",
                    set.name
                ),
            );
        }
        let Some(hash) = &set.freeze_sha256 else {
            return refuse(
                "TG-SCENE-SET-UNFROZEN",
                format!("state set {:?} carries no freeze block", set.name),
            );
        };
        if let Some(reference) = references.iter().find(|r| &r.sha256 != hash) {
            return refuse(
                "TG-SCENE-SET-HASH",
                format!(
                    "state set {:?} freeze hash {hash} does not match the scene's {}",
                    set.name, reference.sha256
                ),
            );
        }
        if (set.rate_num, set.rate_den) != (scene.rate_num, scene.rate_den) {
            return refuse(
                "TG-SCENE-RATE-MISMATCH",
                format!(
                    "state set {:?} runs at {}/{}, the scene at {}/{}",
                    set.name, set.rate_num, set.rate_den, scene.rate_num, scene.rate_den
                ),
            );
        }
        if by_name.insert(set.name.clone(), bytes).is_some() {
            return refuse(
                "TG-SCENE-DUPLICATE",
                format!("state set {:?} is supplied twice", set.name),
            );
        }
    }
    Ok(by_name)
}

fn load_character(
    engine: &dyn ClipEngine,
    scene: &Scene,
    character: &SceneCharacter,
    sets_by_name: &BTreeMap<String, &[u8]>,
    clips_by_name: &BTreeMap<String, &[u8]>,
) -> SceneResult<CharacterRt> {
    assert!(!character.state_sets.is_empty(), "validated at parse");
    let mut templates = Vec::with_capacity(character.state_sets.len());
    for reference in &character.state_sets {
        let Some(bytes) = sets_by_name.get(&reference.name) else {
            return refuse(
                "TG-SCENE-SET-MISSING",
                format!(
                    "state set {:?} for {:?} was not supplied",
                    reference.name, character.name
                ),
            );
        };
        let set = parse_state_set(engine, bytes).map_err(|e| from_state("state set refuses", e))?;
        let mut clips: Vec<&[u8]> = Vec::with_capacity(set.clips.len());
        for clip in &set.clips {
            match clips_by_name.get(&clip.name) {
                Some(bytes) => clips.push(bytes),
                None => {
                    return refuse(
                        "TG-SCENE-CLIP-MISSING",
                        format!(
                            "clip {:?} registered by state set {:?} was not supplied",
                            clip.name, set.name
                        ),
                    );
                }
            }
        }
        let player = StatePlayer::load(engine, set, &clips)
            .map_err(|e| from_state(&format!("state set {:?}", reference.name), e))?;
        templates.push(player);
    }
    // Every override must swap in cleanly at load (the dry run
    // is the real swap, on a scratch clone).
    for template in templates.iter().skip(1) {
        let mut scratch = templates[0].clone();
        scratch.swap_set(template.clone()).map_err(|e| {
            from_state(
                &format!(
                    "override set for {:?} in scene {:?}",
                    character.name, scene.name
                ),
                e,
            )
        })?;
    }
    Ok(CharacterRt {
        player: templates[0].clone(),
        active_set: 0,
        templates,
    })
}

// ---------------------------------------------------------------------
// Scripted runs + trace (the hand surface and twin-run witness).
// Script grammar, one directive per line (`#` comments):
//
//   frames <n>
//   at <frame> set <scene-parameter> <value>
//   at <frame> trigger <scene-parameter>
//   at <frame> select <character> <layer> <state> <clip>
//   at <frame> swap <character> <state-set>
// ---------------------------------------------------------------------

/// One scripted scene command.
#[derive(Debug, Clone, PartialEq)]
pub enum SceneAction {
    /// Set a scene float parameter.
    SetFloat(String, f64),
    /// Set a scene bool parameter.
    SetBool(String, bool),
    /// Fire a scene trigger.
    Trigger(String),
    /// Select: character, layer, state, clip.
    Select(String, String, String, String),
    /// Swap: character, state set.
    Swap(String, String),
}

/// A parsed scene script.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneScript {
    /// Total frames to evaluate.
    pub frames: u64,
    /// Commands by frame, in script order within a frame.
    pub commands: Vec<(u64, SceneAction)>,
}

/// Parses a scene script (parameter types and names checked).
pub fn parse_scene_script(text: &str, scene: &Scene) -> SceneResult<SceneScript> {
    let mut frames: Option<u64> = None;
    let mut commands: Vec<(u64, SceneAction)> = Vec::new();
    for (line_no, raw) in text.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let bad = |message: String| -> SceneError {
            SceneError::new(
                "TG-SCENE-SCRIPT",
                format!("script line {}: {message}", line_no + 1),
            )
        };
        let parts: Vec<&str> = line.split_whitespace().collect();
        if let ["frames", n] = parts.as_slice() {
            if frames.is_some() {
                return Err(bad("frames is declared twice".to_string()));
            }
            let n: u64 = n
                .parse()
                .map_err(|_| bad("frames is not a non-negative integer".to_string()))?;
            if n > SCENE_FRAMES_MAX {
                return Err(bad(format!("frames {n} exceeds {SCENE_FRAMES_MAX}")));
            }
            frames = Some(n);
            continue;
        }
        let (at, rest) = match parts.as_slice() {
            ["at", f, rest @ ..] => (
                f.parse::<u64>()
                    .map_err(|_| bad("at frame is not a non-negative integer".to_string()))?,
                rest,
            ),
            _ => return Err(bad(format!("unrecognised directive {line:?}"))),
        };
        let action = script_action(rest, scene).map_err(bad)?;
        if commands.len() >= SCENE_SCRIPT_COMMANDS_MAX {
            return Err(bad(format!(
                "more than {SCENE_SCRIPT_COMMANDS_MAX} commands"
            )));
        }
        commands.push((at, action));
    }
    let Some(frames) = frames else {
        return refuse("TG-SCENE-SCRIPT", "the script declares no frames count");
    };
    if let Some((frame, _)) = commands.iter().find(|(f, _)| *f >= frames) {
        return refuse(
            "TG-SCENE-SCRIPT",
            format!("a command is scheduled at frame {frame}, outside the {frames}-frame run"),
        );
    }
    Ok(SceneScript { frames, commands })
}

fn script_action(rest: &[&str], scene: &Scene) -> Result<SceneAction, String> {
    match rest {
        ["set", param, value] => match scene.parameter(param).map(|p| p.kind) {
            Some(ParamKind::Float) => {
                let v: f64 = value.parse().map_err(|_| "set value is not a number")?;
                if !v.is_finite() {
                    return Err("set value is not finite".to_string());
                }
                Ok(SceneAction::SetFloat(param.to_string(), v))
            }
            Some(ParamKind::Bool) => match *value {
                "true" => Ok(SceneAction::SetBool(param.to_string(), true)),
                "false" => Ok(SceneAction::SetBool(param.to_string(), false)),
                _ => Err("set value for a bool parameter is not true|false".to_string()),
            },
            Some(ParamKind::Trigger) => {
                Err("a trigger parameter is fired with `trigger`, not `set`".to_string())
            }
            None => Err(format!("set names undeclared scene parameter {param:?}")),
        },
        ["trigger", param] => match scene.parameter(param).map(|p| p.kind) {
            Some(ParamKind::Trigger) => Ok(SceneAction::Trigger(param.to_string())),
            _ => Err(format!(
                "trigger names {param:?}, not a declared scene trigger"
            )),
        },
        ["select", character, layer, state, clip] => {
            if scene.character_index(character).is_none() {
                return Err(format!("select names undeclared character {character:?}"));
            }
            Ok(SceneAction::Select(
                character.to_string(),
                layer.to_string(),
                state.to_string(),
                clip.to_string(),
            ))
        }
        ["swap", character, set] => {
            let Some(index) = scene.character_index(character) else {
                return Err(format!("swap names undeclared character {character:?}"));
            };
            if !scene.characters[index]
                .state_sets
                .iter()
                .any(|s| s.name == *set)
            {
                return Err(format!(
                    "character {character:?} lists no state set {set:?}"
                ));
            }
            Ok(SceneAction::Swap(character.to_string(), set.to_string()))
        }
        _ => Err(format!("unrecognised command {:?}", rest.join(" "))),
    }
}

/// Runs a script: commands scheduled at a frame apply, in
/// script order, before that frame's step.
pub fn run_scene_script(
    player: &mut ScenePlayer,
    script: &SceneScript,
) -> SceneResult<Vec<SceneFrame>> {
    let capacity = usize::try_from(script.frames).unwrap_or(0);
    let mut out = Vec::with_capacity(capacity);
    for frame in 0..script.frames {
        for (at, action) in &script.commands {
            if *at != frame {
                continue;
            }
            match action {
                SceneAction::SetFloat(name, value) => player.set_float(name, *value)?,
                SceneAction::SetBool(name, value) => player.set_bool(name, *value)?,
                SceneAction::Trigger(name) => player.fire_trigger(name)?,
                SceneAction::Select(character, layer, state, clip) => {
                    player.select_clip(character, layer, state, clip)?
                }
                SceneAction::Swap(character, set) => player.swap(character, set)?,
            }
        }
        out.push(player.step()?);
    }
    Ok(out)
}

/// One character's per-frame trace line: exactly the state
/// layer's [`trace_lines`] line for the sample (so a scene's
/// per-character trace is comparable to a lone state player's).
pub fn character_trace_line(frame: &CharacterFrame) -> String {
    trace_lines(std::slice::from_ref(&frame.sample))
        .pop()
        .expect("one sample yields one line")
}

/// The scene trace: one line per frame — every character's
/// state-layer line with its active set, then fired cues.
pub fn scene_trace_lines(frames: &[SceneFrame]) -> Vec<String> {
    frames
        .iter()
        .map(|frame| {
            let mut line = format!("scene f={}", frame.frame);
            for character in &frame.characters {
                line.push_str(&format!(
                    " | {}@{} {}",
                    character.character,
                    character.state_set,
                    character_trace_line(character)
                ));
            }
            if !frame.cues_fired.is_empty() {
                line.push_str(&format!(" | cues={}", frame.cues_fired.join(",")));
            }
            line
        })
        .collect()
}

/// The whole-run digest: SHA-256 of the joined scene trace.
pub fn scene_trace_digest(frames: &[SceneFrame]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(scene_trace_lines(frames).join("\n").as_bytes());
    let mut hex = String::with_capacity(64);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}
