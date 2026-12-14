//! lumen-parallax — the shared-core parallax scene graph.
//!
//! A small, frozen, deterministic scene-graph layer for multiplane
//! 2D backgrounds: a scene is an ordered list of named planes
//! (back to front), each plane carrying a depth factor per axis
//! (Godot's `scroll_scale` convention: 0 = static, 1 = moves with
//! the camera, >1 = foreground), an optional horizontal repeat
//! width, a base offset, an optional ambient drift rate, and one
//! artwork reference per named phase (day / dusk / night …).
//! Evaluating a scene against a camera position, a time, and a
//! phase yields one transform per plane: the wrapped screen offset
//! and the tile origins that cover a viewport. A renderer draws
//! the planes in scene order at those origins; the finishing
//! composite graph ([`lumen-composite`]) sits after this stage.
//!
//! # Provenance and attribution
//!
//! The mechanism is adapted from "Asian Fantasy Parallax
//! Backgrounds Vol 1" by Pixel Dreamer Studio, CC BY 4.0 — see
//! `ATTRIBUTION.md` in this crate. The source artefact's layer
//! structure (7 planes: sky, clouds, far, mid, near, front, fx;
//! factors 0, 0.08, 0.2, 0.45, 0.7, 1.0, and 1.25 on x with the fx
//! plane at 1.0 on y; every plane tiling horizontally at its image
//! width; phase variants swapping artwork only) is the behavioural
//! spec the acceptance battery in `tests/battery.rs` reproduces.
//! No artwork from the source ships in this crate: planes name
//! artwork by opaque reference strings only.
//!
//! # Home and independence
//!
//! This crate depends on no engine crate, on the lumen-composite /
//! boneguide precedent: lumen owns the tree, and lumen and torogao
//! each bundle and consume the crate on their own; neither engine
//! is a runtime dependency of the other.
//!
//! # Ambient drift
//!
//! The ambient-life skill's parallax-drift technique (far layers
//! creep at a few px/s, rates scaling with depth) is realised
//! through this same evaluation, not a second system: a plane's
//! `drift_*_px_per_s` advances its offset by `drift * time_s`
//! before camera coupling, so ambient motion and camera motion
//! compose in one pure function and the global ambient-scale /
//! reduced-motion factor is just a multiplier the caller applies
//! to the drift rates it authors.
//!
//! # Determinism contract
//!
//! Evaluation is a pure function of (scene, camera, time, phase,
//! viewport). The arithmetic is plain f32 in a fixed order (Rust
//! never contracts or reassociates float operations), iteration is
//! over vectors and `BTreeMap`s only, and nothing reads a clock, a
//! random source, or the environment. Two evaluations over the
//! same inputs produce byte-identical transforms on any IEEE-754
//! platform; [`freeze_hash`] pins that byte identity.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The scene format identifier carried in every scene document.
pub const FORMAT_ID: &str = "lumen-parallax/1";
/// Maximum planes per scene.
pub const PLANES_MAX: usize = 64;
/// Maximum named phases per scene.
pub const PHASES_MAX: usize = 16;
/// Maximum tile origins emitted for one plane in one evaluation.
pub const TILES_MAX: usize = 4096;
/// Maximum absolute scroll factor on either axis.
pub const FACTOR_ABS_MAX: f32 = 16.0;
/// Maximum plane / phase name length, in bytes.
pub const NAME_BYTES_MAX: usize = 128;
/// Maximum artwork-reference length, in bytes.
pub const ASSET_BYTES_MAX: usize = 512;
/// Maximum scene document size accepted by [`ParallaxScene::from_json`].
pub const INPUT_BYTES_MAX: usize = 1_048_576;

/// A typed refusal: a stable code plus a human message, in the
/// lumen-engine style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParallaxError {
    code: &'static str,
    message: String,
}

impl ParallaxError {
    /// Builds a refusal with a stable code.
    pub fn new(code: &'static str, message: impl Into<String>) -> ParallaxError {
        ParallaxError {
            code,
            message: message.into(),
        }
    }

    /// The stable machine-readable code.
    pub fn code(&self) -> &'static str {
        self.code
    }
}

impl fmt::Display for ParallaxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ParallaxError {}

