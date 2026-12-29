//! `decomp-spec/1` — the authored decomposition spec.
//!
//! One JSON text file per run: human-authorable, diff-able, exact.
//! Parsed with serde under a closed key set
//! (`deny_unknown_fields`); the field contract is frozen by the
//! design gate (`DESIGN-GATE.md` §3).
//!
//! A layer's `footprint` is a shape set (§3.1) or, for
//! hair-strand-class boundaries polygons cannot carry, a
//! hash-pinned raster mask (`footprint_mask`). `alpha_shapes` /
//! `alpha_mask` modulate footprint alpha the same way.
//! `import-layersplit` drafts specs whose footprints are raster
//! masks; a draft spec (`draft: true`) is authoring input only and
//! `compile` refuses it by name.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::{Error, Mask, Result, SPEC_FORMAT};

/// One shape in a shape set. Coordinates are source pixels, x right,
/// y down, origin top-left.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "shape", rename_all = "snake_case", deny_unknown_fields)]
pub enum Shape {
    Polygon {
        op: Op,
        points: Vec<[f64; 2]>,
    },
    Rect {
        op: Op,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    },
    Circle {
        op: Op,
        cx: f64,
        cy: f64,
        r: f64,
    },
}

impl Shape {
    pub fn op(&self) -> Op {
        match self {
            Shape::Polygon { op, .. } => *op,
            Shape::Rect { op, .. } => *op,
            Shape::Circle { op, .. } => *op,
        }
    }

