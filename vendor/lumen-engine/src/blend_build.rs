//! The `lumen-blend-graph/1` **builder API** (M6 authoring
//! surface, Commission C-10): typed, fluent construction of
//! blend-graph documents without hand-writing JSON.
//!
//! The C1 trial record named the format's dominant friction:
//! clips and the graph were hand-written JSON with
//! hand-computed keys, and "a small graph-builder API or a
//! Blender-side exporter is the fleet-shaped next step". This
//! module is that builder API. It is a *proposal of record*
//! for the authoring surface (Commission C-10 §(a)): the
//! format owner (the `lumen-blend-graph/1` spec of record in
//! the Fyrox adaptation review) disposes; the disposition is
//! recorded in `C-10-RECORD.md`, not in this file.
//!
//! The builder emits exactly the document shape the frozen
//! format specifies — optional fields are emitted only when
//! they carry a non-default value, matching the hand-written
//! documents of record — and [`GraphBuilder::build`] runs the
//! emitted document through the format's own validator
//! ([`crate::blend::validate_document`]) before returning it,
//! so a builder-produced document is either a valid
//! `lumen-blend-graph/1` document or a typed
//! [`BlendError`](crate::blend::BlendError) refusal. The
//! builder never repairs, drops, or clamps: it constructs,
//! and the validator judges.
//!
//! Dual surface (estate doctrine): the same document can be
//! produced by hand as JSON (the C1 route, unchanged) or
//! through this API to surgical precision in code; neither
//! surface is a stub for the other. The C-10 gate test
//! (`tests/blend_builder.rs`) proves the two surfaces agree:
//! the worked example authored through this API is
//! byte-identical in canonical form to the hand-written
//! document of `tests/blend_graph.rs`, and reproduces its
//! pinned sequence digest.

use serde_json::{Value, json};

use crate::blend::{BlendError, BlendResult, Interp, ParamKind, validate_document};

/// A weight as the builder accepts it: a constant factor, or
/// the name of a declared weight parameter whose value at the
/// evaluation frame is used.
#[derive(Debug, Clone, PartialEq)]
pub enum WeightArg {
    /// A constant blend factor.
    Const(f64),
    /// The name of a weight parameter.
    Parameter(String),
}

impl WeightArg {
    /// A constant weight.
    pub fn constant(value: f64) -> WeightArg {
        WeightArg::Const(value)
    }

    /// A weight driven by the named weight parameter.
    pub fn parameter(name: impl Into<String>) -> WeightArg {
        WeightArg::Parameter(name.into())
    }

    fn to_value(&self) -> Value {
        match self {
            WeightArg::Const(value) => json!(value),
            WeightArg::Parameter(name) => json!({ "parameter": name }),
        }
    }
}

/// One key of a parameter driver track, as the builder
/// accepts it. Construct with the typed constructors so the
/// value always matches the parameter's kind; the validator
/// has the final say regardless.
#[derive(Debug, Clone, PartialEq)]
pub struct TrackKeyArg {
    frame: i64,
    value: Value,
    interp: Interp,
}

impl TrackKeyArg {
    /// A step (hold) key carrying a rule (bool) value.
    pub fn step_rule(frame: i64, value: bool) -> TrackKeyArg {
        TrackKeyArg {
            frame,
            value: json!(value),
            interp: Interp::Step,
        }
    }

    /// A step (hold) key carrying a weight (number) value.
    pub fn step_weight(frame: i64, value: f64) -> TrackKeyArg {
        TrackKeyArg {
            frame,
            value: json!(value),
            interp: Interp::Step,
        }
    }

    /// A linear key carrying a weight (number) value: the
    /// segment this key opens lerps to the next key. Weight
    /// parameters only — the validator refuses a linear key
    /// on a rule or index track.
    pub fn linear_weight(frame: i64, value: f64) -> TrackKeyArg {
        TrackKeyArg {
            frame,
            value: json!(value),
            interp: Interp::Linear,
        }
    }

    /// A step (hold) key carrying an index (integer) value.
    pub fn step_index(frame: i64, value: i64) -> TrackKeyArg {
        TrackKeyArg {
            frame,
            value: json!(value),
            interp: Interp::Step,
        }
    }

    fn to_value(&self) -> Value {
        json!({
            "frame": self.frame,
            "value": self.value,
            "interp": match self.interp {
                Interp::Step => "step",
                Interp::Linear => "linear",
            },
        })
    }
}

