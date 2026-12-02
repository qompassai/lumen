//! The `lumen-blend-graph/1` validator, freeze pipeline,
//! and deterministic blend evaluator (M6 mechanism: the
//! ABSM blend-composition model, adapted clean-room from
//! Fyrox's documented model onto the shared core —
//! specification of record:
//! `fyrox-adaptation-review-20261130/BLEND-GRAPH-SPEC.md`).
//!
//! A blend graph is a canonical JSON document: layers with
//! masks, a state graph per layer, pose-source graphs
//! (clip / blend / blend-by-index / blend-space), and the
//! three-type parameter vocabulary (rule / weight / index)
//! whose values are pure functions of the frame via frozen
//! driver tracks. Evaluation is defined by deterministic
//! replay from the range start, so a frame's pose depends
//! only on (rig, clips, document, frame) — never on the
//! order frames were evaluated in.
//!
//! Checks run in specification order and stop at the first
//! failure. Nothing is repaired, dropped, or clamped by
//! the validator; invalid input is a typed [`BlendError`]
//! carrying the `LMN-BLD-*` code vocabulary.

use std::fmt;

use serde_json::Value;

use crate::canonical::{sha256_hex, to_canonical_json};
use crate::clip::Clip;
use crate::eval::{
    Pose, PoseNode, PoseSprite, effective_frame, evaluate_channel, mat_decompose, mat_from_trs,
    mat_identity, mat_mul,
};
use crate::rig::{Bind, Rig};

/// The format stamp. This constant is the one match site
/// for the token; every comparison goes through it.
pub const BLEND_GRAPH_FORMAT: &str = "lumen-blend-graph/1";

/// Maximum document size, in bytes (16 MiB) — the format
/// law's table, shared with the clip format.
pub const DOCUMENT_BYTES_MAX: usize = 16_777_216;
/// Maximum name length, in bytes.
pub const NAME_BYTES_MAX: usize = 128;
/// Maximum layers in one graph.
pub const LAYERS_MAX: usize = 16;
/// Maximum states in one layer.
pub const STATES_PER_LAYER_MAX: usize = 64;
/// Maximum transitions in one layer.
pub const TRANSITIONS_PER_LAYER_MAX: usize = 128;
/// Maximum declared parameters.
pub const PARAMETERS_MAX: usize = 64;
/// Maximum keys in one parameter track.
pub const TRACK_KEYS_MAX: usize = 36_000;
/// Maximum span of a graph's frame range, in frames.
pub const RANGE_SPAN_MAX: i64 = 36_000;
/// Maximum pose-source nesting depth (the root is 1).
pub const SOURCE_DEPTH_MAX: usize = 8;
/// Maximum inputs of one blend node.
pub const BLEND_INPUTS_MAX: usize = 16;
/// Maximum inputs of one blend-by-index node.
pub const INDEX_INPUTS_MAX: usize = 64;
/// Maximum points of one blend-space node.
pub const BLEND_SPACE_POINTS_MAX: usize = 32;
/// Maximum mask entries in one layer.
pub const MASK_ENTRIES_MAX: usize = 1_024;
/// Maximum transition duration / switch length, in frames.
pub const DURATION_MAX: i64 = 3_600;
/// Maximum absolute value of any weight / default / point.
pub const VALUE_MAGNITUDE_MAX: f64 = 1e6;

/// A typed refusal from the blend-graph validator or
/// evaluator: a stable `LMN-BLD-` code plus a human
/// message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlendError {
    code: &'static str,
    message: String,
}

impl BlendError {
    fn new(code: &'static str, message: impl Into<String>) -> BlendError {
        BlendError {
            code,
            message: message.into(),
        }
    }

    /// The stable machine-readable code (for example
    /// `LMN-BLD-FREEZE-MISMATCH`).
    pub fn code(&self) -> &'static str {
        self.code
    }

    /// The human-readable explanation.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for BlendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for BlendError {}

/// The result type every blend-graph operation returns.
pub type BlendResult<T> = Result<T, BlendError>;

/// The three parameter types — the ABSM vocabulary,
/// complete.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamKind {
    /// A boolean switch (transition rules).
    Rule,
    /// An f32 blend weight.
    Weight,
    /// An i32 selection (blend-by-index).
    Index,
}

/// A parameter value, typed by its kind.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ParamValue {
    /// Rule value.
    Rule(bool),
    /// Weight value.
    Weight(f32),
    /// Index value.
    Index(i64),
}

/// How the segment a track key opens interpolates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interp {
    /// Hold the key's value until the next key.
    Step,
    /// Lerp to the next key (weight parameters only).
    Linear,
}

/// One key of a parameter driver track.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackKey {
    /// Integer frame inside the graph range.
    pub frame: i64,
    /// The key's value.
    pub value: ParamValue,
    /// The interpolation of the segment this key opens.
    pub interp: Interp,
}

/// One declared graph parameter with its driver.
#[derive(Debug, Clone, PartialEq)]
pub struct BlendParameter {
    /// Parameter name (unique per graph).
    pub name: String,
    /// The parameter's type.
    pub kind: ParamKind,
    /// Value where no track key governs (and the constant
    /// value when the parameter carries no track).
    pub default: ParamValue,
    /// Driver keys, strictly increasing by frame. Empty
    /// means constant at the default.
    pub track: Vec<TrackKey>,
}

/// A blend weight: a constant, or a weight parameter's
/// value at the evaluation frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WeightSpec {
    /// A constant factor.
    Const(f32),
    /// Arena index of a weight parameter.
    Parameter(usize),
}

/// One layer-mask entry: a target the layer may touch.
#[derive(Debug, Clone, PartialEq)]
pub struct MaskEntry {
    /// Target kind: `joint`, `morph`, or `parameter`.
    pub kind: String,
    /// Target name.
    pub name: String,
    /// Joint entries only: also match the node's rig
    /// descendants.
    pub subtree: bool,
}

/// A pose-source graph node.
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    /// Play a loaded clip's channels.
    Clip {
        /// The clip's name (resolved at evaluator
        /// construction).
        clip: String,
        /// Frame offset added before the clip frame
        /// mapping.
        offset: i64,
        /// Wrap through the clip's loop range (true) or
        /// clamp into its range (false).
        looping: bool,
    },
    /// Weighted blend of child sources, each with its
    /// weight.
    Blend {
        /// (source, weight) pairs in document order.
        inputs: Vec<(Source, WeightSpec)>,
    },
    /// Select one child by an index parameter, with a
    /// smooth switch when the selection changes.
    BlendByIndex {
        /// Arena index of an index parameter.
        index: usize,
        /// Switch length in frames (0 = instant).
        switch_frames: i64,
        /// Child sources in document order.
        inputs: Vec<Source>,
        /// Replay-machine identity, assigned in document
        /// order at parse time.
        machine: usize,
    },
    /// Blend between adjacent points of a weight
    /// parameter's axis.
    BlendSpace {
        /// Arena index of a weight parameter.
        parameter: usize,
        /// (position, source) points, strictly increasing
        /// by position.
        points: Vec<(f32, Source)>,
    },
}

/// One state of a layer: a name and its pose source.
#[derive(Debug, Clone, PartialEq)]
pub struct State {
    /// State name (unique per layer).
    pub name: String,
    /// The state's pose-source graph.
    pub source: Source,
}

/// One transition between two states of a layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Transition {
    /// Source state arena index.
    pub from: usize,
    /// Destination state arena index.
    pub to: usize,
    /// Arena index of the rule parameter gating the
    /// transition.
    pub rule: usize,
    /// Invert the rule's value.
    pub invert: bool,
    /// Crossfade length in frames (0 = instant).
    pub duration: i64,
}

/// One composition layer.
#[derive(Debug, Clone, PartialEq)]
pub struct Layer {
    /// Layer name (unique per graph).
    pub name: String,
    /// The layer's blend factor over the accumulated
    /// pose.
    pub weight: WeightSpec,
    /// The mask, when the layer is restricted. `None`
    /// touches every target.
    pub mask: Option<Vec<MaskEntry>>,
    /// The initial state's arena index.
    pub initial: usize,
    /// States in document order.
    pub states: Vec<State>,
    /// Transitions in document order.
    pub transitions: Vec<Transition>,
}

/// A validated blend-graph document in typed form.
#[derive(Debug, Clone, PartialEq)]
pub struct BlendGraph {
    /// The graph's name.
    pub name: String,
    /// The target rig identity (lowercase hex SHA-256).
    pub rig: String,
    /// Frame-rate numerator.
    pub rate_num: u64,
    /// Frame-rate denominator.
    pub rate_den: u64,
    /// First frame of the graph range.
    pub range_start: i64,
    /// Last frame of the graph range.
    pub range_end: i64,
    /// Declared parameters in document order.
    pub parameters: Vec<BlendParameter>,
    /// Layers in document order.
    pub layers: Vec<Layer>,
    /// The freeze hash recorded by the document, when
    /// frozen.
    pub freeze_sha256: Option<String>,
    /// SHA-256 of the canonical form (freeze block
    /// removed).
    pub computed_sha256: String,
    /// The canonical byte form (freeze block removed).
    pub canonical: String,
}

