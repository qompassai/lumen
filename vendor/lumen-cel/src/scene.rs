//! The cel scene: `lumen-cel-scene/1` — a posed triangle
//! mesh as plain data, plus the rig it is rendered under.
//!
//! The scene is the "3D pose of record" in document form:
//! vertices and per-vertex normals (the pose already
//! applied by whatever produced it), triangles with a
//! material index each, one key direction, an ambient
//! floor, a background, and the frame it renders into.
//! Geometry enters as data, never as code.

use serde::{Deserialize, Serialize};

use crate::cel_error::{CelResult, err};

/// The scene document's format tag.
pub const SCENE_FORMAT: &str = "lumen-cel-scene/1";

/// Largest frame axis, in pixels.
pub const FRAME_AXIS_MAX: u32 = 4096;
/// Largest frame, in pixels.
pub const FRAME_PIXELS_MAX: u64 = 16_777_216;

/// A posed mesh and its rig, as a frozen document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CelScene {
    /// Format tag: [`SCENE_FORMAT`].
    pub format: String,
    /// Register election bound into `lumen-cel-scene/1`
    /// (Phase 2, Phase 1 residual 3): REQUIRED, no default.
    /// A cel scene's register is `cel`.
    #[serde(default)]
    pub register: Option<String>,
    /// Vertex positions, world units.
    pub vertices: Vec<[f32; 3]>,
    /// Per-vertex normals (need not be unit; the renderer
    /// normalises), one per vertex.
    pub normals: Vec<[f32; 3]>,
    /// Triangles as vertex index triples, wound counter-
    /// clockwise seen from outside the surface.
    pub triangles: Vec<[u32; 3]>,
    /// Material index (into the spec's materials) per
    /// triangle, parallel to `triangles`.
    pub tri_materials: Vec<u32>,
    /// Direction TOWARD the single key light (need not be
    /// unit; the renderer normalises).
    pub key_direction: [f32; 3],
    /// Ambient floor on the raw lighting term, in
    /// [0.05, 0.20]: unlit texels read at least this raw
    /// value. The floor never acts as a second light — it
    /// raises the minimum of the one key's term.
    #[serde(default = "default_ambient_floor")]
    pub ambient_floor: f32,
    /// Background (field) colour, sRGB in [0, 1]. The
    /// census's subject is every pixel that differs from
    /// it.
    pub background: [f32; 3],
    /// The subject's height in world units — the outline
    /// width is a percentage of this.
    pub subject_height: f32,
    /// Direction from the subject TOWARD the camera (the
    /// orthographic view direction).
    #[serde(default = "default_view_direction")]
    pub view_direction: [f32; 3],
    /// Camera up hint.
    #[serde(default = "default_up")]
    pub up: [f32; 3],
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// Bounding-sphere fit margin, in [1.0, 4.0].
    #[serde(default = "default_fit_margin")]
    pub fit_margin: f32,
}

fn default_ambient_floor() -> f32 {
    0.10
}

fn default_view_direction() -> [f32; 3] {
    [0.0, 0.0, 1.0]
}

fn default_up() -> [f32; 3] {
    [0.0, 1.0, 0.0]
}

fn default_fit_margin() -> f32 {
    1.08
}

pub(crate) fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(crate) fn length(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}

pub(crate) fn normalize(a: [f32; 3]) -> [f32; 3] {
    let l = length(a);
    if l > 0.0 {
        [a[0] / l, a[1] / l, a[2] / l]
    } else {
        a
    }
}

