//! `torogao-motion-state/1` — the deterministic state layer over
//! `torogao-motion-clip/2` (animation-gap census layer 10, gap
//! G-2). Sequencing is by code, not by parameter graphs: named
//! states, named motion sets, baked transitions.
//! This module is that mechanism in the estate's format law: a
//! state-set document (canonical JSON, freeze-hash identity,
//! integer frames only, rational rate) plus a deterministic
//! integer-frame evaluator. No float time, no wall clock, no RNG
//! anywhere: a scripted command sequence replays bit-identically
//! (the twin-run gate in the G-2 battery proves it).
//!
//! Document shape (registered in FORMATS.md):
//!
//! - `format`: the string `torogao-motion-state/1`.
//! - `name`: state-set name (at most 128 bytes).
//! - `rig`: hierarchy SHA-256, the same identity rule as clips.
//! - `rate`: rational `{num, den}` of positive integers. Every
//!   duration in the document is an integer frame count at this
//!   rate; a float anywhere a frame count is expected refuses
//!   `TG-STATE-FLOAT-FRAME`.
//! - `parameters`: named, typed — `float` (finite f64 channel),
//!   `bool`, `trigger` (edge: set by code, read by transitions
//!   during the frame it is set, consumed by the first
//!   transition that fires on it, auto-cleared at the frame
//!   boundary).
//! - `clips`: the clip registry — `{name, sha256}` pairs naming
//!   motion-clip/2 documents by name + freeze hash. The player
//!   refuses a clip whose freeze hash does not match
//!   (`TG-STATE-CLIP-HASH`); it never silently substitutes.
//! - `motion_sets`: named clip libraries (the references'
//!   motion-set classes): `{name, clips}` — a state names a set
//!   instead of a clip, and code selects the member by name
//!   (the state's `default` member plays until selected).
//! - `layers`: ordered. Layer 0 is the base `override` layer;
//!   later layers are `override` or `additive` (componentwise
//!   addition of weight × sample) with a `weight` that is a
//!   constant or a float-parameter reference. Each layer has
//!   named `states` (`{name, clip|motion_set, default?, loop}`)
//!   and `transitions` (`{from, to, crossfade_frames, when}`).
//! - `when` is exactly one condition: `{"bool": p, "is": b}`,
//!   `{"trigger": p}`, `{"float": p, "op": op, "value": v}`,
//!   or `{"finished": true}` (the from-state is a non-looping
//!   state that has played its last frame).
//! - `freeze`: `{sha256, compiler, band}` exactly as
//!   motion-clip/2 — SHA-256 of the canonical document minus
//!   the freeze block. A state set's identity IS its freeze
//!   hash.
//!
//! Evaluator semantics (integer-frame stepping, fixed order):
//! per frame — (1) scripted commands apply in script order;
//! (2) each layer, in document order, fires at most one
//! transition: the first (document order) whose `from` is the
//! layer's current state and whose condition holds; a trigger
//! condition that fires consumes the trigger, so a second
//! transition reading the same trigger in the same frame does
//! not fire; (3) every active state samples at its playhead
//! and advances exactly one frame. A crossfade of length N
//! occupies frames `t ..= t+N-1` with incoming weight
//! `(k+1)/N` at offset `k`; at frame `t+N` the source
//! contributes exactly zero. A zero-length crossfade is a hard
//! cut at the transition frame. Layers compose in document
//! order: override replaces, additive adds weight × sample.
//! Only numeric clip channels are blended; part-set, exposure,
//! and event lanes are carried by clips, not blended here.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use serde_json::Value;

use crate::clip_seam::{ChannelKind, ClipEngine, ClipPlayback, INPUT_BYTES_MAX};

/// The format stamp. This constant is the one match site for
/// the token; every comparison goes through it.
pub const MOTION_STATE_FORMAT: &str = "torogao-motion-state/1";

/// State-set and member name byte ceiling.
pub const STATE_NAME_BYTES_MAX: usize = 128;

/// A typed refusal from the state layer: a stable `TG-STATE-`
/// code plus a human message, the shape this crate's surfaces
/// report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateError {
    code: String,
    message: String,
}

impl StateError {
    fn new(code: impl Into<String>, message: impl Into<String>) -> StateError {
        StateError {
            code: code.into(),
            message: message.into(),
        }
    }

    /// The stable machine-readable code (for example
    /// `TG-STATE-FLOAT-FRAME`).
    pub fn code(&self) -> &str {
        &self.code
    }

    /// The human-readable explanation.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for StateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for StateError {}

/// The result type every state-layer operation returns.
pub type StateResult<T> = Result<T, StateError>;

fn refuse<T>(code: &str, message: impl Into<String>) -> StateResult<T> {
    Err(StateError::new(code, message))
}

/// A declared parameter's type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamKind {
    /// A finite f64 value channel.
    Float,
    /// A boolean channel.
    Bool,
    /// An edge channel: set by code, consumed by the first
    /// transition that fires on it, cleared at frame end.
    Trigger,
}

/// One declared parameter.
#[derive(Debug, Clone, PartialEq)]
pub struct Parameter {
    /// Parameter name (unique in the document).
    pub name: String,
    /// Its type.
    pub kind: ParamKind,
    /// Default for `Float` parameters (0.0 when undeclared).
    pub default_float: f64,
    /// Default for `Bool` parameters (false when undeclared).
    pub default_bool: bool,
}

/// One clip registry entry: a motion-clip/2 document named by
/// name + freeze hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipRef {
    /// Clip name (matches the clip document's `name`).
    pub name: String,
    /// The clip's freeze hash (lowercase hex SHA-256).
    pub sha256: String,
}

/// A named motion set: an ordered library of registry clips.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MotionSet {
    /// Set name (unique in the document).
    pub name: String,
    /// Member clip names, in document order (all registered).
    pub clips: Vec<String>,
}

/// What a state plays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StateSource {
    /// A single registry clip.
    Clip(String),
    /// A motion set; `default` plays until code selects a
    /// member by name.
    Set {
        /// The set's name.
        name: String,
        /// The member clip that plays when none is selected.
        default: String,
    },
}

/// One named state in a layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    /// State name (unique in its layer).
    pub name: String,
    /// What the state plays.
    pub source: StateSource,
    /// True when the state loops its clip instead of playing
    /// once and holding at the end.
    pub looping: bool,
}

/// A float comparison operator for `when` conditions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmpOp {
    /// `<`
    Lt,
    /// `<=`
    Le,
    /// `==`
    Eq,
    /// `>=`
    Ge,
    /// `>`
    Gt,
    /// `!=`
    Ne,
}

impl CmpOp {
    fn apply(self, lhs: f64, rhs: f64) -> bool {
        match self {
            CmpOp::Lt => lhs < rhs,
            CmpOp::Le => lhs <= rhs,
            CmpOp::Eq => lhs == rhs,
            CmpOp::Ge => lhs >= rhs,
            CmpOp::Gt => lhs > rhs,
            CmpOp::Ne => lhs != rhs,
        }
    }
}

/// A transition condition: exactly one form per transition.
#[derive(Debug, Clone, PartialEq)]
pub enum Condition {
    /// A bool parameter equals `is`.
    Bool {
        /// The parameter's name.
        param: String,
        /// The value it must equal.
        is: bool,
    },
    /// A trigger parameter was fired this frame.
    Trigger {
        /// The parameter's name.
        param: String,
    },
    /// A float parameter compares against a constant.
    Float {
        /// The parameter's name.
        param: String,
        /// The comparison.
        op: CmpOp,
        /// The constant compared against (finite).
        value: f64,
    },
    /// The from-state is non-looping and has played its last
    /// frame.
    Finished,
}

/// One transition in a layer.
#[derive(Debug, Clone, PartialEq)]
pub struct Transition {
    /// The state the layer must be in.
    pub from: String,
    /// The state entered when the transition fires.
    pub to: String,
    /// Crossfade length in integer frames (0 = hard cut).
    pub crossfade_frames: u64,
    /// The condition that fires it.
    pub when: Condition,
}

/// An additive layer's weight.
#[derive(Debug, Clone, PartialEq)]
pub enum LayerWeight {
    /// A constant weight.
    Constant(f64),
    /// A float parameter's current value.
    Parameter(String),
}

