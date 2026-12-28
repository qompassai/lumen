//! The five `game3d/1` document kinds: field-strict parsing,
//! named validation, and the canonical serialisation the
//! state hash is taken over.
//!
//! Parsing is two-stage: serde with `deny_unknown_fields`
//! (an unknown or missing field refuses with the serde
//! message under LG3-302), then `validate()` — bounds, id
//! uniqueness, reference integrity, closed-set conditions —
//! with one named refusal per failure class. Cross-document
//! references (anim / profile / staging ids, entity ids in
//! camera / move / step targets) are resolved by
//! [`crate::world::Sim::load`], which owns all five kinds.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::limits::*;
use crate::math::{Mat4, Quat, Vec3};
use crate::{Game3dResult, err};

/// The format token every document carries.
pub const FORMAT: &str = "game3d/1";

// ---------- canonical form + hashing (spec §1) ----------

/// Canonical serialisation: sorted object keys, no
/// insignificant whitespace. Numbers print through
/// serde_json's correctly-rounded writer.
pub fn canonical_json(value: &Value) -> String {
    let mut out = String::new();
    write_value(value, &mut out);
    out
}

fn write_value(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&n.to_string()),
        Value::String(s) => {
            out.push_str(&serde_json::to_string(s).expect("string serialisation cannot fail"));
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_value(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (i, key) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(key).expect("key serialisation cannot fail"));
                out.push(':');
                write_value(&map[*key], out);
            }
            out.push('}');
        }
    }
}

/// Lowercase hex SHA-256 of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

// ---------- shared shapes ----------

fn default_t() -> [f64; 3] {
    [0.0, 0.0, 0.0]
}
fn default_r() -> [f64; 4] {
    [0.0, 0.0, 0.0, 1.0]
}
fn default_s() -> [f64; 3] {
    [1.0, 1.0, 1.0]
}

/// A TRS transform; omitted parts default to identity parts.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transform {
    #[serde(default = "default_t")]
    pub t: [f64; 3],
    #[serde(default = "default_r")]
    pub r: [f64; 4],
    #[serde(default = "default_s")]
    pub s: [f64; 3],
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            t: default_t(),
            r: default_r(),
            s: default_s(),
        }
    }
}

impl Transform {
    pub fn to_mat4(self) -> Mat4 {
        Mat4::from_trs(
            Vec3::new(self.t[0], self.t[1], self.t[2]),
            Quat::new(self.r[0], self.r[1], self.r[2], self.r[3]),
            Vec3::new(self.s[0], self.s[1], self.s[2]),
        )
    }

    pub fn from_trs(t: Vec3, r: Quat, s: Vec3) -> Self {
        Self {
            t: [t.x, t.y, t.z],
            r: [r.x, r.y, r.z, r.w],
            s: [s.x, s.y, s.z],
        }
    }

    fn check_finite(&self, what: &str) -> Game3dResult<()> {
        let ok = self
            .t
            .iter()
            .chain(self.r.iter())
            .chain(self.s.iter())
            .all(|v| v.is_finite());
        if ok {
            Ok(())
        } else {
            err("LG3-307", format!("{what}: non-finite transform value"))
        }
    }
}

/// Surface material (renderer-facing; the sim carries it to
/// the render bridge unchanged).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Material {
    pub albedo: [f64; 3],
    pub roughness: f64,
    pub emission: [f64; 3],
    pub emission_strength: f64,
    /// Toon/illustrated finish binding (E4); absent keeps the
    /// material on the legacy continuous shading path.
    #[serde(default)]
    pub toon: Option<ToonFinish>,
}

/// The toon finish configuration as data: the same band
/// fields `lumen-factory`'s `ToonConfig` authors (3-band
/// ramp thresholds, shadow/highlight tints, rim strength),
/// carried here in the game3d spec's own shape so the
/// game3d raster consumes it. Tints are linear `[r, g, b]`
/// multipliers in `[0, 1]`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToonFinish {
    pub ramp_low: f64,
    pub ramp_high: f64,
    pub shadow_tint: [f64; 3],
    pub highlight_tint: [f64; 3],
    pub rim_strength: f64,
}