pub(crate) fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub(crate) fn scale(a: [f32; 3], s: f32) -> [f32; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

impl CelScene {
    /// Parses a scene document from JSON text and judges
    /// it against a spec's material count.
    pub fn parse(text: &str, material_count: usize) -> CelResult<CelScene> {
        let scene: CelScene = serde_json::from_str(text)
            .map_err(|e| err("LMN-CEL-101", format!("cel scene does not parse: {e}")))?;
        scene.validate(material_count)?;
        Ok(scene)
    }

    /// The scene's bounding sphere: (centre, radius) over
    /// the vertices.
    pub fn bounding_sphere(&self) -> ([f32; 3], f32) {
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        for v in &self.vertices {
            for i in 0..3 {
                lo[i] = lo[i].min(v[i]);
                hi[i] = hi[i].max(v[i]);
            }
        }
        let centre = [
            (lo[0] + hi[0]) * 0.5,
            (lo[1] + hi[1]) * 0.5,
            (lo[2] + hi[2]) * 0.5,
        ];
        let mut radius = 0.0f32;
        for v in &self.vertices {
            radius = radius.max(length(sub(*v, centre)));
        }
        (centre, radius)
    }

    /// The scene's measured sub-light maximum over its
    /// vertices: max over vertices of
    /// `max(dot(n, key), 0)`. This is the measurement the
    /// spec's gain must have been derived from; the
    /// renderer refuses a spec that disagrees with it.
    pub fn measured_raw_max(&self) -> f32 {
        let key = normalize(self.key_direction);
        let mut max = 0.0f32;
        for n in &self.normals {
            let d = dot(normalize(*n), key);
            if d > max {
                max = d;
            }
        }
        max
    }

    /// Judges the scene's shape against the law's bounds
    /// and a spec's material count.
    pub fn validate(&self, material_count: usize) -> CelResult<()> {
        if self.format != SCENE_FORMAT {
            return Err(err(
                "LMN-CEL-101",
                format!("format {:?} is not {SCENE_FORMAT:?}", self.format),
            ));
        }
        match self.register.as_deref() {
            None => {
                return Err(err(
                    "LMN-CEL-111",
                    "MissingRegister: key \"register\" is absent: register election is required in lumen-cel-scene/1, with no default and no silent fallback (register law SS2.1 rule 1)"
                        .to_string(),
                ));
            }
            Some("cel") => {}
            Some(other) => {
                return Err(err(
                    "LMN-CEL-111",
                    format!(
                        "SceneRegisterMismatch: register {other:?} in a lumen-cel-scene/1 document: the cel scene layer carries the cel register only (register law SS2.3)"
                    ),
                ));
            }
        }
        if self.vertices.is_empty() || self.normals.len() != self.vertices.len() {
            return Err(err(
                "LMN-CEL-102",
                format!(
                    "{} vertices against {} normals (want equal, non-empty)",
                    self.vertices.len(),
                    self.normals.len()
                ),
            ));
        }
        if self.tri_materials.len() != self.triangles.len() || self.triangles.is_empty() {
            return Err(err(
                "LMN-CEL-103",
                format!(
                    "{} triangles against {} material indices (want equal, non-empty)",
                    self.triangles.len(),
                    self.tri_materials.len()
                ),
            ));
        }
        let nv = self.vertices.len() as u32;
        for (i, t) in self.triangles.iter().enumerate() {
            if t.iter().any(|&ix| ix >= nv) {
                return Err(err(
                    "LMN-CEL-104",
                    format!("triangle {i} {t:?} indexes past {nv} vertices"),
                ));
            }
        }
        for (i, &m) in self.tri_materials.iter().enumerate() {
            if usize::try_from(m).unwrap_or(usize::MAX) >= material_count {
                return Err(err(
                    "LMN-CEL-105",
                    format!("triangle {i} names material {m}, outside the spec's {material_count}"),
                ));
            }
        }
        for (i, v) in self.vertices.iter().enumerate() {
            if v.iter().any(|c| !c.is_finite()) {
                return Err(err(
                    "LMN-CEL-106",
                    format!("vertex {i} {v:?} is not finite"),
                ));
            }
        }
        for (i, n) in self.normals.iter().enumerate() {
            if n.iter().any(|c| !c.is_finite()) || dot(*n, *n) < 1e-12 {
                return Err(err(
                    "LMN-CEL-106",
                    format!("normal {i} {n:?} is zero-length or not finite"),
                ));
            }
        }
        if dot(self.key_direction, self.key_direction) < 1e-12 {
            return Err(err("LMN-CEL-107", "key direction is zero-length"));
        }
        if dot(self.view_direction, self.view_direction) < 1e-12 {
            return Err(err("LMN-CEL-107", "view direction is zero-length"));
        }
        if length(cross(self.up, self.view_direction)) < 1e-6 {
            return Err(err(
                "LMN-CEL-107",
                "up hint is parallel to the view direction — no camera basis exists",
            ));
        }
        if !self.ambient_floor.is_finite() || self.ambient_floor < 0.05 || self.ambient_floor > 0.20
        {
            return Err(err(
                "LMN-CEL-108",
                format!(
                    "ambient floor {} is outside the law's [0.05, 0.20]",
                    self.ambient_floor
                ),
            ));
        }
        if self.width == 0
            || self.height == 0
            || self.width > FRAME_AXIS_MAX
            || self.height > FRAME_AXIS_MAX
            || u64::from(self.width) * u64::from(self.height) > FRAME_PIXELS_MAX
        {
            return Err(err(
                "LMN-CEL-109",
                format!(
                    "frame {}x{} is outside the bounds (axis <= {FRAME_AXIS_MAX}, pixels <= {FRAME_PIXELS_MAX})",
                    self.width, self.height
                ),
            ));
        }
        if !self.subject_height.is_finite() || self.subject_height <= 0.0 {
            return Err(err(
                "LMN-CEL-110",
                format!("subject height {} is not positive", self.subject_height),
            ));
        }
        if self
            .background
            .iter()
            .any(|c| !c.is_finite() || *c < 0.0 || *c > 1.0)
        {
            return Err(err(
                "LMN-CEL-110",
                format!(
                    "background {:?} has a component outside [0, 1]",
                    self.background
                ),
            ));
        }
        if !self.fit_margin.is_finite() || self.fit_margin < 1.0 || self.fit_margin > 4.0 {
            return Err(err(
                "LMN-CEL-110",
                format!("fit margin {} is outside [1.0, 4.0]", self.fit_margin),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny_scene() -> CelScene {
        CelScene {
            format: SCENE_FORMAT.into(),
            register: Some("cel".to_string()),
            vertices: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            normals: vec![[0.0, 0.0, 1.0]; 3],
            triangles: vec![[0, 1, 2]],
            tri_materials: vec![0],
            key_direction: [0.0, 0.0, 1.0],
            ambient_floor: 0.10,
            background: [0.93, 0.94, 0.96],
            subject_height: 1.0,
            view_direction: [0.0, 0.0, 1.0],
            up: [0.0, 1.0, 0.0],
            width: 64,
            height: 64,
            fit_margin: 1.08,
        }
    }

    #[test]
    fn tiny_scene_validates_and_measures() {
        let s = tiny_scene();
        s.validate(1).expect("tiny scene is valid");
        assert_eq!(s.measured_raw_max(), 1.0);
        let (c, r) = s.bounding_sphere();
        assert!((c[0] - 0.5).abs() < 1e-6 && (c[1] - 0.5).abs() < 1e-6);
        assert!(r > 0.7 && r < 0.71);
    }

    #[test]
    fn scene_refusals_are_typed() {
        let mut s = tiny_scene();
        s.tri_materials = vec![3];
        assert_eq!(s.validate(1).unwrap_err().code, "LMN-CEL-105");

        let mut s = tiny_scene();
        s.ambient_floor = 0.30;
        assert_eq!(s.validate(1).unwrap_err().code, "LMN-CEL-108");

        let mut s = tiny_scene();
        s.normals[1] = [0.0, 0.0, 0.0];
        assert_eq!(s.validate(1).unwrap_err().code, "LMN-CEL-106");

        let mut s = tiny_scene();
        s.triangles = vec![[0, 1, 9]];
        assert_eq!(s.validate(1).unwrap_err().code, "LMN-CEL-104");
    }
}
