//! The `lumen-plastic/1` document model: a bone-skinned 2D mesh
//! puppet over a paint/raster document.
//!
//! A puppet is data, authored two ways at parity (the estate's
//! dual-usability doctrine): as exact values through this crate's
//! code surface, and by hand through the `lumen-plastic-editor`
//! command surface, which mutates this same model only through
//! named commands. Both paths produce the same document, and the
//! document freezes under the estate canonical-form law: a
//! freeze block whose SHA-256 covers the canonical form of the
//! document without it.
//!
//! Route limits, kept true by contract: this is a flat 2D warp.
//! It carries no rotation-in-depth, no volume, and is not the
//! route for large-amplitude character performance — those stay
//! with the canonical 3D rigs and the sprite-to-3D factory. Its
//! home ground is cheap secondary life from a single drawing:
//! breathing, cloth and hair sway, facial-feature nudges,
//! seamless cut-out joints, flat illustration performances.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::canonical::{sha256_hex, to_canonical_json};

/// The format stamp. Every comparison goes through this constant.
pub const PLASTIC_FORMAT: &str = "lumen-plastic/1";

/// Maximum document size, in bytes (16 MiB).
pub const DOCUMENT_BYTES_MAX: usize = 16_777_216;
/// Maximum puppet name length, in bytes.
pub const NAME_BYTES_MAX: usize = 128;
/// Maximum source asset id length, in bytes.
pub const ASSET_ID_BYTES_MAX: usize = 256;
/// Maximum mesh vertices.
pub const VERTICES_MAX: usize = 65_536;
/// Maximum mesh triangles.
pub const TRIANGLES_MAX: usize = 131_072;
/// Maximum bones in one puppet.
pub const BONES_MAX: usize = 256;
/// Maximum keys in one animation track.
pub const KEYS_PER_TRACK_MAX: usize = 36_000;
/// Maximum absolute frame number in a track.
pub const FRAME_ABS_MAX: i64 = 36_000;
/// Maximum absolute coordinate / length magnitude.
pub const VALUE_MAGNITUDE_MAX: f64 = 1e6;
/// A vertex's skin weights must sum to 1 within this tolerance.
pub const WEIGHT_SUM_TOLERANCE: f64 = 1e-4;

/// A typed refusal. Nothing is repaired, dropped, or clamped at
/// validation time — invalid input is an error carrying the
/// format's `PLASTIC-*` code vocabulary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlasticError {
    code: &'static str,
    message: String,
}

impl PlasticError {
    pub fn new(code: &'static str, message: impl Into<String>) -> PlasticError {
        PlasticError {
            code,
            message: message.into(),
        }
    }

    pub fn code(&self) -> &'static str {
        self.code
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for PlasticError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for PlasticError {}

pub type PlasticResult<T> = Result<T, PlasticError>;

/// The paint/raster document this puppet deforms, bound by
/// content hash. The deformer never reads pixels: it deforms the
/// mesh that lies over the document's rectangle, and the binding
/// exists so a frozen puppet names exactly the document it was
/// authored against.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceBinding {
    /// Asset identifier of the source document.
    pub asset_id: String,
    /// Lowercase hex SHA-256 of the source document's bytes.
    pub sha256: String,
    /// Source document width in pixels.
    pub width: u32,
    /// Source document height in pixels.
    pub height: u32,
}

/// A triangulated mesh over the source document, in document
/// coordinates (pixels, origin top-left, y down — the paint
/// document's own space). Angles are measured in this space.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mesh {
    pub vertices: Vec<[f64; 2]>,
    pub triangles: Vec<[u32; 3]>,
}