/// What a successful validation established about the
/// document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlendReport {
    /// The graph's name.
    pub name: String,
    /// The target rig identity.
    pub rig: String,
    /// Frame-rate numerator.
    pub rate_num: u64,
    /// Frame-rate denominator.
    pub rate_den: u64,
    /// First frame of the graph range.
    pub range_start: i64,
    /// Last frame of the graph range.
    pub range_end: i64,
    /// Declared parameter count.
    pub parameters: usize,
    /// Layer count.
    pub layers: usize,
    /// Total state count across layers.
    pub states: usize,
    /// The freeze hash recorded by the document, when
    /// frozen.
    pub freeze_sha256: Option<String>,
    /// The freeze hash computed over the canonical form.
    pub computed_sha256: String,
}

/// The canonical byte form of a blend-graph document: the
/// canonical JSON writer over the document with its
/// freeze block removed. The freeze hash covers exactly
/// these bytes.
pub fn canonical_bytes(doc: &Value) -> String {
    let mut stripped = doc.clone();
    if let Some(object) = stripped.as_object_mut() {
        object.remove("freeze");
    }
    to_canonical_json(&stripped)
}

/// The freeze hash of a document: lowercase hex SHA-256
/// of its canonical bytes.
pub fn freeze_hash(doc: &Value) -> String {
    sha256_hex(canonical_bytes(doc).as_bytes())
}

/// Freezes a working document: validates it and returns
/// the document with its freeze block inserted. The
/// input is not mutated.
pub fn freeze_graph(doc: &Value) -> BlendResult<Value> {
    let root = doc.as_object().ok_or_else(|| {
        BlendError::new("LMN-BLD-NOT-OBJECT", "the document root is not an object")
    })?;
    if root.contains_key("freeze") {
        return Err(BlendError::new(
            "LMN-BLD-ALREADY-FROZEN",
            "the document already carries a freeze block; edit a thawed copy",
        ));
    }
    validate_document(doc)?;
    let mut frozen_doc = doc.clone();
    let hash = freeze_hash(&frozen_doc);
    let freeze = serde_json::json!({"sha256": hash});
    frozen_doc
        .as_object_mut()
        .expect("root checked above")
        .insert("freeze".to_string(), freeze);
    Ok(frozen_doc)
}

/// Validates a blend-graph document from its bytes and
/// returns the typed model.
pub fn parse_graph(bytes: &[u8]) -> BlendResult<BlendGraph> {
    let doc = read_document(bytes)?;
    validate_document(&doc)
}

/// Validates a blend-graph document from its bytes.
pub fn validate_graph(bytes: &[u8]) -> BlendResult<BlendReport> {
    let doc = read_document(bytes)?;
    let graph = validate_document(&doc)?;
    Ok(report_of(&graph))
}

fn read_document(bytes: &[u8]) -> BlendResult<Value> {
    if bytes.len() > DOCUMENT_BYTES_MAX {
        return Err(BlendError::new(
            "LMN-BLD-TOO-LARGE",
            format!(
                "document is {} bytes, over the {DOCUMENT_BYTES_MAX} byte limit",
                bytes.len()
            ),
        ));
    }
    serde_json::from_slice(bytes).map_err(|error| {
        BlendError::new("LMN-BLD-NOT-JSON", format!("document is not JSON: {error}"))
    })
}

fn report_of(graph: &BlendGraph) -> BlendReport {
    BlendReport {
        name: graph.name.clone(),
        rig: graph.rig.clone(),
        rate_num: graph.rate_num,
        rate_den: graph.rate_den,
        range_start: graph.range_start,
        range_end: graph.range_end,
        parameters: graph.parameters.len(),
        layers: graph.layers.len(),
        states: graph.layers.iter().map(|layer| layer.states.len()).sum(),
        freeze_sha256: graph.freeze_sha256.clone(),
        computed_sha256: graph.computed_sha256.clone(),
    }
}

// ---------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------

/// Validates an already-parsed document and builds the
/// typed model. Checks run in specification order and
/// stop at the first failure.
pub fn validate_document(doc: &Value) -> BlendResult<BlendGraph> {
    let root = doc.as_object().ok_or_else(|| {
        BlendError::new("LMN-BLD-NOT-OBJECT", "the document root is not an object")
    })?;
    check_fields(
        root,
        &[
            "format",
            "name",
            "rig",
            "rate",
            "range",
            "parameters",
            "layers",
            "freeze",
        ],
        "document",
    )?;
    match root.get("format").and_then(Value::as_str) {
        Some(token) if token == BLEND_GRAPH_FORMAT => {}
        Some(token) => {
            return Err(BlendError::new(
                "LMN-BLD-FORMAT",
                format!("format stamp is {token:?}, not {BLEND_GRAPH_FORMAT:?}"),
            ));
        }
        None => {
            return Err(BlendError::new(
                "LMN-BLD-FORMAT",
                "the format field is missing or not a string",
            ));
        }
    }
    let name = required_string(root, "name", "document")?;
    let rig = required_string(root, "rig", "document")?;
    if !is_lower_hex(&rig, 64) {
        return Err(BlendError::new(
            "LMN-BLD-RIG-IDENTITY",
            "rig is not a 64-digit lowercase hex SHA-256 of the hierarchy definition",
        ));
    }
    let rate = required_object(root, "rate", "document")?;
    check_fields(rate, &["num", "den"], "rate")?;
    let rate_num = required_positive_u64(rate, "num", "rate")?;
    let rate_den = required_positive_u64(rate, "den", "rate")?;
    let range = required_object(root, "range", "document")?;
    check_fields(range, &["start", "end"], "range")?;
    let range_start = required_frame(range, "start", "range")?;
    let range_end = required_frame(range, "end", "range")?;
    if range_start < 0 || range_end < range_start {
        return Err(BlendError::new(
            "LMN-BLD-RANGE",
            format!("range {range_start}..={range_end} is empty or negative"),
        ));
    }
    if range_end - range_start > RANGE_SPAN_MAX {
        return Err(BlendError::new(
            "LMN-BLD-RANGE",
            format!(
                "range span {} exceeds the {RANGE_SPAN_MAX} frame limit",
                range_end - range_start
            ),
        ));
    }
    let parameters = parse_parameters(root, range_start, range_end)?;
    let mut machines = 0usize;
    let layers = parse_layers(root, &parameters, &mut machines)?;
    // Freeze reproduction is checked last, once the
    // document is known to be structurally sound.
    let computed_sha256 = freeze_hash(doc);
    let freeze_sha256 = match root.get("freeze") {
        None => None,
        Some(freeze) => {
            let freeze = freeze.as_object().ok_or_else(|| {
                BlendError::new("LMN-BLD-FREEZE-FIELD", "the freeze block is not an object")
            })?;
            check_fields(freeze, &["sha256"], "freeze")?;
            let recorded = required_string(freeze, "sha256", "freeze")?;
            if !is_lower_hex(&recorded, 64) {
                return Err(BlendError::new(
                    "LMN-BLD-FREEZE-FIELD",
                    "freeze sha256 is not a 64-digit lowercase hex digest",
                ));
            }
            if recorded != computed_sha256 {
                return Err(BlendError::new(
                    "LMN-BLD-FREEZE-MISMATCH",
                    format!(
                        "freeze sha256 {recorded} does not reproduce; computed {computed_sha256}"
                    ),
                ));
            }
            Some(recorded)
        }
    };
    Ok(BlendGraph {
        name,
        rig,
        rate_num,
        rate_den,
        range_start,
        range_end,
        parameters,
        layers,
        freeze_sha256,
        computed_sha256,
        canonical: canonical_bytes(doc),
    })
}

fn is_lower_hex(text: &str, digits: usize) -> bool {
    text.len() == digits
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Refuses any field outside the closed set for an
/// object level.
fn check_fields(
    object: &serde_json::Map<String, Value>,
    allowed: &[&str],
    what: &str,
) -> BlendResult<()> {
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(BlendError::new(
                "LMN-BLD-UNKNOWN-FIELD",
                format!("{what} carries unknown field {key:?}"),
            ));
        }
    }
    Ok(())
}

fn required_object<'a>(
    parent: &'a serde_json::Map<String, Value>,
    field: &str,
    what: &str,
) -> BlendResult<&'a serde_json::Map<String, Value>> {
    match parent.get(field) {
        Some(Value::Object(object)) => Ok(object),
        Some(_) => Err(BlendError::new(
            "LMN-BLD-FIELD-TYPE",
            format!("{what} field {field:?} is not an object"),
        )),
        None => Err(BlendError::new(
            "LMN-BLD-MISSING-FIELD",
            format!("{what} is missing required field {field:?}"),
        )),
    }
}

fn required_array<'a>(
    parent: &'a serde_json::Map<String, Value>,
    field: &str,
    what: &str,
) -> BlendResult<&'a Vec<Value>> {
    match parent.get(field) {
        Some(Value::Array(items)) => Ok(items),
        Some(_) => Err(BlendError::new(
            "LMN-BLD-FIELD-TYPE",
            format!("{what} field {field:?} is not an array"),
        )),
        None => Err(BlendError::new(
            "LMN-BLD-MISSING-FIELD",
            format!("{what} is missing required field {field:?}"),
        )),
    }
}

fn optional_array<'a>(
    parent: &'a serde_json::Map<String, Value>,
    field: &str,
    what: &str,
) -> BlendResult<Option<&'a Vec<Value>>> {
    match parent.get(field) {
        Some(Value::Array(items)) => Ok(Some(items)),
        Some(_) => Err(BlendError::new(
            "LMN-BLD-FIELD-TYPE",
            format!("{what} field {field:?} is not an array"),
        )),
        None => Ok(None),
    }
}

