//! Lumen's own rig document (JSON, format `lumen-rig/1`) and
//! the M3 constraint model it carries.
//!
//! A rig declares nodes (id, parent, rest transform), named
//! vec2 parameters, morph channels, and sprite bindings. A
//! morph may carry a face channel declaration
//! (`"face": true`): declared face morphs are the rig's face
//! panel for the facestate solve (M4, `face` module).
//! Constraint declarations live under the document key
//! `ai.qompass.lumen.constraints` — lumen's own key, carrying
//! the M3 semantics (ride + two-bone IK, version 1) — and are
//! validated under the TRG-EXT posture with lumen's own codes:
//! malformed payloads and out-of-range values are
//! `LMN-EXT-001`, unresolved references are `LMN-EXT-002`, and
//! semantic violations (a node claimed as the subject of two
//! constraints, a ride onto itself, a broken IK chain, a
//! dependency cycle) are `LMN-EXT-003`. Unknown declaration
//! versions and unknown constraint kinds are typed refusals,
//! never silent skips.
//!
//! Everything is bounded by named constants; invalid input is
//! a typed [`RigError`], never a panic or a partial rig.

use std::fmt;

use serde_json::Value;

/// The rig format stamp.
pub const RIG_FORMAT: &str = "lumen-rig/1";
/// The constraint declaration key in a rig document.
pub const CONSTRAINTS_KEY: &str = "ai.qompass.lumen.constraints";
/// Maximum rig document size, in bytes (16 MiB).
pub const RIG_BYTES_MAX: usize = 16_777_216;
/// Maximum nodes in one rig.
pub const NODES_MAX: usize = 1024;
/// Maximum parameters in one rig.
pub const PARAMETERS_MAX: usize = 512;
/// Maximum morph channels in one rig.
pub const MORPHS_MAX: usize = 128;
/// Maximum sprite bindings ("layers") in one rig.
pub const SPRITES_MAX: usize = 64;
/// Maximum constraints in one rig (rides + IK chains).
pub const CONSTRAINTS_MAX: usize = 1024;
/// Maximum id length, in bytes.
pub const ID_BYTES_MAX: usize = 64;
/// Maximum atlas path length, in bytes.
pub const PATH_BYTES_MAX: usize = 256;
/// Maximum absolute rest-transform component magnitude.
pub const COORD_MAGNITUDE_MAX: f32 = 1e6;
/// Rest quaternions must be unit within this tolerance.
pub const QUAT_UNIT_TOLERANCE: f32 = 1e-3;

/// A typed refusal from rig parsing/validation: a stable code
/// plus a human message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RigError {
    code: &'static str,
    message: String,
}

impl RigError {
    /// Builds a refusal with a stable code.
    pub fn new(code: &'static str, message: impl Into<String>) -> RigError {
        RigError {
            code,
            message: message.into(),
        }
    }

    /// The stable machine-readable code.
    pub fn code(&self) -> &'static str {
        self.code
    }

    /// The human-readable explanation.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for RigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for RigError {}

/// The result type every rig operation returns.
pub type RigResult<T> = Result<T, RigError>;

fn malformed(message: impl Into<String>) -> RigError {
    RigError::new("LMN-RIG-001", message)
}

/// One rig node: a named transform in a hierarchy. Parents
/// always precede their children in file order, so one
/// file-order pass composes world transforms.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    /// Node id (unique per rig).
    pub id: String,
    /// Parent arena index, or `None` for a root.
    pub parent: Option<usize>,
    /// Rest translation.
    pub translation: [f32; 3],
    /// Rest rotation as a unit quaternion `[x, y, z, w]`.
    pub rotation: [f32; 4],
    /// Rest scale.
    pub scale: [f32; 3],
}

/// What a parameter's value drives when applied. Application
/// happens for every parameter at every value, in file order,
/// with no rest-value skip (M2 lifecycle).
#[derive(Debug, Clone, PartialEq)]
pub enum Bind {
    /// Add the value to the node's local translation x/y.
    TranslationXy(usize),
    /// Add the value to the node's local scale x/y.
    ScaleXy(usize),
    /// Set the morph channel's weight to the value's x.
    Morph(usize),
}