/// One bone of the puppet skeleton. Bones are stored in
/// topological order: a bone's parent always precedes it.
///
/// The angle limits bind the *pose offset* — the animated angle
/// relative to the rest angle — not the absolute angle. The rest
/// pose (offset 0) must lie inside the limits, so a puppet at
/// rest never trips its own limits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bone {
    /// Stable, human-readable bone identifier, unique in the
    /// puppet. Part of the public surface; changes deliberately.
    pub id: String,
    /// Index of the parent bone, or null for a root bone.
    pub parent: Option<u32>,
    /// Rest-pose head position, document coordinates.
    pub rest_head: [f64; 2],
    /// Rest-pose direction of the bone, radians in document
    /// space (0 = +x, positive angles rotate +x toward +y).
    pub rest_angle: f64,
    /// Bone length in document units; strictly positive. The
    /// tail sits at `rest_head + length * (cos, sin)(rest_angle)`
    /// at rest. Length is presentational and documentary: the
    /// skinning math rotates about heads and does not stretch.
    pub length: f64,
    /// Minimum permitted pose offset, radians; `<= 0`.
    pub angle_min: f64,
    /// Maximum permitted pose offset, radians; `>= 0`.
    pub angle_max: f64,
}

/// One (bone, weight) pair of a vertex's skin weights.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeightEntry {
    pub bone: u32,
    pub weight: f64,
}

/// A vertex's skin weights: sparse (bone, weight) pairs whose
/// weights sum to 1. An empty list pins the vertex to the
/// document — it is not skinned and never displaces.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VertexWeights {
    pub entries: Vec<WeightEntry>,
}

/// One key of a bone angle track: at `frame`, the bone's pose
/// offset is `offset` radians relative to its rest angle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AngleKey {
    pub frame: i64,
    pub offset: f64,
}

/// The angle track of one bone. Keys are strictly increasing in
/// frame. Sampling: the first key's value holds before it, the
/// last key's value holds after it, linear interpolation between
/// keys — deterministic, with no hidden easing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoneTrack {
    pub bone: u32,
    pub keys: Vec<AngleKey>,
}

/// One key of the root track: at `frame`, every root bone's head
/// is translated by `offset` document units from its rest head.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RootKey {
    pub frame: i64,
    pub offset: [f64; 2],
}

/// A puppet's animation: per-bone angle tracks plus a root
/// translation track. At most one angle track per bone.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Animation {
    pub bone_tracks: Vec<BoneTrack>,
    pub root_keys: Vec<RootKey>,
}

/// The freeze block: the SHA-256 of the canonical form of the
/// document without this block.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Freeze {
    pub sha256: String,
}

/// A `lumen-plastic/1` document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Puppet {
    pub format: String,
    pub name: String,
    pub source: SourceBinding,
    pub mesh: Mesh,
    pub bones: Vec<Bone>,
    /// One entry per mesh vertex, in vertex order.
    pub weights: Vec<VertexWeights>,
    /// One rigidity value per mesh vertex, in vertex order, each
    /// in `[0, 1]`. Rigidity scales displacement: the evaluated
    /// position is `rest + (1 - rigidity) * (skinned - rest)`, so
    /// rigidity 1 pins the vertex exactly and 0 skins it fully.
    pub rigidity: Vec<f64>,
    pub animation: Animation,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub freeze: Option<Freeze>,
}

impl Puppet {
    /// A blank puppet: no mesh, no bones, empty animation. The
    /// starting point both authoring surfaces build from.
    pub fn blank(name: impl Into<String>, source: SourceBinding) -> Puppet {
        Puppet {
            format: PLASTIC_FORMAT.to_string(),
            name: name.into(),
            source,
            mesh: Mesh {
                vertices: Vec::new(),
                triangles: Vec::new(),
            },
            bones: Vec::new(),
            weights: Vec::new(),
            rigidity: Vec::new(),
            animation: Animation::default(),
            freeze: None,
        }
    }

    /// Parses a document from canonical (or any JSON) bytes and
    /// validates it. A present freeze block is verified.
    pub fn from_bytes(bytes: &[u8]) -> PlasticResult<Puppet> {
        if bytes.len() > DOCUMENT_BYTES_MAX {
            return Err(PlasticError::new(
                "PLASTIC-BOUND",
                format!(
                    "document is {} bytes, over the {DOCUMENT_BYTES_MAX} bound",
                    bytes.len()
                ),
            ));
        }
        let puppet: Puppet = serde_json::from_slice(bytes).map_err(|e| {
            PlasticError::new("PLASTIC-PARSE", format!("document does not parse: {e}"))
        })?;
        puppet.validate()?;
        if puppet.freeze.is_some() {
            puppet.verify_freeze()?;
        }
        Ok(puppet)
    }