    /// Pixel-centre coverage test.
    fn covers(&self, px: f64, py: f64) -> bool {
        match self {
            Shape::Polygon { points, .. } => point_in_polygon(px, py, points),
            Shape::Rect { x, y, w, h, .. } => px >= *x && px < x + w && py >= *y && py < y + h,
            Shape::Circle { cx, cy, r, .. } => {
                let (dx, dy) = (px - cx, py - cy);
                dx * dx + dy * dy <= r * r
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    Add,
    Subtract,
}

/// A shape set: shapes applied in order onto an empty canvas.
pub type ShapeSet = Vec<Shape>;

/// Rasterize a shape set to a 0/255 coverage canvas.
pub fn rasterize(shapes: &ShapeSet, w: u32, h: u32) -> Mask {
    let mut out = Mask::new(w, h);
    for shape in shapes {
        let v = match shape.op() {
            Op::Add => 255,
            Op::Subtract => 0,
        };
        for y in 0..h {
            for x in 0..w {
                if shape.covers(x as f64 + 0.5, y as f64 + 0.5) {
                    out.set(x, y, v);
                }
            }
        }
    }
    out
}

fn point_in_polygon(px: f64, py: f64, pts: &[[f64; 2]]) -> bool {
    if pts.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = pts.len() - 1;
    for i in 0..pts.len() {
        let (xi, yi) = (pts[i][0], pts[i][1]);
        let (xj, yj) = (pts[j][0], pts[j][1]);
        if (yi > py) != (yj > py) {
            let x_int = xi + (py - yi) * (xj - xi) / (yj - yi);
            if px < x_int {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

/// A hash-pinned raster mask reference (path is spec-relative).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaskRef {
    pub path: String,
    pub sha256: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerClass {
    Identity,
    Standard,
    Plate,
}

/// Completion policy for a layer's unobserved footprint pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "policy", rename_all = "snake_case")]
pub enum Completion {
    /// Stay transparent; the layer is reported `incomplete`.
    None,
    /// Eligible for the completion stage. Forbidden on identity
    /// layers and wherever the region intersects an identity zone.
    Routed,
    /// Deterministic local fill (boundary diffusion); provenance is
    /// recorded as `extension`, never `source`.
    Extend,
}

impl Completion {
    pub fn is_routed(&self) -> bool {
        matches!(self, Completion::Routed)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeshSpec {
    /// Target grid cell size in source pixels.
    pub cell_px: u32,
    /// Pivot in source-pixel coordinates.
    pub pivot: [f64; 2],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayerSpec {
    pub id: String,
    pub group: String,
    pub class: LayerClass,
    /// Full intended extent as a shape set (empty when
    /// `footprint_mask` carries the footprint instead).
    #[serde(default)]
    pub footprint: ShapeSet,
    /// Raster-mask footprint (grayscale = alpha), hash-pinned.
    #[serde(default)]
    pub footprint_mask: Option<MaskRef>,
    /// Optional alpha modulation as a shape set.
    #[serde(default)]
    pub alpha_shapes: Option<ShapeSet>,
    /// Optional alpha modulation as a raster mask, hash-pinned.
    #[serde(default)]
    pub alpha_mask: Option<MaskRef>,
    /// Authored additions to the computed observed region.
    #[serde(default)]
    pub observed_add: Option<ShapeSet>,
    /// Authored subtractions from the computed observed region.
    #[serde(default)]
    pub observed_subtract: Option<ShapeSet>,
    pub completion: Completion,
    /// How far the footprint may be grown under neighbours before
    /// completion is computed (hidden-surface margin).
    #[serde(default)]
    pub margin_px: u32,
    /// Mutually exclusive variant set name, if any.
    #[serde(default)]
    pub swap_set: Option<String>,
    pub mesh: MeshSpec,
    /// Completion instruction template (`routed` layers only).
    #[serde(default)]
    pub prompt: Option<String>,
    /// Completion route: `local-qwen` (default) or `hosted`.
    #[serde(default)]
    pub route: Option<String>,
    /// Hosted packets only: the recorded fallback reason.
    #[serde(default)]
    pub fallback_reason: Option<String>,
    /// Hosted packets only: the per-avatar Owner consent record.
    #[serde(default)]
    pub consent_ref: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Zone {
    pub name: String,
    #[serde(default)]
    pub shapes: ShapeSet,
    #[serde(default)]
    pub mask: Option<MaskRef>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceSpec {
    /// Path, spec-relative.
    pub path: String,
    pub sha256: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    pub format: String,
    /// Model/package name (plain file-name charset).
    pub name: String,
    pub source: SourceSpec,
    /// Maximum layer travel in px, for the completion stage's
    /// uncoverable-area computation.
    #[serde(default)]
    pub travel_px: u32,
    /// Feather width in px; identity exclusions are dilated by
    /// feather + registration tolerance before completion masks
    /// are cut.
    #[serde(default = "default_feather")]
    pub feather_px: u32,
    /// True for `import-layersplit` drafts: authoring input only.
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub identity_zones: Vec<Zone>,
    /// Regions exempt from the unclaimed-source-pixel rule.
    #[serde(default)]
    pub ignore: ShapeSet,
    /// Layers in draw order, back to front.
    pub layers: Vec<LayerSpec>,
}

fn default_feather() -> u32 {
    2
}

/// Registration tolerance (px) added to every identity exclusion
/// dilation, per the design's mask arithmetic.
pub const REGISTRATION_TOLERANCE_PX: u32 = 2;

impl Spec {
    pub fn load(path: &Path) -> Result<(Spec, Vec<u8>)> {
        let raw = std::fs::read(path).map_err(|e| crate::io_err("read spec", e))?;
        let spec: Spec =
            serde_json::from_slice(&raw).map_err(|e| crate::json_err("parse spec", e))?;
        Ok((spec, raw))
    }

    pub fn dir_of(path: &Path) -> PathBuf {
        path.parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."))
    }

    /// Resolve a spec-relative path.
    pub fn resolve(&self, spec_dir: &Path, rel: &str) -> PathBuf {
        spec_dir.join(rel)
    }

    /// Load and hash-verify a referenced raster mask.
    pub fn load_mask(&self, spec_dir: &Path, mref: &MaskRef, what: &str) -> Result<Mask> {
        let p = self.resolve(spec_dir, &mref.path);
        let bytes = std::fs::read(&p).map_err(|e| crate::io_err("read mask", e))?;
        let actual = crate::sha256_hex(&bytes);
        if actual != mref.sha256 {
            return Err(Error::named(
                "MASK_HASH_MISMATCH",
                format!(
                    "{what}: {} pins {} but hashes {actual}",
                    mref.path, mref.sha256
                ),
            ));
        }
        let mask = Mask::load_gray(&p)?;
        if mask.w != self.source.width || mask.h != self.source.height {
            return Err(Error::named(
                "MASK_SIZE_MISMATCH",
                format!(
                    "{what}: {} is {}x{}, canvas is {}x{}",
                    mref.path, mask.w, mask.h, self.source.width, self.source.height
                ),
            ));
        }
        Ok(mask)
    }

    /// The footprint alpha canvas of one layer (footprint × alpha
    /// modulation), before margin growth.
    pub fn footprint_alpha(&self, spec_dir: &Path, layer: &LayerSpec) -> Result<Mask> {
        let (w, h) = (self.source.width, self.source.height);
        let mut base = if let Some(mref) = &layer.footprint_mask {
            self.load_mask(spec_dir, mref, "footprint_mask")?
        } else {
            rasterize(&layer.footprint, w, h)
        };
        if let Some(shapes) = &layer.alpha_shapes {
            let m = rasterize(shapes, w, h);
            modulate(&mut base, &m);
        }
        if let Some(mref) = &layer.alpha_mask {
            let m = self.load_mask(spec_dir, mref, "alpha_mask")?;
            modulate(&mut base, &m);
        }
        Ok(base)
    }

    /// The union canvas of all declared identity zones.
    pub fn identity_zone_canvas(&self, spec_dir: &Path) -> Result<Mask> {
        let (w, h) = (self.source.width, self.source.height);
        let mut out = Mask::new(w, h);
        for zone in &self.identity_zones {
            let m = if let Some(mref) = &zone.mask {
                self.load_mask(spec_dir, mref, "identity zone mask")?
            } else {
                rasterize(&zone.shapes, w, h)
            };
            for i in 0..out.px.len() {
                out.px[i] = out.px[i].max(m.px[i]);
            }
        }
        Ok(out)
    }

    /// Structural validation that does not need raster work:
    /// format, name charset, id rules, class/completion law.
    pub fn validate_structure(&self) -> Result<()> {
        if self.format != SPEC_FORMAT {
            return Err(Error::named(
                "SPEC_FORMAT_MISMATCH",
                format!("format is {:?}, expected {SPEC_FORMAT:?}", self.format),
            ));
        }
        if self.name.is_empty()
            || self.name.len() > 128
            || !self
                .name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
            || self.name.starts_with('.')
        {
            return Err(Error::named(
                "SPEC_NAME_INVALID",
                format!("name {:?} is not a plain file name", self.name),
            ));
        }
        if self.layers.is_empty() {
            return Err(Error::named("SPEC_NO_LAYERS", "spec names no layers"));
        }
        let mut seen = std::collections::HashSet::new();
        for layer in &self.layers {
            if layer.id.is_empty()
                || layer.id.len() > 63
                || !layer
                    .id
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
            {
                return Err(Error::named(
                    "LAYER_ID_INVALID",
                    format!("layer id {:?} must be [a-z0-9_], 1..=63 bytes", layer.id),
                ));
            }
            if !seen.insert(layer.id.clone()) {
                return Err(Error::named(
                    "LAYER_ID_DUPLICATE",
                    format!("layer id {:?} appears twice", layer.id),
                ));
            }
            if layer.class == LayerClass::Identity && layer.completion != Completion::None {
                return Err(Error::named(
                    "COMPLETION_ON_IDENTITY",
                    format!(
                        "layer {:?}: identity layers take completion policy `none`, always",
                        layer.id
                    ),
                ));
            }
            if layer.completion.is_routed() {
                if layer.prompt.as_deref().unwrap_or("").is_empty() {
                    return Err(Error::named(
                        "ROUTED_WITHOUT_PROMPT",
                        format!("layer {:?}: routed completion needs a prompt", layer.id),
                    ));
                }
                match layer.route.as_deref().unwrap_or("local-qwen") {
                    "local-qwen" => {}
                    "hosted" => {
                        if layer.fallback_reason.as_deref().unwrap_or("").is_empty()
                            || layer.consent_ref.as_deref().unwrap_or("").is_empty()
                        {
                            return Err(Error::named(
                                "HOSTED_PACKET_INCOMPLETE",
                                format!(
                                    "layer {:?}: a hosted packet must record its fallback reason and the per-avatar consent record",
                                    layer.id
                                ),
                            ));
                        }
                    }
                    other => {
                        return Err(Error::named(
                            "ROUTE_UNKNOWN",
                            format!("layer {:?}: unknown route {other:?}", layer.id),
                        ));
                    }
                }
            }
            if layer.mesh.cell_px == 0 {
                return Err(Error::named(
                    "MESH_CELL_ZERO",
                    format!("layer {:?}: mesh cell_px must be >= 1", layer.id),
                ));
            }
            if layer.footprint.is_empty() && layer.footprint_mask.is_none() {
                return Err(Error::named(
                    "LAYER_FOOTPRINT_EMPTY",
                    format!(
                        "layer {:?}: no footprint shapes and no footprint mask",
                        layer.id
                    ),
                ));
            }
            if layer.alpha_shapes.is_some() && layer.alpha_mask.is_some() {
                return Err(Error::named(
                    "ALPHA_DOUBLE_SOURCE",
                    format!(
                        "layer {:?}: alpha_shapes and alpha_mask are mutually exclusive",
                        layer.id
                    ),
                ));
            }
        }
        Ok(())
    }
}

fn modulate(base: &mut Mask, m: &Mask) {
    for i in 0..base.px.len() {
        base.px[i] = ((base.px[i] as u32 * m.px[i] as u32) / 255) as u8;
    }
}