/// One layer of a state set.
#[derive(Debug, Clone, PartialEq)]
pub struct Layer {
    /// Layer name (unique in the document).
    pub name: String,
    /// True for an additive layer, false for override.
    pub additive: bool,
    /// The layer weight (additive layers only).
    pub weight: Option<LayerWeight>,
    /// Index of the initial state in `states`.
    pub initial: usize,
    /// The layer's states, in document order.
    pub states: Vec<State>,
    /// The layer's transitions, in document order (the
    /// evaluation order).
    pub transitions: Vec<Transition>,
}

/// A parsed, validated `torogao-motion-state/1` document.
#[derive(Debug, Clone, PartialEq)]
pub struct StateSet {
    /// State-set name.
    pub name: String,
    /// Rig hierarchy hash the set was authored against.
    pub rig: String,
    /// Frame-rate numerator.
    pub rate_num: u64,
    /// Frame-rate denominator.
    pub rate_den: u64,
    /// Declared parameters, in document order.
    pub parameters: Vec<Parameter>,
    /// The clip registry, in document order.
    pub clips: Vec<ClipRef>,
    /// Motion sets, in document order.
    pub motion_sets: Vec<MotionSet>,
    /// Layers, in document order (evaluation order).
    pub layers: Vec<Layer>,
    /// The freeze hash, when the document is frozen.
    pub freeze_sha256: Option<String>,
}

impl StateSet {
    /// Looks up a parameter by name.
    pub fn parameter(&self, name: &str) -> Option<&Parameter> {
        self.parameters.iter().find(|p| p.name == name)
    }

    /// Looks up a layer by name.
    pub fn layer(&self, name: &str) -> Option<&Layer> {
        self.layers.iter().find(|l| l.name == name)
    }
}

/// What a successful validation established about the
/// document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateReport {
    /// The state-set name.
    pub name: String,
    /// Layer count.
    pub layers: usize,
    /// Total state count across layers.
    pub states: usize,
    /// Total transition count across layers.
    pub transitions: usize,
    /// Parameter count.
    pub parameters: usize,
    /// Registry clip count.
    pub clips: usize,
    /// The freeze hash, when the document is frozen.
    pub freeze_sha256: Option<String>,
}