/// One named vec2 parameter.
#[derive(Debug, Clone, PartialEq)]
pub struct Parameter {
    /// Parameter id (unique per rig).
    pub id: String,
    /// Default (rest) value.
    pub default: [f32; 2],
    /// Optional effect applied each frame.
    pub bind: Option<Bind>,
}

/// One morph channel, owned by a node.
#[derive(Debug, Clone, PartialEq)]
pub struct Morph {
    /// Morph channel id (unique per rig).
    pub id: String,
    /// Owning node arena index.
    pub node: usize,
    /// Declared face channel: a morph the rig declares as
    /// part of its face panel (`"face": true` in the rig
    /// document; absent means false). Declared face morphs
    /// are solved by the facestate module (M4) into the
    /// pose's face channel values, whatever their name.
    pub face: bool,
}

/// One sprite binding: an atlas cell shown on a node, the cell
/// chosen by a parameter's x component.
#[derive(Debug, Clone, PartialEq)]
pub struct Sprite {
    /// Node arena index the sprite rides.
    pub node: usize,
    /// Atlas path as declared (a project-relative reference;
    /// U1 does not open it).
    pub atlas: String,
    /// Parameter arena index selecting the cell.
    pub cell_parameter: usize,
    /// Number of cells in the atlas.
    pub cells: u32,
}

/// What a two-bone IK chain reaches for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IkTarget {
    /// A vec2 parameter (arena index); its value is the target
    /// position in model (world) space.
    Param(usize),
    /// Another node (arena index); its world origin is the
    /// target position.
    Node(usize),
}

/// One model-declared constraint, in declaration order.
#[derive(Debug, Clone, PartialEq)]
pub enum Constraint {
    /// Copy/ride: the rider adopts the source's world
    /// transform, mixed per component by weights in [0, 1].
    Ride {
        /// Constraint name (unique per rig).
        name: String,
        /// Rider node arena index.
        node: usize,
        /// Source node arena index.
        source: usize,
        /// Translation mix weight.
        translate: f32,
        /// Rotation mix weight.
        rotate: f32,
        /// Scale mix weight.
        scale: f32,
    },
    /// Analytic two-bone IK over a root -> mid -> end chain.
    Ik {
        /// Constraint name (unique per rig).
        name: String,
        /// Chain root joint arena index.
        root: usize,
        /// Mid joint arena index (direct child of root).
        mid: usize,
        /// End effector arena index (direct child of mid).
        end: usize,
        /// What the effector reaches for.
        target: IkTarget,
        /// Authored pole direction in model space (non-zero).
        pole: [f32; 3],
    },
}

impl Constraint {
    /// The declaration's name.
    pub fn name(&self) -> &str {
        match self {
            Constraint::Ride { name, .. } => name,
            Constraint::Ik { name, .. } => name,
        }
    }
}

/// A validated rig document.
#[derive(Debug, Clone, PartialEq)]
pub struct Rig {
    /// Rig name.
    pub name: String,
    /// Nodes in file order (parents precede children).
    pub nodes: Vec<Node>,
    /// Parameters in file order.
    pub parameters: Vec<Parameter>,
    /// Morph channels in file order.
    pub morphs: Vec<Morph>,
    /// Sprite bindings in file order.
    pub sprites: Vec<Sprite>,
    /// Constraints in declaration order.
    pub constraints: Vec<Constraint>,
}

impl Rig {
    /// Parses and validates a rig document from its bytes.
    pub fn parse(bytes: &[u8]) -> RigResult<Rig> {
        if bytes.len() > RIG_BYTES_MAX {
            return Err(malformed(format!(
                "rig document is {} bytes, over the {RIG_BYTES_MAX} byte limit",
                bytes.len()
            )));
        }
        let doc: Value = serde_json::from_slice(bytes).map_err(|error| {
            RigError::new(
                "LMN-RIG-NOT-JSON",
                format!("rig document is not JSON: {error}"),
            )
        })?;
        Self::from_value(&doc)
    }

