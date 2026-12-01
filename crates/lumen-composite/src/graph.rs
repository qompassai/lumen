//! The `lumen-composite/1` graph format: parse, validate, freeze.
//!
//! A graph is JSON data. Nodes are named ops with typed
//! parameters; edges route one node's output into a numbered
//! input slot of another. Validation is total and loud: an
//! unknown op, a dangling edge, a duplicate id, a cycle, or a
//! missing output node is a typed refusal at load/freeze time —
//! never a silent default. [`Graph::validate`] is the freeze
//! gate; [`crate::ops::evaluate`] re-checks structure as it runs.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::CompositeError;

/// The format identifier every graph document must carry.
pub const FORMAT_ID: &str = "lumen-composite/1";

/// Blend modes for [`Op::Blend`], all evaluated in linear space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BlendMode {
    /// Source-over with the layer's own colour.
    Over,
    /// `base * layer`.
    Multiply,
    /// `1 - (1 - base) * (1 - layer)`.
    Screen,
    /// `base + layer`.
    Add,
}

/// Keying mode for [`Op::Matte`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MatteMode {
    /// Distance on Rec.709 luma from the target's luma.
    Luma,
    /// Euclidean distance on linear RGB from the target colour.
    Chroma,
}

/// One node's operation, with typed parameters.
///
/// Every variant's input-slot count is fixed and documented;
/// edges name the slot they feed. All parameters are plain data
/// — a graph is a document, never a closure.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Op {
    /// Slot count 0. Pulls the named external layer as this
    /// node's output.
    Input {
        /// The external layer name.
        layer: String,
    },
    /// Slot count 2: slot 0 = base, slot 1 = layer. Composites
    /// the layer over the base in linear space:
    /// `a = layer_a * opacity`, `out_rgb = base_rgb * (1 - a) +
    /// blend(base_rgb, layer_rgb) * a`, `out_a = a + base_a *
    /// (1 - a)`, where `blend` is the mode's function (for
    /// [`BlendMode::Over`], `blend = layer_rgb`).
    Blend {
        /// The blend mode.
        mode: BlendMode,
        /// Layer opacity multiplier, `[0, 1]`.
        opacity: f32,
    },
    /// Slot count 1. Colour grade, applied in this order:
    /// exposure/offset (`rgb * exposure + offset`), saturation
    /// (mix toward Rec.709 luma by `saturation`; 1 = unchanged,
    /// 0 = grey), gamma (`max(rgb, 0)^gamma`). Alpha unchanged.
    Grade {
        /// Multiplicative exposure.
        exposure: f32,
        /// Gamma exponent: the stored value IS the exponent
        /// applied, `max(rgb, 0)^gamma`. Callers wanting the
        /// photographic convention store `1.0 / gamma`.
        gamma: f32,
        /// Saturation multiplier.
        saturation: f32,
        /// Additive offset per channel (same value all channels).
        offset: f32,
    },
    /// Slot count 1. Separable box blur, kernel width
    /// `2 * radius + 1`, one horizontal then one vertical pass,
    /// edge-clamped. `radius = 0` is the identity.
    Blur {
        /// Blur radius in pixels.
        radius: u32,
    },
    /// Slot count 1. Glow: a hard bright-pass
    /// (`max(rgb - threshold, 0)` per channel) blurred by
    /// [`Op::Blur`]'s rule with `radius`, scaled by `strength`,
    /// added back to the input. Alpha unchanged.
    Glow {
        /// Bright-pass threshold in linear units.
        threshold: f32,
        /// Added-back strength.
        strength: f32,
        /// Bright-pass blur radius in pixels.
        radius: u32,
    },
    /// Slot count 2: slot 0 = image, slot 1 = depth (depth read
    /// from the red channel, linear). Depth-of-field gather:
    /// each pixel's blur radius is
    /// `min(coefficient * |depth - focus_depth|, max_radius)`,
    /// and its output is the mean of 9 bilinear taps — the
    /// centre plus 8 ring taps at that radius on the diagonals
    /// and cardinals. Alpha is the centre tap's alpha.
    Bokeh {
        /// The in-focus depth value.
        focus_depth: f32,
        /// Radius growth per unit of depth distance.
        coefficient: f32,
        /// Radius cap in pixels.
        max_radius: f32,
    },
    /// Slot count 2: slot 0 = image, slot 1 = offset field
    /// (red/green channels, centred at 0.5). Output pixel `p`
    /// samples the image bilinearly at
    /// `p + (offset.rg - 0.5) * strength` (pixel units).
    Warp {
        /// Displacement scale in pixels at offset extremes.
        strength: f32,
    },
    /// Slot count 1. Produces a matte: RGB passes through,
    /// alpha becomes the key value
    /// `clamp((distance - tolerance) / softness, 0, 1)` where
    /// `distance` is the mode's distance from `target`; with
    /// `softness = 0` the key is the step `distance > tolerance`.
    /// A pixel identical to the target keys to alpha 0.
    Matte {
        /// Luma or chroma distance.
        mode: MatteMode,
        /// The keyed-out colour (linear RGB).
        target: [f32; 3],
        /// Distance at which the key starts opening.
        tolerance: f32,
        /// Distance band over which the key fully opens.
        softness: f32,
    },
    /// Slot count 3: slot 0 = foreground, slot 1 = background,
    /// slot 2 = matte (its alpha channel is the mix factor).
    /// `out = fg * m + bg * (1 - m)` per channel, alpha included.
    KeyMix,
    /// Slot count 1. Deterministic grain: per-pixel integer-hash
    /// noise in `[-0.5, 0.5] * amount`, derived from `seed` and
    /// the pixel coordinates, added to RGB. Alpha unchanged.
    /// The seed is a parameter because unseeded randomness does
    /// not exist in this crate.
    Grain {
        /// The explicit noise seed.
        seed: u64,
        /// Noise amplitude in linear units.
        amount: f32,
    },
}