fn is_hex_sha256(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn member_name(value: &Value, what: &str) -> StateResult<String> {
    let name = value
        .as_str()
        .ok_or_else(|| StateError::new("TG-STATE-NAME", format!("{what} name is not a string")))?;
    if name.is_empty() || name.len() > STATE_NAME_BYTES_MAX {
        return refuse(
            "TG-STATE-NAME",
            format!(
                "{what} name is {} bytes; must be 1..={STATE_NAME_BYTES_MAX}",
                name.len()
            ),
        );
    }
    Ok(name.to_string())
}

/// Reads a required integer frame count: a float (even an
/// integral one) refuses `TG-STATE-FLOAT-FRAME`, a negative
/// integer refuses `TG-STATE-NEGATIVE-FRAME`.
fn frame_count(value: &Value, what: &str) -> StateResult<u64> {
    if let Some(n) = value.as_u64() {
        return Ok(n);
    }
    if let Some(n) = value.as_i64() {
        if n < 0 {
            return refuse(
                "TG-STATE-NEGATIVE-FRAME",
                format!("{what} is {n}; frame counts are non-negative"),
            );
        }
        return Ok(n as u64);
    }
    refuse(
        "TG-STATE-FLOAT-FRAME",
        format!("{what} is not an integer frame count; float frames refuse"),
    )
}

fn finite_number(value: &Value, what: &str) -> StateResult<f64> {
    match value.as_f64() {
        Some(v) if v.is_finite() => Ok(v),
        _ => refuse(
            "TG-STATE-PARAM-VALUE",
            format!("{what} is not a finite number"),
        ),
    }
}

/// Validates a state-set document from its bytes. A document
/// carrying a freeze block is held to the frozen rule (the
/// hash must reproduce).
pub fn validate_state_set(engine: &dyn ClipEngine, bytes: &[u8]) -> StateResult<StateReport> {
    if bytes.len() > INPUT_BYTES_MAX {
        return refuse(
            "TG-STATE-TOO-LARGE",
            format!(
                "document is {} bytes, over the {INPUT_BYTES_MAX} byte limit",
                bytes.len()
            ),
        );
    }
    let doc: Value = serde_json::from_slice(bytes).map_err(|error| {
        StateError::new(
            "TG-STATE-NOT-JSON",
            format!("document is not JSON: {error}"),
        )
    })?;
    validate_state_document(engine, &doc)
}

/// Validates an already-parsed document (see
/// [`validate_state_set`]).
pub fn validate_state_document(engine: &dyn ClipEngine, doc: &Value) -> StateResult<StateReport> {
    let set = parse_state_document(engine, doc)?;
    Ok(StateReport {
        name: set.name.clone(),
        layers: set.layers.len(),
        states: set.layers.iter().map(|l| l.states.len()).sum(),
        transitions: set.layers.iter().map(|l| l.transitions.len()).sum(),
        parameters: set.parameters.len(),
        clips: set.clips.len(),
        freeze_sha256: set.freeze_sha256.clone(),
    })
}

/// Parses and validates a state-set document from its bytes,
/// returning the typed document the player consumes.
pub fn parse_state_set(engine: &dyn ClipEngine, bytes: &[u8]) -> StateResult<StateSet> {
    if bytes.len() > INPUT_BYTES_MAX {
        return refuse(
            "TG-STATE-TOO-LARGE",
            format!(
                "document is {} bytes, over the {INPUT_BYTES_MAX} byte limit",
                bytes.len()
            ),
        );
    }
    let doc: Value = serde_json::from_slice(bytes).map_err(|error| {
        StateError::new(
            "TG-STATE-NOT-JSON",
            format!("document is not JSON: {error}"),
        )
    })?;
    parse_state_document(engine, &doc)
}

/// Freezes a working document: validates it and returns the
/// document with its freeze block inserted. The input is not
/// mutated.
pub fn freeze_state_document(
    engine: &dyn ClipEngine,
    doc: &Value,
    compiler: &str,
    band: &str,
) -> StateResult<Value> {
    let root = doc.as_object().ok_or_else(|| {
        StateError::new("TG-STATE-NOT-OBJECT", "the document root is not an object")
    })?;
    if root.contains_key("freeze") {
        return refuse(
            "TG-STATE-ALREADY-FROZEN",
            "the document already carries a freeze block; edit a thawed copy",
        );
    }
    parse_state_document(engine, doc)?;
    let mut frozen = doc.clone();
    let hash = engine.freeze_hash(&frozen);
    let freeze = serde_json::json!({
        "band": band,
        "compiler": compiler,
        "sha256": hash,
    });
    frozen
        .as_object_mut()
        .expect("root checked above")
        .insert("freeze".to_string(), freeze);
    Ok(frozen)
}

/// The full validation + typed parse, in specification order
/// (deterministic first error).
fn parse_state_document(engine: &dyn ClipEngine, doc: &Value) -> StateResult<StateSet> {
    let root = doc.as_object().ok_or_else(|| {
        StateError::new("TG-STATE-NOT-OBJECT", "the document root is not an object")
    })?;

    // The format stamp: the one match site.
    match root.get("format").and_then(Value::as_str) {
        Some(token) if token == MOTION_STATE_FORMAT => {}
        Some(token) => {
            return refuse(
                "TG-STATE-FORMAT",
                format!("format is {token:?}, not {MOTION_STATE_FORMAT:?}"),
            );
        }
        None => {
            return refuse("TG-STATE-FORMAT", "the document carries no format stamp");
        }
    }

    let name = match root.get("name") {
        Some(value) => member_name(value, "state-set")?,
        None => return refuse("TG-STATE-NAME", "the document carries no name"),
    };

    let rig = match root.get("rig").and_then(Value::as_str) {
        Some(text) if is_hex_sha256(text) => text.to_string(),
        _ => {
            return refuse(
                "TG-STATE-RIG",
                "rig is not a lowercase hex SHA-256 hierarchy hash",
            );
        }
    };

    let (rate_num, rate_den) = match root.get("rate") {
        Some(Value::Object(rate)) => {
            let num = rate.get("num").and_then(Value::as_u64);
            let den = rate.get("den").and_then(Value::as_u64);
            match (num, den) {
                (Some(n), Some(d)) if n > 0 && d > 0 => (n, d),
                _ => {
                    return refuse(
                        "TG-STATE-RATE",
                        "rate must be {num, den} of positive integers",
                    );
                }
            }
        }
        _ => return refuse("TG-STATE-RATE", "the document carries no rational rate"),
    };

    // Parameters.
    let mut parameters: Vec<Parameter> = Vec::new();
    match root.get("parameters") {
        Some(Value::Array(items)) => {
            for item in items {
                let obj = item.as_object().ok_or_else(|| {
                    StateError::new("TG-STATE-PARAMETER", "a parameter is not an object")
                })?;
                let pname = match obj.get("name") {
                    Some(value) => member_name(value, "parameter")?,
                    None => return refuse("TG-STATE-PARAMETER", "a parameter carries no name"),
                };
                if parameters.iter().any(|p: &Parameter| p.name == pname) {
                    return refuse(
                        "TG-STATE-DUPLICATE-PARAMETER",
                        format!("parameter {pname:?} is declared twice"),
                    );
                }
                let kind = match obj.get("type").and_then(Value::as_str) {
                    Some("float") => ParamKind::Float,
                    Some("bool") => ParamKind::Bool,
                    Some("trigger") => ParamKind::Trigger,
                    other => {
                        return refuse(
                            "TG-STATE-PARAMETER",
                            format!("parameter {pname:?} has unknown type {other:?}"),
                        );
                    }
                };
                let mut parameter = Parameter {
                    name: pname.clone(),
                    kind,
                    default_float: 0.0,
                    default_bool: false,
                };
                match (kind, obj.get("default")) {
                    (ParamKind::Float, Some(value)) => {
                        parameter.default_float =
                            finite_number(value, &format!("parameter {pname:?} default"))?;
                    }
                    (ParamKind::Bool, Some(Value::Bool(b))) => {
                        parameter.default_bool = *b;
                    }
                    (ParamKind::Bool, Some(_)) => {
                        return refuse(
                            "TG-STATE-PARAM-VALUE",
                            format!("parameter {pname:?} default is not a bool"),
                        );
                    }
                    (ParamKind::Trigger, Some(_)) => {
                        return refuse(
                            "TG-STATE-PARAM-VALUE",
                            format!(
                                "trigger parameter {pname:?} carries a default; triggers are edges and hold no value"
                            ),
                        );
                    }
                    _ => {}
                }
                parameters.push(parameter);
            }
        }
        Some(_) => return refuse("TG-STATE-PARAMETER", "parameters is not an array"),
        None => {}
    }

    // Clip registry.
    let mut clips: Vec<ClipRef> = Vec::new();
    match root.get("clips") {
        Some(Value::Array(items)) => {
            for item in items {
                let obj = item.as_object().ok_or_else(|| {
                    StateError::new("TG-STATE-CLIP", "a clip registry entry is not an object")
                })?;
                let cname = match obj.get("name") {
                    Some(value) => member_name(value, "clip")?,
                    None => {
                        return refuse("TG-STATE-CLIP", "a clip registry entry carries no name");
                    }
                };
                if clips.iter().any(|c: &ClipRef| c.name == cname) {
                    return refuse(
                        "TG-STATE-DUPLICATE-CLIP",
                        format!("clip {cname:?} is registered twice"),
                    );
                }
                let sha = match obj.get("sha256").and_then(Value::as_str) {
                    Some(text) if is_hex_sha256(text) => text.to_string(),
                    _ => {
                        return refuse(
                            "TG-STATE-CLIP",
                            format!("clip {cname:?} sha256 is not a lowercase hex freeze hash"),
                        );
                    }
                };
                clips.push(ClipRef {
                    name: cname,
                    sha256: sha,
                });
            }
        }
        Some(_) => return refuse("TG-STATE-CLIP", "clips is not an array"),
        None => {}
    }
    let clip_known = |n: &str| clips.iter().any(|c| c.name == n);

    // Motion sets.
    let mut motion_sets: Vec<MotionSet> = Vec::new();
    match root.get("motion_sets") {
        Some(Value::Array(items)) => {
            for item in items {
                let obj = item.as_object().ok_or_else(|| {
                    StateError::new("TG-STATE-SET", "a motion set is not an object")
                })?;
                let sname = match obj.get("name") {
                    Some(value) => member_name(value, "motion set")?,
                    None => return refuse("TG-STATE-SET", "a motion set carries no name"),
                };
                if motion_sets.iter().any(|s: &MotionSet| s.name == sname) {
                    return refuse(
                        "TG-STATE-DUPLICATE-SET",
                        format!("motion set {sname:?} is declared twice"),
                    );
                }
                let members = match obj.get("clips") {
                    Some(Value::Array(list)) if !list.is_empty() => list,
                    _ => {
                        return refuse(
                            "TG-STATE-SET",
                            format!("motion set {sname:?} has no member clips"),
                        );
                    }
                };
                let mut names = Vec::new();
                for member in members {
                    let mname = match member.as_str() {
                        Some(text) => text.to_string(),
                        None => {
                            return refuse(
                                "TG-STATE-SET",
                                format!("motion set {sname:?} has a non-string member"),
                            );
                        }
                    };
                    if !clip_known(&mname) {
                        return refuse(
                            "TG-STATE-UNKNOWN-CLIP",
                            format!("motion set {sname:?} names unregistered clip {mname:?}"),
                        );
                    }
                    names.push(mname);
                }
                motion_sets.push(MotionSet {
                    name: sname,
                    clips: names,
                });
            }
        }
        Some(_) => return refuse("TG-STATE-SET", "motion_sets is not an array"),
        None => {}
    }
    let set_known = |n: &str| motion_sets.iter().find(|s| s.name == n);

    // Layers.
    let layer_items = match root.get("layers") {
        Some(Value::Array(items)) if !items.is_empty() => items.clone(),
        _ => return refuse("TG-STATE-EMPTY", "the document declares no layers"),
    };
    let mut layers: Vec<Layer> = Vec::new();
    for (layer_index, item) in layer_items.iter().enumerate() {
        let obj = item
            .as_object()
            .ok_or_else(|| StateError::new("TG-STATE-LAYER", "a layer is not an object"))?;
        let lname = match obj.get("name") {
            Some(value) => member_name(value, "layer")?,
            None => return refuse("TG-STATE-LAYER", "a layer carries no name"),
        };
        if layers.iter().any(|l: &Layer| l.name == lname) {
            return refuse(
                "TG-STATE-DUPLICATE-LAYER",
                format!("layer {lname:?} is declared twice"),
            );
        }
        let additive = match obj.get("kind").and_then(Value::as_str) {
            Some("override") => false,
            Some("additive") => true,
            other => {
                return refuse(
                    "TG-STATE-LAYER-KIND",
                    format!("layer {lname:?} has unknown kind {other:?}"),
                );
            }
        };
        if layer_index == 0 && additive {
            return refuse(
                "TG-STATE-LAYER-KIND",
                "layer 0 is the base layer and must be override",
            );
        }
        let weight = match (additive, obj.get("weight")) {
            (true, Some(Value::Number(n))) => match n.as_f64() {
                Some(w) if w.is_finite() && w >= 0.0 => Some(LayerWeight::Constant(w)),
                _ => {
                    return refuse(
                        "TG-STATE-WEIGHT",
                        format!("layer {lname:?} weight is not a finite non-negative number"),
                    );
                }
            },
            (true, Some(Value::String(pname))) => {
                match parameters.iter().find(|p| &p.name == pname) {
                    Some(p) if p.kind == ParamKind::Float => {
                        Some(LayerWeight::Parameter(pname.clone()))
                    }
                    Some(_) => {
                        return refuse(
                            "TG-STATE-WEIGHT",
                            format!(
                                "layer {lname:?} weight parameter {pname:?} is not a float parameter"
                            ),
                        );
                    }
                    None => {
                        return refuse(
                            "TG-STATE-UNKNOWN-PARAMETER",
                            format!("layer {lname:?} weight names undeclared parameter {pname:?}"),
                        );
                    }
                }
            }
            (true, _) => {
                return refuse(
                    "TG-STATE-WEIGHT",
                    format!("additive layer {lname:?} carries no weight"),
                );
            }
            (false, Some(_)) => {
                return refuse(
                    "TG-STATE-WEIGHT",
                    format!(
                        "override layer {lname:?} carries a weight; override weight is 1 by definition"
                    ),
                );
            }
            (false, None) => None,
        };

        // States.
        let state_items = match obj.get("states") {
            Some(Value::Array(items)) if !items.is_empty() => items.clone(),
            _ => {
                return refuse(
                    "TG-STATE-EMPTY",
                    format!("layer {lname:?} declares no states"),
                );
            }
        };
        let mut states: Vec<State> = Vec::new();
        for sitem in &state_items {
            let sobj = sitem
                .as_object()
                .ok_or_else(|| StateError::new("TG-STATE-STATE", "a state is not an object"))?;
            let sname = match sobj.get("name") {
                Some(value) => member_name(value, "state")?,
                None => return refuse("TG-STATE-STATE", "a state carries no name"),
            };
            if states.iter().any(|s: &State| s.name == sname) {
                return refuse(
                    "TG-STATE-DUPLICATE-STATE",
                    format!("layer {lname:?} declares state {sname:?} twice"),
                );
            }
            let source = match (sobj.get("clip"), sobj.get("motion_set")) {
                (Some(Value::String(cname)), None) => {
                    if !clip_known(cname) {
                        return refuse(
                            "TG-STATE-UNKNOWN-CLIP",
                            format!("state {sname:?} names unregistered clip {cname:?}"),
                        );
                    }
                    StateSource::Clip(cname.clone())
                }
                (None, Some(Value::String(setname))) => {
                    let set = match set_known(setname) {
                        Some(set) => set,
                        None => {
                            return refuse(
                                "TG-STATE-UNKNOWN-SET",
                                format!("state {sname:?} names undeclared motion set {setname:?}"),
                            );
                        }
                    };
                    let default = match sobj.get("default") {
                        Some(Value::String(dname)) => {
                            if !set.clips.iter().any(|c| c == dname) {
                                return refuse(
                                    "TG-STATE-SET",
                                    format!(
                                        "state {sname:?} default {dname:?} is not a member of set {setname:?}"
                                    ),
                                );
                            }
                            dname.clone()
                        }
                        Some(_) => {
                            return refuse(
                                "TG-STATE-SET",
                                format!("state {sname:?} default is not a string"),
                            );
                        }
                        None => set.clips[0].clone(),
                    };
                    StateSource::Set {
                        name: setname.clone(),
                        default,
                    }
                }
                _ => {
                    return refuse(
                        "TG-STATE-STATE",
                        format!("state {sname:?} must name exactly one of clip / motion_set"),
                    );
                }
            };
            let looping = match sobj.get("loop") {
                Some(Value::Bool(b)) => *b,
                Some(_) => {
                    return refuse(
                        "TG-STATE-STATE",
                        format!("state {sname:?} loop is not a bool"),
                    );
                }
                None => false,
            };
            states.push(State {
                name: sname,
                source,
                looping,
            });
        }
        let initial = match obj.get("initial") {
            Some(Value::String(iname)) => match states.iter().position(|s| &s.name == iname) {
                Some(index) => index,
                None => {
                    return refuse(
                        "TG-STATE-UNKNOWN-STATE",
                        format!("layer {lname:?} initial names unknown state {iname:?}"),
                    );
                }
            },
            Some(_) => {
                return refuse(
                    "TG-STATE-LAYER",
                    format!("layer {lname:?} initial is not a string"),
                );
            }
            None => 0,
        };

        // Transitions.
        let mut transitions: Vec<Transition> = Vec::new();
        match obj.get("transitions") {
            Some(Value::Array(items)) => {
                for titem in items {
                    let tobj = titem.as_object().ok_or_else(|| {
                        StateError::new("TG-STATE-TRANSITION", "a transition is not an object")
                    })?;
                    let from = match tobj.get("from").and_then(Value::as_str) {
                        Some(text) if states.iter().any(|s| s.name == text) => text.to_string(),
                        Some(text) => {
                            return refuse(
                                "TG-STATE-UNKNOWN-STATE",
                                format!(
                                    "transition names unknown from-state {text:?} in layer {lname:?}"
                                ),
                            );
                        }
                        None => {
                            return refuse(
                                "TG-STATE-TRANSITION",
                                "a transition carries no from-state",
                            );
                        }
                    };
                    let to = match tobj.get("to").and_then(Value::as_str) {
                        Some(text) if states.iter().any(|s| s.name == text) => text.to_string(),
                        Some(text) => {
                            return refuse(
                                "TG-STATE-UNKNOWN-STATE",
                                format!(
                                    "transition names unknown to-state {text:?} in layer {lname:?}"
                                ),
                            );
                        }
                        None => {
                            return refuse(
                                "TG-STATE-TRANSITION",
                                "a transition carries no to-state",
                            );
                        }
                    };
                    let crossfade_frames = match tobj.get("crossfade_frames") {
                        Some(value) => frame_count(value, "crossfade_frames")?,
                        None => 0,
                    };
                    let when = match tobj.get("when") {
                        Some(value) => parse_condition(value, &parameters)?,
                        None => {
                            return refuse(
                                "TG-STATE-CONDITION",
                                "a transition carries no when condition",
                            );
                        }
                    };
                    transitions.push(Transition {
                        from,
                        to,
                        crossfade_frames,
                        when,
                    });
                }
            }
            Some(_) => {
                return refuse(
                    "TG-STATE-TRANSITION",
                    format!("layer {lname:?} transitions is not an array"),
                );
            }
            None => {}
        }

        layers.push(Layer {
            name: lname,
            additive,
            weight,
            initial,
            states,
            transitions,
        });
    }

    // The freeze block, when present, must reproduce.
    let freeze_sha256 = match root.get("freeze") {
        Some(Value::Object(freeze)) => {
            let sha = freeze.get("sha256").and_then(Value::as_str);
            let compiler = freeze.get("compiler").and_then(Value::as_str);
            let band = freeze.get("band").and_then(Value::as_str);
            match (sha, compiler, band) {
                (Some(sha), Some(_), Some(_)) if is_hex_sha256(sha) => {
                    if engine.freeze_hash(doc) != sha {
                        return refuse(
                            "TG-STATE-FREEZE-HASH",
                            "the freeze hash does not reproduce over the canonical document",
                        );
                    }
                    Some(sha.to_string())
                }
                _ => {
                    return refuse(
                        "TG-STATE-FREEZE",
                        "the freeze block must carry sha256, compiler, and band",
                    );
                }
            }
        }
        Some(_) => return refuse("TG-STATE-FREEZE", "the freeze block is not an object"),
        None => None,
    };

    Ok(StateSet {
        name,
        rig,
        rate_num,
        rate_den,
        parameters,
        clips,
        motion_sets,
        layers,
        freeze_sha256,
    })
}

fn parse_condition(value: &Value, parameters: &[Parameter]) -> StateResult<Condition> {
    let obj = value.as_object().ok_or_else(|| {
        StateError::new("TG-STATE-CONDITION", "a when condition is not an object")
    })?;
    let lookup = |name: &str| -> StateResult<&Parameter> {
        parameters.iter().find(|p| p.name == name).ok_or_else(|| {
            StateError::new(
                "TG-STATE-UNKNOWN-PARAMETER",
                format!("condition names undeclared parameter {name:?}"),
            )
        })
    };
    let kinds = ["bool", "trigger", "float", "finished"]
        .iter()
        .filter(|k| obj.contains_key(**k))
        .count();
    if kinds != 1 {
        return refuse(
            "TG-STATE-CONDITION",
            "a when condition must carry exactly one of bool / trigger / float / finished",
        );
    }
    if let Some(pname) = obj.get("bool").and_then(Value::as_str) {
        let param = lookup(pname)?;
        if param.kind != ParamKind::Bool {
            return refuse(
                "TG-STATE-PARAM-TYPE",
                format!("bool condition names {pname:?}, which is not a bool parameter"),
            );
        }
        return match obj.get("is") {
            Some(Value::Bool(b)) => Ok(Condition::Bool {
                param: pname.to_string(),
                is: *b,
            }),
            _ => refuse(
                "TG-STATE-CONDITION",
                "a bool condition must carry \"is\": true|false",
            ),
        };
    }
    if let Some(pname) = obj.get("trigger").and_then(Value::as_str) {
        let param = lookup(pname)?;
        if param.kind != ParamKind::Trigger {
            return refuse(
                "TG-STATE-PARAM-TYPE",
                format!("trigger condition names {pname:?}, which is not a trigger parameter"),
            );
        }
        return Ok(Condition::Trigger {
            param: pname.to_string(),
        });
    }
    if let Some(pname) = obj.get("float").and_then(Value::as_str) {
        let param = lookup(pname)?;
        if param.kind != ParamKind::Float {
            return refuse(
                "TG-STATE-PARAM-TYPE",
                format!("float condition names {pname:?}, which is not a float parameter"),
            );
        }
        let op = match obj.get("op").and_then(Value::as_str) {
            Some("<") => CmpOp::Lt,
            Some("<=") => CmpOp::Le,
            Some("==") => CmpOp::Eq,
            Some(">=") => CmpOp::Ge,
            Some(">") => CmpOp::Gt,
            Some("!=") => CmpOp::Ne,
            other => {
                return refuse(
                    "TG-STATE-CONDITION",
                    format!("float condition has unknown op {other:?}"),
                );
            }
        };
        let constant = match obj.get("value") {
            Some(value) => finite_number(value, "float condition value")?,
            None => {
                return refuse("TG-STATE-CONDITION", "a float condition carries no value");
            }
        };
        return Ok(Condition::Float {
            param: pname.to_string(),
            op,
            value: constant,
        });
    }
    if obj.get("finished") == Some(&Value::Bool(true)) {
        return Ok(Condition::Finished);
    }
    refuse(
        "TG-STATE-CONDITION",
        "a when condition is malformed (finished must be true)",
    )
}

// ---------------------------------------------------------------------
// The deterministic player.
// ---------------------------------------------------------------------

/// A channel identity in the composed output: clip target
/// kind (`joint` / `morph` / `parameter`), name, property.
pub type ChannelKey = (String, String, String);

fn kind_name(kind: ChannelKind) -> &'static str {
    match kind {
        ChannelKind::Joint => "joint",
        ChannelKind::Morph => "morph",
        ChannelKind::Parameter => "parameter",
        ChannelKind::PartSet => "part_set",
    }
}