    /// Validates an already-parsed rig document.
    pub fn from_value(doc: &Value) -> RigResult<Rig> {
        let root = doc
            .as_object()
            .ok_or_else(|| malformed("the rig document root is not an object"))?;
        match root.get("format").and_then(Value::as_str) {
            Some(token) if token == RIG_FORMAT => {}
            Some(token) => {
                return Err(malformed(format!(
                    "format stamp is {token:?}, not {RIG_FORMAT:?}"
                )));
            }
            None => return Err(malformed("the format field is missing or not a string")),
        }
        let name = text_field(root, "name", NAME_BYTES_MAX)?;
        let nodes = parse_nodes(root)?;
        let morphs = parse_morphs(root, &nodes)?;
        let parameters = parse_parameters(root, &nodes, &morphs)?;
        let sprites = parse_sprites(root, &nodes, &parameters)?;
        let constraints = parse_constraints(root, &nodes, &parameters)?;
        Ok(Rig {
            name,
            nodes,
            parameters,
            morphs,
            sprites,
            constraints,
        })
    }

    /// Arena index of a node id, when present.
    pub fn node_index(&self, id: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.id == id)
    }

    /// Arena index of a parameter id, when present.
    pub fn parameter_index(&self, id: &str) -> Option<usize> {
        self.parameters.iter().position(|p| p.id == id)
    }

    /// Arena index of a morph id, when present.
    pub fn morph_index(&self, id: &str) -> Option<usize> {
        self.morphs.iter().position(|m| m.id == id)
    }

    /// Rest world translations, composed in file order. Used
    /// by constraint validation (zero-length bone checks).
    pub fn rest_world_translations(&self) -> Vec<[f32; 3]> {
        // Rotation/scale-aware composition lives in eval; for
        // the rest-pose bone check the plain hierarchy sum of
        // rest translations is the authored bone geometry.
        let mut out: Vec<[f32; 3]> = Vec::with_capacity(self.nodes.len());
        for node in &self.nodes {
            let base = node.parent.map_or([0.0; 3], |p| out[p]);
            out.push([
                base[0] + node.translation[0],
                base[1] + node.translation[1],
                base[2] + node.translation[2],
            ]);
        }
        out
    }
}

const NAME_BYTES_MAX: usize = 128;

fn text_field(
    parent: &serde_json::Map<String, Value>,
    field: &str,
    max_bytes: usize,
) -> RigResult<String> {
    match parent.get(field) {
        Some(Value::String(text)) if !text.is_empty() && text.len() <= max_bytes => {
            Ok(text.clone())
        }
        Some(Value::String(text)) if text.is_empty() => Err(malformed(format!("{field} is empty"))),
        Some(Value::String(text)) => Err(malformed(format!(
            "{field} is {} bytes, over the {max_bytes} limit",
            text.len()
        ))),
        Some(_) => Err(malformed(format!("{field} is not a string"))),
        None => Err(malformed(format!("required field {field} is missing"))),
    }
}

fn id_field(parent: &serde_json::Map<String, Value>, field: &str) -> RigResult<String> {
    text_field(parent, field, ID_BYTES_MAX)
}

fn array_field<'a>(
    parent: &'a serde_json::Map<String, Value>,
    field: &str,
) -> RigResult<&'a Vec<Value>> {
    match parent.get(field) {
        Some(Value::Array(items)) => Ok(items),
        Some(_) => Err(malformed(format!("{field} is not an array"))),
        None => Ok(&EMPTY_ARRAY),
    }
}

static EMPTY_ARRAY: Vec<Value> = Vec::new();