fn required_string(
    parent: &serde_json::Map<String, Value>,
    field: &str,
    what: &str,
) -> BlendResult<String> {
    match parent.get(field) {
        Some(Value::String(text)) if !text.is_empty() && text.len() <= NAME_BYTES_MAX => {
            Ok(text.clone())
        }
        Some(Value::String(text)) if text.is_empty() => Err(BlendError::new(
            "LMN-BLD-FIELD-TYPE",
            format!("{what} field {field:?} is empty"),
        )),
        Some(Value::String(text)) => Err(BlendError::new(
            "LMN-BLD-FIELD-TOO-LONG",
            format!(
                "{what} field {field:?} is {} bytes, over the {NAME_BYTES_MAX} limit",
                text.len()
            ),
        )),
        Some(_) => Err(BlendError::new(
            "LMN-BLD-FIELD-TYPE",
            format!("{what} field {field:?} is not a string"),
        )),
        None => Err(BlendError::new(
            "LMN-BLD-MISSING-FIELD",
            format!("{what} is missing required field {field:?}"),
        )),
    }
}

fn required_positive_u64(
    parent: &serde_json::Map<String, Value>,
    field: &str,
    what: &str,
) -> BlendResult<u64> {
    match parent.get(field) {
        Some(value) => match value.as_u64() {
            Some(v) if v > 0 => Ok(v),
            _ => Err(BlendError::new(
                "LMN-BLD-RATE",
                format!("{what} field {field:?} is not a positive integer"),
            )),
        },
        None => Err(BlendError::new(
            "LMN-BLD-MISSING-FIELD",
            format!("{what} is missing required field {field:?}"),
        )),
    }
}

fn required_frame(
    parent: &serde_json::Map<String, Value>,
    field: &str,
    what: &str,
) -> BlendResult<i64> {
    match parent.get(field) {
        Some(value) => value.as_i64().ok_or_else(|| {
            BlendError::new(
                "LMN-BLD-FIELD-TYPE",
                format!("{what} field {field:?} is not an integer frame"),
            )
        }),
        None => Err(BlendError::new(
            "LMN-BLD-MISSING-FIELD",
            format!("{what} is missing required field {field:?}"),
        )),
    }
}

fn optional_frame(
    parent: &serde_json::Map<String, Value>,
    field: &str,
    what: &str,
    default: i64,
) -> BlendResult<i64> {
    match parent.get(field) {
        Some(value) => value.as_i64().ok_or_else(|| {
            BlendError::new(
                "LMN-BLD-FIELD-TYPE",
                format!("{what} field {field:?} is not an integer frame"),
            )
        }),
        None => Ok(default),
    }
}

fn optional_bool(
    parent: &serde_json::Map<String, Value>,
    field: &str,
    what: &str,
    default: bool,
) -> BlendResult<bool> {
    match parent.get(field) {
        Some(Value::Bool(v)) => Ok(*v),
        Some(_) => Err(BlendError::new(
            "LMN-BLD-FIELD-TYPE",
            format!("{what} field {field:?} is not a boolean"),
        )),
        None => Ok(default),
    }
}

/// A finite f64 within the format's magnitude cap.
fn checked_f64(value: &Value, what: &str) -> BlendResult<f64> {
    let v = value
        .as_f64()
        .ok_or_else(|| BlendError::new("LMN-BLD-FIELD-TYPE", format!("{what} is not a number")))?;
    if !v.is_finite() {
        return Err(BlendError::new(
            "LMN-BLD-NONFINITE",
            format!("{what} is not finite"),
        ));
    }
    if v.abs() > VALUE_MAGNITUDE_MAX {
        return Err(BlendError::new(
            "LMN-BLD-MAGNITUDE",
            format!("{what} magnitude {v} exceeds the {VALUE_MAGNITUDE_MAX} cap"),
        ));
    }
    Ok(v)
}

/// A typed parameter value read against a kind.
fn parse_param_value(value: &Value, kind: ParamKind, what: &str) -> BlendResult<ParamValue> {
    match kind {
        ParamKind::Rule => match value.as_bool() {
            Some(v) => Ok(ParamValue::Rule(v)),
            None => Err(BlendError::new(
                "LMN-BLD-PARAM-VALUE",
                format!("{what} is not a boolean (rule parameter)"),
            )),
        },
        ParamKind::Weight => Ok(ParamValue::Weight(checked_f64(value, what)? as f32)),
        ParamKind::Index => match value.as_i64() {
            Some(v) => Ok(ParamValue::Index(v)),
            None => Err(BlendError::new(
                "LMN-BLD-PARAM-VALUE",
                format!("{what} is not an integer (index parameter)"),
            )),
        },
    }
}

fn parse_parameters(
    root: &serde_json::Map<String, Value>,
    range_start: i64,
    range_end: i64,
) -> BlendResult<Vec<BlendParameter>> {
    let items = required_array(root, "parameters", "document")?;
    if items.len() > PARAMETERS_MAX {
        return Err(BlendError::new(
            "LMN-BLD-PARAMETERS",
            format!(
                "{} parameters exceed the {PARAMETERS_MAX} limit",
                items.len()
            ),
        ));
    }
    let mut parameters: Vec<BlendParameter> = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let what = format!("parameter {index}");
        let object = item.as_object().ok_or_else(|| {
            BlendError::new("LMN-BLD-FIELD-TYPE", format!("{what} is not an object"))
        })?;
        check_fields(object, &["name", "type", "default", "track"], &what)?;
        let name = required_string(object, "name", &what)?;
        if parameters.iter().any(|p: &BlendParameter| p.name == name) {
            return Err(BlendError::new(
                "LMN-BLD-PARAM-DUP",
                format!("duplicate parameter name {name:?}"),
            ));
        }
        let kind = match object.get("type").and_then(Value::as_str) {
            Some("rule") => ParamKind::Rule,
            Some("weight") => ParamKind::Weight,
            Some("index") => ParamKind::Index,
            Some(other) => {
                return Err(BlendError::new(
                    "LMN-BLD-PARAM-TYPE",
                    format!("parameter {name:?} has unknown type {other:?}"),
                ));
            }
            None => {
                return Err(BlendError::new(
                    "LMN-BLD-PARAM-TYPE",
                    format!("parameter {name:?} is missing its type"),
                ));
            }
        };
        let default = match object.get("default") {
            Some(value) => parse_param_value(value, kind, &format!("parameter {name:?} default"))?,
            None => {
                return Err(BlendError::new(
                    "LMN-BLD-MISSING-FIELD",
                    format!("parameter {name:?} is missing required field \"default\""),
                ));
            }
        };
        let mut track = Vec::new();
        if let Some(keys) = optional_array(object, "track", &what)? {
            if keys.len() > TRACK_KEYS_MAX {
                return Err(BlendError::new(
                    "LMN-BLD-TRACK",
                    format!(
                        "parameter {name:?} track has {} keys, over the {TRACK_KEYS_MAX} limit",
                        keys.len()
                    ),
                ));
            }
            for (key_index, key) in keys.iter().enumerate() {
                let key_what = format!("parameter {name:?} track key {key_index}");
                let key_object = key.as_object().ok_or_else(|| {
                    BlendError::new("LMN-BLD-FIELD-TYPE", format!("{key_what} is not an object"))
                })?;
                check_fields(key_object, &["frame", "value", "interp"], &key_what)?;
                let frame = required_frame(key_object, "frame", &key_what)?;
                if frame < range_start || frame > range_end {
                    return Err(BlendError::new(
                        "LMN-BLD-TRACK-FRAME",
                        format!(
                            "{key_what} frame {frame} is outside the graph range \
                             {range_start}..={range_end}"
                        ),
                    ));
                }
                if let Some(prev) = track.last() {
                    let prev: &TrackKey = prev;
                    if frame <= prev.frame {
                        return Err(BlendError::new(
                            "LMN-BLD-TRACK-ORDER",
                            format!(
                                "{key_what} frame {frame} does not strictly increase \
                                 after {}",
                                prev.frame
                            ),
                        ));
                    }
                }
                let value = match key_object.get("value") {
                    Some(value) => parse_param_value(value, kind, &format!("{key_what} value"))?,
                    None => {
                        return Err(BlendError::new(
                            "LMN-BLD-MISSING-FIELD",
                            format!("{key_what} is missing required field \"value\""),
                        ));
                    }
                };
                let interp = match key_object.get("interp").and_then(Value::as_str) {
                    Some("step") => Interp::Step,
                    Some("linear") => {
                        if kind != ParamKind::Weight {
                            return Err(BlendError::new(
                                "LMN-BLD-TRACK-INTERP",
                                format!(
                                    "{key_what} uses linear interpolation on a \
                                     non-weight parameter"
                                ),
                            ));
                        }
                        Interp::Linear
                    }
                    Some(other) => {
                        return Err(BlendError::new(
                            "LMN-BLD-TRACK-INTERP",
                            format!("{key_what} has unknown interp {other:?}"),
                        ));
                    }
                    None => {
                        return Err(BlendError::new(
                            "LMN-BLD-MISSING-FIELD",
                            format!("{key_what} is missing required field \"interp\""),
                        ));
                    }
                };
                track.push(TrackKey {
                    frame,
                    value,
                    interp,
                });
            }
            if let Some(last) = track.last()
                && last.interp != Interp::Step
            {
                return Err(BlendError::new(
                    "LMN-BLD-TRACK-INTERP",
                    format!("parameter {name:?} track's final key must open a step segment"),
                ));
            }
        }
        parameters.push(BlendParameter {
            name,
            kind,
            default,
            track,
        });
    }
    Ok(parameters)
}