impl Op {
    /// The number of input slots this op consumes.
    pub fn input_count(&self) -> usize {
        match self {
            Op::Input { .. } => 0,
            Op::Grade { .. }
            | Op::Blur { .. }
            | Op::Glow { .. }
            | Op::Matte { .. }
            | Op::Grain { .. } => 1,
            Op::Blend { .. } | Op::Bokeh { .. } | Op::Warp { .. } => 2,
            Op::KeyMix => 3,
        }
    }

    /// The stable op name, as written in the JSON format.
    pub fn kind(&self) -> &'static str {
        match self {
            Op::Input { .. } => "input",
            Op::Blend { .. } => "blend",
            Op::Grade { .. } => "grade",
            Op::Blur { .. } => "blur",
            Op::Glow { .. } => "glow",
            Op::Bokeh { .. } => "bokeh",
            Op::Warp { .. } => "warp",
            Op::Matte { .. } => "matte",
            Op::KeyMix => "key_mix",
            Op::Grain { .. } => "grain",
        }
    }
}

/// One node: a stable id plus its op.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    /// The node id, unique within the graph.
    pub id: String,
    /// The node's operation.
    pub op: Op,
}

/// One routing edge: `from`'s output feeds `to`'s slot `input`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct Edge {
    /// The producing node id.
    pub from: String,
    /// The consuming node id.
    pub to: String,
    /// The input slot on the consuming node.
    pub input: usize,
}

/// A validated composite graph.
#[derive(Debug, Clone, PartialEq)]
pub struct Graph {
    nodes: Vec<Node>,
    edges: Vec<Edge>,
    output: String,
}

#[derive(Debug, Deserialize)]
struct RawGraph {
    format: String,
    nodes: Vec<RawNode>,
    #[serde(default)]
    edges: Vec<Edge>,
    output: String,
}

#[derive(Debug, Deserialize)]
struct RawNode {
    id: String,
    #[serde(flatten)]
    op: serde_json::Value,
}

impl Graph {
    /// Parses and validates a graph from its JSON document.
    ///
    /// # Errors
    /// Returns `graph_format` for malformed JSON or a wrong
    /// format id, `unknown_op` for an op name outside the
    /// curated set, and whatever [`Graph::validate`] refuses.
    pub fn from_json(text: &str) -> Result<Graph, CompositeError> {
        let raw: RawGraph = serde_json::from_str(text).map_err(|e| {
            CompositeError::new("graph_format", format!("graph JSON does not parse: {e}"))
        })?;
        if raw.format != FORMAT_ID {
            return Err(CompositeError::new(
                "graph_format",
                format!("format id {:?} is not {FORMAT_ID:?}", raw.format),
            ));
        }
        let mut nodes = Vec::with_capacity(raw.nodes.len());
        for raw_node in raw.nodes {
            let op: Op = serde_json::from_value(raw_node.op.clone()).map_err(|e| {
                let kind = raw_node
                    .op
                    .get("kind")
                    .and_then(|k| k.as_str())
                    .unwrap_or("<missing>");
                CompositeError::new(
                    "unknown_op",
                    format!(
                        "node {:?}: op kind {kind:?} is not in the curated set or its parameters do not type-check: {e}",
                        raw_node.id
                    ),
                )
            })?;
            nodes.push(Node {
                id: raw_node.id,
                op,
            });
        }
        let graph = Graph {
            nodes,
            edges: raw.edges,
            output: raw.output,
        };
        graph.validate()?;
        Ok(graph)
    }

    /// Serializes the graph back to its JSON document. Parsing
    /// the result yields an equal graph.
    ///
    /// # Errors
    /// Returns `graph_format` if serialization fails (it cannot
    /// for values this type holds; the error is typed anyway).
    pub fn to_json(&self) -> Result<String, CompositeError> {
        let mut nodes = Vec::with_capacity(self.nodes.len());
        for node in &self.nodes {
            let mut value = serde_json::to_value(&node.op).map_err(|e| {
                CompositeError::new("graph_format", format!("op does not serialize: {e}"))
            })?;
            value
                .as_object_mut()
                .expect("an op serializes to a JSON object")
                .insert("id".to_string(), serde_json::Value::String(node.id.clone()));
            nodes.push(value);
        }
        let doc = serde_json::json!({
            "format": FORMAT_ID,
            "nodes": nodes,
            "edges": self.edges,
            "output": self.output,
        });
        serde_json::to_string(&doc).map_err(|e| {
            CompositeError::new("graph_format", format!("graph does not serialize: {e}"))
        })
    }

