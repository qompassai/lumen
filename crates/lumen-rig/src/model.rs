//! The `estate-rig/1` format: types, the fail-fast path-qualified
//! validator, and the deterministic writer.
//!
//! The contract mirrors iki's `.iki` v1 (`packages/format/src`,
//! read firsthand) under the estate's own format marker and
//! version, per the item-7 spec §1/§4. One deliberate divergence
//! from the coordinator spec's §4 summary: expressions mirror the
//! upstream source shape exactly (`parameters` is a list of
//! `{parameter, value, blend?}` entries, `id` is required), because
//! the spec directs the lane to read `animations.ts` firsthand and
//! mirror it.
//!
//! Model space: origin at canvas centre, +y up. Mesh vertices are
//! part-local ±0.5 unit space; mesh UVs are atlas-normalised 0..1,
//! top-left origin, no flip. Left/Right in parameter ids name the
//! CHARACTER's side (the character's left eye sits at positive x).

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};

/// The estate format marker written into every model.
pub const FORMAT: &str = "estate-rig/1";
/// The estate format version.
pub const VERSION: u32 = 1;
/// iki's default loop group name; a motion group may not use it.
pub const DEFAULT_LOOP: &str = "Idle";
/// Seconds an absent fade stands for (upstream `DEFAULT_FADE_SECONDS`).
pub const DEFAULT_FADE_SECONDS: f64 = 0.4;
/// Longest generator label (upstream `IKI_GENERATOR_LABEL_MAX`).
pub const GENERATOR_LABEL_MAX: usize = 128;
/// Vertex cap per mesh (upstream validator).
pub const MAX_VERTICES: usize = 65536;

/// The standard parameter ids (upstream `StandardParameter`, the
/// Cubism-standard vocabulary `estate-faceparams/1` already emits).
pub mod param {
    pub const MOUTH_OPEN_Y: &str = "ParamMouthOpenY";
    pub const MOUTH_FORM: &str = "ParamMouthForm";
    pub const MOUTH_WIDTH: &str = "ParamMouthWidth";
    pub const EYE_L_OPEN: &str = "ParamEyeLOpen";
    pub const EYE_R_OPEN: &str = "ParamEyeROpen";
    pub const EYE_L_SMILE: &str = "ParamEyeLSmile";
    pub const EYE_R_SMILE: &str = "ParamEyeRSmile";
    pub const EYE_L_FORM: &str = "ParamEyeLForm";
    pub const EYE_R_FORM: &str = "ParamEyeRForm";
    pub const EYE_BALL_X: &str = "ParamEyeBallX";
    pub const EYE_BALL_Y: &str = "ParamEyeBallY";
    pub const ANGLE_X: &str = "ParamAngleX";
    pub const ANGLE_Y: &str = "ParamAngleY";
    pub const ANGLE_Z: &str = "ParamAngleZ";
    pub const BODY_ANGLE_X: &str = "ParamBodyAngleX";
    pub const BODY_ANGLE_Y: &str = "ParamBodyAngleY";
    pub const BODY_ANGLE_Z: &str = "ParamBodyAngleZ";
    pub const BREATH: &str = "ParamBreath";
    pub const AMBIENT_SWAY: &str = "ParamAmbientSway";
    pub const BROW_L_Y: &str = "ParamBrowLY";
    pub const BROW_R_Y: &str = "ParamBrowRY";
    pub const BROW_L_ANGLE: &str = "ParamBrowLAngle";
    pub const BROW_R_ANGLE: &str = "ParamBrowRAngle";
    pub const CHEEK: &str = "ParamCheek";
    pub const HAIR_SWAY_X: &str = "ParamHairSwayX";
    pub const HAIR_SWAY_Z: &str = "ParamHairSwayZ";
    pub const HAIR_SIDE_WAVE: &str = "ParamHairSideWave";
    pub const ARM_L: &str = "ParamArmL";
    pub const ARM_R: &str = "ParamArmR";
}

/// Parameters a loop may never animate (procedural in upstream).
const LOOP_FORBIDDEN: [&str; 5] = [
    param::EYE_L_OPEN,
    param::EYE_R_OPEN,
    param::BREATH,
    param::AMBIENT_SWAY,
    "ParamEyeOpen",
];