/// One named plane of a parallax scene.
///
/// Draw order is the plane's position in [`ParallaxScene::planes`]
/// (index 0 is drawn first, furthest back). `assets` maps every
/// phase name of the scene to the artwork reference for that
/// plane in that phase; a phase swap changes artwork only, never
/// geometry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaneSpec {
    /// Plane name (the source layout: `sky`, `clouds`, `far`,
    /// `mid`, `near`, `front`, `fx`).
    pub name: String,
    /// Depth factor on x: 0 = static, 1 = moves with the camera,
    /// >1 = foreground.
    pub scroll_factor_x: f32,
    /// Depth factor on y, same convention.
    pub scroll_factor_y: f32,
    /// Horizontal tile width in pixels; 0 means the plane does
    /// not repeat. In the source layout every plane repeats at
    /// its image width (= the canvas width).
    #[serde(default)]
    pub repeat_width_px: f32,
    /// Authored base offset on x, in pixels.
    #[serde(default)]
    pub base_offset_x_px: f32,
    /// Authored base offset on y, in pixels.
    #[serde(default)]
    pub base_offset_y_px: f32,
    /// Ambient drift rate on x, in pixels per second (may be
    /// negative). Zero unless authored.
    #[serde(default)]
    pub drift_x_px_per_s: f32,
    /// Ambient drift rate on y, in pixels per second.
    #[serde(default)]
    pub drift_y_px_per_s: f32,
    /// Artwork reference per phase name.
    pub assets: BTreeMap<String, String>,
}

/// A parallax scene document (format `lumen-parallax/1`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParallaxScene {
    /// Format identifier; must equal [`FORMAT_ID`].
    pub format: String,
    /// Canvas width in pixels (the source layouts: 320 pixel /
    /// 960 sd / 1920 hd).
    pub canvas_width_px: f32,
    /// Canvas height in pixels (180 / 540 / 1080 in the source).
    pub canvas_height_px: f32,
    /// Named phases, in cycle order (the source: day, dusk, night).
    pub phases: Vec<String>,
    /// Planes in draw order, back to front.
    pub planes: Vec<PlaneSpec>,
}

/// The inputs one evaluation is a pure function of.
#[derive(Debug, Clone, PartialEq)]
pub struct EvalInput {
    /// Camera position on x, in pixels.
    pub camera_x_px: f32,
    /// Camera position on y, in pixels.
    pub camera_y_px: f32,
    /// Scene time in seconds; only the planes' drift terms read it.
    pub time_s: f32,
    /// The active phase name; must be one of the scene's phases.
    pub phase: String,
    /// Viewport width in pixels; tile origins cover `[0, width)`.
    pub viewport_width_px: f32,
    /// Viewport height in pixels (carried for symmetry; the
    /// source mechanism repeats on x only, so y never tiles).
    pub viewport_height_px: f32,
}

/// One plane's evaluated transform.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaneTransform {
    /// Plane name, copied from the spec.
    pub name: String,
    /// The artwork reference resolved for the active phase.
    pub asset: String,
    /// Screen offset on x: for a repeating plane, the wrapped
    /// phase offset in `[0, repeat_width_px)`; otherwise the raw
    /// offset.
    pub offset_x_px: f32,
    /// Screen offset on y (never wrapped: the source repeats on
    /// x only).
    pub offset_y_px: f32,
    /// Tile origins on x covering the viewport, ascending, spaced
    /// exactly `repeat_width_px` apart for a repeating plane, or
    /// the single raw offset for a non-repeating plane.
    pub tile_origins_x_px: Vec<f32>,
}

impl ParallaxScene {
    /// Parses a scene document, refusing oversized or malformed
    /// input with a typed error. Does not validate; call
    /// [`ParallaxScene::validate`] (evaluation validates first).
    pub fn from_json(bytes: &[u8]) -> Result<ParallaxScene, ParallaxError> {
        if bytes.len() > INPUT_BYTES_MAX {
            return Err(ParallaxError::new(
                "input-too-large",
                format!(
                    "scene document is {} bytes, over the {INPUT_BYTES_MAX}-byte bound",
                    bytes.len()
                ),
            ));
        }
        serde_json::from_slice(bytes).map_err(|err| {
            ParallaxError::new("bad-json", format!("scene document does not parse: {err}"))
        })
    }