fn vec_f32<const N: usize>(value: Option<&Value>, context: &str) -> RigResult<[f32; N]> {
    let mut out = [0.0f32; N];
    match value {
        None => Ok(out),
        Some(Value::Array(items)) if items.len() == N => {
            for (slot, item) in out.iter_mut().zip(items.iter()) {
                let number = item
                    .as_f64()
                    .ok_or_else(|| malformed(format!("{context} carries a non-number component")))?
                    as f32;
                if !number.is_finite() || number.abs() > COORD_MAGNITUDE_MAX {
                    return Err(malformed(format!(
                        "{context} component {number} is not finite or exceeds the \
                         {COORD_MAGNITUDE_MAX} magnitude cap"
                    )));
                }
                *slot = number;
            }
            Ok(out)
        }
        Some(_) => Err(malformed(format!(
            "{context} is not an array of {N} numbers"
        ))),
    }
}

fn parse_nodes(root: &serde_json::Map<String, Value>) -> RigResult<Vec<Node>> {
    let raw = array_field(root, "nodes")?;
    if raw.is_empty() {
        return Err(malformed("the rig carries no nodes"));
    }
    if raw.len() > NODES_MAX {
        return Err(malformed(format!(
            "{} nodes, over the {NODES_MAX} limit",
            raw.len()
        )));
    }
    let mut nodes: Vec<Node> = Vec::with_capacity(raw.len());
    for (index, item) in raw.iter().enumerate() {
        let obj = item
            .as_object()
            .ok_or_else(|| malformed(format!("node {index} is not an object")))?;
        let id = id_field(obj, "id")?;
        if nodes.iter().any(|n: &Node| n.id == id) {
            return Err(malformed(format!("duplicate node id {id:?}")));
        }
        let parent = match obj.get("parent") {
            None | Some(Value::Null) => None,
            Some(Value::String(parent_id)) => {
                let found = nodes.iter().position(|n| &n.id == parent_id);
                match found {
                    Some(p) => Some(p),
                    None => {
                        return Err(RigError::new(
                            "LMN-RIG-002",
                            format!(
                                "node {id:?} parent {parent_id:?} is not a preceding node; \
                                 parents precede children in file order"
                            ),
                        ));
                    }
                }
            }
            Some(_) => return Err(malformed(format!("node {id:?} parent is not a string"))),
        };
        let translation = vec_f32::<3>(obj.get("translation"), &format!("node {id} translation"))?;
        let rotation = match obj.get("rotation") {
            None => [0.0, 0.0, 0.0, 1.0],
            Some(v) => vec_f32::<4>(Some(v), &format!("node {id} rotation"))?,
        };
        let norm = (rotation.iter().map(|c| c * c).sum::<f32>()).sqrt();
        if norm == 0.0 || (norm - 1.0).abs() > QUAT_UNIT_TOLERANCE {
            return Err(malformed(format!(
                "node {id} rest rotation is not a unit quaternion (norm {norm})"
            )));
        }
        let scale = match obj.get("scale") {
            None => [1.0, 1.0, 1.0],
            Some(v) => vec_f32::<3>(Some(v), &format!("node {id} scale"))?,
        };
        nodes.push(Node {
            id,
            parent,
            translation,
            rotation,
            scale,
        });
    }
    Ok(nodes)
}

fn parse_morphs(root: &serde_json::Map<String, Value>, nodes: &[Node]) -> RigResult<Vec<Morph>> {
    let raw = array_field(root, "morphs")?;
    if raw.len() > MORPHS_MAX {
        return Err(malformed(format!(
            "{} morphs, over the {MORPHS_MAX} limit",
            raw.len()
        )));
    }
    let mut morphs: Vec<Morph> = Vec::with_capacity(raw.len());
    for (index, item) in raw.iter().enumerate() {
        let obj = item
            .as_object()
            .ok_or_else(|| malformed(format!("morph {index} is not an object")))?;
        let id = id_field(obj, "id")?;
        if morphs.iter().any(|m: &Morph| m.id == id) {
            return Err(malformed(format!("duplicate morph id {id:?}")));
        }
        let node_id = id_field(obj, "node")?;
        let node = nodes.iter().position(|n| n.id == node_id).ok_or_else(|| {
            RigError::new(
                "LMN-RIG-002",
                format!("morph {id:?} node {node_id:?} not found"),
            )
        })?;
        let face = match obj.get("face") {
            None => false,
            Some(Value::Bool(face)) => *face,
            Some(_) => {
                return Err(malformed(format!(
                    "morph {id:?} face declaration is not a boolean"
                )));
            }
        };
        morphs.push(Morph { id, node, face });
    }
    Ok(morphs)
}