/// Resolves a parameter reference by name, requiring a
/// kind.
fn parameter_ref(
    parameters: &[BlendParameter],
    name: &str,
    kind: ParamKind,
    what: &str,
) -> BlendResult<usize> {
    match parameters.iter().position(|p| p.name == name) {
        Some(index) if parameters[index].kind == kind => Ok(index),
        Some(index) => Err(BlendError::new(
            "LMN-BLD-PARAM-REF",
            format!(
                "{what} names parameter {name:?} of the wrong type ({:?}, not {kind:?})",
                parameters[index].kind
            ),
        )),
        None => Err(BlendError::new(
            "LMN-BLD-PARAM-REF",
            format!("{what} names unknown parameter {name:?}"),
        )),
    }
}

/// A weight in either of its two forms.
fn parse_weight_spec(
    value: &Value,
    parameters: &[BlendParameter],
    what: &str,
) -> BlendResult<WeightSpec> {
    match value {
        Value::Number(_) => Ok(WeightSpec::Const(checked_f64(value, what)? as f32)),
        Value::Object(object) => {
            check_fields(object, &["parameter"], what)?;
            let name = required_string(object, "parameter", what)?;
            Ok(WeightSpec::Parameter(parameter_ref(
                parameters,
                &name,
                ParamKind::Weight,
                what,
            )?))
        }
        _ => Err(BlendError::new(
            "LMN-BLD-WEIGHT",
            format!("{what} is neither a number nor a parameter reference"),
        )),
    }
}

fn parse_layers(
    root: &serde_json::Map<String, Value>,
    parameters: &[BlendParameter],
    machines: &mut usize,
) -> BlendResult<Vec<Layer>> {
    let items = required_array(root, "layers", "document")?;
    if items.is_empty() || items.len() > LAYERS_MAX {
        return Err(BlendError::new(
            "LMN-BLD-LAYERS",
            format!("layer count {} is outside 1..={LAYERS_MAX}", items.len()),
        ));
    }
    let mut layers: Vec<Layer> = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let what = format!("layer {index}");
        let object = item.as_object().ok_or_else(|| {
            BlendError::new("LMN-BLD-FIELD-TYPE", format!("{what} is not an object"))
        })?;
        check_fields(
            object,
            &["name", "weight", "mask", "initial", "states", "transitions"],
            &what,
        )?;
        let name = required_string(object, "name", &what)?;
        if layers.iter().any(|l: &Layer| l.name == name) {
            return Err(BlendError::new(
                "LMN-BLD-LAYER-DUP",
                format!("duplicate layer name {name:?}"),
            ));
        }
        let weight = match object.get("weight") {
            Some(value) => parse_weight_spec(value, parameters, &format!("layer {name:?} weight"))?,
            None => {
                return Err(BlendError::new(
                    "LMN-BLD-MISSING-FIELD",
                    format!("layer {name:?} is missing required field \"weight\""),
                ));
            }
        };
        let mask = match object.get("mask") {
            None => None,
            Some(Value::Array(entries)) => {
                if entries.len() > MASK_ENTRIES_MAX {
                    return Err(BlendError::new(
                        "LMN-BLD-MASK",
                        format!(
                            "layer {name:?} mask has {} entries, over the {MASK_ENTRIES_MAX} limit",
                            entries.len()
                        ),
                    ));
                }
                let mut parsed = Vec::with_capacity(entries.len());
                for (entry_index, entry) in entries.iter().enumerate() {
                    let entry_what = format!("layer {name:?} mask entry {entry_index}");
                    let entry_object = entry.as_object().ok_or_else(|| {
                        BlendError::new(
                            "LMN-BLD-FIELD-TYPE",
                            format!("{entry_what} is not an object"),
                        )
                    })?;
                    check_fields(entry_object, &["kind", "name", "subtree"], &entry_what)?;
                    let kind = required_string(entry_object, "kind", &entry_what)?;
                    if !["joint", "morph", "parameter"].contains(&kind.as_str()) {
                        return Err(BlendError::new(
                            "LMN-BLD-MASK",
                            format!("{entry_what} has unknown kind {kind:?}"),
                        ));
                    }
                    let target = required_string(entry_object, "name", &entry_what)?;
                    let subtree = optional_bool(entry_object, "subtree", &entry_what, false)?;
                    if subtree && kind != "joint" {
                        return Err(BlendError::new(
                            "LMN-BLD-MASK",
                            format!("{entry_what} sets subtree on a {kind} target"),
                        ));
                    }
                    parsed.push(MaskEntry {
                        kind,
                        name: target,
                        subtree,
                    });
                }
                Some(parsed)
            }
            Some(_) => {
                return Err(BlendError::new(
                    "LMN-BLD-FIELD-TYPE",
                    format!("layer {name:?} field \"mask\" is not an array"),
                ));
            }
        };
        let state_items = required_array(object, "states", &what)?;
        if state_items.is_empty() || state_items.len() > STATES_PER_LAYER_MAX {
            return Err(BlendError::new(
                "LMN-BLD-STATES",
                format!(
                    "layer {name:?} has {} states, outside 1..={STATES_PER_LAYER_MAX}",
                    state_items.len()
                ),
            ));
        }
        let mut states: Vec<State> = Vec::with_capacity(state_items.len());
        for (state_index, state_item) in state_items.iter().enumerate() {
            let state_what = format!("layer {name:?} state {state_index}");
            let state_object = state_item.as_object().ok_or_else(|| {
                BlendError::new(
                    "LMN-BLD-FIELD-TYPE",
                    format!("{state_what} is not an object"),
                )
            })?;
            check_fields(state_object, &["name", "source"], &state_what)?;
            let state_name = required_string(state_object, "name", &state_what)?;
            if states.iter().any(|s: &State| s.name == state_name) {
                return Err(BlendError::new(
                    "LMN-BLD-STATE-DUP",
                    format!("layer {name:?} duplicates state name {state_name:?}"),
                ));
            }
            let source = match state_object.get("source") {
                Some(value) => parse_source(
                    value,
                    parameters,
                    machines,
                    1,
                    &format!("layer {name:?} state {state_name:?} source"),
                )?,
                None => {
                    return Err(BlendError::new(
                        "LMN-BLD-MISSING-FIELD",
                        format!("{state_what} is missing required field \"source\""),
                    ));
                }
            };
            states.push(State {
                name: state_name,
                source,
            });
        }
        let initial_name = required_string(object, "initial", &what)?;
        let initial = match states.iter().position(|s| s.name == initial_name) {
            Some(index) => index,
            None => {
                return Err(BlendError::new(
                    "LMN-BLD-INITIAL",
                    format!(
                        "layer {name:?} initial state {initial_name:?} is not a declared state"
                    ),
                ));
            }
        };
        let mut transitions = Vec::new();
        if let Some(items) = optional_array(object, "transitions", &what)? {
            if items.len() > TRANSITIONS_PER_LAYER_MAX {
                return Err(BlendError::new(
                    "LMN-BLD-TRANSITIONS",
                    format!(
                        "layer {name:?} has {} transitions, over the {TRANSITIONS_PER_LAYER_MAX} limit",
                        items.len()
                    ),
                ));
            }
            for (t_index, t_item) in items.iter().enumerate() {
                let t_what = format!("layer {name:?} transition {t_index}");
                let t_object = t_item.as_object().ok_or_else(|| {
                    BlendError::new("LMN-BLD-FIELD-TYPE", format!("{t_what} is not an object"))
                })?;
                check_fields(
                    t_object,
                    &["from", "to", "rule", "invert", "duration"],
                    &t_what,
                )?;
                let from_name = required_string(t_object, "from", &t_what)?;
                let to_name = required_string(t_object, "to", &t_what)?;
                let state_index = |state_name: &str| -> BlendResult<usize> {
                    states
                        .iter()
                        .position(|s| s.name == state_name)
                        .ok_or_else(|| {
                            BlendError::new(
                                "LMN-BLD-TRANSITION",
                                format!("{t_what} names unknown state {state_name:?}"),
                            )
                        })
                };
                let from = state_index(&from_name)?;
                let to = state_index(&to_name)?;
                if from == to {
                    return Err(BlendError::new(
                        "LMN-BLD-TRANSITION",
                        format!("{t_what} transitions from {from_name:?} to itself"),
                    ));
                }
                let rule_name = required_string(t_object, "rule", &t_what)?;
                let rule = parameter_ref(parameters, &rule_name, ParamKind::Rule, &t_what)?;
                let invert = optional_bool(t_object, "invert", &t_what, false)?;
                let duration = required_frame(t_object, "duration", &t_what)?;
                if !(0..=DURATION_MAX).contains(&duration) {
                    return Err(BlendError::new(
                        "LMN-BLD-TRANSITION",
                        format!("{t_what} duration {duration} is outside 0..={DURATION_MAX}"),
                    ));
                }
                transitions.push(Transition {
                    from,
                    to,
                    rule,
                    invert,
                    duration,
                });
            }
        }
        layers.push(Layer {
            name,
            weight,
            mask,
            initial,
            states,
            transitions,
        });
    }
    Ok(layers)
}