#[derive(Debug, Clone)]
struct ParamRt {
    float_value: f64,
    bool_value: bool,
    trigger_pending: bool,
}

#[derive(Debug, Clone)]
struct StateRt {
    state_index: usize,
    clip_name: String,
    age: u64,
}

#[derive(Debug, Clone)]
struct FadeRt {
    from: StateRt,
    to: StateRt,
    len: u64,
    progress: u64,
}

#[derive(Debug, Clone)]
struct LayerRt {
    current: StateRt,
    fade: Option<FadeRt>,
    /// Motion-set member selections, by state index.
    selected: BTreeMap<usize, String>,
}

/// One layer's contribution to one frame.
#[derive(Debug, Clone, PartialEq)]
pub struct LayerFrame {
    /// The layer's name.
    pub layer: String,
    /// Active states with their blend weights (one entry, or
    /// two during a crossfade: outgoing then incoming).
    pub states: Vec<(String, f64)>,
    /// The layer's composition weight (1.0 for override).
    pub weight: f64,
}

/// The composed output of one evaluated frame.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameSample {
    /// The frame index (0-based from player start).
    pub frame: u64,
    /// Per-layer state/weight readout, in document order.
    pub layers: Vec<LayerFrame>,
    /// The composed numeric channels, sorted by channel key.
    pub channels: Vec<(ChannelKey, Vec<f64>)>,
}