/// One declared graph parameter under construction: a name,
/// one of the three ABSM kinds, a typed default, and an
/// optional driver track.
#[derive(Debug, Clone, PartialEq)]
pub struct ParameterArg {
    name: String,
    kind: ParamKind,
    default: Value,
    track: Vec<TrackKeyArg>,
}

impl ParameterArg {
    /// A rule (bool) parameter, constant at `default` until
    /// a track is added.
    pub fn rule(name: impl Into<String>, default: bool) -> ParameterArg {
        ParameterArg {
            name: name.into(),
            kind: ParamKind::Rule,
            default: json!(default),
            track: Vec::new(),
        }
    }

    /// A weight (number) parameter, constant at `default`
    /// until a track is added.
    pub fn weight(name: impl Into<String>, default: f64) -> ParameterArg {
        ParameterArg {
            name: name.into(),
            kind: ParamKind::Weight,
            default: json!(default),
            track: Vec::new(),
        }
    }

    /// An index (integer) parameter, constant at `default`
    /// until a track is added.
    pub fn index(name: impl Into<String>, default: i64) -> ParameterArg {
        ParameterArg {
            name: name.into(),
            kind: ParamKind::Index,
            default: json!(default),
            track: Vec::new(),
        }
    }

    /// Adds the driver track: the parameter becomes a pure
    /// function of the frame. Keys must be strictly
    /// increasing by frame inside the graph range — the
    /// validator enforces it at
    /// [`GraphBuilder::build`] time.
    pub fn track(mut self, keys: Vec<TrackKeyArg>) -> ParameterArg {
        self.track = keys;
        self
    }

    fn to_value(&self) -> Value {
        let mut object = json!({
            "name": self.name,
            "type": match self.kind {
                ParamKind::Rule => "rule",
                ParamKind::Weight => "weight",
                ParamKind::Index => "index",
            },
            "default": self.default,
        });
        if !self.track.is_empty() {
            let keys: Vec<Value> = self.track.iter().map(TrackKeyArg::to_value).collect();
            object["track"] = Value::Array(keys);
        }
        object
    }
}

/// One layer-mask entry under construction: a target kind
/// and name, with the joint subtree flag.
#[derive(Debug, Clone, PartialEq)]
pub struct MaskArg {
    kind: &'static str,
    name: String,
    subtree: bool,
}

impl MaskArg {
    /// A joint entry matching exactly the named node.
    pub fn joint(name: impl Into<String>) -> MaskArg {
        MaskArg {
            kind: "joint",
            name: name.into(),
            subtree: false,
        }
    }

    /// Marks a joint entry as matching the named node and
    /// its rig descendants.
    pub fn subtree(mut self) -> MaskArg {
        self.subtree = true;
        self
    }

    /// A morph entry matching the named morph.
    pub fn morph(name: impl Into<String>) -> MaskArg {
        MaskArg {
            kind: "morph",
            name: name.into(),
            subtree: false,
        }
    }

    /// A parameter entry matching the named rig parameter.
    pub fn parameter(name: impl Into<String>) -> MaskArg {
        MaskArg {
            kind: "parameter",
            name: name.into(),
            subtree: false,
        }
    }

    fn to_value(&self) -> Value {
        let mut object = json!({ "kind": self.kind, "name": self.name });
        if self.subtree {
            object["subtree"] = json!(true);
        }
        object
    }
}

/// A pose-source graph node under construction — the four
/// node kinds of the frozen format.
#[derive(Debug, Clone, PartialEq)]
pub enum SourceArg {
    /// Play a loaded clip's channels.
    Clip {
        /// The clip's name (resolved at evaluator
        /// construction).
        clip: String,
        /// Frame offset added before the clip frame mapping.
        offset: i64,
        /// Wrap through the clip's loop range (true) or
        /// clamp into its range (false).
        looping: bool,
    },
    /// Weighted blend of child sources.
    Blend {
        /// (source, weight) pairs in document order.
        inputs: Vec<(SourceArg, WeightArg)>,
    },
    /// Select one child by an index parameter, with a
    /// smooth switch when the selection changes.
    BlendByIndex {
        /// The name of the index parameter.
        index: String,
        /// Switch length in frames (0 = instant).
        switch_frames: i64,
        /// Child sources in document order.
        inputs: Vec<SourceArg>,
    },
    /// Blend between adjacent points of a weight
    /// parameter's axis.
    BlendSpace {
        /// The name of the weight parameter.
        parameter: String,
        /// (position, source) points, strictly increasing
        /// by position.
        points: Vec<(f64, SourceArg)>,
    },
}