fn is_empty_vec<T>(v: &[T]) -> bool {
    v.is_empty()
}
fn is_empty_map<K, V>(m: &BTreeMap<K, V>) -> bool {
    m.is_empty()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Generator {
    pub tool: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rigger: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Canvas {
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Parameter {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub min: f64,
    pub max: f64,
    pub default: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Texture {
    pub source: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct UvRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mesh {
    pub vertices: Vec<f64>,
    pub uvs: Vec<f64>,
    pub indices: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Keyform {
    pub value: f64,
    pub offsets: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Warp {
    pub parameter: String,
    pub keyforms: Vec<Keyform>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Grid2dKeyform {
    pub offsets: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Warp2d {
    pub parameter: String,
    #[serde(rename = "parameterY")]
    pub parameter_y: String,
    #[serde(rename = "valuesX")]
    pub values_x: Vec<f64>,
    #[serde(rename = "valuesY")]
    pub values_y: Vec<f64>,
    pub keyforms2d: Vec<Grid2dKeyform>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Channel {
    TranslateX,
    TranslateY,
    Rotate,
    ScaleX,
    ScaleY,
    Opacity,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Binding {
    pub parameter: String,
    pub channel: Channel,
    pub from: f64,
    pub to: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    pub x: f64,
    pub y: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<f64>,
    #[serde(default, rename = "scaleX", skip_serializing_if = "Option::is_none")]
    pub scale_x: Option<f64>,
    #[serde(default, rename = "scaleY", skip_serializing_if = "Option::is_none")]
    pub scale_y: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartTexture {
    pub index: usize,
    pub uv: UvRect,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub masks: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct OcclusionStop {
    pub value: f64,
    pub amount: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Occlusion {
    pub by: Vec<String>,
    pub parameter: String,
    pub stops: Vec<OcclusionStop>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub id: String,
    pub color: [f64; 4],
    pub width: f64,
    pub height: f64,
    pub transform: Transform,
    pub order: i64,
    #[serde(default, skip_serializing_if = "is_empty_vec")]
    pub bindings: Vec<Binding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texture: Option<PartTexture>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deformer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mesh: Option<Mesh>,
    #[serde(default, skip_serializing_if = "is_empty_vec")]
    pub warps: Vec<Warp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warp2d: Option<Warp2d>,
    #[serde(default, skip_serializing_if = "is_empty_vec")]
    pub warps2d: Vec<Warp2d>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<Clip>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occlusion: Option<Occlusion>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WarpGrid {
    pub cols: u32,
    pub rows: u32,
    pub points: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GridKeyform {
    pub value: f64,
    pub offsets: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GridWarp {
    pub parameter: String,
    pub keyforms: Vec<GridKeyform>,
}

/// A deformer node. `kind` absent or `"matrix"` is a matrix
/// deformer; `"warp"` is a warp deformer (then `grid` is required
/// and `pivot`/`transform` do not apply).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Deformer {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pivot: Option<Point>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transform: Option<Transform>,
    #[serde(default, skip_serializing_if = "is_empty_vec")]
    pub bindings: Vec<Binding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid: Option<WarpGrid>,
    #[serde(default, skip_serializing_if = "is_empty_vec")]
    pub warps: Vec<GridWarp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warp2d: Option<Warp2d>,
}

impl Deformer {
    pub fn is_warp(&self) -> bool {
        self.kind.as_deref() == Some("warp")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PhysicsMode {
    Follow,
    Lag,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhysicsInput {
    pub parameter: String,
    pub weight: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<PhysicsMode>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhysicsOutput {
    pub parameter: String,
    pub scale: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Physics {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<PhysicsInput>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inputs: Option<Vec<PhysicsInput>>,
    pub output: PhysicsOutput,
    pub mass: f64,
    pub stiffness: f64,
    pub damping: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChainSegment {
    pub output: PhysicsOutput,
    #[serde(default, rename = "restAngle", skip_serializing_if = "Option::is_none")]
    pub rest_angle: Option<f64>,
    pub mass: f64,
    pub stiffness: f64,
    pub damping: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Gravity {
    pub angle: f64,
    pub strength: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhysicsChain {
    pub id: String,
    #[serde(rename = "anchorDeformer")]
    pub anchor_deformer: String,
    pub gravity: Gravity,
    pub segments: Vec<ChainSegment>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Blend {
    Add,
    Multiply,
    Overwrite,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExpressionParameter {
    pub parameter: String,
    pub value: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blend: Option<Blend>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Expression {
    pub id: String,
    pub description: String,
    #[serde(default, rename = "fadeIn", skip_serializing_if = "Option::is_none")]
    pub fade_in: Option<f64>,
    #[serde(default, rename = "fadeOut", skip_serializing_if = "Option::is_none")]
    pub fade_out: Option<f64>,
    pub parameters: Vec<ExpressionParameter>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Interpolation {
    Linear,
    Smooth,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MotionCurve {
    pub parameter: String,
    pub keys: Vec<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interpolation: Option<Interpolation>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MotionClip {
    pub description: String,
    pub duration: f64,
    #[serde(default, rename = "fadeIn", skip_serializing_if = "Option::is_none")]
    pub fade_in: Option<f64>,
    #[serde(default, rename = "fadeOut", skip_serializing_if = "Option::is_none")]
    pub fade_out: Option<f64>,
    pub curves: Vec<MotionCurve>,
}

/// A complete `estate-rig/1` model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Model {
    pub format: String,
    pub version: u32,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generator: Option<Generator>,
    pub canvas: Canvas,
    pub parameters: Vec<Parameter>,
    #[serde(default, skip_serializing_if = "is_empty_vec")]
    pub textures: Vec<Texture>,
    pub parts: Vec<Part>,
    #[serde(default, skip_serializing_if = "is_empty_vec")]
    pub deformers: Vec<Deformer>,
    #[serde(default, skip_serializing_if = "is_empty_vec")]
    pub physics: Vec<Physics>,
    #[serde(
        default,
        rename = "physicsChains",
        skip_serializing_if = "is_empty_vec"
    )]
    pub physics_chains: Vec<PhysicsChain>,
    #[serde(default, skip_serializing_if = "is_empty_vec")]
    pub expressions: Vec<Expression>,
    #[serde(default, skip_serializing_if = "is_empty_map")]
    pub motions: BTreeMap<String, Vec<MotionClip>>,
    #[serde(default, skip_serializing_if = "is_empty_map")]
    pub loops: BTreeMap<String, Vec<MotionClip>>,
}

impl Model {
    pub fn parameter(&self, id: &str) -> Option<&Parameter> {
        self.parameters.iter().find(|p| p.id == id)
    }
    pub fn part(&self, id: &str) -> Option<&Part> {
        self.parts.iter().find(|p| p.id == id)
    }
    pub fn deformer(&self, id: &str) -> Option<&Deformer> {
        self.deformers.iter().find(|d| d.id == id)
    }
    /// Ids of parameters any physics rig or chain writes.
    pub fn physics_outputs(&self) -> HashSet<&str> {
        let mut out = HashSet::new();
        for p in &self.physics {
            out.insert(p.output.parameter.as_str());
        }
        for c in &self.physics_chains {
            for s in &c.segments {
                out.insert(s.output.parameter.as_str());
            }
        }
        out
    }
}

fn err(path: &str, msg: &str) -> String {
    format!("{path} {msg}")
}

fn finite(v: f64, path: &str) -> Result<(), String> {
    if v.is_finite() {
        Ok(())
    } else {
        Err(err(path, "must be a finite number"))
    }
}

fn check_label(v: &str, path: &str) -> Result<(), String> {
    if v.trim().is_empty() {
        return Err(err(path, "must not be blank"));
    }
    if v.chars().count() > GENERATOR_LABEL_MAX {
        return Err(err(
            path,
            &format!("exceeds the {GENERATOR_LABEL_MAX}-character label limit"),
        ));
    }
    if v.chars().any(|c| c.is_control()) {
        return Err(err(path, "must not contain control characters"));
    }
    Ok(())
}

fn check_warp_values(
    parameter: &str,
    values: &[f64],
    path: &str,
    params: &HashMap<&str, &Parameter>,
) -> Result<(), String> {
    let p = params.get(parameter).ok_or_else(|| {
        err(
            &format!("{path}.parameter"),
            &format!("names undeclared parameter \"{parameter}\""),
        )
    })?;
    for (i, v) in values.iter().enumerate() {
        finite(*v, &format!("{path}.keyforms[{i}].value"))?;
        if *v < p.min || *v > p.max {
            return Err(err(
                &format!("{path}.keyforms[{i}].value"),
                &format!(
                    "{v} is out of range for parameter \"{parameter}\" ([{}, {}])",
                    p.min, p.max
                ),
            ));
        }
        if i > 0 && *v <= values[i - 1] {
            return Err(err(
                &format!("{path}.keyforms[{i}].value"),
                "keyform values must be strictly ascending",
            ));
        }
    }
    Ok(())
}

fn check_warp2d(
    w: &Warp2d,
    path: &str,
    target_len: usize,
    params: &HashMap<&str, &Parameter>,
) -> Result<(), String> {
    if w.parameter == w.parameter_y {
        return Err(err(path, "parameter and parameterY must differ"));
    }
    for (field, id) in [("parameter", &w.parameter), ("parameterY", &w.parameter_y)] {
        if !params.contains_key(id.as_str()) {
            return Err(err(
                &format!("{path}.{field}"),
                &format!("names undeclared parameter \"{id}\""),
            ));
        }
    }
    for (field, values) in [("valuesX", &w.values_x), ("valuesY", &w.values_y)] {
        if values.len() < 2 {
            return Err(err(
                &format!("{path}.{field}"),
                "must list at least 2 values",
            ));
        }
        for (i, v) in values.iter().enumerate() {
            finite(*v, &format!("{path}.{field}[{i}]"))?;
            if i > 0 && *v <= values[i - 1] {
                return Err(err(
                    &format!("{path}.{field}"),
                    "must be strictly ascending",
                ));
            }
        }
    }
    let want = w.values_x.len() * w.values_y.len();
    if w.keyforms2d.len() != want {
        return Err(err(
            &format!("{path}.keyforms2d"),
            &format!(
                "has {} entries, expected valuesX.len * valuesY.len = {want}",
                w.keyforms2d.len()
            ),
        ));
    }
    for (k, kf) in w.keyforms2d.iter().enumerate() {
        if kf.offsets.len() != target_len {
            return Err(err(
                &format!("{path}.keyforms2d[{k}].offsets"),
                &format!(
                    "has length {}, expected {target_len} (the warp target's flat length)",
                    kf.offsets.len()
                ),
            ));
        }
        for (i, v) in kf.offsets.iter().enumerate() {
            finite(*v, &format!("{path}.keyforms2d[{k}].offsets[{i}]"))?;
        }
    }
    Ok(())
}

fn check_binding(
    b: &Binding,
    path: &str,
    matrix_only: bool,
    params: &HashMap<&str, &Parameter>,
) -> Result<(), String> {
    if !params.contains_key(b.parameter.as_str()) {
        return Err(err(
            &format!("{path}.parameter"),
            &format!("names undeclared parameter \"{}\"", b.parameter),
        ));
    }
    if matrix_only && b.channel == Channel::Opacity {
        return Err(err(
            &format!("{path}.channel"),
            "opacity is not a matrix channel (deformer bindings are matrix-only)",
        ));
    }
    finite(b.from, &format!("{path}.from"))?;
    finite(b.to, &format!("{path}.to"))?;
    Ok(())
}

fn check_mesh(m: &Mesh, path: &str) -> Result<(), String> {
    if !m.vertices.len().is_multiple_of(2) || m.vertices.is_empty() {
        return Err(err(
            &format!("{path}.vertices"),
            "must be a non-empty flat [x, y, ...] array of even length",
        ));
    }
    if m.vertices.len() / 2 > MAX_VERTICES {
        return Err(err(
            &format!("{path}.vertices"),
            &format!("exceeds the {MAX_VERTICES}-vertex limit"),
        ));
    }
    for (i, v) in m.vertices.iter().enumerate() {
        finite(*v, &format!("{path}.vertices[{i}]"))?;
    }
    if m.uvs.len() != m.vertices.len() {
        return Err(err(
            &format!("{path}.uvs"),
            &format!(
                "length {} must equal vertices length {}",
                m.uvs.len(),
                m.vertices.len()
            ),
        ));
    }
    for (i, v) in m.uvs.iter().enumerate() {
        finite(*v, &format!("{path}.uvs[{i}]"))?;
        if !(0.0..=1.0).contains(v) {
            return Err(err(&format!("{path}.uvs[{i}]"), "must be in 0..1"));
        }
    }
    if !m.indices.len().is_multiple_of(3) {
        return Err(err(
            &format!("{path}.indices"),
            "length must be a multiple of 3",
        ));
    }
    let n = (m.vertices.len() / 2) as u32;
    for (i, v) in m.indices.iter().enumerate() {
        if *v >= n {
            return Err(err(
                &format!("{path}.indices[{i}]"),
                &format!("{v} is out of range (mesh has {n} vertices)"),
            ));
        }
    }
    Ok(())
}

/// Validate a model against every `estate-rig/1` invariant.
/// Fail-fast: the FIRST violation is returned as one
/// path-qualified message (e.g. `parts[3].mesh.indices[12] ...`).
pub fn validate(model: &Model) -> Result<(), String> {
    if model.format != FORMAT {
        return Err(err(
            "format",
            &format!(
                "must be \"{FORMAT}\", got \"{}\" (wrong format marker)",
                model.format
            ),
        ));
    }
    if model.version != VERSION {
        return Err(err(
            "version",
            &format!("must be {VERSION}, got {}", model.version),
        ));
    }
    if model.name.trim().is_empty() {
        return Err(err("name", "must not be blank"));
    }
    if let Some(g) = &model.generator {
        check_label(&g.tool, "generator.tool")?;
        if let Some(r) = &g.rigger {
            check_label(r, "generator.rigger")?;
        }
        if let Some(p) = &g.plugin {
            check_label(p, "generator.plugin")?;
        }
    }
    finite(model.canvas.width, "canvas.width")?;
    finite(model.canvas.height, "canvas.height")?;
    if model.canvas.width <= 0.0 {
        return Err(err("canvas.width", "must be > 0"));
    }
    if model.canvas.height <= 0.0 {
        return Err(err("canvas.height", "must be > 0"));
    }

    // Parameters.
    let mut params: HashMap<&str, &Parameter> = HashMap::new();
    for (i, p) in model.parameters.iter().enumerate() {
        let at = format!("parameters[{i}]");
        if p.id.trim().is_empty() {
            return Err(err(&format!("{at}.id"), "must not be blank"));
        }
        if params.insert(p.id.as_str(), p).is_some() {
            return Err(err(
                &format!("{at}.id"),
                &format!("duplicate parameter id \"{}\"", p.id),
            ));
        }
        finite(p.min, &format!("{at}.min"))?;
        finite(p.max, &format!("{at}.max"))?;
        finite(p.default, &format!("{at}.default"))?;
        if p.min >= p.max {
            return Err(err(&format!("{at}.min"), "must be < max"));
        }
    }

    // Textures.
    for (i, t) in model.textures.iter().enumerate() {
        if !t.source.starts_with("data:image/") {
            return Err(err(
                &format!("textures[{i}].source"),
                "must be a data:image/ URI (v1 accepts embedded atlas pages only)",
            ));
        }
    }

    // Deformers first: parts and chains reference them.
    let mut deformers: HashMap<&str, &Deformer> = HashMap::new();
    for (i, d) in model.deformers.iter().enumerate() {
        let at = format!("deformers[{i}]");
        if d.id.trim().is_empty() {
            return Err(err(&format!("{at}.id"), "must not be blank"));
        }
        if deformers.insert(d.id.as_str(), d).is_some() {
            return Err(err(
                &format!("{at}.id"),
                &format!("duplicate deformer id \"{}\"", d.id),
            ));
        }
        if let Some(kind) = &d.kind
            && kind != "matrix"
            && kind != "warp"
        {
            return Err(err(
                &format!("{at}.kind"),
                &format!("must be \"matrix\" or \"warp\", got \"{kind}\""),
            ));
        }
        for (j, b) in d.bindings.iter().enumerate() {
            check_binding(b, &format!("{at}.bindings[{j}]"), true, &params)?;
        }
        if d.is_warp() {
            let grid = d
                .grid
                .as_ref()
                .ok_or_else(|| err(&format!("{at}.grid"), "a warp deformer must carry a grid"))?;
            if grid.cols == 0 {
                return Err(err(
                    &format!("{at}.grid.cols"),
                    "must be a positive integer",
                ));
            }
            if grid.rows == 0 {
                return Err(err(
                    &format!("{at}.grid.rows"),
                    "must be a positive integer",
                ));
            }
            let want = ((grid.cols + 1) * (grid.rows + 1) * 2) as usize;
            if grid.points.len() != want {
                return Err(err(
                    &format!("{at}.grid.points"),
                    &format!(
                        "has length {}, expected (cols+1)*(rows+1)*2 = {want}",
                        grid.points.len()
                    ),
                ));
            }
            for (k, v) in grid.points.iter().enumerate() {
                finite(*v, &format!("{at}.grid.points[{k}]"))?;
            }
            check_grid_regularity(grid, &format!("{at}.grid"))?;
            if !d.warps.is_empty() && d.warp2d.is_some() {
                return Err(err(
                    &at,
                    "a warp deformer carries warps XOR warp2d, never both",
                ));
            }
            let mut seen: HashSet<&str> = HashSet::new();
            for (j, w) in d.warps.iter().enumerate() {
                let wat = format!("{at}.warps[{j}]");
                if !seen.insert(w.parameter.as_str()) {
                    return Err(err(
                        &format!("{wat}.parameter"),
                        &format!(
                            "parameter \"{}\" is repeated inside one deformer's warps",
                            w.parameter
                        ),
                    ));
                }
                if w.keyforms.is_empty() {
                    return Err(err(&format!("{wat}.keyforms"), "must be non-empty"));
                }
                let values: Vec<f64> = w.keyforms.iter().map(|k| k.value).collect();
                check_warp_values(&w.parameter, &values, &wat, &params)?;
                for (k, kf) in w.keyforms.iter().enumerate() {
                    if kf.offsets.len() != grid.points.len() {
                        return Err(err(
                            &format!("{wat}.keyforms[{k}].offsets"),
                            &format!(
                                "has length {}, expected grid points length {}",
                                kf.offsets.len(),
                                grid.points.len()
                            ),
                        ));
                    }
                    for (n, v) in kf.offsets.iter().enumerate() {
                        finite(*v, &format!("{wat}.keyforms[{k}].offsets[{n}]"))?;
                    }
                }
            }
            if let Some(w) = &d.warp2d {
                check_warp2d(w, &format!("{at}.warp2d"), grid.points.len(), &params)?;
            }
        } else {
            let pivot = d.pivot.as_ref().ok_or_else(|| {
                err(
                    &format!("{at}.pivot"),
                    "a matrix deformer must carry a pivot",
                )
            })?;
            finite(pivot.x, &format!("{at}.pivot.x"))?;
            finite(pivot.y, &format!("{at}.pivot.y"))?;
            if d.grid.is_some() || !d.warps.is_empty() || d.warp2d.is_some() {
                return Err(err(
                    &at,
                    "a matrix deformer must not carry a grid or grid warps",
                ));
            }
        }
    }
    // Deformer hierarchy: parents exist, no warp-under-warp, no
    // cycles, matrix-under-warp pivots inside the rest grid.
    for (i, d) in model.deformers.iter().enumerate() {
        let at = format!("deformers[{i}]");
        if let Some(parent_id) = &d.parent {
            let parent = deformers.get(parent_id.as_str()).ok_or_else(|| {
                err(
                    &format!("{at}.parent"),
                    &format!("names undeclared deformer \"{parent_id}\""),
                )
            })?;
            if d.is_warp() && parent.is_warp() {
                return Err(err(
                    &format!("{at}.parent"),
                    &format!(
                        "warp deformer \"{}\" may not sit under another warp deformer (warp-under-warp)",
                        d.id
                    ),
                ));
            }
            if !d.is_warp() && parent.is_warp() {
                let grid = parent.grid.as_ref().expect("warp grid checked above");
                let pivot = d.pivot.as_ref().expect("matrix pivot checked above");
                let (min_x, max_x, min_y, max_y) = grid_bounds(grid);
                if pivot.x < min_x || pivot.x > max_x || pivot.y < min_y || pivot.y > max_y {
                    return Err(err(
                        &format!("{at}.pivot"),
                        "matrix deformer under a warp must have its pivot inside the warp's rest grid",
                    ));
                }
            }
        }
        // Cycle walk.
        let mut cur = d;
        for _ in 0..=model.deformers.len() {
            match &cur.parent {
                None => break,
                Some(p) => {
                    cur = deformers[p.as_str()];
                }
            }
        }
        if cur.parent.is_some() {
            return Err(err(
                &format!("{at}.parent"),
                "deformer hierarchy contains a cycle",
            ));
        }
    }

    // Parts.
    let mut parts: HashMap<&str, &Part> = HashMap::new();
    for (i, p) in model.parts.iter().enumerate() {
        let at = format!("parts[{i}]");
        if p.id.trim().is_empty() {
            return Err(err(&format!("{at}.id"), "must not be blank"));
        }
        if parts.insert(p.id.as_str(), p).is_some() {
            return Err(err(
                &format!("{at}.id"),
                &format!("duplicate part id \"{}\"", p.id),
            ));
        }
        for (c, v) in p.color.iter().enumerate() {
            finite(*v, &format!("{at}.color[{c}]"))?;
            if !(0.0..=1.0).contains(v) {
                return Err(err(&format!("{at}.color[{c}]"), "must be in 0..1"));
            }
        }
        finite(p.width, &format!("{at}.width"))?;
        finite(p.height, &format!("{at}.height"))?;
        if p.width <= 0.0 {
            return Err(err(&format!("{at}.width"), "must be > 0"));
        }
        if p.height <= 0.0 {
            return Err(err(&format!("{at}.height"), "must be > 0"));
        }
        let t = &p.transform;
        finite(t.x, &format!("{at}.transform.x"))?;
        finite(t.y, &format!("{at}.transform.y"))?;
        for (field, v) in [
            ("rotation", t.rotation),
            ("scaleX", t.scale_x),
            ("scaleY", t.scale_y),
        ] {
            if let Some(v) = v {
                finite(v, &format!("{at}.transform.{field}"))?;
            }
        }
        if let Some(o) = t.opacity {
            finite(o, &format!("{at}.transform.opacity"))?;
            if !(0.0..=1.0).contains(&o) {
                return Err(err(&format!("{at}.transform.opacity"), "must be in 0..1"));
            }
        }
        for (j, b) in p.bindings.iter().enumerate() {
            check_binding(b, &format!("{at}.bindings[{j}]"), false, &params)?;
        }
        if let Some(tex) = &p.texture {
            if tex.index >= model.textures.len() {
                return Err(err(
                    &format!("{at}.texture.index"),
                    &format!(
                        "{} is out of range ({} textures declared)",
                        tex.index,
                        model.textures.len()
                    ),
                ));
            }
            let uv = &tex.uv;
            for (field, v) in [
                ("x", uv.x),
                ("y", uv.y),
                ("width", uv.width),
                ("height", uv.height),
            ] {
                finite(v, &format!("{at}.texture.uv.{field}"))?;
                if !(0.0..=1.0).contains(&v) {
                    return Err(err(&format!("{at}.texture.uv.{field}"), "must be in 0..1"));
                }
            }
            if uv.x + uv.width > 1.0 || uv.y + uv.height > 1.0 {
                return Err(err(&format!("{at}.texture.uv"), "exceeds atlas bounds"));
            }
        }
        if let Some(m) = &p.mesh {
            check_mesh(m, &format!("{at}.mesh"))?;
        }
        let mesh_len = p.mesh.as_ref().map(|m| m.vertices.len());
        for (j, w) in p.warps.iter().enumerate() {
            let wat = format!("{at}.warps[{j}]");
            let ml = mesh_len.ok_or_else(|| {
                err(
                    &wat,
                    "warps require a mesh (a clipped/warped part must carry one)",
                )
            })?;
            if w.keyforms.is_empty() {
                return Err(err(&format!("{wat}.keyforms"), "must be non-empty"));
            }
            let values: Vec<f64> = w.keyforms.iter().map(|k| k.value).collect();
            check_warp_values(&w.parameter, &values, &wat, &params)?;
            for (k, kf) in w.keyforms.iter().enumerate() {
                if kf.offsets.len() != ml {
                    return Err(err(
                        &format!("{wat}.keyforms[{k}].offsets"),
                        &format!(
                            "has length {}, expected mesh vertices length {ml}",
                            kf.offsets.len()
                        ),
                    ));
                }
                for (n, v) in kf.offsets.iter().enumerate() {
                    finite(*v, &format!("{wat}.keyforms[{k}].offsets[{n}]"))?;
                }
            }
        }
        if let Some(w) = &p.warp2d {
            let ml =
                mesh_len.ok_or_else(|| err(&format!("{at}.warp2d"), "warp2d requires a mesh"))?;
            check_warp2d(w, &format!("{at}.warp2d"), ml, &params)?;
        }
        for (j, w) in p.warps2d.iter().enumerate() {
            let ml = mesh_len
                .ok_or_else(|| err(&format!("{at}.warps2d[{j}]"), "warps2d requires a mesh"))?;
            check_warp2d(w, &format!("{at}.warps2d[{j}]"), ml, &params)?;
        }
        if let Some(def) = &p.deformer {
            let d = deformers.get(def.as_str()).ok_or_else(|| {
                err(
                    &format!("{at}.deformer"),
                    &format!("names undeclared deformer \"{def}\""),
                )
            })?;
            if d.is_warp() && p.mesh.is_none() {
                return Err(err(
                    &format!("{at}.deformer"),
                    &format!(
                        "part under warp deformer \"{def}\" must carry a mesh (clipless mesh rule)"
                    ),
                ));
            }
        }
    }
    // Clip + occlusion cross-checks (need the whole part table).
    let outputs = model.physics_outputs();
    for (i, p) in model.parts.iter().enumerate() {
        let at = format!("parts[{i}]");
        if p.clip.is_some() && p.occlusion.is_some() {
            return Err(err(&at, "a part is not both clipped and occluded"));
        }
        if let Some(clip) = &p.clip {
            if clip.masks.is_empty() {
                return Err(err(&format!("{at}.clip.masks"), "must not be empty"));
            }
            for (j, mask_id) in clip.masks.iter().enumerate() {
                let mat = format!("{at}.clip.masks[{j}]");
                if mask_id == &p.id {
                    return Err(err(&mat, &format!("\"{mask_id}\" cannot clip itself")));
                }
                let mask = parts
                    .get(mask_id.as_str())
                    .ok_or_else(|| err(&mat, &format!("\"{mask_id}\" is not a declared part")))?;
                if mask.mesh.is_none() {
                    return Err(err(
                        &mat,
                        &format!(
                            "clip mask \"{mask_id}\" carries no mesh (a mask must be a mesh part)"
                        ),
                    ));
                }
                if mask.clip.is_some() {
                    return Err(err(
                        &mat,
                        &format!(
                            "clip mask \"{mask_id}\" is itself clipped (masks are flat, no nesting)"
                        ),
                    ));
                }
            }
        }
        if let Some(occ) = &p.occlusion {
            if occ.by.is_empty() {
                return Err(err(&format!("{at}.occlusion.by"), "must not be empty"));
            }
            for (j, by_id) in occ.by.iter().enumerate() {
                let bat = format!("{at}.occlusion.by[{j}]");
                if by_id == &p.id {
                    return Err(err(&bat, &format!("\"{by_id}\" cannot occlude itself")));
                }
                let other = parts
                    .get(by_id.as_str())
                    .ok_or_else(|| err(&bat, &format!("\"{by_id}\" is not a declared part")))?;
                if other.mesh.is_none() {
                    return Err(err(&bat, &format!("occluder \"{by_id}\" carries no mesh")));
                }
                if other.clip.is_some() || other.occlusion.is_some() {
                    return Err(err(
                        &bat,
                        &format!(
                            "occluder \"{by_id}\" is itself clipped or occluded (occluders are plain mesh parts)"
                        ),
                    ));
                }
            }
            let prm = params.get(occ.parameter.as_str()).ok_or_else(|| {
                err(
                    &format!("{at}.occlusion.parameter"),
                    &format!("names undeclared parameter \"{}\"", occ.parameter),
                )
            })?;
            if outputs.contains(occ.parameter.as_str()) {
                return Err(err(
                    &format!("{at}.occlusion.parameter"),
                    &format!(
                        "\"{}\" is a physics output (an occlusion parameter may not be one)",
                        occ.parameter
                    ),
                ));
            }
            if occ.stops.is_empty() {
                return Err(err(&format!("{at}.occlusion.stops"), "must be non-empty"));
            }
            for (j, s) in occ.stops.iter().enumerate() {
                let sat = format!("{at}.occlusion.stops[{j}]");
                finite(s.value, &format!("{sat}.value"))?;
                finite(s.amount, &format!("{sat}.amount"))?;
                if s.value < prm.min || s.value > prm.max {
                    return Err(err(
                        &format!("{sat}.value"),
                        &format!(
                            "{} is out of range for parameter \"{}\" ([{}, {}])",
                            s.value, occ.parameter, prm.min, prm.max
                        ),
                    ));
                }
                if !(0.0..=1.0).contains(&s.amount) {
                    return Err(err(&format!("{sat}.amount"), "must be in 0..1"));
                }
                if j > 0 && s.value <= occ.stops[j - 1].value {
                    return Err(err(
                        &format!("{sat}.value"),
                        "occlusion stops must be strictly ascending by value",
                    ));
                }
            }
        }
    }

    // Physics.
    for (i, ph) in model.physics.iter().enumerate() {
        let at = format!("physics[{i}]");
        if ph.id.trim().is_empty() {
            return Err(err(&format!("{at}.id"), "must not be blank"));
        }
        let inputs: &[PhysicsInput] = match (&ph.input, &ph.inputs) {
            (Some(_), Some(_)) => {
                return Err(err(&at, "carries input XOR inputs, never both"));
            }
            (None, None) => {
                return Err(err(&at, "must carry input or inputs"));
            }
            (Some(_), None) => std::slice::from_ref(ph.input.as_ref().expect("checked")),
            (None, Some(list)) => {
                if list.is_empty() {
                    return Err(err(&format!("{at}.inputs"), "must be non-empty"));
                }
                list
            }
        };
        if !params.contains_key(ph.output.parameter.as_str()) {
            return Err(err(
                &format!("{at}.output.parameter"),
                &format!("names undeclared parameter \"{}\"", ph.output.parameter),
            ));
        }
        finite(ph.output.scale, &format!("{at}.output.scale"))?;
        let mut seen: HashSet<&str> = HashSet::new();
        for (j, input) in inputs.iter().enumerate() {
            let iat = format!("{at}.inputs[{j}]");
            if !params.contains_key(input.parameter.as_str()) {
                return Err(err(
                    &format!("{iat}.parameter"),
                    &format!("names undeclared parameter \"{}\"", input.parameter),
                ));
            }
            if input.parameter == ph.output.parameter {
                return Err(err(
                    &format!("{iat}.parameter"),
                    &format!(
                        "physics input parameter \"{}\" equals the output parameter (input == output is refused)",
                        input.parameter
                    ),
                ));
            }
            if !seen.insert(input.parameter.as_str()) {
                return Err(err(
                    &format!("{iat}.parameter"),
                    &format!("parameter \"{}\" drives this rig twice", input.parameter),
                ));
            }
            finite(input.weight, &format!("{iat}.weight"))?;
        }
        finite(ph.mass, &format!("{at}.mass"))?;
        finite(ph.stiffness, &format!("{at}.stiffness"))?;
        finite(ph.damping, &format!("{at}.damping"))?;
        if ph.mass <= 0.0 {
            return Err(err(&format!("{at}.mass"), "must be > 0"));
        }
        if ph.stiffness <= 0.0 {
            return Err(err(&format!("{at}.stiffness"), "must be > 0"));
        }
        if ph.damping < 0.0 {
            return Err(err(&format!("{at}.damping"), "must be >= 0"));
        }
    }
    for (i, c) in model.physics_chains.iter().enumerate() {
        let at = format!("physicsChains[{i}]");
        if c.id.trim().is_empty() {
            return Err(err(&format!("{at}.id"), "must not be blank"));
        }
        let anchor = deformers.get(c.anchor_deformer.as_str()).ok_or_else(|| {
            err(
                &format!("{at}.anchorDeformer"),
                &format!("names undeclared deformer \"{}\"", c.anchor_deformer),
            )
        })?;
        if anchor.is_warp() {
            return Err(err(
                &format!("{at}.anchorDeformer"),
                &format!(
                    "\"{}\" is a warp deformer (a chain anchor must be a matrix deformer)",
                    c.anchor_deformer
                ),
            ));
        }
        finite(c.gravity.angle, &format!("{at}.gravity.angle"))?;
        finite(c.gravity.strength, &format!("{at}.gravity.strength"))?;
        if c.gravity.strength < 0.0 {
            return Err(err(&format!("{at}.gravity.strength"), "must be >= 0"));
        }
        if c.segments.is_empty() {
            return Err(err(&format!("{at}.segments"), "must be non-empty"));
        }
        for (j, s) in c.segments.iter().enumerate() {
            let sat = format!("{at}.segments[{j}]");
            if !params.contains_key(s.output.parameter.as_str()) {
                return Err(err(
                    &format!("{sat}.output.parameter"),
                    &format!("names undeclared parameter \"{}\"", s.output.parameter),
                ));
            }
            finite(s.output.scale, &format!("{sat}.output.scale"))?;
            if let Some(r) = s.rest_angle {
                finite(r, &format!("{sat}.restAngle"))?;
            }
            finite(s.mass, &format!("{sat}.mass"))?;
            finite(s.stiffness, &format!("{sat}.stiffness"))?;
            finite(s.damping, &format!("{sat}.damping"))?;
            if s.mass <= 0.0 {
                return Err(err(&format!("{sat}.mass"), "must be > 0"));
            }
            if s.stiffness < 0.0 {
                return Err(err(&format!("{sat}.stiffness"), "must be >= 0"));
            }
            if s.damping < 0.0 {
                return Err(err(&format!("{sat}.damping"), "must be >= 0"));
            }
        }
    }

    // Expressions.
    let mut expr_ids: HashSet<&str> = HashSet::new();
    for (i, e) in model.expressions.iter().enumerate() {
        let at = format!("expressions[{i}]");
        if e.id.trim().is_empty() {
            return Err(err(&format!("{at}.id"), "must not be blank"));
        }
        if !expr_ids.insert(e.id.as_str()) {
            return Err(err(
                &format!("{at}.id"),
                &format!("duplicate expression id \"{}\"", e.id),
            ));
        }
        if e.description.trim().is_empty() {
            return Err(err(
                &format!("{at}.description"),
                "must contain a non-whitespace character",
            ));
        }
        for (field, v) in [("fadeIn", e.fade_in), ("fadeOut", e.fade_out)] {
            if let Some(v) = v {
                finite(v, &format!("{at}.{field}"))?;
                if v < 0.0 {
                    return Err(err(&format!("{at}.{field}"), "must be >= 0"));
                }
            }
        }
        if e.parameters.is_empty() {
            return Err(err(&format!("{at}.parameters"), "must be non-empty"));
        }
        let mut seen: HashSet<&str> = HashSet::new();
        for (j, ep) in e.parameters.iter().enumerate() {
            let eat = format!("{at}.parameters[{j}]");
            if !params.contains_key(ep.parameter.as_str()) {
                return Err(err(
                    &format!("{eat}.parameter"),
                    &format!("names undeclared parameter \"{}\"", ep.parameter),
                ));
            }
            if !seen.insert(ep.parameter.as_str()) {
                return Err(err(
                    &format!("{eat}.parameter"),
                    &format!(
                        "parameter \"{}\" appears twice in one expression",
                        ep.parameter
                    ),
                ));
            }
            finite(ep.value, &format!("{eat}.value"))?;
        }
    }

    // Motions + loops.
    check_clip_groups(&model.motions, "motions", false, &params)?;
    check_clip_groups(&model.loops, "loops", true, &params)?;
    Ok(())
}

fn check_clip_groups(
    groups: &BTreeMap<String, Vec<MotionClip>>,
    field: &str,
    is_loop: bool,
    params: &HashMap<&str, &Parameter>,
) -> Result<(), String> {
    if !is_loop && groups.contains_key(DEFAULT_LOOP) {
        return Err(err(
            &format!("motions[\"{DEFAULT_LOOP}\"]"),
            "is the loop a model starts on: declare it under loops, not motions",
        ));
    }
    for (group, clips) in groups {
        let at = format!("{field}[\"{group}\"]");
        if group.trim().is_empty() {
            return Err(err(&at, "group name must be non-empty"));
        }
        if clips.is_empty() {
            return Err(err(&at, "must be a non-empty array of clips"));
        }
        for (i, clip) in clips.iter().enumerate() {
            let cat = format!("{at}[{i}]");
            if clip.description.trim().is_empty() {
                return Err(err(
                    &format!("{cat}.description"),
                    "must contain a non-whitespace character",
                ));
            }
            finite(clip.duration, &format!("{cat}.duration"))?;
            if clip.duration <= 0.0 {
                return Err(err(&format!("{cat}.duration"), "must be > 0"));
            }
            for (fade_field, v) in [("fadeIn", clip.fade_in), ("fadeOut", clip.fade_out)] {
                if let Some(v) = v {
                    finite(v, &format!("{cat}.{fade_field}"))?;
                    if v < 0.0 {
                        return Err(err(&format!("{cat}.{fade_field}"), "must be >= 0"));
                    }
                    if !is_loop && v > clip.duration {
                        return Err(err(
                            &format!("{cat}.{fade_field}"),
                            "must not exceed the clip duration (one-shot fades are capped by duration)",
                        ));
                    }
                }
            }
            if clip.curves.is_empty() {
                return Err(err(&format!("{cat}.curves"), "must be non-empty"));
            }
            let mut seen: HashSet<&str> = HashSet::new();
            for (j, curve) in clip.curves.iter().enumerate() {
                let uat = format!("{cat}.curves[{j}]");
                if !params.contains_key(curve.parameter.as_str()) {
                    return Err(err(
                        &format!("{uat}.parameter"),
                        &format!("names undeclared parameter \"{}\"", curve.parameter),
                    ));
                }
                if !seen.insert(curve.parameter.as_str()) {
                    return Err(err(
                        &format!("{uat}.parameter"),
                        &format!(
                            "parameter \"{}\" appears twice in one clip",
                            curve.parameter
                        ),
                    ));
                }
                if is_loop && LOOP_FORBIDDEN.contains(&curve.parameter.as_str()) {
                    return Err(err(
                        &format!("{uat}.parameter"),
                        &format!(
                            "a loop may not animate \"{}\" (blink, breath and ambient sway stay procedural)",
                            curve.parameter
                        ),
                    ));
                }
                if curve.keys.is_empty() {
                    return Err(err(&format!("{uat}.keys"), "must be non-empty"));
                }
                for (k, key) in curve.keys.iter().enumerate() {
                    let kat = format!("{uat}.keys[{k}]");
                    finite(key[0], &format!("{kat}[0]"))?;
                    finite(key[1], &format!("{kat}[1]"))?;
                    if key[0] < 0.0 || key[0] > clip.duration {
                        return Err(err(
                            &format!("{kat}[0]"),
                            &format!("must be within [0, duration = {}]", clip.duration),
                        ));
                    }
                    if k > 0 && key[0] <= curve.keys[k - 1][0] {
                        return Err(err(
                            &format!("{kat}[0]"),
                            "key times must be strictly increasing",
                        ));
                    }
                }
            }
        }
        if is_loop {
            let first: HashSet<&str> = clips[0]
                .curves
                .iter()
                .map(|c| c.parameter.as_str())
                .collect();
            for (i, clip) in clips.iter().enumerate().skip(1) {
                let own: HashSet<&str> = clip.curves.iter().map(|c| c.parameter.as_str()).collect();
                if own != first {
                    return Err(err(
                        &format!("{at}[{i}]"),
                        "does not animate the same parameter set as the group's first clip (every clip of a loop animates the same parameters)",
                    ));
                }
            }
        }
    }
    Ok(())
}

/// The warp grid's (min_x, max_x, min_y, max_y) over its rest points.
pub fn grid_bounds(grid: &WarpGrid) -> (f64, f64, f64, f64) {
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for p in grid.points.as_chunks::<2>().0 {
        min_x = min_x.min(p[0]);
        max_x = max_x.max(p[0]);
        min_y = min_y.min(p[1]);
        max_y = max_y.max(p[1]);
    }
    (min_x, max_x, min_y, max_y)
}

/// The REST grid must be a regular axis-aligned lattice: column 0
/// smallest x, x strictly increasing across a row; row 0 largest y
/// (top), y strictly decreasing down a column; nonzero cells. A
/// grid written bottom-row-first fails here by name.
fn check_grid_regularity(grid: &WarpGrid, path: &str) -> Result<(), String> {
    let cols = (grid.cols + 1) as usize;
    let rows = (grid.rows + 1) as usize;
    let pt = |r: usize, c: usize| -> (f64, f64) {
        let i = (r * cols + c) * 2;
        (grid.points[i], grid.points[i + 1])
    };
    for r in 0..rows {
        for c in 0..cols {
            let (x, y) = pt(r, c);
            if c > 0 {
                let (px, _) = pt(r, c - 1);
                if x <= px {
                    return Err(err(
                        &format!("{path}.points"),
                        "rest grid is not a regular lattice: x must strictly increase with column index (row 0 is the TOP row, largest y)",
                    ));
                }
            }
            if r > 0 {
                let (_, py) = pt(r - 1, c);
                if y >= py {
                    return Err(err(
                        &format!("{path}.points"),
                        "rest grid is not a regular lattice: y must strictly decrease with row index (row 0 is the TOP row, largest y; a bottom-row-first grid is refused)",
                    ));
                }
                let (x0, _) = pt(0, c);
                if x != x0 {
                    return Err(err(
                        &format!("{path}.points"),
                        "rest grid is not a regular lattice: columns must be axis-aligned (same x in every row)",
                    ));
                }
            }
            if c == 0 && r > 0 {
                let (_, y0) = pt(r, 0);
                let (_, y_first) = pt(r, 1.min(cols - 1));
                if y0 != y_first {
                    return Err(err(
                        &format!("{path}.points"),
                        "rest grid is not a regular lattice: rows must be axis-aligned (same y in every column)",
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Parse JSON text into a model and validate it. Malformed JSON and
/// every contract violation are named refusals, never panics.
pub fn parse_model(json: &str) -> Result<Model, String> {
    let model: Model = serde_json::from_str(json)
        .map_err(|e| format!("model: malformed estate-rig/1 document: {e}"))?;
    validate(&model)?;
    Ok(model)
}

/// Serialise a validated model. Deterministic: struct field order
/// is fixed, maps are `BTreeMap`s, and float formatting is
/// serde_json's shortest-round-trip, so load → save → load → save
/// is byte-identical.
pub fn write_model(model: &Model) -> Result<String, String> {
    validate(model)?;
    serde_json::to_string(model).map_err(|e| format!("model: serialise failed: {e}"))
}