    /// The document's canonical bytes — the form the freeze hash
    /// covers and the form frozen artefacts are stored in.
    pub fn to_canonical_bytes(&self) -> Vec<u8> {
        let value = serde_json::to_value(self).expect("puppet serializes");
        to_canonical_json(&value).into_bytes()
    }

    /// The SHA-256 the freeze block would carry: the hash of the
    /// canonical form of this document without its freeze block.
    pub fn freeze_hash(&self) -> String {
        let mut unfrozen = self.clone();
        unfrozen.freeze = None;
        sha256_hex(&unfrozen.to_canonical_bytes())
    }

    /// Freezes the document in place: validates, then sets the
    /// freeze block. Any later edit must clear the block (the
    /// editor does so on execute) — a frozen document whose
    /// contents change no longer verifies.
    pub fn freeze(&mut self) -> PlasticResult<()> {
        self.validate()?;
        let hash = self.freeze_hash();
        self.freeze = Some(Freeze { sha256: hash });
        Ok(())
    }

    /// Verifies a present freeze block against the document.
    pub fn verify_freeze(&self) -> PlasticResult<()> {
        match &self.freeze {
            None => Err(PlasticError::new(
                "PLASTIC-FREEZE-MISSING",
                "document carries no freeze block",
            )),
            Some(freeze) => {
                let actual = self.freeze_hash();
                if actual == freeze.sha256 {
                    Ok(())
                } else {
                    Err(PlasticError::new(
                        "PLASTIC-FREEZE-HASH",
                        format!(
                            "freeze hash mismatch: block claims {}, document hashes to {actual}",
                            freeze.sha256
                        ),
                    ))
                }
            }
        }
    }