impl SourceArg {
    /// A clip node with the format's defaults (offset 0,
    /// looping). Adjust with
    /// [`SourceArg::offset`] / [`SourceArg::no_loop`].
    pub fn clip(name: impl Into<String>) -> SourceArg {
        SourceArg::Clip {
            clip: name.into(),
            offset: 0,
            looping: true,
        }
    }

    /// Sets a clip node's frame offset.
    pub fn offset(mut self, offset: i64) -> SourceArg {
        match &mut self {
            SourceArg::Clip { offset: slot, .. } => *slot = offset,
            _ => debug_assert!(false, "offset applies to clip nodes only"),
        }
        self
    }

    /// Makes a clip node clamp into its range instead of
    /// looping.
    pub fn no_loop(mut self) -> SourceArg {
        match &mut self {
            SourceArg::Clip { looping, .. } => *looping = false,
            _ => debug_assert!(false, "no_loop applies to clip nodes only"),
        }
        self
    }

    /// A weighted blend node over (source, weight) inputs.
    pub fn blend(inputs: Vec<(SourceArg, WeightArg)>) -> SourceArg {
        SourceArg::Blend { inputs }
    }

    /// A blend-by-index node over the named index
    /// parameter, with an instant switch until
    /// [`SourceArg::switch_frames`] says otherwise.
    pub fn blend_by_index(index: impl Into<String>, inputs: Vec<SourceArg>) -> SourceArg {
        SourceArg::BlendByIndex {
            index: index.into(),
            switch_frames: 0,
            inputs,
        }
    }

    /// Sets a blend-by-index node's smooth-switch length,
    /// in frames.
    pub fn switch_frames(mut self, frames: i64) -> SourceArg {
        match &mut self {
            SourceArg::BlendByIndex { switch_frames, .. } => *switch_frames = frames,
            _ => debug_assert!(false, "switch_frames applies to blend-by-index nodes only"),
        }
        self
    }

    /// A blend-space node over the named weight parameter,
    /// with (position, source) points.
    pub fn blend_space(parameter: impl Into<String>, points: Vec<(f64, SourceArg)>) -> SourceArg {
        SourceArg::BlendSpace {
            parameter: parameter.into(),
            points,
        }
    }

    fn to_value(&self) -> Value {
        match self {
            SourceArg::Clip {
                clip,
                offset,
                looping,
            } => {
                let mut object = json!({ "node": "clip", "clip": clip });
                if *offset != 0 {
                    object["offset"] = json!(offset);
                }
                if !*looping {
                    object["loop"] = json!(false);
                }
                object
            }
            SourceArg::Blend { inputs } => {
                let inputs: Vec<Value> = inputs
                    .iter()
                    .map(|(source, weight)| {
                        json!({ "source": source.to_value(), "weight": weight.to_value() })
                    })
                    .collect();
                json!({ "node": "blend", "inputs": inputs })
            }
            SourceArg::BlendByIndex {
                index,
                switch_frames,
                inputs,
            } => {
                let mut object = json!({
                    "node": "blend_by_index",
                    "index": index,
                    "inputs": inputs.iter().map(SourceArg::to_value).collect::<Vec<Value>>(),
                });
                if *switch_frames != 0 {
                    object["switch_frames"] = json!(switch_frames);
                }
                object
            }
            SourceArg::BlendSpace { parameter, points } => {
                let points: Vec<Value> = points
                    .iter()
                    .map(|(at, source)| json!({ "at": at, "source": source.to_value() }))
                    .collect();
                json!({ "node": "blend_space", "parameter": parameter, "points": points })
            }
        }
    }
}

/// One state transition under construction.
#[derive(Debug, Clone, PartialEq)]
struct TransitionArg {
    from: String,
    to: String,
    rule: String,
    invert: bool,
    duration: i64,
}

impl TransitionArg {
    fn to_value(&self) -> Value {
        let mut object = json!({
            "from": self.from,
            "to": self.to,
            "rule": self.rule,
            "duration": self.duration,
        });
        if self.invert {
            object["invert"] = json!(true);
        }
        object
    }
}