/// The deterministic state player. Construct with
/// [`StatePlayer::load`], drive with the command methods
/// (`set_float`, `set_bool`, `fire_trigger`, `select_clip`),
/// and advance with [`StatePlayer::step`].
#[derive(Debug, Clone)]
pub struct StatePlayer {
    set: StateSet,
    clips: BTreeMap<String, Arc<dyn ClipPlayback>>,
    params: Vec<ParamRt>,
    layers: Vec<LayerRt>,
    frame: u64,
}

impl StatePlayer {
    /// Loads a player: every registry clip must be supplied
    /// (as motion-clip/2 document bytes), frozen, rig-matching,
    /// and freeze-hash-identical to the registry entry. Also
    /// refuses channel-shape disagreement across clips and a
    /// crossfade longer than its non-looping target state.
    pub fn load(
        engine: &dyn ClipEngine,
        set: StateSet,
        clip_documents: &[&[u8]],
    ) -> StateResult<StatePlayer> {
        let mut clips: BTreeMap<String, Arc<dyn ClipPlayback>> = BTreeMap::new();
        let mut shapes: BTreeMap<ChannelKey, usize> = BTreeMap::new();
        for bytes in clip_documents {
            let report = engine.inspect_clip(bytes).map_err(|error| {
                StateError::new(error.code(), format!("clip refuses: {}", error.message()))
            })?;
            let frozen_hash = match &report.freeze_sha256 {
                Some(hash) => hash.clone(),
                None => {
                    return refuse(
                        "TG-STATE-CLIP-UNFROZEN",
                        format!(
                            "clip {:?} carries no freeze block; the registry names frozen clips",
                            report.name
                        ),
                    );
                }
            };
            if report.rig != set.rig {
                return refuse(
                    "TG-STATE-RIG-MISMATCH",
                    format!(
                        "clip {:?} targets rig {}, the state set targets {}",
                        report.name, report.rig, set.rig
                    ),
                );
            }
            let entry = match set.clips.iter().find(|c| c.name == report.name) {
                Some(entry) => entry,
                None => {
                    return refuse(
                        "TG-STATE-UNKNOWN-CLIP",
                        format!(
                            "supplied clip {:?} is not in the state set's registry",
                            report.name
                        ),
                    );
                }
            };
            if entry.sha256 != frozen_hash {
                return refuse(
                    "TG-STATE-CLIP-HASH",
                    format!(
                        "clip {:?} freeze hash {frozen_hash} does not match the registry's {}",
                        report.name, entry.sha256
                    ),
                );
            }
            let clip = engine.open_clip(bytes).map_err(|error| {
                StateError::new(
                    "TG-STATE-CLIP-PARSE",
                    format!("clip {:?} does not parse: {error}", report.name),
                )
            })?;
            for channel in clip.channels() {
                let key = (
                    kind_name(channel.kind).to_string(),
                    channel.name.clone(),
                    channel.property.clone(),
                );
                match shapes.get(&key) {
                    Some(&n) if n != channel.components => {
                        return refuse(
                            "TG-STATE-CHANNEL-SHAPE",
                            format!(
                                "channel {key:?} has {} components in one clip and {n} in another",
                                channel.components
                            ),
                        );
                    }
                    _ => {
                        shapes.insert(key, channel.components);
                    }
                }
            }
            clips.insert(report.name.clone(), Arc::from(clip));
        }
        for entry in &set.clips {
            if !clips.contains_key(&entry.name) {
                return refuse(
                    "TG-STATE-CLIP-MISSING",
                    format!("registry clip {:?} was not supplied", entry.name),
                );
            }
        }

        // Crossfade-vs-target-length: a fade into a
        // non-looping state may not outlast the state itself.
        let duration = |clip: &dyn ClipPlayback| -> u64 {
            let (start, end) = clip.frame_span();
            (end - start + 1).max(0) as u64
        };
        for layer in &set.layers {
            for transition in &layer.transitions {
                if transition.crossfade_frames == 0 {
                    continue;
                }
                let target = layer
                    .states
                    .iter()
                    .find(|s| s.name == transition.to)
                    .expect("validated");
                if target.looping {
                    continue;
                }
                let members: Vec<&str> = match &target.source {
                    StateSource::Clip(name) => vec![name.as_str()],
                    StateSource::Set { name, .. } => set
                        .motion_sets
                        .iter()
                        .find(|s| &s.name == name)
                        .expect("validated")
                        .clips
                        .iter()
                        .map(String::as_str)
                        .collect(),
                };
                for member in members {
                    let d = duration(clips[member].as_ref());
                    if transition.crossfade_frames > d {
                        return refuse(
                            "TG-STATE-CROSSFADE-TOO-LONG",
                            format!(
                                "crossfade of {} frames into state {:?} outlasts clip {member:?} ({d} frames, non-looping)",
                                transition.crossfade_frames, target.name
                            ),
                        );
                    }
                }
            }
        }

        let params = set
            .parameters
            .iter()
            .map(|p| ParamRt {
                float_value: p.default_float,
                bool_value: p.default_bool,
                trigger_pending: false,
            })
            .collect();
        let layers = set
            .layers
            .iter()
            .map(|layer| {
                let state = &layer.states[layer.initial];
                LayerRt {
                    current: StateRt {
                        state_index: layer.initial,
                        clip_name: resolve_source(state, None),
                        age: 0,
                    },
                    fade: None,
                    selected: BTreeMap::new(),
                }
            })
            .collect();
        Ok(StatePlayer {
            set,
            clips,
            params,
            layers,
            frame: 0,
        })
    }