    /// The freeze gate: total structural validation.
    ///
    /// # Errors
    /// `duplicate_id`, `dangling_edge` (an edge naming a missing
    /// node, feeding a slot the op does not have, or feeding one
    /// slot twice), `missing_slot` (an op input slot with no
    /// edge), `cycle`, or `missing_output`.
    pub fn validate(&self) -> Result<(), CompositeError> {
        let mut by_id: BTreeMap<&str, &Node> = BTreeMap::new();
        for node in &self.nodes {
            if by_id.insert(node.id.as_str(), node).is_some() {
                return Err(CompositeError::new(
                    "duplicate_id",
                    format!("node id {:?} appears twice", node.id),
                ));
            }
        }
        if !by_id.contains_key(self.output.as_str()) {
            return Err(CompositeError::new(
                "missing_output",
                format!("output node {:?} does not exist", self.output),
            ));
        }
        let mut fed: BTreeMap<(&str, usize), &str> = BTreeMap::new();
        for edge in &self.edges {
            let Some(to_node) = by_id.get(edge.to.as_str()) else {
                return Err(CompositeError::new(
                    "dangling_edge",
                    format!("edge feeds missing node {:?}", edge.to),
                ));
            };
            if !by_id.contains_key(edge.from.as_str()) {
                return Err(CompositeError::new(
                    "dangling_edge",
                    format!("edge draws from missing node {:?}", edge.from),
                ));
            }
            if edge.input >= to_node.op.input_count() {
                return Err(CompositeError::new(
                    "dangling_edge",
                    format!(
                        "edge feeds slot {} of node {:?}, whose op {:?} has {} slot(s)",
                        edge.input,
                        edge.to,
                        to_node.op.kind(),
                        to_node.op.input_count()
                    ),
                ));
            }
            if fed
                .insert((edge.to.as_str(), edge.input), edge.from.as_str())
                .is_some()
            {
                return Err(CompositeError::new(
                    "dangling_edge",
                    format!(
                        "slot {} of node {:?} is fed by more than one edge",
                        edge.input, edge.to
                    ),
                ));
            }
        }
        for node in &self.nodes {
            for slot in 0..node.op.input_count() {
                if !fed.contains_key(&(node.id.as_str(), slot)) {
                    return Err(CompositeError::new(
                        "missing_slot",
                        format!(
                            "node {:?} ({}) slot {slot} has no feeding edge",
                            node.id,
                            node.op.kind()
                        ),
                    ));
                }
            }
        }
        // Cycle check over the dependency relation (consumer ->
        // producer), by iterative deepening on the node count.
        let order = self.topological_order()?;
        if order.len() != self.nodes.len() {
            return Err(CompositeError::new(
                "cycle",
                "the graph contains a dependency cycle",
            ));
        }
        Ok(())
    }

    /// Node ids in evaluation order (producers before consumers).
    ///
    /// # Errors
    /// Returns `cycle` when no full ordering exists.
    pub fn topological_order(&self) -> Result<Vec<String>, CompositeError> {
        let mut deps: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for node in &self.nodes {
            deps.insert(node.id.as_str(), Vec::new());
        }
        for edge in &self.edges {
            if let Some(list) = deps.get_mut(edge.to.as_str()) {
                list.push(edge.from.as_str());
            }
        }
        let mut order: Vec<String> = Vec::with_capacity(self.nodes.len());
        let mut placed: BTreeMap<&str, bool> = BTreeMap::new();
        loop {
            let mut progressed = false;
            for node in &self.nodes {
                if placed.contains_key(node.id.as_str()) {
                    continue;
                }
                let ready = deps[node.id.as_str()]
                    .iter()
                    .all(|d| placed.contains_key(d));
                if ready {
                    placed.insert(node.id.as_str(), true);
                    order.push(node.id.clone());
                    progressed = true;
                }
            }
            if order.len() == self.nodes.len() {
                return Ok(order);
            }
            if !progressed {
                return Err(CompositeError::new(
                    "cycle",
                    "the graph contains a dependency cycle",
                ));
            }
        }
    }

    /// All nodes, in document order.
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    /// All edges, in document order.
    pub fn edges(&self) -> &[Edge] {
        &self.edges
    }

    /// The output node id.
    pub fn output(&self) -> &str {
        &self.output
    }

    /// Builds a graph from parts and validates it. Used by the
    /// editor's command stack, which mutates documents only
    /// through this constructor so an invalid graph can never be
    /// represented as a document state.
    ///
    /// # Errors
    /// Propagates [`Graph::validate`]'s refusals.
    pub fn build(
        nodes: Vec<Node>,
        edges: Vec<Edge>,
        output: String,
    ) -> Result<Graph, CompositeError> {
        let graph = Graph {
            nodes,
            edges,
            output,
        };
        graph.validate()?;
        Ok(graph)
    }
}