/// One composition layer under construction.
#[derive(Debug, Clone, PartialEq)]
pub struct LayerArg {
    name: String,
    weight: WeightArg,
    mask: Option<Vec<MaskArg>>,
    initial: String,
    states: Vec<(String, SourceArg)>,
    transitions: Vec<TransitionArg>,
}

impl LayerArg {
    /// A layer with the given name, constant weight 1.0,
    /// no mask (touches every target), and the named
    /// initial state. Adjust with the builder methods.
    pub fn new(name: impl Into<String>, initial: impl Into<String>) -> LayerArg {
        LayerArg {
            name: name.into(),
            weight: WeightArg::Const(1.0),
            mask: None,
            initial: initial.into(),
            states: Vec::new(),
            transitions: Vec::new(),
        }
    }

    /// Sets the layer's blend factor: a constant, or a
    /// weight parameter via [`WeightArg::parameter`].
    pub fn weight(mut self, weight: WeightArg) -> LayerArg {
        self.weight = weight;
        self
    }

    /// Restricts the layer to the masked targets. Without
    /// a mask the layer touches every target.
    pub fn mask(mut self, entries: Vec<MaskArg>) -> LayerArg {
        self.mask = Some(entries);
        self
    }

    /// Adds a state with its pose source. State names must
    /// be unique per layer — the validator enforces it.
    pub fn state(mut self, name: impl Into<String>, source: SourceArg) -> LayerArg {
        self.states.push((name.into(), source));
        self
    }

    /// Adds a transition gated by the named rule parameter,
    /// crossfading over `duration` frames (0 = instant).
    pub fn transition(
        mut self,
        from: impl Into<String>,
        to: impl Into<String>,
        rule: impl Into<String>,
        duration: i64,
    ) -> LayerArg {
        self.transitions.push(TransitionArg {
            from: from.into(),
            to: to.into(),
            rule: rule.into(),
            invert: false,
            duration,
        });
        self
    }

    /// Adds a transition gated by the *inverse* of the
    /// named rule parameter.
    pub fn transition_inverted(
        mut self,
        from: impl Into<String>,
        to: impl Into<String>,
        rule: impl Into<String>,
        duration: i64,
    ) -> LayerArg {
        self.transitions.push(TransitionArg {
            from: from.into(),
            to: to.into(),
            rule: rule.into(),
            invert: true,
            duration,
        });
        self
    }

    fn to_value(&self) -> Value {
        let states: Vec<Value> = self
            .states
            .iter()
            .map(|(name, source)| json!({ "name": name, "source": source.to_value() }))
            .collect();
        let mut object = json!({
            "name": self.name,
            "weight": self.weight.to_value(),
            "initial": self.initial,
            "states": states,
        });
        if let Some(mask) = &self.mask {
            object["mask"] = Value::Array(mask.iter().map(MaskArg::to_value).collect());
        }
        if !self.transitions.is_empty() {
            object["transitions"] = Value::Array(
                self.transitions
                    .iter()
                    .map(TransitionArg::to_value)
                    .collect(),
            );
        }
        object
    }
}

/// A `lumen-blend-graph/1` document under construction.
/// Create with [`GraphBuilder::new`], declare parameters
/// and layers, then [`GraphBuilder::build`] to a validated
/// document value (or [`GraphBuilder::freeze`] straight to
/// a frozen document).
#[derive(Debug, Clone, PartialEq)]
pub struct GraphBuilder {
    name: String,
    rig: String,
    rate_num: u64,
    rate_den: u64,
    range_start: i64,
    range_end: i64,
    parameters: Vec<ParameterArg>,
    layers: Vec<LayerArg>,
}

impl GraphBuilder {
    /// A graph under construction with the given name and
    /// target rig identity (the clip format's posture: 64
    /// lowercase hex chars). The rate defaults to 60/1 and
    /// the range to a single frame at 0 until set.
    pub fn new(name: impl Into<String>, rig: impl Into<String>) -> GraphBuilder {
        GraphBuilder {
            name: name.into(),
            rig: rig.into(),
            rate_num: 60,
            rate_den: 1,
            range_start: 0,
            range_end: 0,
            parameters: Vec::new(),
            layers: Vec::new(),
        }
    }