fn parse_parameters(
    root: &serde_json::Map<String, Value>,
    nodes: &[Node],
    morphs: &[Morph],
) -> RigResult<Vec<Parameter>> {
    let raw = array_field(root, "parameters")?;
    if raw.len() > PARAMETERS_MAX {
        return Err(malformed(format!(
            "{} parameters, over the {PARAMETERS_MAX} limit",
            raw.len()
        )));
    }
    let mut parameters: Vec<Parameter> = Vec::with_capacity(raw.len());
    for (index, item) in raw.iter().enumerate() {
        let obj = item
            .as_object()
            .ok_or_else(|| malformed(format!("parameter {index} is not an object")))?;
        let id = id_field(obj, "id")?;
        if parameters.iter().any(|p: &Parameter| p.id == id) {
            return Err(malformed(format!("duplicate parameter id {id:?}")));
        }
        let default = vec_f32::<2>(obj.get("default"), &format!("parameter {id} default"))?;
        let bind = parse_bind(obj, &id, nodes, morphs)?;
        parameters.push(Parameter { id, default, bind });
    }
    Ok(parameters)
}

fn parse_bind(
    obj: &serde_json::Map<String, Value>,
    id: &str,
    nodes: &[Node],
    morphs: &[Morph],
) -> RigResult<Option<Bind>> {
    let Some(bind) = obj.get("bind") else {
        return Ok(None);
    };
    let bind = bind
        .as_object()
        .ok_or_else(|| malformed(format!("parameter {id} bind is not an object")))?;
    let field = text_field(bind, "field", 32)?;
    match field.as_str() {
        "translation_xy" | "scale_xy" => {
            let node_id = id_field(bind, "node")?;
            let node = nodes.iter().position(|n| n.id == node_id).ok_or_else(|| {
                RigError::new(
                    "LMN-RIG-002",
                    format!("parameter {id} bind node {node_id:?} not found"),
                )
            })?;
            Ok(Some(if field == "translation_xy" {
                Bind::TranslationXy(node)
            } else {
                Bind::ScaleXy(node)
            }))
        }
        "morph" => {
            let morph_id = id_field(bind, "morph")?;
            let morph = morphs
                .iter()
                .position(|m| m.id == morph_id)
                .ok_or_else(|| {
                    RigError::new(
                        "LMN-RIG-002",
                        format!("parameter {id} bind morph {morph_id:?} not found"),
                    )
                })?;
            Ok(Some(Bind::Morph(morph)))
        }
        other => Err(malformed(format!(
            "parameter {id} bind field {other:?} is not translation_xy, scale_xy, or morph"
        ))),
    }
}

fn parse_sprites(
    root: &serde_json::Map<String, Value>,
    nodes: &[Node],
    parameters: &[Parameter],
) -> RigResult<Vec<Sprite>> {
    let raw = array_field(root, "sprites")?;
    if raw.len() > SPRITES_MAX {
        return Err(malformed(format!(
            "{} sprite bindings, over the {SPRITES_MAX} limit",
            raw.len()
        )));
    }
    let mut sprites: Vec<Sprite> = Vec::with_capacity(raw.len());
    for (index, item) in raw.iter().enumerate() {
        let obj = item
            .as_object()
            .ok_or_else(|| malformed(format!("sprite {index} is not an object")))?;
        let node_id = id_field(obj, "node")?;
        let node = nodes.iter().position(|n| n.id == node_id).ok_or_else(|| {
            RigError::new("LMN-RIG-002", format!("sprite node {node_id:?} not found"))
        })?;
        let atlas = text_field(obj, "atlas", PATH_BYTES_MAX)?;
        let cell_id = id_field(obj, "cell_parameter")?;
        let cell_parameter = parameters
            .iter()
            .position(|p| p.id == cell_id)
            .ok_or_else(|| {
                RigError::new(
                    "LMN-RIG-002",
                    format!("sprite cell_parameter {cell_id:?} not found"),
                )
            })?;
        let cells = match obj.get("cells") {
            None => 24,
            Some(v) => v
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| *n >= 1 && *n <= 4096)
                .ok_or_else(|| malformed("sprite cells is not an integer in 1..=4096"))?,
        };
        sprites.push(Sprite {
            node,
            atlas,
            cell_parameter,
            cells,
        });
    }
    Ok(sprites)
}