impl ToonFinish {
    fn check(&self, what: &str) -> Game3dResult<()> {
        let unit = |v: f64| v.is_finite() && (0.0..=1.0).contains(&v);
        let ok = unit(self.ramp_low)
            && unit(self.ramp_high)
            && self.ramp_low < self.ramp_high
            && unit(self.rim_strength)
            && self.shadow_tint.iter().all(|&v| unit(v))
            && self.highlight_tint.iter().all(|&v| unit(v));
        if ok {
            Ok(())
        } else {
            err(
                "LG3-307",
                format!("{what}: toon finish values outside their bands"),
            )
        }
    }
}

impl Material {
    fn check_finite(&self, what: &str) -> Game3dResult<()> {
        let ok = self
            .albedo
            .iter()
            .chain(self.emission.iter())
            .all(|v| v.is_finite())
            && self.roughness.is_finite()
            && self.emission_strength.is_finite();
        if !ok {
            return err("LG3-307", format!("{what}: non-finite material value"));
        }
        match &self.toon {
            Some(toon) => toon.check(what),
            None => Ok(()),
        }
    }
}

/// Static or dynamic geometry: an axis-aligned box centred on
/// the transform, or a named mesh from a GLB source
/// (`"<source>#<mesh-name>"`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Geometry {
    #[serde(rename = "box")]
    Box([f64; 3]),
    #[serde(rename = "mesh")]
    Mesh(String),
}

/// A collider shape, in the owning entity's local space.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Shape {
    #[serde(rename = "aabb")]
    Aabb { min: [f64; 3], max: [f64; 3] },
    #[serde(rename = "sphere")]
    Sphere { c: [f64; 3], r: f64 },
}

impl Shape {
    fn check(&self, what: &str) -> Game3dResult<()> {
        match self {
            Shape::Aabb { min, max } => {
                if !(min.iter().chain(max.iter()).all(|v| v.is_finite())) {
                    return err("LG3-307", format!("{what}: non-finite aabb"));
                }
                if min[0] > max[0] || min[1] > max[1] || min[2] > max[2] {
                    return err("LG3-307", format!("{what}: aabb min exceeds max"));
                }
                Ok(())
            }
            Shape::Sphere { c, r } => {
                if !c.iter().all(|v| v.is_finite()) || !r.is_finite() || *r <= 0.0 {
                    return err("LG3-307", format!("{what}: bad sphere"));
                }
                Ok(())
            }
        }
    }

    /// The shape's local AABB (a sphere's is its bounding box;
    /// movement resolution works on AABBs — see crate docs).
    pub fn local_aabb(&self) -> crate::math::Aabb {
        match self {
            Shape::Aabb { min, max } => crate::math::Aabb::new(
                Vec3::new(min[0], min[1], min[2]),
                Vec3::new(max[0], max[1], max[2]),
            ),
            Shape::Sphere { c, r } => crate::math::Aabb::new(
                Vec3::new(c[0] - r, c[1] - r, c[2] - r),
                Vec3::new(c[0] + r, c[1] + r, c[2] + r),
            ),
        }
    }
}

// ---------- scene ----------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Light {
    pub dir: [f64; 3],
    pub energy: f64,
}