    /// The state set being played.
    pub fn set(&self) -> &StateSet {
        &self.set
    }

    /// The next frame index [`step`](Self::step) will produce.
    pub fn frame(&self) -> u64 {
        self.frame
    }

    fn param_index(&self, name: &str, kind: ParamKind) -> StateResult<usize> {
        match self.set.parameters.iter().position(|p| p.name == name) {
            Some(index) if self.set.parameters[index].kind == kind => Ok(index),
            Some(_) => refuse(
                "TG-STATE-PARAM-TYPE",
                format!("parameter {name:?} is not a {kind:?} parameter"),
            ),
            None => refuse(
                "TG-STATE-UNKNOWN-PARAMETER",
                format!("parameter {name:?} is not declared"),
            ),
        }
    }

    /// Sets a float parameter (must be finite).
    pub fn set_float(&mut self, name: &str, value: f64) -> StateResult<()> {
        if !value.is_finite() {
            return refuse(
                "TG-STATE-PARAM-VALUE",
                format!("float parameter {name:?} cannot be set to a non-finite value"),
            );
        }
        let index = self.param_index(name, ParamKind::Float)?;
        self.params[index].float_value = value;
        Ok(())
    }

    /// Sets a bool parameter.
    pub fn set_bool(&mut self, name: &str, value: bool) -> StateResult<()> {
        let index = self.param_index(name, ParamKind::Bool)?;
        self.params[index].bool_value = value;
        Ok(())
    }

    /// Fires a trigger parameter: it reads true for this
    /// frame's transition evaluation only.
    pub fn fire_trigger(&mut self, name: &str) -> StateResult<()> {
        let index = self.param_index(name, ParamKind::Trigger)?;
        self.params[index].trigger_pending = true;
        Ok(())
    }

    /// Selects the motion-set member a state will play the
    /// next time it is entered.
    pub fn select_clip(
        &mut self,
        layer_name: &str,
        state_name: &str,
        clip_name: &str,
    ) -> StateResult<()> {
        let (layer_index, state_index, set_name) = {
            let layer = match self.set.layer(layer_name) {
                Some(layer) => layer,
                None => {
                    return refuse(
                        "TG-STATE-UNKNOWN-LAYER",
                        format!("layer {layer_name:?} is not declared"),
                    );
                }
            };
            let state_index = match layer.states.iter().position(|s| s.name == state_name) {
                Some(index) => index,
                None => {
                    return refuse(
                        "TG-STATE-UNKNOWN-STATE",
                        format!("layer {layer_name:?} has no state {state_name:?}"),
                    );
                }
            };
            let set_name = match &layer.states[state_index].source {
                StateSource::Set { name, .. } => name.clone(),
                StateSource::Clip(_) => {
                    return refuse(
                        "TG-STATE-STATE",
                        format!("state {state_name:?} plays a single clip; nothing to select"),
                    );
                }
            };
            (
                self.set
                    .layers
                    .iter()
                    .position(|l| l.name == layer_name)
                    .expect("found above"),
                state_index,
                set_name,
            )
        };
        let set = self
            .set
            .motion_sets
            .iter()
            .find(|s| s.name == set_name)
            .expect("validated");
        if !set.clips.iter().any(|c| c == clip_name) {
            return refuse(
                "TG-STATE-UNKNOWN-CLIP",
                format!("clip {clip_name:?} is not a member of motion set {set_name:?}"),
            );
        }
        self.layers[layer_index]
            .selected
            .insert(state_index, clip_name.to_string());
        Ok(())
    }

    /// The state a layer is in, or is crossfading into: the
    /// readout a scene's cross-character condition tests.
    /// `None` when the layer is not declared.
    pub fn layer_state(&self, layer_name: &str) -> Option<&str> {
        let layer_index = self.set.layers.iter().position(|l| l.name == layer_name)?;
        let rt = &self.layers[layer_index];
        let state_index = match &rt.fade {
            Some(fade) => fade.to.state_index,
            None => rt.current.state_index,
        };
        Some(
            self.set.layers[layer_index].states[state_index]
                .name
                .as_str(),
        )
    }

    /// Whole-set override swap (AP-08b): re-binds this running
    /// player to `incoming`'s state set and clips, keeping the
    /// clock, parameters, current states, crossfades, playhead
    /// ages, and selections. `incoming` is a freshly loaded
    /// player (so it already passed every `load` check). The
    /// two sets must be swap-compatible — identical topology,
    /// differing only in clip assignment (see
    /// [`check_swap_compatible`]) — and their registries must
    /// compose the same channel shape. A live clip is remapped
    /// by position: a single-clip state takes the incoming
    /// state's clip; a motion-set member at index i becomes
    /// member i of the same-named incoming set. On refusal the
    /// player is unchanged.
    pub fn swap_set(&mut self, incoming: StatePlayer) -> StateResult<()> {
        check_swap_compatible(&self.set, &incoming.set)?;
        let current_shape = self.channel_shape();
        let incoming_shape = incoming.channel_shape();
        if current_shape != incoming_shape {
            return refuse(
                "TG-STATE-SWAP-SHAPE",
                format!(
                    "state set {:?} composes {} channels, {:?} composes {}; a swap may not change the output shape",
                    incoming.set.name,
                    incoming_shape.len(),
                    self.set.name,
                    current_shape.len()
                ),
            );
        }
        let mut layers = self.layers.clone();
        for (layer_index, rt) in layers.iter_mut().enumerate() {
            rt.current.clip_name = self.remap_clip(&incoming.set, layer_index, &rt.current);
            if let Some(fade) = &mut rt.fade {
                fade.from.clip_name = self.remap_clip(&incoming.set, layer_index, &fade.from);
                fade.to.clip_name = self.remap_clip(&incoming.set, layer_index, &fade.to);
            }
            let mut selected = BTreeMap::new();
            for (state_index, clip_name) in &rt.selected {
                let probe = StateRt {
                    state_index: *state_index,
                    clip_name: clip_name.clone(),
                    age: 0,
                };
                selected.insert(
                    *state_index,
                    self.remap_clip(&incoming.set, layer_index, &probe),
                );
            }
            rt.selected = selected;
        }
        self.set = incoming.set;
        self.clips = incoming.clips;
        self.layers = layers;
        Ok(())
    }

    /// Channel key → component count over every registry clip.
    fn channel_shape(&self) -> BTreeMap<ChannelKey, usize> {
        let mut shape = BTreeMap::new();
        for clip in self.clips.values() {
            for channel in clip.channels() {
                let key = (
                    kind_name(channel.kind).to_string(),
                    channel.name.clone(),
                    channel.property.clone(),
                );
                shape.insert(key, channel.components);
            }
        }
        shape
    }

    /// The incoming set's clip for a live state runtime (the
    /// positional remap `swap_set` documents). Callers have
    /// established swap compatibility, so every lookup holds.
    fn remap_clip(&self, incoming: &StateSet, layer_index: usize, rt: &StateRt) -> String {
        match &incoming.layers[layer_index].states[rt.state_index].source {
            StateSource::Clip(name) => name.clone(),
            StateSource::Set { name, .. } => {
                let current_members = &self
                    .set
                    .motion_sets
                    .iter()
                    .find(|s| &s.name == name)
                    .expect("swap-compatible sets share motion-set names")
                    .clips;
                let position = current_members
                    .iter()
                    .position(|c| c == &rt.clip_name)
                    .expect("a live motion-set clip is a member of its set");
                let incoming_members = &incoming
                    .motion_sets
                    .iter()
                    .find(|s| &s.name == name)
                    .expect("swap-compatible sets share motion-set names")
                    .clips;
                assert_eq!(incoming_members.len(), current_members.len());
                incoming_members[position].clone()
            }
        }
    }