fn ext_malformed(message: impl Into<String>) -> RigError {
    RigError::new("LMN-EXT-001", message)
}

fn ext_unresolved(message: impl Into<String>) -> RigError {
    RigError::new("LMN-EXT-002", message)
}

fn ext_semantic(message: impl Into<String>) -> RigError {
    RigError::new("LMN-EXT-003", message)
}

fn parse_constraints(
    root: &serde_json::Map<String, Value>,
    nodes: &[Node],
    parameters: &[Parameter],
) -> RigResult<Vec<Constraint>> {
    let Some(section) = root.get(CONSTRAINTS_KEY) else {
        return Ok(Vec::new());
    };
    let section = section
        .as_object()
        .ok_or_else(|| ext_malformed("constraints section is not an object"))?;
    match section.get("version").and_then(Value::as_u64) {
        Some(1) => {}
        _ => {
            return Err(ext_malformed(
                "constraints \"version\" must be 1; unknown versions refuse",
            ));
        }
    }
    let entries = section
        .get("constraints")
        .and_then(Value::as_array)
        .ok_or_else(|| ext_malformed("\"constraints\" must be an array"))?;
    if entries.len() > CONSTRAINTS_MAX {
        return Err(ext_malformed("constraint count exceeds cap"));
    }
    let resolve_node = |name: &str, what: &str| -> RigResult<usize> {
        nodes
            .iter()
            .position(|n| n.id == name)
            .ok_or_else(|| ext_unresolved(format!("constraint {what} node {name:?} not found")))
    };
    let mut claimed: Vec<Option<usize>> = vec![None; nodes.len()];
    let mut constraints: Vec<Constraint> = Vec::with_capacity(entries.len());
    for entry in entries {
        let index = constraints.len();
        let constraint =
            parse_constraint(entry, index, nodes, parameters, &resolve_node, &mut claimed)?;
        constraints.push(constraint);
    }
    check_constraint_cycles(nodes, &constraints)?;
    Ok(constraints)
}

fn claim(
    claimed: &mut [Option<usize>],
    nodes: &[Node],
    node: usize,
    index: usize,
    name: &str,
) -> RigResult<()> {
    if claimed[node].is_some() {
        return Err(ext_semantic(format!(
            "node {:?} is the subject of more than one constraint (constraint {name:?})",
            nodes[node].id
        )));
    }
    claimed[node] = Some(index);
    Ok(())
}

fn parse_constraint(
    entry: &Value,
    index: usize,
    nodes: &[Node],
    parameters: &[Parameter],
    resolve_node: &impl Fn(&str, &str) -> RigResult<usize>,
    claimed: &mut [Option<usize>],
) -> RigResult<Constraint> {
    let obj = entry
        .as_object()
        .ok_or_else(|| ext_malformed("constraint is not an object"))?;
    let name = match obj.get("name").and_then(Value::as_str) {
        Some(s) if !s.is_empty() && s.len() <= ID_BYTES_MAX => s.to_string(),
        _ => return Err(ext_malformed("constraint without a non-empty \"name\"")),
    };
    match obj.get("kind").and_then(Value::as_str) {
        Some("ride") => parse_ride(obj, &name, index, nodes, resolve_node, claimed),
        Some("ik") => parse_ik(obj, &name, index, nodes, parameters, resolve_node, claimed),
        _ => Err(ext_malformed(format!(
            "constraint {name:?} has a missing or unknown \"kind\" (want \"ride\" or \"ik\")"
        ))),
    }
}