fn parse_source(
    value: &Value,
    parameters: &[BlendParameter],
    machines: &mut usize,
    depth: usize,
    what: &str,
) -> BlendResult<Source> {
    if depth > SOURCE_DEPTH_MAX {
        return Err(BlendError::new(
            "LMN-BLD-SOURCE-DEPTH",
            format!("{what} nests past the {SOURCE_DEPTH_MAX} depth limit"),
        ));
    }
    let object = value
        .as_object()
        .ok_or_else(|| BlendError::new("LMN-BLD-FIELD-TYPE", format!("{what} is not an object")))?;
    let kind = match object.get("node").and_then(Value::as_str) {
        Some(kind) => kind,
        None => {
            return Err(BlendError::new(
                "LMN-BLD-SOURCE-KIND",
                format!("{what} is missing its node kind"),
            ));
        }
    };
    match kind {
        "clip" => {
            check_fields(object, &["node", "clip", "offset", "loop"], what)?;
            let clip = required_string(object, "clip", what)?;
            let offset = optional_frame(object, "offset", what, 0)?;
            if offset.abs() > RANGE_SPAN_MAX {
                return Err(BlendError::new(
                    "LMN-BLD-SOURCE",
                    format!("{what} offset {offset} exceeds the {RANGE_SPAN_MAX} frame limit"),
                ));
            }
            let looping = optional_bool(object, "loop", what, true)?;
            Ok(Source::Clip {
                clip,
                offset,
                looping,
            })
        }
        "blend" => {
            check_fields(object, &["node", "inputs"], what)?;
            let items = required_array(object, "inputs", what)?;
            if items.is_empty() || items.len() > BLEND_INPUTS_MAX {
                return Err(BlendError::new(
                    "LMN-BLD-SOURCE",
                    format!(
                        "{what} has {} inputs, outside 1..={BLEND_INPUTS_MAX}",
                        items.len()
                    ),
                ));
            }
            let mut inputs = Vec::with_capacity(items.len());
            for (input_index, item) in items.iter().enumerate() {
                let input_what = format!("{what} input {input_index}");
                let input_object = item.as_object().ok_or_else(|| {
                    BlendError::new(
                        "LMN-BLD-FIELD-TYPE",
                        format!("{input_what} is not an object"),
                    )
                })?;
                check_fields(input_object, &["source", "weight"], &input_what)?;
                let weight = match input_object.get("weight") {
                    Some(w) => parse_weight_spec(w, parameters, &format!("{input_what} weight"))?,
                    None => {
                        return Err(BlendError::new(
                            "LMN-BLD-MISSING-FIELD",
                            format!("{input_what} is missing required field \"weight\""),
                        ));
                    }
                };
                let source = match input_object.get("source") {
                    Some(s) => parse_source(s, parameters, machines, depth + 1, &input_what)?,
                    None => {
                        return Err(BlendError::new(
                            "LMN-BLD-MISSING-FIELD",
                            format!("{input_what} is missing required field \"source\""),
                        ));
                    }
                };
                inputs.push((source, weight));
            }
            Ok(Source::Blend { inputs })
        }
        "blend_by_index" => {
            check_fields(object, &["node", "index", "switch_frames", "inputs"], what)?;
            let index_name = required_string(object, "index", what)?;
            let index = parameter_ref(parameters, &index_name, ParamKind::Index, what)?;
            let switch_frames = optional_frame(object, "switch_frames", what, 0)?;
            if !(0..=DURATION_MAX).contains(&switch_frames) {
                return Err(BlendError::new(
                    "LMN-BLD-SOURCE",
                    format!("{what} switch_frames {switch_frames} is outside 0..={DURATION_MAX}"),
                ));
            }
            let items = required_array(object, "inputs", what)?;
            if items.is_empty() || items.len() > INDEX_INPUTS_MAX {
                return Err(BlendError::new(
                    "LMN-BLD-SOURCE",
                    format!(
                        "{what} has {} inputs, outside 1..={INDEX_INPUTS_MAX}",
                        items.len()
                    ),
                ));
            }
            // The machine identity is assigned before the
            // children are parsed, so construction-time
            // collection in the same traversal order agrees.
            let machine = *machines;
            *machines += 1;
            let mut inputs = Vec::with_capacity(items.len());
            for (input_index, item) in items.iter().enumerate() {
                inputs.push(parse_source(
                    item,
                    parameters,
                    machines,
                    depth + 1,
                    &format!("{what} input {input_index}"),
                )?);
            }
            Ok(Source::BlendByIndex {
                index,
                switch_frames,
                inputs,
                machine,
            })
        }
        "blend_space" => {
            check_fields(object, &["node", "parameter", "points"], what)?;
            let parameter_name = required_string(object, "parameter", what)?;
            let parameter = parameter_ref(parameters, &parameter_name, ParamKind::Weight, what)?;
            let items = required_array(object, "points", what)?;
            if items.len() < 2 || items.len() > BLEND_SPACE_POINTS_MAX {
                return Err(BlendError::new(
                    "LMN-BLD-SOURCE",
                    format!(
                        "{what} has {} points, outside 2..={BLEND_SPACE_POINTS_MAX}",
                        items.len()
                    ),
                ));
            }
            let mut points: Vec<(f32, Source)> = Vec::with_capacity(items.len());
            for (point_index, item) in items.iter().enumerate() {
                let point_what = format!("{what} point {point_index}");
                let point_object = item.as_object().ok_or_else(|| {
                    BlendError::new(
                        "LMN-BLD-FIELD-TYPE",
                        format!("{point_what} is not an object"),
                    )
                })?;
                check_fields(point_object, &["at", "source"], &point_what)?;
                let at = match point_object.get("at") {
                    Some(v) => checked_f64(v, &format!("{point_what} position"))? as f32,
                    None => {
                        return Err(BlendError::new(
                            "LMN-BLD-MISSING-FIELD",
                            format!("{point_what} is missing required field \"at\""),
                        ));
                    }
                };
                if let Some((prev_at, _)) = points.last()
                    && at <= *prev_at
                {
                    return Err(BlendError::new(
                        "LMN-BLD-SOURCE",
                        format!("{point_what} position {at} does not strictly increase"),
                    ));
                }
                let source = match point_object.get("source") {
                    Some(s) => parse_source(s, parameters, machines, depth + 1, &point_what)?,
                    None => {
                        return Err(BlendError::new(
                            "LMN-BLD-MISSING-FIELD",
                            format!("{point_what} is missing required field \"source\""),
                        ));
                    }
                };
                points.push((at, source));
            }
            Ok(Source::BlendSpace { parameter, points })
        }
        other => Err(BlendError::new(
            "LMN-BLD-SOURCE-KIND",
            format!("{what} has unknown node kind {other:?}"),
        )),
    }
}

// ---------------------------------------------------------------------
// Evaluation
// ---------------------------------------------------------------------

/// A composition target resolved against the rig.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Slot {
    Translation(usize),
    Rotation(usize),
    Scale(usize),
    Morph(usize),
    Parameter(usize),
}

impl Slot {
    fn is_rotation(self) -> bool {
        matches!(self, Slot::Rotation(_))
    }
}

/// A sparse evaluated pose: (target, value, coverage) in
/// production order.
type SparsePose = Vec<(Slot, Vec<f32>, f32)>;

fn slot_of(rig: &Rig, channel: &crate::clip::Channel) -> Option<Slot> {
    match (channel.kind.as_str(), channel.property.as_str()) {
        ("joint", "translation") => rig.node_index(&channel.name).map(Slot::Translation),
        ("joint", "rotation") => rig.node_index(&channel.name).map(Slot::Rotation),
        ("joint", "scale") => rig.node_index(&channel.name).map(Slot::Scale),
        ("morph", "weight") => rig.morph_index(&channel.name).map(Slot::Morph),
        ("parameter", "value") => rig.parameter_index(&channel.name).map(Slot::Parameter),
        _ => None,
    }
}

/// The value of a parameter at a frame: its driver track
/// evaluated under the spec's hold/lerp rules, or its
/// default when it carries no track.
fn value_at(parameter: &BlendParameter, frame: i64) -> ParamValue {
    if parameter.track.is_empty() {
        return parameter.default;
    }
    let track = &parameter.track;
    let next = track.partition_point(|key| key.frame <= frame);
    if next == 0 {
        return track[0].value;
    }
    let k0 = &track[next - 1];
    if next == track.len() || k0.interp == Interp::Step {
        return k0.value;
    }
    let k1 = &track[next];
    match (k0.value, k1.value) {
        (ParamValue::Weight(a), ParamValue::Weight(b)) => {
            let span = (k1.frame - k0.frame) as f32;
            let t = (frame - k0.frame) as f32 / span;
            ParamValue::Weight(a + (b - a) * t)
        }
        _ => k0.value,
    }
}

fn smoothstep(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn quat_dot(a: &[f32], b: &[f32]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3]
}

fn quat_normalized(q: [f32; 4]) -> Option<[f32; 4]> {
    let len = quat_dot(&q, &q).sqrt();
    if len == 0.0 || !len.is_finite() {
        None
    } else {
        Some([q[0] / len, q[1] / len, q[2] / len, q[3] / len])
    }
}

/// The two-value blend at the heart of every composition
/// step: a normalised weighted average, with quaternion
/// sign alignment to the first value. Callers guarantee
/// `wa + wb != 0` for non-rotation targets.
fn blend_pair(slot: Slot, a: &[f32], b: &[f32], wa: f32, wb: f32) -> Vec<f32> {
    if slot.is_rotation() {
        let mut b = [b[0], b[1], b[2], b[3]];
        if quat_dot(a, &b) < 0.0 {
            b = [-b[0], -b[1], -b[2], -b[3]];
        }
        let sum = [
            a[0] * wa + b[0] * wb,
            a[1] * wa + b[1] * wb,
            a[2] * wa + b[2] * wb,
            a[3] * wa + b[3] * wb,
        ];
        return quat_normalized(sum).map_or_else(|| a.to_vec(), |q| q.to_vec());
    }
    let denom = wa + wb;
    a.iter()
        .zip(b.iter())
        .map(|(x, y)| (x * wa + y * wb) / denom)
        .collect()
}