fn default_gravity() -> f64 {
    -18.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorldCfg {
    pub background: [f64; 3],
    pub sun: Light,
    pub fill: Light,
    #[serde(default = "default_gravity")]
    pub gravity: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PieceCollider {
    #[serde(rename = "box")]
    Box,
    #[serde(rename = "none")]
    None,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Piece {
    pub name: String,
    pub geometry: Geometry,
    #[serde(default)]
    pub transform: Transform,
    pub material: Material,
    pub collider: PieceCollider,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ColliderMode {
    #[serde(rename = "static")]
    Static,
    #[serde(rename = "dynamic")]
    Dynamic,
    #[serde(rename = "hitbox")]
    Hitbox,
    #[serde(rename = "hurtbox")]
    Hurtbox,
    #[serde(rename = "trigger")]
    Trigger,
}

/// The closed component set (spec §2). An unknown `type`
/// refuses at parse.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", deny_unknown_fields)]
pub enum Component {
    #[serde(rename = "skinned_actor")]
    SkinnedActor { model: String, anim: String },
    #[serde(rename = "mesh")]
    Mesh {
        geometry: Geometry,
        material: Material,
    },
    #[serde(rename = "collider")]
    Collider { shape: Shape, mode: ColliderMode },
    #[serde(rename = "behaviour")]
    Behaviour { profile: String },
    #[serde(rename = "save_point")]
    SavePoint,
    #[serde(rename = "player")]
    Player,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entity {
    pub id: String,
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub transform: Transform,
    #[serde(default)]
    pub components: Vec<Component>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spawn {
    pub id: String,
    #[serde(default)]
    pub transform: Transform,
}

/// The scene's starting camera (spec §2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", deny_unknown_fields)]
pub enum CameraCfg {
    #[serde(rename = "follow")]
    Follow {
        target: String,
        offset: [f64; 3],
        look_offset: [f64; 3],
        lerp: f64,
        #[serde(default)]
        fov_y_deg: Option<f64>,
    },
    #[serde(rename = "fixed")]
    Fixed {
        pos: [f64; 3],
        look_at: [f64; 3],
        #[serde(default)]
        fov_y_deg: Option<f64>,
    },
}

impl CameraCfg {
    pub fn fov_y_deg(&self) -> f64 {
        match self {
            CameraCfg::Follow { fov_y_deg, .. } | CameraCfg::Fixed { fov_y_deg, .. } => {
                fov_y_deg.unwrap_or(50.0)
            }
        }
    }
}

fn d_speed() -> f64 {
    3.4
}
fn d_dash_speed() -> f64 {
    9.0
}
fn d_dash_ticks() -> u64 {
    12
}
fn d_jump_speed() -> f64 {
    6.5
}

/// The scene's player tuning (spec §6 step 1), with the
/// spec's defaults.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlayerCfg {
    #[serde(default = "d_speed")]
    pub speed: f64,
    #[serde(default = "d_dash_speed")]
    pub dash_speed: f64,
    #[serde(default = "d_dash_ticks")]
    pub dash_ticks: u64,
    #[serde(default = "d_jump_speed")]
    pub jump_speed: f64,
}

impl Default for PlayerCfg {
    fn default() -> Self {
        Self {
            speed: d_speed(),
            dash_speed: d_dash_speed(),
            dash_ticks: d_dash_ticks(),
            jump_speed: d_jump_speed(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneDoc {
    pub format: String,
    pub kind: String,
    pub id: String,
    pub world: WorldCfg,
    #[serde(default)]
    pub pieces: Vec<Piece>,
    #[serde(default)]
    pub entities: Vec<Entity>,
    #[serde(default)]
    pub spawns: Vec<Spawn>,
    pub camera: CameraCfg,
    #[serde(default)]
    pub player: PlayerCfg,
}

// ---------- anim ----------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClipRef {
    pub source: String,
    #[serde(default)]
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Segment {
    pub name: String,
    pub clip: String,
    pub from: u64,
    pub to: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnimState {
    pub name: String,
    #[serde(default)]
    pub clip: Option<String>,
    #[serde(default)]
    pub segments: Option<String>,
    #[serde(rename = "loop", default)]
    pub is_loop: bool,
    /// The staging bound to this state (spec §6 step 1:
    /// the anim document binds a staging to a state; the
    /// staging starts when an actor enters the state).
    #[serde(default)]
    pub staging: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnimTransition {
    pub from: String,
    pub to: String,
    pub on: String,
}

fn default_blend() -> u64 {
    6
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnimDoc {
    pub format: String,
    pub kind: String,
    pub id: String,
    #[serde(default)]
    pub clips: BTreeMap<String, ClipRef>,
    #[serde(default)]
    pub segments: BTreeMap<String, Vec<Segment>>,
    pub states: Vec<AnimState>,
    #[serde(default)]
    pub transitions: Vec<AnimTransition>,
    pub initial: String,
    #[serde(default = "default_blend")]
    pub blend_ticks: u64,
}

// ---------- profile ----------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MoveCfg {
    pub toward: String,
    pub speed: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileState {
    pub name: String,
    #[serde(default)]
    pub anim: Option<String>,
    #[serde(rename = "move", default)]
    pub movement: Option<MoveCfg>,
    #[serde(default)]
    pub staging: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileTransition {
    pub from: String,
    pub to: String,
    pub on: String,
}

fn default_hp() -> i64 {
    30
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileDoc {
    pub format: String,
    pub kind: String,
    pub id: String,
    pub states: Vec<ProfileState>,
    #[serde(default)]
    pub transitions: Vec<ProfileTransition>,
    pub initial: String,
    #[serde(default = "default_hp")]
    pub hp: i64,
}

// ---------- staging ----------

/// A camera key's look target: an entity id (`"self"` = the
/// staging's binding actor) or a literal point.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum LookTarget {
    Entity(String),
    Point([f64; 3]),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CamKey {
    pub tick: u64,
    pub pos: [f64; 3],
    pub look_at: LookTarget,
}

/// One staging step. Fields are verb-specific; `validate`
/// enforces the per-verb required/allowed sets by name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub at: u64,
    #[serde(rename = "do")]
    pub verb: String,
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub collider: Option<String>,
    #[serde(default)]
    pub damage: Option<i64>,
    #[serde(default)]
    pub keys: Option<Vec<CamKey>>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub ticks: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StagingDoc {
    pub format: String,
    pub kind: String,
    pub id: String,
    pub duration_ticks: u64,
    #[serde(default)]
    pub steps: Vec<Step>,
}

/// A game flag value (spec §7): bool or int.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FlagVal {
    Bool(bool),
    Int(i64),
}

impl FlagVal {
    /// Whether the flag counts as set for `cond:flag` /
    /// `flag:` conditions: `true`, or a non-zero int.
    pub fn is_set(&self) -> bool {
        match self {
            FlagVal::Bool(b) => *b,
            FlagVal::Int(i) => *i != 0,
        }
    }
}

// ---------- conditions (closed sets, parsed once) ----------

/// An anim transition condition (spec §3).
#[derive(Debug, Clone, PartialEq)]
pub enum AnimCond {
    Trigger(String),
    End,
    SpeedGt(f64),
    SpeedLe(f64),
    Flag(String),
    NoFlag(String),
}

pub fn parse_anim_cond(text: &str) -> Game3dResult<AnimCond> {
    let bad = || crate::Game3dError::new("LG3-306", format!("unknown anim condition `{text}`"));
    if text == "end" {
        return Ok(AnimCond::End);
    }
    let mut parts = text.splitn(2, ':');
    match (parts.next(), parts.next()) {
        (Some("trigger"), Some(name)) if valid_id(name) => Ok(AnimCond::Trigger(name.to_string())),
        (Some("cond"), Some(rest)) => {
            let mut inner = rest.splitn(2, ':');
            match (inner.next(), inner.next()) {
                (Some("speed_gt"), Some(v)) => {
                    v.parse::<f64>().map(AnimCond::SpeedGt).map_err(|_| bad())
                }
                (Some("speed_le"), Some(v)) => {
                    v.parse::<f64>().map(AnimCond::SpeedLe).map_err(|_| bad())
                }
                (Some("flag"), Some(name)) if valid_id(name) => {
                    Ok(AnimCond::Flag(name.to_string()))
                }
                (Some("noflag"), Some(name)) if valid_id(name) => {
                    Ok(AnimCond::NoFlag(name.to_string()))
                }
                _ => Err(bad()),
            }
        }
        _ => Err(bad()),
    }
}

/// A profile transition condition (spec §4).
#[derive(Debug, Clone, PartialEq)]
pub enum ProfileCond {
    DistLt(f64),
    DistGt(f64),
    Timer(u64),
    AnimEnd,
    HitTaken,
    HpLe(i64),
    HpGt(i64),
    Flag(String),
    NoFlag(String),
}

pub fn parse_profile_cond(text: &str) -> Game3dResult<ProfileCond> {
    let bad = || crate::Game3dError::new("LG3-306", format!("unknown profile condition `{text}`"));
    match text {
        "anim_end" => return Ok(ProfileCond::AnimEnd),
        "hit_taken" => return Ok(ProfileCond::HitTaken),
        _ => {}
    }
    let mut parts = text.splitn(2, ':');
    match (parts.next(), parts.next()) {
        (Some("dist_lt"), Some(v)) => v.parse::<f64>().map(ProfileCond::DistLt).map_err(|_| bad()),
        (Some("dist_gt"), Some(v)) => v.parse::<f64>().map(ProfileCond::DistGt).map_err(|_| bad()),
        (Some("timer"), Some(v)) => v.parse::<u64>().map(ProfileCond::Timer).map_err(|_| bad()),
        (Some("hp_le"), Some(v)) => v.parse::<i64>().map(ProfileCond::HpLe).map_err(|_| bad()),
        (Some("hp_gt"), Some(v)) => v.parse::<i64>().map(ProfileCond::HpGt).map_err(|_| bad()),
        (Some("flag"), Some(name)) if valid_id(name) => Ok(ProfileCond::Flag(name.to_string())),
        (Some("noflag"), Some(name)) if valid_id(name) => Ok(ProfileCond::NoFlag(name.to_string())),
        _ => Err(bad()),
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_ID_BYTES
}

fn check_id(id: &str, what: &str) -> Game3dResult<()> {
    if valid_id(id) {
        Ok(())
    } else {
        err(
            "LG3-307",
            format!("{what}: id is empty or over {MAX_ID_BYTES} bytes"),
        )
    }
}

// ---------- parsing ----------

fn parse_typed<T: for<'de> Deserialize<'de>>(text: &str, kind: &str) -> Game3dResult<T> {
    if text.len() > MAX_DOC_BYTES {
        return err("LG3-303", format!("{kind} document exceeds the byte bound"));
    }
    serde_json::from_str(text).map_err(|e| {
        crate::Game3dError::new(
            "LG3-302",
            format!("{kind} document does not match the game3d/1 shape: {e}"),
        )
    })
}

fn check_header(format: &str, kind: &str, want: &str) -> Game3dResult<()> {
    if format != FORMAT {
        return err(
            "LG3-301",
            format!("format token is `{format}`, not `{FORMAT}`"),
        );
    }
    if kind != want {
        return err("LG3-301", format!("kind is `{kind}`, not `{want}`"));
    }
    Ok(())
}

pub fn parse_scene(text: &str) -> Game3dResult<SceneDoc> {
    let doc: SceneDoc = parse_typed(text, "scene")?;
    check_header(&doc.format, &doc.kind, "scene")?;
    doc.validate()?;
    Ok(doc)
}

pub fn parse_anim(text: &str) -> Game3dResult<AnimDoc> {
    let doc: AnimDoc = parse_typed(text, "anim")?;
    check_header(&doc.format, &doc.kind, "anim")?;
    doc.validate()?;
    Ok(doc)
}

pub fn parse_profile(text: &str) -> Game3dResult<ProfileDoc> {
    let doc: ProfileDoc = parse_typed(text, "profile")?;
    check_header(&doc.format, &doc.kind, "profile")?;
    doc.validate()?;
    Ok(doc)
}

pub fn parse_staging(text: &str) -> Game3dResult<StagingDoc> {
    let doc: StagingDoc = parse_typed(text, "staging")?;
    check_header(&doc.format, &doc.kind, "staging")?;
    doc.validate()?;
    Ok(doc)
}

// ---------- validation ----------

impl SceneDoc {
    /// The index of the entity with `id`, if present.
    pub fn entity_index(&self, id: &str) -> Option<usize> {
        self.entities.iter().position(|e| e.id == id)
    }

    pub fn validate(&self) -> Game3dResult<()> {
        check_id(&self.id, "scene")?;
        if self.entities.len() > MAX_ENTITIES {
            return err("LG3-303", "scene entity count exceeds the bound");
        }
        if self.pieces.len() > MAX_PIECES {
            return err("LG3-303", "scene piece count exceeds the bound");
        }
        if !self.world.gravity.is_finite()
            || !self.world.background.iter().all(|v| v.is_finite())
            || !self.world.sun.dir.iter().all(|v| v.is_finite())
            || !self.world.fill.dir.iter().all(|v| v.is_finite())
            || !self.world.sun.energy.is_finite()
            || !self.world.fill.energy.is_finite()
        {
            return err("LG3-307", "scene world values must be finite");
        }
        let mut piece_names = BTreeSet::new();
        for piece in &self.pieces {
            check_id(&piece.name, "piece")?;
            if !piece_names.insert(piece.name.clone()) {
                return err("LG3-304", format!("duplicate piece name `{}`", piece.name));
            }
            piece.transform.check_finite("piece")?;
            piece.material.check_finite("piece")?;
            match &piece.geometry {
                Geometry::Box(size) => {
                    if !size.iter().all(|v| v.is_finite() && *v > 0.0) {
                        return err("LG3-307", "box geometry sizes must be positive and finite");
                    }
                }
                Geometry::Mesh(src) => check_mesh_ref(src)?,
            }
        }
        let mut ids = BTreeSet::new();
        let mut players = 0usize;
        for entity in &self.entities {
            check_id(&entity.id, "entity")?;
            if !ids.insert(entity.id.clone()) {
                return err("LG3-304", format!("duplicate entity id `{}`", entity.id));
            }
            entity.transform.check_finite("entity")?;
            for component in &entity.components {
                match component {
                    Component::Player => players += 1,
                    Component::Collider { shape, .. } => shape.check("collider")?,
                    Component::Mesh { geometry, material } => {
                        material.check_finite("mesh component")?;
                        if let Geometry::Mesh(src) = geometry {
                            check_mesh_ref(src)?;
                        }
                        if let Geometry::Box(size) = geometry
                            && !size.iter().all(|v| v.is_finite() && *v > 0.0)
                        {
                            return err("LG3-307", "box geometry sizes must be positive");
                        }
                    }
                    Component::SkinnedActor { model, anim } => {
                        check_id(model, "skinned_actor model")?;
                        check_id(anim, "skinned_actor anim")?;
                    }
                    Component::Behaviour { profile } => check_id(profile, "behaviour profile")?,
                    Component::SavePoint => {}
                }
            }
        }
        if players != 1 {
            return err(
                "LG3-308",
                format!("scene must carry exactly one player component, found {players}"),
            );
        }
        // Parent integrity: existence, depth, acyclicity.
        for entity in &self.entities {
            let mut depth = 0usize;
            let mut cursor = entity;
            let mut seen = BTreeSet::new();
            while let Some(parent_id) = &cursor.parent {
                if !seen.insert(parent_id.clone()) {
                    return err(
                        "LG3-307",
                        format!("entity parent chain cycles at `{parent_id}`"),
                    );
                }
                depth += 1;
                if depth > MAX_PARENT_DEPTH {
                    return err("LG3-307", "entity parent chain exceeds the depth bound");
                }
                cursor = self
                    .entities
                    .iter()
                    .find(|e| &e.id == parent_id)
                    .ok_or_else(|| {
                        crate::Game3dError::new(
                            "LG3-305",
                            format!("entity `{}` names missing parent `{parent_id}`", entity.id),
                        )
                    })?;
            }
        }
        let mut spawn_ids = BTreeSet::new();
        for spawn in &self.spawns {
            check_id(&spawn.id, "spawn")?;
            if !spawn_ids.insert(spawn.id.clone()) {
                return err("LG3-304", format!("duplicate spawn id `{}`", spawn.id));
            }
            spawn.transform.check_finite("spawn")?;
        }
        match &self.camera {
            CameraCfg::Follow {
                target,
                offset,
                look_offset,
                lerp,
                fov_y_deg,
            } => {
                if self.entity_index(target).is_none() {
                    return err(
                        "LG3-305",
                        format!("camera target `{target}` is not an entity"),
                    );
                }
                if !offset
                    .iter()
                    .chain(look_offset.iter())
                    .all(|v| v.is_finite())
                {
                    return err("LG3-307", "camera offsets must be finite");
                }
                if !(*lerp > 0.0 && *lerp <= 1.0) {
                    return err("LG3-307", "camera lerp must be in (0, 1]");
                }
                check_fov(*fov_y_deg)?;
            }
            CameraCfg::Fixed {
                pos,
                look_at,
                fov_y_deg,
            } => {
                if !pos.iter().chain(look_at.iter()).all(|v| v.is_finite()) {
                    return err("LG3-307", "fixed camera values must be finite");
                }
                check_fov(*fov_y_deg)?;
            }
        }
        let p = &self.player;
        if !(p.speed > 0.0 && p.speed.is_finite())
            || !(p.dash_speed > 0.0 && p.dash_speed.is_finite())
            || !(p.jump_speed > 0.0 && p.jump_speed.is_finite())
            || p.dash_ticks == 0
        {
            return err("LG3-307", "player tuning values must be positive");
        }
        Ok(())
    }
}

fn check_fov(fov: Option<f64>) -> Game3dResult<()> {
    match fov {
        Some(v) if !(v > 0.0 && v < 180.0) => err("LG3-307", "fov_y_deg must be in (0, 180)"),
        _ => Ok(()),
    }
}

fn check_mesh_ref(src: &str) -> Game3dResult<()> {
    match src.split_once('#') {
        Some((path, name)) if !path.is_empty() && !name.is_empty() => Ok(()),
        _ => err(
            "LG3-307",
            format!("mesh geometry `{src}` is not of the form <source>#<mesh-name>"),
        ),
    }
}

impl AnimDoc {
    pub fn state(&self, name: &str) -> Option<&AnimState> {
        self.states.iter().find(|s| s.name == name)
    }

    pub fn validate(&self) -> Game3dResult<()> {
        check_id(&self.id, "anim")?;
        if self.states.len() > MAX_DOC_STATES {
            return err("LG3-303", "anim state count exceeds the bound");
        }
        let mut names = BTreeSet::new();
        for state in &self.states {
            check_id(&state.name, "anim state")?;
            if !names.insert(state.name.clone()) {
                return err("LG3-304", format!("duplicate anim state `{}`", state.name));
            }
            match (&state.clip, &state.segments) {
                (Some(clip), None) => {
                    if !self.clips.contains_key(clip) {
                        return err(
                            "LG3-305",
                            format!("anim state `{}` names missing clip `{clip}`", state.name),
                        );
                    }
                }
                (None, Some(chain)) => {
                    if !self.segments.contains_key(chain) {
                        return err(
                            "LG3-305",
                            format!(
                                "anim state `{}` names missing segments `{chain}`",
                                state.name
                            ),
                        );
                    }
                }
                _ => {
                    return err(
                        "LG3-307",
                        format!(
                            "anim state `{}` must name exactly one of clip / segments",
                            state.name
                        ),
                    );
                }
            }
        }
        if !names.contains(&self.initial) {
            return err(
                "LG3-305",
                format!("anim initial state `{}` does not exist", self.initial),
            );
        }
        for (clip_id, clip_ref) in &self.clips {
            check_id(clip_id, "clip")?;
            check_id(&clip_ref.source, "clip source")?;
        }
        for (chain_name, chain) in &self.segments {
            check_id(chain_name, "segment chain")?;
            if chain.is_empty() {
                return err("LG3-307", format!("segment chain `{chain_name}` is empty"));
            }
            let mut seg_names = BTreeSet::new();
            for segment in chain {
                check_id(&segment.name, "segment")?;
                if !seg_names.insert(segment.name.clone()) {
                    return err("LG3-304", format!("duplicate segment `{}`", segment.name));
                }
                if !self.clips.contains_key(&segment.clip) {
                    return err(
                        "LG3-305",
                        format!("segment names missing clip `{}`", segment.clip),
                    );
                }
                if segment.to <= segment.from {
                    return err("LG3-307", "segment `to` must exceed `from`");
                }
            }
        }
        for transition in &self.transitions {
            if transition.from != "*" && !names.contains(&transition.from) {
                return err(
                    "LG3-305",
                    format!("anim transition from missing state `{}`", transition.from),
                );
            }
            if !names.contains(&transition.to) {
                return err(
                    "LG3-305",
                    format!("anim transition to missing state `{}`", transition.to),
                );
            }
            parse_anim_cond(&transition.on)?;
        }
        Ok(())
    }
}

impl ProfileDoc {
    pub fn state(&self, name: &str) -> Option<&ProfileState> {
        self.states.iter().find(|s| s.name == name)
    }

    pub fn validate(&self) -> Game3dResult<()> {
        check_id(&self.id, "profile")?;
        if self.states.len() > MAX_DOC_STATES {
            return err("LG3-303", "profile state count exceeds the bound");
        }
        let mut names = BTreeSet::new();
        for state in &self.states {
            check_id(&state.name, "profile state")?;
            if !names.insert(state.name.clone()) {
                return err(
                    "LG3-304",
                    format!("duplicate profile state `{}`", state.name),
                );
            }
            if let Some(movement) = &state.movement {
                if !(movement.speed > 0.0 && movement.speed.is_finite()) {
                    return err("LG3-307", "profile move speed must be positive and finite");
                }
                check_id(&movement.toward, "profile move target")?;
            }
        }
        if !names.contains(&self.initial) {
            return err(
                "LG3-305",
                format!("profile initial state `{}` does not exist", self.initial),
            );
        }
        for transition in &self.transitions {
            if transition.from != "*" && !names.contains(&transition.from) {
                return err(
                    "LG3-305",
                    format!(
                        "profile transition from missing state `{}`",
                        transition.from
                    ),
                );
            }
            if !names.contains(&transition.to) {
                return err(
                    "LG3-305",
                    format!("profile transition to missing state `{}`", transition.to),
                );
            }
            parse_profile_cond(&transition.on)?;
        }
        if self.hp < 0 {
            return err("LG3-307", "profile hp must not be negative");
        }
        Ok(())
    }
}

impl StagingDoc {
    pub fn validate(&self) -> Game3dResult<()> {
        check_id(&self.id, "staging")?;
        if self.steps.len() > MAX_STAGING_STEPS {
            return err("LG3-303", "staging step count exceeds the bound");
        }
        if self.duration_ticks == 0 {
            return err("LG3-307", "staging duration_ticks must be positive");
        }
        for step in &self.steps {
            if step.at >= self.duration_ticks {
                return err(
                    "LG3-307",
                    format!("staging step at {} is outside the duration", step.at),
                );
            }
            validate_step(step)?;
        }
        Ok(())
    }
}

fn validate_step(step: &Step) -> Game3dResult<()> {
    // (required fields, allowed fields) per verb — the closed
    // verb set of spec §5.
    let (required, allowed): (&[&str], &[&str]) = match step.verb.as_str() {
        "play" => (&["target", "state"], &["target", "state"]),
        "hitbox_on" => (&["target", "collider"], &["target", "collider", "damage"]),
        "hitbox_off" => (&["target", "collider"], &["target", "collider"]),
        "camera" => (&["keys"], &["keys"]),
        "spawn" | "despawn" => (&["target"], &["target"]),
        "event" | "flag" | "unflag" => (&["name"], &["name"]),
        "hitstop" => (&["ticks"], &["ticks"]),
        other => {
            return err("LG3-306", format!("unknown staging verb `{other}`"));
        }
    };
    let present: &[(&str, bool)] = &[
        ("target", step.target.is_some()),
        ("state", step.state.is_some()),
        ("collider", step.collider.is_some()),
        ("damage", step.damage.is_some()),
        ("keys", step.keys.is_some()),
        ("name", step.name.is_some()),
        ("ticks", step.ticks.is_some()),
    ];
    for (field, is_present) in present {
        if *is_present && !allowed.contains(field) {
            return err(
                "LG3-302",
                format!("staging verb `{}` does not take field `{field}`", step.verb),
            );
        }
        if required.contains(field) && !is_present {
            return err(
                "LG3-302",
                format!("staging verb `{}` requires field `{field}`", step.verb),
            );
        }
    }
    if let Some(keys) = &step.keys {
        if keys.is_empty() {
            return err("LG3-307", "camera step keys must not be empty");
        }
        for pair in keys.windows(2) {
            if pair[1].tick <= pair[0].tick {
                return err("LG3-307", "camera key ticks must increase");
            }
        }
        for key in keys {
            if !key.pos.iter().all(|v| v.is_finite()) {
                return err("LG3-307", "camera key pos must be finite");
            }
            if let LookTarget::Point(p) = &key.look_at
                && !p.iter().all(|v| v.is_finite())
            {
                return err("LG3-307", "camera key look_at must be finite");
            }
        }
    }
    if let Some(damage) = step.damage
        && damage < 0
    {
        return err("LG3-307", "hitbox damage must not be negative");
    }
    Ok(())
}