    /// Checks every scene invariant, returning the first refusal.
    ///
    /// The factor-order rule — x scroll factors non-decreasing in
    /// draw order — is the estate contract the source layout
    /// exhibits (0, 0.08, 0.2, 0.45, 0.7, 1.0, 1.25): draw order
    /// and depth order coincide, so a renderer never has to sort.
    pub fn validate(&self) -> Result<(), ParallaxError> {
        if self.format != FORMAT_ID {
            return Err(ParallaxError::new(
                "bad-format",
                format!("format is {:?}, expected {FORMAT_ID:?}", self.format),
            ));
        }
        if !(self.canvas_width_px.is_finite() && self.canvas_width_px > 0.0)
            || !(self.canvas_height_px.is_finite() && self.canvas_height_px > 0.0)
        {
            return Err(ParallaxError::new(
                "bad-canvas",
                "canvas dimensions must be finite and positive",
            ));
        }
        if self.phases.is_empty() || self.phases.len() > PHASES_MAX {
            return Err(ParallaxError::new(
                "bad-phases",
                format!(
                    "scene carries {} phases, outside 1..={PHASES_MAX}",
                    self.phases.len()
                ),
            ));
        }
        for (index, phase) in self.phases.iter().enumerate() {
            check_name(phase, "phase")?;
            if self.phases[..index].contains(phase) {
                return Err(ParallaxError::new(
                    "duplicate-phase",
                    format!("phase {phase:?} appears twice"),
                ));
            }
        }
        if self.planes.is_empty() || self.planes.len() > PLANES_MAX {
            return Err(ParallaxError::new(
                "bad-planes",
                format!(
                    "scene carries {} planes, outside 1..={PLANES_MAX}",
                    self.planes.len()
                ),
            ));
        }
        let mut previous_factor_x: Option<f32> = None;
        for plane in &self.planes {
            check_name(&plane.name, "plane")?;
            for (label, value) in [
                ("scroll_factor_x", plane.scroll_factor_x),
                ("scroll_factor_y", plane.scroll_factor_y),
            ] {
                if !value.is_finite() || value.abs() > FACTOR_ABS_MAX {
                    return Err(ParallaxError::new(
                        "bad-factor",
                        format!(
                            "plane {:?} {label} is {value}, outside finite ±{FACTOR_ABS_MAX}",
                            plane.name
                        ),
                    ));
                }
            }
            if let Some(previous) = previous_factor_x
                && plane.scroll_factor_x < previous
            {
                return Err(ParallaxError::new(
                    "factor-order",
                    format!(
                        "plane {:?} scroll_factor_x {} follows {previous}: \
                         x factors must be non-decreasing in draw order",
                        plane.name, plane.scroll_factor_x
                    ),
                ));
            }
            previous_factor_x = Some(plane.scroll_factor_x);
            if !(plane.repeat_width_px.is_finite() && plane.repeat_width_px >= 0.0) {
                return Err(ParallaxError::new(
                    "bad-repeat",
                    format!(
                        "plane {:?} repeat_width_px is {}, expected finite and >= 0",
                        plane.name, plane.repeat_width_px
                    ),
                ));
            }
            for (label, value) in [
                ("base_offset_x_px", plane.base_offset_x_px),
                ("base_offset_y_px", plane.base_offset_y_px),
                ("drift_x_px_per_s", plane.drift_x_px_per_s),
                ("drift_y_px_per_s", plane.drift_y_px_per_s),
            ] {
                if !value.is_finite() {
                    return Err(ParallaxError::new(
                        "bad-value",
                        format!("plane {:?} {label} is not finite", plane.name),
                    ));
                }
            }
            for phase in &self.phases {
                match plane.assets.get(phase) {
                    None => {
                        return Err(ParallaxError::new(
                            "missing-asset",
                            format!("plane {:?} has no artwork for phase {phase:?}", plane.name),
                        ));
                    }
                    Some(asset) => {
                        if asset.is_empty() || asset.len() > ASSET_BYTES_MAX {
                            return Err(ParallaxError::new(
                                "bad-asset",
                                format!(
                                    "plane {:?} artwork for phase {phase:?} is {} bytes, \
                                     outside 1..={ASSET_BYTES_MAX}",
                                    plane.name,
                                    asset.len()
                                ),
                            ));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Evaluates the scene against one input set, in draw order.
    ///
    /// Per plane, the raw offset is
    /// `base + drift * time_s - camera * scroll_factor` per axis.
    /// On x, a repeating plane's raw offset is wrapped into
    /// `[0, repeat_width_px)` and expanded into tile origins from
    /// `wrapped - repeat_width_px` up to the viewport width, so
    /// the tiles always cover `[0, viewport_width_px)`.
    pub fn evaluate(&self, input: &EvalInput) -> Result<Vec<PlaneTransform>, ParallaxError> {
        self.validate()?;
        if !self.phases.contains(&input.phase) {
            return Err(ParallaxError::new(
                "unknown-phase",
                format!("phase {:?} is not one of the scene's phases", input.phase),
            ));
        }
        for (label, value) in [
            ("camera_x_px", input.camera_x_px),
            ("camera_y_px", input.camera_y_px),
            ("time_s", input.time_s),
        ] {
            if !value.is_finite() {
                return Err(ParallaxError::new(
                    "bad-input",
                    format!("{label} is not finite"),
                ));
            }
        }
        if !(input.viewport_width_px.is_finite() && input.viewport_width_px > 0.0)
            || !(input.viewport_height_px.is_finite() && input.viewport_height_px > 0.0)
        {
            return Err(ParallaxError::new(
                "bad-input",
                "viewport dimensions must be finite and positive",
            ));
        }
        let mut transforms = Vec::with_capacity(self.planes.len());
        for plane in &self.planes {
            let raw_x = plane.base_offset_x_px + plane.drift_x_px_per_s * input.time_s
                - input.camera_x_px * plane.scroll_factor_x;
            let raw_y = plane.base_offset_y_px + plane.drift_y_px_per_s * input.time_s
                - input.camera_y_px * plane.scroll_factor_y;
            let (offset_x_px, tile_origins_x_px) = if plane.repeat_width_px > 0.0 {
                let wrapped = raw_x.rem_euclid(plane.repeat_width_px);
                let mut origins = Vec::new();
                let mut origin = wrapped - plane.repeat_width_px;
                while origin < input.viewport_width_px {
                    if origins.len() >= TILES_MAX {
                        return Err(ParallaxError::new(
                            "tile-overflow",
                            format!(
                                "plane {:?} needs more than {TILES_MAX} tiles to cover \
                                 a {}-px viewport at a {}-px repeat",
                                plane.name, input.viewport_width_px, plane.repeat_width_px
                            ),
                        ));
                    }
                    origins.push(origin);
                    origin += plane.repeat_width_px;
                }
                (wrapped, origins)
            } else {
                (raw_x, vec![raw_x])
            };
            // Validated above: every plane carries every phase.
            let asset = plane
                .assets
                .get(&input.phase)
                .expect("validate() guarantees an artwork reference per phase")
                .clone();
            transforms.push(PlaneTransform {
                name: plane.name.clone(),
                asset,
                offset_x_px,
                offset_y_px: raw_y,
                tile_origins_x_px,
            });
        }
        Ok(transforms)
    }
}

/// The freeze hash of one evaluation: the lowercase hex SHA-256 of
/// the canonical transform bytes. Per plane, in order, the bytes
/// are the name plus a `0x00` separator, the asset plus a `0x00`
/// separator, the little-endian f32 bit patterns of `offset_x_px`
/// and `offset_y_px`, the tile count as a little-endian u32, and
/// each tile origin's little-endian bit pattern.
pub fn freeze_hash(transforms: &[PlaneTransform]) -> String {
    let mut hasher = Sha256::new();
    for transform in transforms {
        hasher.update(transform.name.as_bytes());
        hasher.update([0u8]);
        hasher.update(transform.asset.as_bytes());
        hasher.update([0u8]);
        hasher.update(transform.offset_x_px.to_bits().to_le_bytes());
        hasher.update(transform.offset_y_px.to_bits().to_le_bytes());
        let tile_count = u32::try_from(transform.tile_origins_x_px.len())
            .expect("tile count is bounded by TILES_MAX, far below u32::MAX");
        hasher.update(tile_count.to_le_bytes());
        for origin in &transform.tile_origins_x_px {
            hasher.update(origin.to_bits().to_le_bytes());
        }
    }
    format!("{:x}", hasher.finalize())
}

fn check_name(name: &str, kind: &str) -> Result<(), ParallaxError> {
    if name.is_empty() || name.len() > NAME_BYTES_MAX {
        Err(ParallaxError::new(
            "bad-name",
            format!(
                "{kind} name is {} bytes, outside 1..={NAME_BYTES_MAX}",
                name.len()
            ),
        ))
    } else {
        Ok(())
    }
}