    /// Full structural validation. Checks run in document order
    /// and stop at the first failure, so the reported error is
    /// deterministic. Nothing is repaired or clamped here.
    pub fn validate(&self) -> PlasticResult<()> {
        if self.format != PLASTIC_FORMAT {
            return Err(PlasticError::new(
                "PLASTIC-FORMAT",
                format!(
                    "format stamp is {:?}, expected {PLASTIC_FORMAT:?}",
                    self.format
                ),
            ));
        }
        if self.name.len() > NAME_BYTES_MAX {
            return Err(PlasticError::new(
                "PLASTIC-BOUND",
                "puppet name exceeds the byte bound",
            ));
        }
        // Source binding.
        if self.source.asset_id.len() > ASSET_ID_BYTES_MAX {
            return Err(PlasticError::new(
                "PLASTIC-BOUND",
                "source asset id exceeds the byte bound",
            ));
        }
        if self.source.width == 0 || self.source.height == 0 {
            return Err(PlasticError::new(
                "PLASTIC-SOURCE",
                "source document must have nonzero width and height",
            ));
        }
        if self.source.sha256.len() != 64
            || !self
                .source
                .sha256
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        {
            return Err(PlasticError::new(
                "PLASTIC-SOURCE",
                "source sha256 must be 64 lowercase hex characters",
            ));
        }
        // Mesh.
        if self.mesh.vertices.len() > VERTICES_MAX {
            return Err(PlasticError::new(
                "PLASTIC-BOUND",
                "mesh exceeds the vertex bound",
            ));
        }
        if self.mesh.triangles.len() > TRIANGLES_MAX {
            return Err(PlasticError::new(
                "PLASTIC-BOUND",
                "mesh exceeds the triangle bound",
            ));
        }
        for (i, v) in self.mesh.vertices.iter().enumerate() {
            check_point(*v, &format!("mesh vertex {i}"))?;
        }
        let vertex_count = self.mesh.vertices.len() as u32;
        for (i, tri) in self.mesh.triangles.iter().enumerate() {
            if tri.iter().any(|&idx| idx >= vertex_count) {
                return Err(PlasticError::new(
                    "PLASTIC-MESH-INDEX",
                    format!("triangle {i} references a vertex outside the mesh"),
                ));
            }
            if tri[0] == tri[1] || tri[1] == tri[2] || tri[0] == tri[2] {
                return Err(PlasticError::new(
                    "PLASTIC-MESH-INDEX",
                    format!("triangle {i} repeats a vertex index"),
                ));
            }
        }
        // Bones.
        if self.bones.len() > BONES_MAX {
            return Err(PlasticError::new(
                "PLASTIC-BOUND",
                "puppet exceeds the bone bound",
            ));
        }
        for (i, bone) in self.bones.iter().enumerate() {
            if bone.id.is_empty() || bone.id.len() > NAME_BYTES_MAX {
                return Err(PlasticError::new(
                    "PLASTIC-BONE-ID",
                    format!("bone {i} has an empty or over-long id"),
                ));
            }
            if self.bones[..i].iter().any(|b| b.id == bone.id) {
                return Err(PlasticError::new(
                    "PLASTIC-BONE-ID",
                    format!("bone id {:?} is duplicated", bone.id),
                ));
            }
            if let Some(parent) = bone.parent
                && (parent as usize) >= i
            {
                return Err(PlasticError::new(
                    "PLASTIC-BONE-PARENT",
                    format!(
                        "bone {i} ({:?}) names parent {parent}, which does not precede it",
                        bone.id
                    ),
                ));
            }
            check_point(bone.rest_head, &format!("bone {i} rest head"))?;
            check_scalar(bone.rest_angle, &format!("bone {i} rest angle"))?;
            if !bone.length.is_finite() || bone.length <= 0.0 || bone.length > VALUE_MAGNITUDE_MAX {
                return Err(PlasticError::new(
                    "PLASTIC-BONE-LENGTH",
                    format!(
                        "bone {i} ({:?}) length must be in (0, {VALUE_MAGNITUDE_MAX}]",
                        bone.id
                    ),
                ));
            }
            if !bone.angle_min.is_finite()
                || !bone.angle_max.is_finite()
                || bone.angle_min > bone.angle_max
                || bone.angle_min > 0.0
                || bone.angle_max < 0.0
            {
                return Err(PlasticError::new(
                    "PLASTIC-BONE-LIMITS",
                    format!(
                        "bone {i} ({:?}) limits [{}, {}] must be finite, ordered, and contain the rest offset 0",
                        bone.id, bone.angle_min, bone.angle_max
                    ),
                ));
            }
        }
        // Weights and rigidity ride in vertex order.
        if self.weights.len() != self.mesh.vertices.len() {
            return Err(PlasticError::new(
                "PLASTIC-WEIGHTS-LENGTH",
                format!(
                    "weights carry {} entries for {} vertices",
                    self.weights.len(),
                    self.mesh.vertices.len()
                ),
            ));
        }
        if self.rigidity.len() != self.mesh.vertices.len() {
            return Err(PlasticError::new(
                "PLASTIC-RIGIDITY-LENGTH",
                format!(
                    "rigidity carries {} entries for {} vertices",
                    self.rigidity.len(),
                    self.mesh.vertices.len()
                ),
            ));
        }
        for (i, vw) in self.weights.iter().enumerate() {
            let mut sum = 0.0f64;
            for (j, entry) in vw.entries.iter().enumerate() {
                if (entry.bone as usize) >= self.bones.len() {
                    return Err(PlasticError::new(
                        "PLASTIC-WEIGHT-BONE",
                        format!(
                            "vertex {i} entry {j} names bone {}, which does not exist",
                            entry.bone
                        ),
                    ));
                }
                if vw.entries[..j].iter().any(|e| e.bone == entry.bone) {
                    return Err(PlasticError::new(
                        "PLASTIC-WEIGHT-BONE",
                        format!("vertex {i} names bone {} twice", entry.bone),
                    ));
                }
                if !entry.weight.is_finite() || !(0.0..=1.0).contains(&entry.weight) {
                    return Err(PlasticError::new(
                        "PLASTIC-WEIGHT-SUM",
                        format!("vertex {i} entry {j} weight must be in [0, 1]"),
                    ));
                }
                sum += entry.weight;
            }
            if !vw.entries.is_empty() && (sum - 1.0).abs() > WEIGHT_SUM_TOLERANCE {
                return Err(PlasticError::new(
                    "PLASTIC-WEIGHT-SUM",
                    format!("vertex {i} weights sum to {sum}, not 1"),
                ));
            }
        }
        for (i, r) in self.rigidity.iter().enumerate() {
            if !r.is_finite() || !(0.0..=1.0).contains(r) {
                return Err(PlasticError::new(
                    "PLASTIC-RIGIDITY-RANGE",
                    format!("vertex {i} rigidity {r} is outside [0, 1]"),
                ));
            }
        }
        // Animation tracks.
        for track in &self.animation.bone_tracks {
            if (track.bone as usize) >= self.bones.len() {
                return Err(PlasticError::new(
                    "PLASTIC-TRACK-BONE",
                    format!(
                        "angle track names bone {}, which does not exist",
                        track.bone
                    ),
                ));
            }
            if self
                .animation
                .bone_tracks
                .iter()
                .filter(|t| t.bone == track.bone)
                .count()
                > 1
            {
                return Err(PlasticError::new(
                    "PLASTIC-TRACK-BONE",
                    format!("bone {} carries more than one angle track", track.bone),
                ));
            }
            check_keys(track.keys.iter().map(|k| (k.frame, k.offset)))?;
        }
        check_keys(
            self.animation
                .root_keys
                .iter()
                .map(|k| (k.frame, k.offset[0])),
        )?;
        for key in &self.animation.root_keys {
            check_point(key.offset, "root key offset")?;
        }
        Ok(())
    }
}