/// The two-side blend of a transition, an index switch,
/// or a blend-space segment, with factor `phi` toward
/// `b`: targets both sides produce blend fully; targets
/// only one side produces keep that side's value at that
/// side's effective coverage, fading against what lies
/// beneath them.
fn combine_two(a: &SparsePose, b: &SparsePose, phi: f32) -> SparsePose {
    let mut out: SparsePose = Vec::with_capacity(a.len() + b.len());
    for (slot, a_value, a_cov) in a {
        let ea = (1.0 - phi) * a_cov;
        match b.iter().find(|(s, _, _)| s == slot) {
            Some((_, b_value, b_cov)) => {
                let eb = phi * b_cov;
                if ea + eb == 0.0 {
                    continue;
                }
                out.push((
                    *slot,
                    blend_pair(*slot, a_value, b_value, ea, eb),
                    (ea + eb).min(1.0),
                ));
            }
            None => {
                if ea > 0.0 {
                    out.push((*slot, a_value.clone(), ea));
                }
            }
        }
    }
    for (slot, b_value, b_cov) in b {
        if a.iter().any(|(s, _, _)| s == slot) {
            continue;
        }
        let eb = phi * b_cov;
        if eb > 0.0 {
            out.push((*slot, b_value.clone(), eb));
        }
    }
    out
}

/// One layer's replayed machine state.
#[derive(Debug, Clone, Copy)]
struct LayerMachine {
    state: usize,
    transition: Option<TransitionRun>,
}

/// A transition in progress.
#[derive(Debug, Clone, Copy)]
struct TransitionRun {
    to: usize,
    start: i64,
    duration: i64,
}

/// One blend-by-index node's replayed machine state.
#[derive(Debug, Clone, Copy)]
struct IndexMachine {
    current: i64,
    previous: i64,
    switch_start: i64,
}

/// A blend graph under evaluation with its rig and clips.
/// Evaluation is a pure function of (rig, clips, graph,
/// frame); machine state is re-derived by replay on every
/// call, never kept between calls.
#[derive(Debug, Clone)]
pub struct BlendEvaluator {
    rig: Rig,
    clips: Vec<Clip>,
    clip_slots: Vec<Vec<Slot>>,
    clip_lookup: Vec<(String, usize)>,
    mask_slots: Vec<Option<Vec<Slot>>>,
    index_nodes: Vec<(usize, usize)>,
    graph: BlendGraph,
}

impl BlendEvaluator {
    /// Builds an evaluator: every clip channel must
    /// resolve against the rig, every clip the graph
    /// names must be loaded, and every mask target must
    /// exist in the rig.
    pub fn new(rig: Rig, clips: Vec<Clip>, graph: BlendGraph) -> BlendResult<BlendEvaluator> {
        let mut clip_slots = Vec::with_capacity(clips.len());
        for clip in &clips {
            let mut slots = Vec::with_capacity(clip.channels.len());
            for channel in &clip.channels {
                let slot = slot_of(&rig, channel).ok_or_else(|| {
                    BlendError::new(
                        "LMN-BLD-UNKNOWN-TARGET",
                        format!(
                            "clip {:?} channel targets unknown {} {:?} ({})",
                            clip.name, channel.kind, channel.name, channel.property
                        ),
                    )
                })?;
                slots.push(slot);
            }
            clip_slots.push(slots);
        }
        let mut clip_names: Vec<String> = Vec::new();
        for layer in &graph.layers {
            for state in &layer.states {
                collect_clip_names(&state.source, &mut clip_names);
            }
        }
        let mut clip_lookup = Vec::with_capacity(clip_names.len());
        for name in &clip_names {
            let index = clips
                .iter()
                .position(|clip| &clip.name == name)
                .ok_or_else(|| {
                    BlendError::new(
                        "LMN-BLD-UNKNOWN-CLIP",
                        format!("the graph names clip {name:?}, which is not loaded"),
                    )
                })?;
            clip_lookup.push((name.clone(), index));
        }
        let mut mask_slots = Vec::with_capacity(graph.layers.len());
        for layer in &graph.layers {
            match &layer.mask {
                None => mask_slots.push(None),
                Some(entries) => {
                    let mut slots: Vec<Slot> = Vec::new();
                    for entry in entries {
                        expand_mask_entry(&rig, entry, &mut slots)?;
                    }
                    slots.sort();
                    slots.dedup();
                    mask_slots.push(Some(slots));
                }
            }
        }
        let mut index_nodes = Vec::new();
        for layer in &graph.layers {
            for state in &layer.states {
                collect_index_nodes(&state.source, &mut index_nodes);
            }
        }
        Ok(BlendEvaluator {
            rig,
            clips,
            clip_slots,
            clip_lookup,
            mask_slots,
            index_nodes,
            graph,
        })
    }

    /// The graph under evaluation.
    pub fn graph(&self) -> &BlendGraph {
        &self.graph
    }