fn name_arg(obj: &serde_json::Map<String, Value>, key: &str, name: &str) -> RigResult<String> {
    obj.get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| ext_malformed(format!("constraint {name:?} without a {key:?}")))
}

fn parse_ride(
    obj: &serde_json::Map<String, Value>,
    name: &str,
    index: usize,
    nodes: &[Node],
    resolve_node: &impl Fn(&str, &str) -> RigResult<usize>,
    claimed: &mut [Option<usize>],
) -> RigResult<Constraint> {
    let node = resolve_node(&name_arg(obj, "node", name)?, "ride")?;
    let source = resolve_node(&name_arg(obj, "source", name)?, "ride source")?;
    if node == source {
        return Err(ext_semantic(format!(
            "ride {name:?} rides node {:?} onto itself",
            nodes[node].id
        )));
    }
    let mix = |key: &str| -> RigResult<f32> {
        match obj.get(key) {
            None => Ok(1.0),
            Some(value) => {
                let v = value.as_f64().ok_or_else(|| {
                    ext_malformed(format!("ride {name:?} mix {key:?} is not a number"))
                })? as f32;
                if !v.is_finite() || !(0.0..=1.0).contains(&v) {
                    return Err(ext_malformed(format!(
                        "ride {name:?} mix {key:?} is outside [0, 1]"
                    )));
                }
                Ok(v)
            }
        }
    };
    let (translate, rotate, scale) = (mix("translate")?, mix("rotate")?, mix("scale")?);
    claim(claimed, nodes, node, index, name)?;
    Ok(Constraint::Ride {
        name: name.to_string(),
        node,
        source,
        translate,
        rotate,
        scale,
    })
}