    fn condition_holds(&self, condition: &Condition, layer_index: usize) -> bool {
        match condition {
            Condition::Bool { param, is } => {
                let index = self
                    .set
                    .parameters
                    .iter()
                    .position(|p| &p.name == param)
                    .expect("validated");
                self.params[index].bool_value == *is
            }
            Condition::Trigger { param } => {
                let index = self
                    .set
                    .parameters
                    .iter()
                    .position(|p| &p.name == param)
                    .expect("validated");
                self.params[index].trigger_pending
            }
            Condition::Float { param, op, value } => {
                let index = self
                    .set
                    .parameters
                    .iter()
                    .position(|p| &p.name == param)
                    .expect("validated");
                op.apply(self.params[index].float_value, *value)
            }
            Condition::Finished => {
                let rt = &self.layers[layer_index];
                if rt.fade.is_some() {
                    return false;
                }
                let state = &self.set.layers[layer_index].states[rt.current.state_index];
                if state.looping {
                    return false;
                }
                let clip = &self.clips[&rt.current.clip_name];
                let (start, end) = clip.frame_span();
                let duration = (end - start + 1).max(0) as u64;
                rt.current.age >= duration
            }
        }
    }

    fn sample_state(&self, rt: &StateRt, looping: bool) -> BTreeMap<ChannelKey, Vec<f64>> {
        let clip = &self.clips[&rt.clip_name];
        let (start, end) = clip.frame_span();
        let t = if looping && !clip.has_loop() {
            let duration = (end - start + 1).max(1) as f64;
            start as f64 + (rt.age as f64 % duration)
        } else {
            clip.effective_frame(start + rt.age as i64) as f64
        };
        let mut out = BTreeMap::new();
        for (index, channel) in clip.channels().iter().enumerate() {
            let key = (
                kind_name(channel.kind).to_string(),
                channel.name.clone(),
                channel.property.clone(),
            );
            out.insert(key, clip.sample(index, t));
        }
        out
    }

    /// Advances the player by exactly one frame and returns
    /// the composed sample. Order: transitions fire (at most
    /// one per layer, document order), then every active
    /// state samples and advances, then pending triggers
    /// clear.
    pub fn step(&mut self) -> FrameSample {
        // (1) Transitions.
        for layer_index in 0..self.set.layers.len() {
            if self.layers[layer_index].fade.is_some() {
                continue;
            }
            let current_name = self.set.layers[layer_index].states
                [self.layers[layer_index].current.state_index]
                .name
                .clone();
            let mut fired: Option<usize> = None;
            for (t_index, transition) in self.set.layers[layer_index].transitions.iter().enumerate()
            {
                if transition.from != current_name {
                    continue;
                }
                if self.condition_holds(&transition.when, layer_index) {
                    fired = Some(t_index);
                    break;
                }
            }
            if let Some(t_index) = fired {
                let transition = self.set.layers[layer_index].transitions[t_index].clone();
                if let Condition::Trigger { param } = &transition.when {
                    let index = self
                        .set
                        .parameters
                        .iter()
                        .position(|p| &p.name == param)
                        .expect("validated");
                    self.params[index].trigger_pending = false;
                }
                let to_index = self.set.layers[layer_index]
                    .states
                    .iter()
                    .position(|s| s.name == transition.to)
                    .expect("validated");
                let selected = self.layers[layer_index].selected.get(&to_index).cloned();
                let incoming = StateRt {
                    state_index: to_index,
                    clip_name: resolve_source(
                        &self.set.layers[layer_index].states[to_index],
                        selected.as_deref(),
                    ),
                    age: 0,
                };
                let rt = &mut self.layers[layer_index];
                if transition.crossfade_frames == 0 {
                    rt.current = incoming;
                } else {
                    let outgoing = rt.current.clone();
                    rt.fade = Some(FadeRt {
                        from: outgoing,
                        to: incoming,
                        len: transition.crossfade_frames,
                        progress: 0,
                    });
                }
            }
        }

        // (2) Sample + advance.
        let mut composed: BTreeMap<ChannelKey, Vec<f64>> = BTreeMap::new();
        let mut layer_frames = Vec::new();
        for layer_index in 0..self.set.layers.len() {
            let layer = &self.set.layers[layer_index];
            let weight = if layer.additive {
                match &layer.weight {
                    Some(LayerWeight::Constant(w)) => *w,
                    Some(LayerWeight::Parameter(pname)) => {
                        let index = self
                            .set
                            .parameters
                            .iter()
                            .position(|p| &p.name == pname)
                            .expect("validated");
                        self.params[index].float_value
                    }
                    None => 1.0,
                }
            } else {
                1.0
            };
            let rt = &self.layers[layer_index];
            let (sample, states_readout) = if let Some(fade) = &rt.fade {
                let w_in = (fade.progress + 1) as f64 / fade.len as f64;
                let w_out = 1.0 - w_in;
                let from_state = &layer.states[fade.from.state_index];
                let to_state = &layer.states[fade.to.state_index];
                let a = self.sample_state(&fade.from, from_state.looping);
                let b = self.sample_state(&fade.to, to_state.looping);
                let mut blended: BTreeMap<ChannelKey, Vec<f64>> = BTreeMap::new();
                for (key, values) in &a {
                    blended.insert(key.clone(), values.iter().map(|v| v * w_out).collect());
                }
                for (key, values) in &b {
                    let entry = blended
                        .entry(key.clone())
                        .or_insert_with(|| vec![0.0; values.len()]);
                    for (i, v) in values.iter().enumerate() {
                        entry[i] += v * w_in;
                    }
                }
                (
                    blended,
                    vec![
                        (from_state.name.clone(), w_out),
                        (to_state.name.clone(), w_in),
                    ],
                )
            } else {
                let state = &layer.states[rt.current.state_index];
                (
                    self.sample_state(&rt.current, state.looping),
                    vec![(state.name.clone(), 1.0)],
                )
            };
            if layer.additive {
                for (key, values) in sample {
                    let entry = composed
                        .entry(key)
                        .or_insert_with(|| vec![0.0; values.len()]);
                    for (i, v) in values.iter().enumerate() {
                        entry[i] += weight * v;
                    }
                }
            } else {
                for (key, values) in sample {
                    composed.insert(key, values);
                }
            }
            layer_frames.push(LayerFrame {
                layer: layer.name.clone(),
                states: states_readout,
                weight,
            });

            // Advance this layer's playheads.
            let rt = &mut self.layers[layer_index];
            rt.current.age += 1;
            let mut completed: Option<StateRt> = None;
            if let Some(fade) = &mut rt.fade {
                fade.from.age += 1;
                fade.to.age += 1;
                fade.progress += 1;
                if fade.progress >= fade.len {
                    completed = Some(fade.to.clone());
                }
            }
            if let Some(to) = completed {
                rt.fade = None;
                rt.current = to;
            }
        }

        // (3) Pending triggers clear at the frame boundary.
        for param in &mut self.params {
            param.trigger_pending = false;
        }

        let sample = FrameSample {
            frame: self.frame,
            layers: layer_frames,
            channels: composed.into_iter().collect(),
        };
        self.frame += 1;
        sample
    }
}