    fn clip_index(&self, name: &str) -> usize {
        self.clip_lookup
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, index)| *index)
            .expect("graph clip references are resolved at construction")
    }

    fn weight_at(&self, parameter: usize, frame: i64) -> f32 {
        match value_at(&self.graph.parameters[parameter], frame) {
            ParamValue::Weight(v) => v,
            _ => 0.0,
        }
    }

    fn rule_at(&self, parameter: usize, frame: i64) -> bool {
        match value_at(&self.graph.parameters[parameter], frame) {
            ParamValue::Rule(v) => v,
            _ => false,
        }
    }

    fn index_value_at(&self, parameter: usize, frame: i64) -> i64 {
        match value_at(&self.graph.parameters[parameter], frame) {
            ParamValue::Index(v) => v,
            _ => 0,
        }
    }

    fn weight_of(&self, spec: &WeightSpec, frame: i64) -> f32 {
        match spec {
            WeightSpec::Const(v) => *v,
            WeightSpec::Parameter(index) => self.weight_at(*index, frame),
        }
    }

    /// Replays every machine from the range start to
    /// `frame`, per the spec's replay definition.
    fn replay(&self, frame: i64) -> (Vec<LayerMachine>, Vec<IndexMachine>) {
        let start = self.graph.range_start;
        let mut layers: Vec<LayerMachine> = self
            .graph
            .layers
            .iter()
            .map(|layer| LayerMachine {
                state: layer.initial,
                transition: None,
            })
            .collect();
        let mut indices: Vec<IndexMachine> = self
            .index_nodes
            .iter()
            .map(|(parameter, count)| {
                let value = self
                    .index_value_at(*parameter, start)
                    .clamp(0, *count as i64 - 1);
                IndexMachine {
                    current: value,
                    previous: value,
                    switch_start: start,
                }
            })
            .collect();
        for t in start..=frame {
            for (layer_index, layer) in self.graph.layers.iter().enumerate() {
                let machine = &mut layers[layer_index];
                if let Some(run) = machine.transition
                    && t - run.start >= run.duration
                {
                    machine.state = run.to;
                    machine.transition = None;
                }
                if machine.transition.is_none() {
                    for transition in layer
                        .transitions
                        .iter()
                        .filter(|tr| tr.from == machine.state)
                    {
                        let active = self.rule_at(transition.rule, t) != transition.invert;
                        if active {
                            if transition.duration == 0 {
                                machine.state = transition.to;
                            } else {
                                machine.transition = Some(TransitionRun {
                                    to: transition.to,
                                    start: t,
                                    duration: transition.duration,
                                });
                            }
                            break;
                        }
                    }
                }
            }
            if t > start {
                for (machine_index, (parameter, count)) in self.index_nodes.iter().enumerate() {
                    let value = self
                        .index_value_at(*parameter, t)
                        .clamp(0, *count as i64 - 1);
                    let machine = &mut indices[machine_index];
                    if value != machine.current {
                        machine.previous = machine.current;
                        machine.current = value;
                        machine.switch_start = t;
                    }
                }
            }
        }
        (layers, indices)
    }

    fn eval_source(
        &self,
        source: &Source,
        frame: i64,
        index_machines: &[IndexMachine],
    ) -> SparsePose {
        match source {
            Source::Clip {
                clip,
                offset,
                looping,
            } => {
                let clip_index = self.clip_index(clip);
                let clip = &self.clips[clip_index];
                let clip_frame = if *looping {
                    effective_frame(clip, frame + offset)
                } else {
                    (frame + offset).clamp(clip.range_start, clip.range_end)
                };
                clip.channels
                    .iter()
                    .zip(self.clip_slots[clip_index].iter())
                    .map(|(channel, slot)| (*slot, evaluate_channel(channel, clip_frame), 1.0))
                    .collect()
            }
            Source::Blend { inputs } => {
                struct Acc {
                    slot: Slot,
                    sum: Vec<f32>,
                    denom: f32,
                    total: f32,
                    first: Vec<f32>,
                }
                let mut accs: Vec<Acc> = Vec::new();
                for (input, weight) in inputs {
                    let w = self.weight_of(weight, frame);
                    let sub = self.eval_source(input, frame, index_machines);
                    for (slot, value, coverage) in sub {
                        let position = match accs.iter().position(|acc: &Acc| acc.slot == slot) {
                            Some(position) => position,
                            None => {
                                accs.push(Acc {
                                    slot,
                                    sum: vec![0.0; value.len()],
                                    denom: 0.0,
                                    total: 0.0,
                                    first: value.clone(),
                                });
                                accs.len() - 1
                            }
                        };
                        let acc = &mut accs[position];
                        let signed = if slot.is_rotation() && quat_dot(&acc.first, &value) < 0.0 {
                            value.iter().map(|v| -v).collect::<Vec<f32>>()
                        } else {
                            value
                        };
                        let effective = w * coverage;
                        for (sum, v) in acc.sum.iter_mut().zip(signed.iter()) {
                            *sum += v * effective;
                        }
                        acc.denom += effective;
                        acc.total += w;
                    }
                }
                let mut out = Vec::with_capacity(accs.len());
                for acc in accs {
                    if acc.denom == 0.0 {
                        continue;
                    }
                    let value = if acc.slot.is_rotation() {
                        let sum = [acc.sum[0], acc.sum[1], acc.sum[2], acc.sum[3]];
                        quat_normalized(sum).map_or_else(|| acc.first.clone(), |q| q.to_vec())
                    } else {
                        acc.sum.iter().map(|v| v / acc.denom).collect()
                    };
                    let coverage = if acc.total != 0.0 {
                        (acc.denom / acc.total).clamp(0.0, 1.0)
                    } else {
                        1.0
                    };
                    out.push((acc.slot, value, coverage));
                }
                out
            }
            Source::BlendByIndex {
                switch_frames,
                inputs,
                machine,
                ..
            } => {
                let machine_state = index_machines[*machine];
                let current = self.eval_source(
                    &inputs[machine_state.current as usize],
                    frame,
                    index_machines,
                );
                if *switch_frames == 0 || machine_state.previous == machine_state.current {
                    return current;
                }
                let elapsed = frame - machine_state.switch_start;
                if elapsed >= *switch_frames {
                    return current;
                }
                let previous = self.eval_source(
                    &inputs[machine_state.previous as usize],
                    frame,
                    index_machines,
                );
                let phi = smoothstep(elapsed as f32 / *switch_frames as f32);
                combine_two(&previous, &current, phi)
            }
            Source::BlendSpace { parameter, points } => {
                let value = self.weight_at(*parameter, frame);
                if value <= points[0].0 {
                    return self.eval_source(&points[0].1, frame, index_machines);
                }
                let last = points.len() - 1;
                if value >= points[last].0 {
                    return self.eval_source(&points[last].1, frame, index_machines);
                }
                let segment = points.partition_point(|(at, _)| *at <= value) - 1;
                let (at0, source0) = &points[segment];
                let (at1, source1) = &points[segment + 1];
                let phi = (value - at0) / (at1 - at0);
                let a = self.eval_source(source0, frame, index_machines);
                let b = self.eval_source(source1, frame, index_machines);
                combine_two(&a, &b, phi)
            }
        }
    }

    fn eval_layer(
        &self,
        layer: &Layer,
        machine: &LayerMachine,
        frame: i64,
        index_machines: &[IndexMachine],
    ) -> SparsePose {
        match machine.transition {
            Some(run) => {
                let from =
                    self.eval_source(&layer.states[machine.state].source, frame, index_machines);
                let to = self.eval_source(&layer.states[run.to].source, frame, index_machines);
                let phi = smoothstep((frame - run.start) as f32 / run.duration as f32);
                combine_two(&from, &to, phi)
            }
            None => self.eval_source(&layer.states[machine.state].source, frame, index_machines),
        }
    }

    fn rest_value(&self, slot: Slot) -> Vec<f32> {
        match slot {
            Slot::Translation(index) => self.rig.nodes[index].translation.to_vec(),
            Slot::Rotation(index) => self.rig.nodes[index].rotation.to_vec(),
            Slot::Scale(index) => self.rig.nodes[index].scale.to_vec(),
            Slot::Morph(_) => vec![0.0],
            Slot::Parameter(index) => vec![self.rig.parameters[index].default[0]],
        }
    }

    /// Evaluates one frame: replay, layer composition
    /// over the rest pose, parameter binds, and the
    /// hierarchy composition — the session evaluator's
    /// pose shape.
    pub fn evaluate(&self, frame: i64) -> Pose {
        let frame = frame.clamp(self.graph.range_start, self.graph.range_end);
        let (layer_machines, index_machines) = self.replay(frame);
        let mut accumulated: Vec<(Slot, Vec<f32>)> = Vec::new();
        for (layer_index, layer) in self.graph.layers.iter().enumerate() {
            let weight = self.weight_of(&layer.weight, frame);
            if weight == 0.0 {
                continue;
            }
            let output =
                self.eval_layer(layer, &layer_machines[layer_index], frame, &index_machines);
            for (slot, value, coverage) in output {
                if let Some(mask) = &self.mask_slots[layer_index]
                    && !mask.contains(&slot)
                {
                    continue;
                }
                let factor = weight * coverage;
                if factor == 0.0 {
                    continue;
                }
                let base = match accumulated.iter().find(|(s, _)| *s == slot) {
                    Some((_, value)) => value.clone(),
                    None => self.rest_value(slot),
                };
                let composed = if slot.is_rotation() {
                    blend_pair(slot, &base, &value, 1.0 - factor, factor)
                } else {
                    base.iter()
                        .zip(value.iter())
                        .map(|(b, v)| b + (v - b) * factor)
                        .collect()
                };
                match accumulated.iter_mut().find(|(s, _)| *s == slot) {
                    Some(slot_entry) => slot_entry.1 = composed,
                    None => accumulated.push((slot, composed)),
                }
            }
        }
        self.build_pose(frame, &accumulated)
    }

    fn build_pose(&self, frame: i64, accumulated: &[(Slot, Vec<f32>)]) -> Pose {
        let mut local_t: Vec<[f32; 3]> = self.rig.nodes.iter().map(|n| n.translation).collect();
        let mut local_r: Vec<[f32; 4]> = self.rig.nodes.iter().map(|n| n.rotation).collect();
        let mut local_s: Vec<[f32; 3]> = self.rig.nodes.iter().map(|n| n.scale).collect();
        let mut params: Vec<[f32; 2]> = self.rig.parameters.iter().map(|p| p.default).collect();
        let mut morphs: Vec<f32> = vec![0.0; self.rig.morphs.len()];
        for (slot, value) in accumulated {
            match slot {
                Slot::Translation(index) => {
                    local_t[*index] = [value[0], value[1], value[2]];
                }
                Slot::Rotation(index) => {
                    local_r[*index] = [value[0], value[1], value[2], value[3]];
                }
                Slot::Scale(index) => {
                    local_s[*index] = [value[0], value[1], value[2]];
                }
                Slot::Morph(index) => morphs[*index] = value[0],
                Slot::Parameter(index) => params[*index] = [value[0], 0.0],
            }
        }
        // The evaluator's apply pass: every parameter, in
        // file order, no rest-value skip.
        let mut applied = Vec::with_capacity(self.rig.parameters.len());
        for (index, parameter) in self.rig.parameters.iter().enumerate() {
            let value = params[index];
            match &parameter.bind {
                Some(Bind::TranslationXy(node)) => {
                    local_t[*node][0] += value[0];
                    local_t[*node][1] += value[1];
                }
                Some(Bind::ScaleXy(node)) => {
                    local_s[*node][0] += value[0];
                    local_s[*node][1] += value[1];
                }
                Some(Bind::Morph(morph)) => {
                    morphs[*morph] = value[0];
                }
                None => {}
            }
            applied.push(parameter.id.clone());
        }
        let mut world: Vec<[f32; 16]> = vec![mat_identity(); self.rig.nodes.len()];
        for index in 0..self.rig.nodes.len() {
            let local = mat_from_trs(local_t[index], local_r[index], local_s[index]);
            world[index] = match self.rig.nodes[index].parent {
                None => local,
                Some(parent) => mat_mul(world[parent], local),
            };
        }
        let nodes = self
            .rig
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| {
                let matrix = world[index];
                let (translation, rotation, scale) = mat_decompose(matrix);
                PoseNode {
                    id: node.id.clone(),
                    translation,
                    rotation,
                    scale,
                    matrix,
                }
            })
            .collect();
        let parameters = self
            .rig
            .parameters
            .iter()
            .enumerate()
            .map(|(index, p)| (p.id.clone(), params[index]))
            .collect();
        let morph_values = self
            .rig
            .morphs
            .iter()
            .enumerate()
            .map(|(index, m)| (m.id.clone(), morphs[index]))
            .collect();
        let sprites = self
            .rig
            .sprites
            .iter()
            .map(|sprite| {
                let value = params[sprite.cell_parameter][0];
                let cell = if value.is_finite() && value > 0.0 {
                    (value.round() as u32).min(sprite.cells - 1)
                } else {
                    0
                };
                PoseSprite {
                    node: self.rig.nodes[sprite.node].id.clone(),
                    atlas: sprite.atlas.clone(),
                    cell,
                }
            })
            .collect();
        Pose {
            frame,
            nodes,
            parameters,
            morphs: morph_values,
            sprites,
            // Blend graphs compose continuous channels; an
            // exposure selection is discrete and is resolved
            // by the session evaluator, not blended — a
            // graph-built pose carries none.
            exposure: Vec::new(),
            face: Vec::new(),
            applied_parameters: applied,
        }
    }
}