#[allow(clippy::too_many_arguments)]
fn parse_ik(
    obj: &serde_json::Map<String, Value>,
    name: &str,
    index: usize,
    nodes: &[Node],
    parameters: &[Parameter],
    resolve_node: &impl Fn(&str, &str) -> RigResult<usize>,
    claimed: &mut [Option<usize>],
) -> RigResult<Constraint> {
    let root = resolve_node(&name_arg(obj, "root", name)?, "ik")?;
    let mid = resolve_node(&name_arg(obj, "mid", name)?, "ik")?;
    let end = resolve_node(&name_arg(obj, "end", name)?, "ik")?;
    let target = parse_ik_target(obj, name, parameters, resolve_node)?;
    let pole = parse_pole(obj, name)?;
    if nodes[mid].parent != Some(root) || nodes[end].parent != Some(mid) {
        return Err(ext_semantic(format!(
            "ik {name:?} chain is not root -> mid -> end in direct parent/child steps"
        )));
    }
    // Zero-length bone check on rest translations summed up
    // the hierarchy (authored bone geometry).
    let mut rest = vec![[0.0f32; 3]; nodes.len()];
    for (i, node) in nodes.iter().enumerate() {
        let base = node.parent.map_or([0.0; 3], |p| rest[p]);
        rest[i] = [
            base[0] + node.translation[0],
            base[1] + node.translation[1],
            base[2] + node.translation[2],
        ];
    }
    let bone = |a: usize, b: usize| -> f32 {
        let d = [
            rest[b][0] - rest[a][0],
            rest[b][1] - rest[a][1],
            rest[b][2] - rest[a][2],
        ];
        (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
    };
    if bone(root, mid) == 0.0 || bone(mid, end) == 0.0 {
        return Err(ext_semantic(format!(
            "ik {name:?} has a zero-length bone at rest (coincident joint origins)"
        )));
    }
    claim(claimed, nodes, root, index, name)?;
    claim(claimed, nodes, mid, index, name)?;
    claim(claimed, nodes, end, index, name)?;
    Ok(Constraint::Ik {
        name: name.to_string(),
        root,
        mid,
        end,
        target,
        pole,
    })
}

fn parse_ik_target(
    obj: &serde_json::Map<String, Value>,
    name: &str,
    parameters: &[Parameter],
    resolve_node: &impl Fn(&str, &str) -> RigResult<usize>,
) -> RigResult<IkTarget> {
    match (obj.get("target_param"), obj.get("target_node")) {
        (Some(param_value), None) => {
            let param_name = param_value.as_str().ok_or_else(|| {
                ext_malformed(format!("ik {name:?} \"target_param\" is not a name"))
            })?;
            let param = parameters
                .iter()
                .position(|p| p.id == param_name)
                .ok_or_else(|| {
                    ext_unresolved(format!("ik {name:?} target param {param_name:?} not found"))
                })?;
            Ok(IkTarget::Param(param))
        }
        (None, Some(node_value)) => {
            let node_name = node_value.as_str().ok_or_else(|| {
                ext_malformed(format!("ik {name:?} \"target_node\" is not a name"))
            })?;
            Ok(IkTarget::Node(resolve_node(node_name, "ik target")?))
        }
        _ => Err(ext_malformed(format!(
            "ik {name:?} must carry exactly one of \"target_param\" / \"target_node\""
        ))),
    }
}

fn parse_pole(obj: &serde_json::Map<String, Value>, name: &str) -> RigResult<[f32; 3]> {
    let raw = obj
        .get("pole")
        .and_then(Value::as_array)
        .filter(|items| items.len() == 3)
        .ok_or_else(|| ext_malformed(format!("ik {name:?} without a \"pole\" [x, y, z] triple")))?;
    let mut pole = [0.0f32; 3];
    for (slot, item) in pole.iter_mut().zip(raw.iter()) {
        let number = item
            .as_f64()
            .ok_or_else(|| ext_malformed(format!("ik {name:?} pole is not numeric")))?
            as f32;
        if !number.is_finite() {
            return Err(ext_malformed(format!(
                "ik {name:?} pole components must be finite numbers"
            )));
        }
        *slot = number;
    }
    if pole == [0.0, 0.0, 0.0] {
        return Err(ext_semantic(format!(
            "ik {name:?} pole is the zero vector; the bend side must be authored"
        )));
    }
    Ok(pole)
}

/// Dependency-cycle check over the combined graph: a node
/// depends on its parent (hierarchy), a ride's rider depends
/// on its source, and an IK chain's root depends on its target
/// node. Any cycle refuses (LMN-EXT-003): file-order
/// evaluation must never resolve a cycle by ordering luck.
fn check_constraint_cycles(nodes: &[Node], constraints: &[Constraint]) -> RigResult<()> {
    // deps[i] = nodes whose evaluated transform node i reads.
    let mut deps: Vec<Vec<usize>> = vec![Vec::new(); nodes.len()];
    for (i, node) in nodes.iter().enumerate() {
        if let Some(parent) = node.parent {
            deps[i].push(parent);
        }
    }
    for constraint in constraints {
        match constraint {
            Constraint::Ride { node, source, .. } => deps[*node].push(*source),
            Constraint::Ik {
                root,
                target: IkTarget::Node(target),
                ..
            } => deps[*root].push(*target),
            Constraint::Ik { .. } => {}
        }
    }
    // Iterative DFS with an explicit stack and a depth cap of
    // the node count: state 0 = unvisited, 1 = on stack,
    // 2 = done.
    let mut state = vec![0u8; nodes.len()];
    for start in 0..nodes.len() {
        if state[start] != 0 {
            continue;
        }
        let mut stack: Vec<(usize, usize)> = vec![(start, 0)];
        state[start] = 1;
        while let Some(&(node, child)) = stack.last() {
            if child < deps[node].len() {
                let next = deps[node][child];
                if let Some(top) = stack.last_mut() {
                    top.1 += 1;
                }
                match state[next] {
                    1 => {
                        return Err(ext_semantic(
                            "constraint dependency cycle: a rider or chain depends on \
                             its own descendant",
                        ));
                    }
                    0 => {
                        state[next] = 1;
                        stack.push((next, 0));
                    }
                    _ => {}
                }
            } else {
                state[node] = 2;
                stack.pop();
            }
        }
    }
    Ok(())
}