fn check_scalar(value: f64, what: &str) -> PlasticResult<()> {
    if !value.is_finite() || value.abs() > VALUE_MAGNITUDE_MAX {
        return Err(PlasticError::new(
            "PLASTIC-BOUND",
            format!("{what} must be finite and within {VALUE_MAGNITUDE_MAX}"),
        ));
    }
    Ok(())
}

fn check_point(point: [f64; 2], what: &str) -> PlasticResult<()> {
    check_scalar(point[0], what)?;
    check_scalar(point[1], what)?;
    Ok(())
}

fn check_keys(keys: impl Iterator<Item = (i64, f64)>) -> PlasticResult<()> {
    let mut previous: Option<i64> = None;
    let mut count = 0usize;
    for (frame, value) in keys {
        count += 1;
        if count > KEYS_PER_TRACK_MAX {
            return Err(PlasticError::new(
                "PLASTIC-BOUND",
                "track exceeds the key bound",
            ));
        }
        if frame.abs() > FRAME_ABS_MAX {
            return Err(PlasticError::new(
                "PLASTIC-BOUND",
                format!("key frame {frame} exceeds the frame bound"),
            ));
        }
        if !value.is_finite() {
            return Err(PlasticError::new(
                "PLASTIC-TRACK-KEYS",
                format!("key at frame {frame} carries a non-finite value"),
            ));
        }
        if let Some(prev) = previous
            && frame <= prev
        {
            return Err(PlasticError::new(
                "PLASTIC-TRACK-KEYS",
                format!("key frames must strictly increase ({prev} then {frame})"),
            ));
        }
        previous = Some(frame);
    }
    Ok(())
}

/// Builds a regular grid mesh over a rectangle: `cols` by `rows`
/// cells, vertices in row-major order (row 0 at `y`), two
/// triangles per cell with consistent winding. The deterministic
/// starting mesh both authoring surfaces offer; the triangles it
/// produces are ordinary data afterwards, editable like any
/// other.
pub fn grid_mesh(x: f64, y: f64, width: f64, height: f64, cols: u32, rows: u32) -> Mesh {
    let mut vertices = Vec::with_capacity(((cols + 1) * (rows + 1)) as usize);
    for r in 0..=rows {
        for c in 0..=cols {
            vertices.push([
                x + width * (f64::from(c) / f64::from(cols)),
                y + height * (f64::from(r) / f64::from(rows)),
            ]);
        }
    }
    let stride = cols + 1;
    let mut triangles = Vec::with_capacity((cols * rows * 2) as usize);
    for r in 0..rows {
        for c in 0..cols {
            let a = r * stride + c;
            let b = a + 1;
            let d = a + stride;
            let e = d + 1;
            triangles.push([a, b, e]);
            triangles.push([a, e, d]);
        }
    }
    Mesh {
        vertices,
        triangles,
    }
}