/// Refuses `TG-STATE-SWAP-TOPOLOGY` unless `incoming` may
/// replace `current` under a running player: same rig, rate,
/// parameters (name, kind, defaults), motion sets (names and
/// member counts, in order), and layers (name, kind, weight,
/// initial state, states by name / looping / source kind /
/// motion-set name, transitions identical). Only the clip
/// assignment — registry, single-clip names, motion-set
/// members, motion-set defaults — may differ.
pub fn check_swap_compatible(current: &StateSet, incoming: &StateSet) -> StateResult<()> {
    let topology = |what: String| -> StateResult<()> {
        refuse(
            "TG-STATE-SWAP-TOPOLOGY",
            format!(
                "state set {:?} cannot replace {:?}: {what}",
                incoming.name, current.name
            ),
        )
    };
    if current.rig != incoming.rig {
        return topology("the rig differs".to_string());
    }
    if (current.rate_num, current.rate_den) != (incoming.rate_num, incoming.rate_den) {
        return topology("the rate differs".to_string());
    }
    if current.parameters != incoming.parameters {
        return topology("the parameter list differs".to_string());
    }
    let set_shape = |set: &StateSet| -> Vec<(String, usize)> {
        set.motion_sets
            .iter()
            .map(|m| (m.name.clone(), m.clips.len()))
            .collect()
    };
    if set_shape(current) != set_shape(incoming) {
        return topology("the motion sets differ in names or member counts".to_string());
    }
    if current.layers.len() != incoming.layers.len() {
        return topology("the layer count differs".to_string());
    }
    for (a, b) in current.layers.iter().zip(incoming.layers.iter()) {
        if a.name != b.name
            || a.additive != b.additive
            || a.weight != b.weight
            || a.initial != b.initial
            || a.transitions != b.transitions
            || a.states.len() != b.states.len()
        {
            return topology(format!("layer {:?} differs in shape", a.name));
        }
        for (sa, sb) in a.states.iter().zip(b.states.iter()) {
            let same_source = match (&sa.source, &sb.source) {
                (StateSource::Clip(_), StateSource::Clip(_)) => true,
                (StateSource::Set { name: na, .. }, StateSource::Set { name: nb, .. }) => na == nb,
                _ => false,
            };
            if sa.name != sb.name || sa.looping != sb.looping || !same_source {
                return topology(format!(
                    "state {:?} in layer {:?} differs in name, looping, or source kind",
                    sa.name, a.name
                ));
            }
        }
    }
    Ok(())
}

fn resolve_source(state: &State, selected: Option<&str>) -> String {
    match &state.source {
        StateSource::Clip(name) => name.clone(),
        StateSource::Set { default, .. } => selected.unwrap_or(default).to_string(),
    }
}

// ---------------------------------------------------------------------
// Scripted runs + trace (the hand surface and the twin-run
// witness). Script grammar, one directive per line (`#`
// comments):
//
//   frames <n>
//   at <frame> set <parameter> <value>
//   at <frame> trigger <parameter>
//   at <frame> select <layer> <state> <clip>
// ---------------------------------------------------------------------

/// One scripted command.
#[derive(Debug, Clone, PartialEq)]
pub enum ScriptAction {
    /// `set` a float parameter.
    SetFloat(String, f64),
    /// `set` a bool parameter.
    SetBool(String, bool),
    /// `trigger` a trigger parameter.
    Trigger(String),
    /// `select` a motion-set member: layer, state, clip.
    Select(String, String, String),
}

/// A parsed trace script.
#[derive(Debug, Clone, PartialEq)]
pub struct Script {
    /// Total frames to evaluate.
    pub frames: u64,
    /// Commands by frame, in script order within a frame.
    pub commands: Vec<(u64, ScriptAction)>,
}

/// Parses a trace script against a state set (parameter
/// types are checked at parse time).
pub fn parse_script(text: &str, set: &StateSet) -> StateResult<Script> {
    let mut frames: Option<u64> = None;
    let mut commands: Vec<(u64, ScriptAction)> = Vec::new();
    for (line_no, raw) in text.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        let bad = |message: &str| -> StateError {
            StateError::new(
                "TG-STATE-SCRIPT",
                format!("script line {}: {message}", line_no + 1),
            )
        };
        match parts.as_slice() {
            ["frames", n] => {
                if frames.is_some() {
                    return Err(bad("frames is declared twice"));
                }
                frames = Some(
                    n.parse::<u64>()
                        .map_err(|_| bad("frames is not a non-negative integer"))?,
                );
            }
            ["at", f, "set", param, value] => {
                let frame: u64 = f
                    .parse()
                    .map_err(|_| bad("at frame is not a non-negative integer"))?;
                let declared = set
                    .parameter(param)
                    .ok_or_else(|| bad(&format!("set names undeclared parameter {param:?}")))?;
                let action = match declared.kind {
                    ParamKind::Float => {
                        let v: f64 = value
                            .parse()
                            .map_err(|_| bad("set value is not a number"))?;
                        if !v.is_finite() {
                            return Err(bad("set value is not finite"));
                        }
                        ScriptAction::SetFloat(param.to_string(), v)
                    }
                    ParamKind::Bool => match *value {
                        "true" => ScriptAction::SetBool(param.to_string(), true),
                        "false" => ScriptAction::SetBool(param.to_string(), false),
                        _ => return Err(bad("set value for a bool parameter is not true|false")),
                    },
                    ParamKind::Trigger => {
                        return Err(bad(
                            "a trigger parameter is fired with `trigger`, not `set`",
                        ));
                    }
                };
                commands.push((frame, action));
            }
            ["at", f, "trigger", param] => {
                let frame: u64 = f
                    .parse()
                    .map_err(|_| bad("at frame is not a non-negative integer"))?;
                match set.parameter(param) {
                    Some(p) if p.kind == ParamKind::Trigger => {}
                    _ => {
                        return Err(bad(&format!(
                            "trigger names {param:?}, which is not a declared trigger parameter"
                        )));
                    }
                }
                commands.push((frame, ScriptAction::Trigger(param.to_string())));
            }
            ["at", f, "select", layer, state, clip] => {
                let frame: u64 = f
                    .parse()
                    .map_err(|_| bad("at frame is not a non-negative integer"))?;
                commands.push((
                    frame,
                    ScriptAction::Select(layer.to_string(), state.to_string(), clip.to_string()),
                ));
            }
            _ => return Err(bad(&format!("unrecognised directive {line:?}"))),
        }
    }
    let frames = match frames {
        Some(n) => n,
        None => {
            return refuse("TG-STATE-SCRIPT", "the script declares no frames count");
        }
    };
    for (frame, _) in &commands {
        if *frame >= frames {
            return refuse(
                "TG-STATE-SCRIPT",
                format!("a command is scheduled at frame {frame}, outside the {frames}-frame run"),
            );
        }
    }
    Ok(Script { frames, commands })
}

/// Runs a script: commands scheduled at a frame apply, in
/// script order, before that frame's step.
pub fn run_script(player: &mut StatePlayer, script: &Script) -> StateResult<Vec<FrameSample>> {
    let mut out = Vec::with_capacity(script.frames as usize);
    for frame in 0..script.frames {
        for (at, action) in &script.commands {
            if *at != frame {
                continue;
            }
            match action {
                ScriptAction::SetFloat(name, value) => player.set_float(name, *value)?,
                ScriptAction::SetBool(name, value) => player.set_bool(name, *value)?,
                ScriptAction::Trigger(name) => player.fire_trigger(name)?,
                ScriptAction::Select(layer, state, clip) => {
                    player.select_clip(layer, state, clip)?
                }
            }
        }
        out.push(player.step());
    }
    Ok(out)
}

/// The canonical channel text a trace digest covers: sorted
/// `kind:name:property=v,...` entries with 6-decimal values.
pub fn channel_text(sample: &FrameSample) -> String {
    let mut parts = Vec::new();
    for ((kind, name, property), values) in &sample.channels {
        let joined: Vec<String> = values.iter().map(|v| format!("{v:.6}")).collect();
        parts.push(format!("{kind}:{name}:{property}={}", joined.join(",")));
    }
    parts.join(";")
}

/// Renders the trace lines for a run: one line per frame —
/// frame index, per-layer active states and weights, and the
/// first 16 hex of the frame's channel digest.
pub fn trace_lines(samples: &[FrameSample]) -> Vec<String> {
    use sha2::{Digest, Sha256};
    samples
        .iter()
        .map(|sample| {
            let mut line = format!("f={}", sample.frame);
            for layer in &sample.layers {
                for (state, w) in &layer.states {
                    line.push_str(&format!(" {}:{}={:.3}", layer.layer, state, w));
                }
                if layer.weight != 1.0 {
                    line.push_str(&format!(" {}@w={:.3}", layer.layer, layer.weight));
                }
            }
            let digest = Sha256::digest(channel_text(sample).as_bytes());
            let hex: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
            line.push_str(&format!(" ch={hex}"));
            line
        })
        .collect()
}

/// The whole-run digest: SHA-256 of the joined trace lines.
/// Two runs of the same script over the same documents must
/// produce the same digest (the twin-run gate).
pub fn trace_digest(samples: &[FrameSample]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(trace_lines(samples).join("\n").as_bytes());
    let mut hex = String::with_capacity(64);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}