    /// Sets the frame rate (informational — evaluation is
    /// frame-based).
    pub fn rate(mut self, num: u64, den: u64) -> GraphBuilder {
        self.rate_num = num;
        self.rate_den = den;
        self
    }

    /// Sets the frame range the graph covers.
    pub fn range(mut self, start: i64, end: i64) -> GraphBuilder {
        self.range_start = start;
        self.range_end = end;
        self
    }

    /// Declares a parameter. Names must be unique — the
    /// validator enforces it.
    pub fn parameter(mut self, parameter: ParameterArg) -> GraphBuilder {
        self.parameters.push(parameter);
        self
    }

    /// Adds a composition layer. Layers compose in the
    /// order they are added.
    pub fn layer(mut self, layer: LayerArg) -> GraphBuilder {
        self.layers.push(layer);
        self
    }

    /// The document value, exactly as constructed — no
    /// validation. Prefer [`GraphBuilder::build`] unless a
    /// caller needs the raw document (for example, to feed
    /// a planted-error control to the validator).
    pub fn document(&self) -> Value {
        json!({
            "format": crate::blend::BLEND_GRAPH_FORMAT,
            "name": self.name,
            "rig": self.rig,
            "rate": { "num": self.rate_num, "den": self.rate_den },
            "range": { "start": self.range_start, "end": self.range_end },
            "parameters": self.parameters.iter().map(ParameterArg::to_value).collect::<Vec<Value>>(),
            "layers": self.layers.iter().map(LayerArg::to_value).collect::<Vec<Value>>(),
        })
    }

    /// Builds the document and validates it through the
    /// format's own validator: `Ok` carries the document
    /// value, `Err` carries the validator's typed refusal,
    /// unchanged. The builder adds no refusal codes of its
    /// own.
    pub fn build(&self) -> BlendResult<Value> {
        let document = self.document();
        validate_document(&document)?;
        Ok(document)
    }

    /// Builds, validates, and freezes the document in one
    /// step (see [`crate::blend::freeze_graph`]).
    pub fn freeze(&self) -> BlendResult<Value> {
        let document = self.build()?;
        crate::blend::freeze_graph(&document)
    }
}

/// A refusal passthrough kept for call-site symmetry with
/// the format module: builder refusals are always the
/// validator's own [`BlendError`] values.
pub fn builder_refusal(error: &BlendError) -> &'static str {
    error.code()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal_builder() -> GraphBuilder {
        GraphBuilder::new(
            "minimal",
            "c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1",
        )
        .range(0, 10)
        .parameter(ParameterArg::weight("speed", 0.0))
        .layer(LayerArg::new("base", "only").state(
            "only",
            SourceArg::blend_space(
                "speed",
                vec![(0.0, SourceArg::clip("a")), (1.0, SourceArg::clip("b"))],
            ),
        ))
    }

    #[test]
    fn minimal_graph_builds_and_validates() {
        let document = minimal_builder().build().expect("minimal graph builds");
        let graph = validate_document(&document).expect("document validates");
        assert_eq!(graph.name, "minimal");
        assert_eq!(graph.parameters.len(), 1);
        assert_eq!(graph.layers.len(), 1);
    }

    #[test]
    fn duplicate_parameter_is_the_validators_refusal() {
        // Positive control: the builder does not silently
        // accept what the format refuses — the refusal is
        // the validator's own code, surfaced unchanged.
        let builder = minimal_builder().parameter(ParameterArg::weight("speed", 1.0));
        let error = builder.build().expect_err("duplicate parameter refused");
        assert_eq!(builder_refusal(&error), "LMN-BLD-PARAM-DUP");
    }

    #[test]
    fn linear_key_on_a_rule_track_is_refused() {
        // A linear key smuggled onto a rule parameter's
        // track must reach the validator and be refused
        // there (the builder's typed constructors make this
        // awkward, not impossible — the track vector is a
        // plain list).
        let builder = GraphBuilder::new(
            "bad-interp",
            "c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1c1",
        )
        .range(0, 10)
        .parameter(ParameterArg::rule("gate", false).track(vec![TrackKeyArg {
            frame: 0,
            value: json!(true),
            interp: Interp::Linear,
        }]))
        .layer(LayerArg::new("base", "only").state("only", SourceArg::clip("a")));
        let error = builder.build().expect_err("linear-on-rule refused");
        assert_eq!(error.code(), "LMN-BLD-TRACK-INTERP");
    }
}