fn collect_clip_names(source: &Source, out: &mut Vec<String>) {
    match source {
        Source::Clip { clip, .. } => {
            if !out.contains(clip) {
                out.push(clip.clone());
            }
        }
        Source::Blend { inputs } => {
            for (input, _) in inputs {
                collect_clip_names(input, out);
            }
        }
        Source::BlendByIndex { inputs, .. } => {
            for input in inputs {
                collect_clip_names(input, out);
            }
        }
        Source::BlendSpace { points, .. } => {
            for (_, point) in points {
                collect_clip_names(point, out);
            }
        }
    }
}

fn collect_index_nodes(source: &Source, out: &mut Vec<(usize, usize)>) {
    match source {
        Source::Clip { .. } => {}
        Source::Blend { inputs } => {
            for (input, _) in inputs {
                collect_index_nodes(input, out);
            }
        }
        Source::BlendByIndex {
            index,
            inputs,
            machine,
            ..
        } => {
            debug_assert_eq!(*machine, out.len());
            out.push((*index, inputs.len()));
            for input in inputs {
                collect_index_nodes(input, out);
            }
        }
        Source::BlendSpace { points, .. } => {
            for (_, point) in points {
                collect_index_nodes(point, out);
            }
        }
    }
}

fn expand_mask_entry(rig: &Rig, entry: &MaskEntry, out: &mut Vec<Slot>) -> BlendResult<()> {
    let unknown = || {
        BlendError::new(
            "LMN-BLD-UNKNOWN-TARGET",
            format!("mask names unknown {} {:?}", entry.kind, entry.name),
        )
    };
    match entry.kind.as_str() {
        "joint" => {
            let node = rig.node_index(&entry.name).ok_or_else(unknown)?;
            let mut nodes = vec![node];
            if entry.subtree {
                for candidate in 0..rig.nodes.len() {
                    if candidate != node && is_descendant(rig, candidate, node) {
                        nodes.push(candidate);
                    }
                }
            }
            for node in nodes {
                out.push(Slot::Translation(node));
                out.push(Slot::Rotation(node));
                out.push(Slot::Scale(node));
            }
            Ok(())
        }
        "morph" => {
            let morph = rig.morph_index(&entry.name).ok_or_else(unknown)?;
            out.push(Slot::Morph(morph));
            Ok(())
        }
        "parameter" => {
            let parameter = rig.parameter_index(&entry.name).ok_or_else(unknown)?;
            out.push(Slot::Parameter(parameter));
            Ok(())
        }
        _ => Err(unknown()),
    }
}

fn is_descendant(rig: &Rig, node: usize, ancestor: usize) -> bool {
    let mut current = rig.nodes[node].parent;
    while let Some(parent) = current {
        if parent == ancestor {
            return true;
        }
        current = rig.nodes[parent].parent;
    }
    false
}

// ---------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const RIG_HEX: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    fn mini_doc() -> Value {
        json!({
            "format": BLEND_GRAPH_FORMAT,
            "name": "mini",
            "rig": RIG_HEX,
            "rate": {"num": 60, "den": 1},
            "range": {"start": 0, "end": 60},
            "parameters": [
                {"name": "go", "type": "rule", "default": false},
                {"name": "mix", "type": "weight", "default": 0.5,
                 "track": [
                     {"frame": 0, "value": 0.0, "interp": "linear"},
                     {"frame": 60, "value": 1.0, "interp": "step"}
                 ]},
                {"name": "sel", "type": "index", "default": 0}
            ],
            "layers": [
                {"name": "base", "weight": 1.0, "initial": "only",
                 "states": [
                     {"name": "only", "source": {"node": "clip", "clip": "idle"}}
                 ]}
            ]
        })
    }

    fn parse(doc: &Value) -> BlendResult<BlendGraph> {
        parse_graph(to_canonical_json(doc).as_bytes())
    }

    #[test]
    fn minimal_graph_parses() {
        let graph = parse(&mini_doc()).expect("mini graph parses");
        assert_eq!(graph.name, "mini");
        assert_eq!(graph.parameters.len(), 3);
        assert_eq!(graph.layers.len(), 1);
        assert_eq!(graph.freeze_sha256, None);
    }

    #[test]
    fn freeze_round_trip_reproduces() {
        let frozen = freeze_graph(&mini_doc()).expect("graph freezes");
        let graph = parse(&frozen).expect("frozen graph parses");
        assert_eq!(
            graph.freeze_sha256.as_deref(),
            Some(graph.computed_sha256.as_str())
        );
        assert_eq!(graph.computed_sha256, freeze_hash(&mini_doc()));
    }

    #[test]
    fn planted_control_corrupted_frozen_graph_refuses() {
        // The verifier control: a frozen document whose
        // content changed after the freeze must refuse
        // with the mismatch code, never evaluate.
        let mut frozen = freeze_graph(&mini_doc()).expect("graph freezes");
        frozen["layers"][0]["weight"] = json!(0.25);
        let error = parse(&frozen).expect_err("corrupted frozen graph refuses");
        assert_eq!(error.code(), "LMN-BLD-FREEZE-MISMATCH");
    }

    #[test]
    fn unknown_field_refuses() {
        let mut doc = mini_doc();
        doc["bogus"] = json!(1);
        assert_eq!(parse(&doc).unwrap_err().code(), "LMN-BLD-UNKNOWN-FIELD");
    }

    #[test]
    fn wrong_format_refuses() {
        let mut doc = mini_doc();
        doc["format"] = json!("lumen-blend-graph/2");
        assert_eq!(parse(&doc).unwrap_err().code(), "LMN-BLD-FORMAT");
    }

    #[test]
    fn duplicate_parameter_refuses() {
        let mut doc = mini_doc();
        doc["parameters"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name": "go", "type": "rule", "default": true}));
        assert_eq!(parse(&doc).unwrap_err().code(), "LMN-BLD-PARAM-DUP");
    }

    #[test]
    fn linear_track_on_rule_parameter_refuses() {
        let mut doc = mini_doc();
        doc["parameters"][0]["track"] = json!([
            {"frame": 0, "value": false, "interp": "linear"},
            {"frame": 60, "value": true, "interp": "step"}
        ]);
        assert_eq!(parse(&doc).unwrap_err().code(), "LMN-BLD-TRACK-INTERP");
    }

    #[test]
    fn track_frame_out_of_range_refuses() {
        let mut doc = mini_doc();
        doc["parameters"][1]["track"] = json!([
            {"frame": 0, "value": 0.0, "interp": "linear"},
            {"frame": 61, "value": 1.0, "interp": "step"}
        ]);
        assert_eq!(parse(&doc).unwrap_err().code(), "LMN-BLD-TRACK-FRAME");
    }

    #[test]
    fn transition_to_unknown_state_refuses() {
        let mut doc = mini_doc();
        doc["layers"][0]["transitions"] = json!([
            {"from": "only", "to": "ghost", "rule": "go", "duration": 4}
        ]);
        assert_eq!(parse(&doc).unwrap_err().code(), "LMN-BLD-TRANSITION");
    }

    #[test]
    fn rule_reference_of_wrong_type_refuses() {
        let mut doc = mini_doc();
        doc["layers"][0]["states"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name": "other", "source": {"node": "clip", "clip": "idle"}}));
        doc["layers"][0]["transitions"] = json!([
            {"from": "only", "to": "other", "rule": "mix", "duration": 4}
        ]);
        assert_eq!(parse(&doc).unwrap_err().code(), "LMN-BLD-PARAM-REF");
    }

    #[test]
    fn mask_subtree_on_morph_refuses() {
        let mut doc = mini_doc();
        doc["layers"][0]["mask"] = json!([
            {"kind": "morph", "name": "smile", "subtree": true}
        ]);
        assert_eq!(parse(&doc).unwrap_err().code(), "LMN-BLD-MASK");
    }

    #[test]
    fn blend_space_points_must_increase() {
        let mut doc = mini_doc();
        doc["layers"][0]["states"][0]["source"] = json!({
            "node": "blend_space", "parameter": "mix",
            "points": [
                {"at": 1.0, "source": {"node": "clip", "clip": "idle"}},
                {"at": 0.5, "source": {"node": "clip", "clip": "idle"}}
            ]
        });
        assert_eq!(parse(&doc).unwrap_err().code(), "LMN-BLD-SOURCE");
    }

    #[test]
    fn source_depth_limit_refuses() {
        // Eight nested blends put the innermost clip at
        // depth 9, past the limit of 8.
        let mut source = json!({"node": "clip", "clip": "idle"});
        for _ in 0..8 {
            source = json!({
                "node": "blend",
                "inputs": [{"source": source, "weight": 1.0}]
            });
        }
        let mut doc = mini_doc();
        doc["layers"][0]["states"][0]["source"] = source;
        assert_eq!(parse(&doc).unwrap_err().code(), "LMN-BLD-SOURCE-DEPTH");
    }

    #[test]
    fn weight_track_lerps_and_holds() {
        let graph = parse(&mini_doc()).expect("mini graph parses");
        let mix = &graph.parameters[1];
        assert_eq!(value_at(mix, 0), ParamValue::Weight(0.0));
        assert_eq!(value_at(mix, 30), ParamValue::Weight(0.5));
        assert_eq!(value_at(mix, 60), ParamValue::Weight(1.0));
    }

    #[test]
    fn smoothstep_endpoints_and_midpoint() {
        assert_eq!(smoothstep(0.0), 0.0);
        assert_eq!(smoothstep(1.0), 1.0);
        assert_eq!(smoothstep(0.5), 0.5);
        assert_eq!(smoothstep(-1.0), 0.0);
        assert_eq!(smoothstep(2.0), 1.0);
    }
}
