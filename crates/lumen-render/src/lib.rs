//! lumen-render — lumen's deterministic CPU sprite renderer
//! (stage U4; DESIGN `lumen-engine-upgrade-20261129` section 5).
//!
//! The renderer consumes an evaluated [`Pose`] from
//! `lumen-engine` plus the [`Rig`] it was evaluated from, and
//! rasterizes the rig's sprite bindings: each binding's atlas
//! cell, selected by the evaluator (never reinterpreted here),
//! drawn under its node's evaluated world transform.
//!
//! # The rasterization contract (what determinism means here)
//!
//! Rendering is a pure function of (stage, atlases, rig, pose).
//! Every rule below is normative; two runs over the same inputs
//! produce byte-identical frames on any IEEE-754 platform,
//! because the arithmetic is plain f32 in a fixed order (Rust
//! never contracts or reassociates float operations).
//!
//! 1. Sprites draw in rig file order (painter's order); the
//!    pose's sprite list is the rig's binding list, same order.
//! 2. A sprite's cell rectangle comes from its atlas grid: the
//!    grid's `columns` divide the binding's `cells` count into
//!    rows, and the atlas image divides exactly into
//!    `columns` x `rows` cells. Anything else is a typed
//!    refusal, never a guess.
//! 3. Cell pixel coordinates `(u, v)` (u right, v down from the
//!    cell's top-left) map to canvas coordinates through the
//!    affine `A = [[m0, m1, ox + ppu * m3], [m4, m5, oy + ppu *
//!    m7]]`, where `(m0, m1, m4, m5)` and `(m3, m7)` are the
//!    x/y linear part and x/y translation of the node's world
//!    matrix (row-major, column-vector convention, as
//!    `lumen-engine` composes it), `ppu` is the stage's
//!    pixels-per-unit, and `(ox, oy)` is the stage origin: the
//!    canvas pixel position of model `(0, 0)`. Model +y is
//!    canvas +y (screen-space model convention). The z row and
//!    column of the world matrix do not participate: the
//!    renderer draws the x/y projection of the world transform.
//! 4. Sampling is inverse-mapped nearest-neighbour: a canvas
//!    pixel `(x, y)` samples the texel at
//!    `floor(A^-1 * (x + 0.5, y + 0.5))`, and contributes only
//!    when that texel lies inside the cell. A degenerate
//!    transform (zero determinant) draws nothing.
//! 5. Compositing is source-over in premultiplied f32: the
//!    framebuffer starts at the stage background (premultiplied)
//!    and each texel applies `out = src + dst * (1 - src_a)`
//!    per channel, alpha included, in sprite order.
//! 6. Quantization unpremultiplies (`c / a` when `a > 0`, else
//!    0), clamps to `[0, 1]`, and rounds `v * 255` with
//!    `f32::round` (half away from zero).
//!
//! The frame hash is the lowercase hex SHA-256 of the final
//! RGBA8 bytes, row-major, no padding.

#![forbid(unsafe_code)]

use std::fmt;

pub mod mastering;
pub mod mesh;
pub mod vector;

use lumen_engine::eval::Pose;
use lumen_engine::rig::Rig;
use sha2::{Digest, Sha256};

/// Maximum stage (canvas) width or height, in pixels.
pub const STAGE_SIDE_MAX: u32 = 4096;
/// Maximum stage area, in pixels.
pub const STAGE_PIXELS_MAX: usize = 16_777_216;
/// Maximum atlas width or height, in pixels.
pub const ATLAS_SIDE_MAX: u32 = 16_384;
/// Maximum atlas grid columns.
pub const GRID_COLUMNS_MAX: u32 = 1024;

/// A typed refusal from the renderer: a stable code plus a
/// human message, in the lumen-engine style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderError {
    code: &'static str,
    message: String,
}

impl RenderError {
    /// Builds a refusal with a stable code.
    pub fn new(code: &'static str, message: impl Into<String>) -> RenderError {
        RenderError {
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

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for RenderError {}

/// The result type every renderer operation returns.
pub type RenderResult<T> = Result<T, RenderError>;

fn malformed(message: impl Into<String>) -> RenderError {
    RenderError::new("LMN-RND-001", message)
}

/// The stage: canvas geometry plus the model-to-canvas mapping
/// (contract rule 3).
#[derive(Debug, Clone, PartialEq)]
pub struct Stage {
    /// Canvas width in pixels.
    pub width: u32,
    /// Canvas height in pixels.
    pub height: u32,
    /// Background RGBA8, drawn before any sprite.
    pub background: [u8; 4],
    /// Pixels per model unit.
    pub pixels_per_unit: f32,
    /// Canvas pixel position of model `(0, 0)`.
    pub origin: [f32; 2],
}

impl Stage {
    /// Validates and builds a stage.
    pub fn new(
        width: u32,
        height: u32,
        background: [u8; 4],
        pixels_per_unit: f32,
        origin: [f32; 2],
    ) -> RenderResult<Stage> {
        if width == 0 || height == 0 || width > STAGE_SIDE_MAX || height > STAGE_SIDE_MAX {
            return Err(malformed(format!(
                "stage side {width}x{height} is outside 1..={STAGE_SIDE_MAX}"
            )));
        }
        if (width as usize) * (height as usize) > STAGE_PIXELS_MAX {
            return Err(malformed(format!(
                "stage area {} exceeds {STAGE_PIXELS_MAX} pixels",
                (width as usize) * (height as usize)
            )));
        }
        if !pixels_per_unit.is_finite() || pixels_per_unit <= 0.0 {
            return Err(malformed(format!(
                "pixels_per_unit {pixels_per_unit} is not a positive finite value"
            )));
        }
        if !origin[0].is_finite() || !origin[1].is_finite() {
            return Err(malformed("stage origin is not finite"));
        }
        Ok(Stage {
            width,
            height,
            background,
            pixels_per_unit,
            origin,
        })
    }
}

/// One decoded atlas image: RGBA8, row-major, no padding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AtlasImage {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl AtlasImage {
    /// Builds an atlas image from raw RGBA8 bytes.
    pub fn from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> RenderResult<AtlasImage> {
        if width == 0 || height == 0 || width > ATLAS_SIDE_MAX || height > ATLAS_SIDE_MAX {
            return Err(malformed(format!(
                "atlas side {width}x{height} is outside 1..={ATLAS_SIDE_MAX}"
            )));
        }
        if rgba.len() != (width as usize) * (height as usize) * 4 {
            return Err(malformed(format!(
                "atlas byte length {} does not match {width}x{height} RGBA",
                rgba.len()
            )));
        }
        Ok(AtlasImage {
            width,
            height,
            rgba,
        })
    }

    /// Decodes a PNG atlas image.
    pub fn decode_png(bytes: &[u8]) -> RenderResult<AtlasImage> {
        let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).map_err(
            |error| RenderError::new("LMN-RND-005", format!("atlas PNG decode failed: {error}")),
        )?;
        let rgba = image.to_rgba8();
        let (width, height) = rgba.dimensions();
        AtlasImage::from_rgba(width, height, rgba.into_raw())
    }

    /// Atlas width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Atlas height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// One texel's RGBA8 value. Callers guarantee the
    /// coordinates are inside the image.
    fn texel(&self, x: u32, y: u32) -> [u8; 4] {
        let index = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        [
            self.rgba[index],
            self.rgba[index + 1],
            self.rgba[index + 2],
            self.rgba[index + 3],
        ]
    }
}

/// One rendered frame: RGBA8, row-major, no padding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameBuffer {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl FrameBuffer {
    /// Builds a frame from raw RGBA8 bytes (row-major, no
    /// padding) — the entry point for frame sources outside
    /// the sprite route, e.g. the vector route (`vector`).
    /// A byte count that does not match the dimensions is a
    /// typed refusal, never a truncation.
    pub fn from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> RenderResult<FrameBuffer> {
        let expected = (width as usize) * (height as usize) * 4;
        if rgba.len() != expected {
            return Err(malformed(format!(
                "frame buffer holds {} bytes for {width}x{height} (expected {expected})",
                rgba.len()
            )));
        }
        Ok(FrameBuffer {
            width,
            height,
            rgba,
        })
    }

    /// Frame width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Frame height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The frame's RGBA8 bytes.
    pub fn pixels(&self) -> &[u8] {
        &self.rgba
    }

    /// One pixel's RGBA8 value.
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let index = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        [
            self.rgba[index],
            self.rgba[index + 1],
            self.rgba[index + 2],
            self.rgba[index + 3],
        ]
    }

    /// Lowercase hex SHA-256 of the frame's RGBA8 bytes.
    pub fn hash(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(&self.rgba);
        format!("{:x}", hasher.finalize())
    }

    /// Encodes the frame as PNG bytes (the `image` crate's
    /// encoder; deterministic for a fixed encoder version).
    pub fn to_png(&self) -> RenderResult<Vec<u8>> {
        let image = image::RgbaImage::from_raw(self.width, self.height, self.rgba.clone())
            .ok_or_else(|| malformed("frame buffer does not match its dimensions"))?;
        let mut bytes = std::io::Cursor::new(Vec::new());
        image
            .write_to(&mut bytes, image::ImageFormat::Png)
            .map_err(|error| {
                RenderError::new("LMN-RND-005", format!("frame PNG encode failed: {error}"))
            })?;
        Ok(bytes.into_inner())
    }

    /// Writes the frame to a PNG file.
    pub fn save_png(&self, path: &std::path::Path) -> RenderResult<()> {
        std::fs::write(path, self.to_png()?).map_err(|error| {
            RenderError::new(
                "LMN-RND-005",
                format!("frame PNG write to {} failed: {error}", path.display()),
            )
        })
    }
}

/// An atlas registered with a scene: its image plus the grid
/// geometry the rig's bindings are resolved against.
struct AtlasEntry {
    path: String,
    image: AtlasImage,
    columns: u32,
}

/// A renderable scene: one stage plus every atlas the rig's
/// sprite bindings name.
pub struct Scene {
    stage: Stage,
    atlases: Vec<AtlasEntry>,
}

impl Scene {
    /// A scene over one stage, with no atlases yet.
    pub fn new(stage: Stage) -> Scene {
        Scene {
            stage,
            atlases: Vec::new(),
        }
    }

    /// The scene's stage.
    pub fn stage(&self) -> &Stage {
        &self.stage
    }

    /// Registers an atlas image under the path a rig binding
    /// declares, with its grid column count.
    pub fn add_atlas(&mut self, path: &str, image: AtlasImage, columns: u32) -> RenderResult<()> {
        if columns == 0 || columns > GRID_COLUMNS_MAX {
            return Err(malformed(format!(
                "atlas {path:?} columns {columns} is outside 1..={GRID_COLUMNS_MAX}"
            )));
        }
        if self.atlases.iter().any(|entry| entry.path == path) {
            return Err(malformed(format!("atlas {path:?} registered twice")));
        }
        self.atlases.push(AtlasEntry {
            path: path.to_string(),
            image,
            columns,
        });
        Ok(())
    }

    /// Renders one evaluated pose into a frame, under the
    /// rasterization contract in the crate docs.
    pub fn render(&self, rig: &Rig, pose: &Pose) -> RenderResult<FrameBuffer> {
        let buffer = self.render_premultiplied(rig, pose)?;
        Ok(FrameBuffer {
            width: self.stage.width,
            height: self.stage.height,
            rgba: quantize(&buffer),
        })
    }

    /// The premultiplied f32 framebuffer behind [`Scene::render`]
    /// (contract rules 1–5), before quantization (rule 6). The
    /// mastering path (`mastering`) consumes this buffer so
    /// float output never passes through RGBA8.
    pub(crate) fn render_premultiplied(&self, rig: &Rig, pose: &Pose) -> RenderResult<Vec<f32>> {
        if pose.sprites.len() != rig.sprites.len() || pose.nodes.len() != rig.nodes.len() {
            return Err(RenderError::new(
                "LMN-RND-004",
                format!(
                    "pose ({} sprites, {} nodes) does not match rig ({} sprites, {} nodes)",
                    pose.sprites.len(),
                    pose.nodes.len(),
                    rig.sprites.len(),
                    rig.nodes.len()
                ),
            ));
        }
        let stage = &self.stage;
        let pixel_count = (stage.width as usize) * (stage.height as usize);
        let mut buffer = vec![0.0f32; pixel_count * 4];
        let background = premultiply(stage.background);
        for pixel in buffer.as_chunks_mut::<4>().0 {
            pixel.copy_from_slice(&background);
        }
        for (index, binding) in rig.sprites.iter().enumerate() {
            let selection = &pose.sprites[index];
            let node = &rig.nodes[binding.node];
            if selection.node != node.id || selection.atlas != binding.atlas {
                return Err(RenderError::new(
                    "LMN-RND-004",
                    format!(
                        "pose sprite {index} (node {:?}, atlas {:?}) does not match rig binding (node {:?}, atlas {:?})",
                        selection.node, selection.atlas, node.id, binding.atlas
                    ),
                ));
            }
            if selection.cell >= binding.cells {
                return Err(RenderError::new(
                    "LMN-RND-003",
                    format!(
                        "pose sprite {index} selects cell {}, outside the binding's {} cells",
                        selection.cell, binding.cells
                    ),
                ));
            }
            let entry = self
                .atlases
                .iter()
                .find(|entry| entry.path == binding.atlas)
                .ok_or_else(|| {
                    RenderError::new(
                        "LMN-RND-002",
                        format!("no atlas registered for binding path {:?}", binding.atlas),
                    )
                })?;
            draw_sprite(
                &mut buffer,
                stage,
                entry,
                binding.cells,
                selection.cell,
                &pose.nodes[binding.node].matrix,
            )?;
        }
        Ok(buffer)
    }
}

/// Converts one RGBA8 colour to premultiplied f32 in `[0, 1]`.
fn premultiply(colour: [u8; 4]) -> [f32; 4] {
    let alpha = f32::from(colour[3]) / 255.0;
    [
        f32::from(colour[0]) / 255.0 * alpha,
        f32::from(colour[1]) / 255.0 * alpha,
        f32::from(colour[2]) / 255.0 * alpha,
        alpha,
    ]
}

/// Quantizes a premultiplied f32 framebuffer to RGBA8
/// (contract rule 6).
fn quantize(buffer: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(buffer.len());
    for pixel in buffer.as_chunks::<4>().0 {
        let alpha = pixel[3];
        if alpha <= 0.0 {
            out.extend_from_slice(&[0, 0, 0, 0]);
            continue;
        }
        for component in &pixel[..3] {
            let value = (component / alpha).clamp(0.0, 1.0);
            out.push((value * 255.0).round() as u8);
        }
        out.push((alpha.clamp(0.0, 1.0) * 255.0).round() as u8);
    }
    out
}

/// Draws one sprite's selected cell into the premultiplied
/// framebuffer (contract rules 2–5).
fn draw_sprite(
    buffer: &mut [f32],
    stage: &Stage,
    entry: &AtlasEntry,
    cells: u32,
    cell: u32,
    matrix: &[f32; 16],
) -> RenderResult<()> {
    let columns = entry.columns;
    if !cells.is_multiple_of(columns) {
        return Err(RenderError::new(
            "LMN-RND-003",
            format!(
                "atlas {:?} grid of {columns} columns does not divide the binding's {cells} cells",
                entry.path
            ),
        ));
    }
    let rows = cells / columns;
    let image = &entry.image;
    if !image.width().is_multiple_of(columns) || !image.height().is_multiple_of(rows) {
        return Err(RenderError::new(
            "LMN-RND-003",
            format!(
                "atlas {:?} image {}x{} does not divide into a {columns}x{rows} grid",
                entry.path,
                image.width(),
                image.height()
            ),
        ));
    }
    let cell_width = image.width() / columns;
    let cell_height = image.height() / rows;
    let cell_x = (cell % columns) * cell_width;
    let cell_y = (cell / columns) * cell_height;

    // The composed affine (contract rule 3): cell pixels ->
    // canvas pixels.
    let a = matrix[0];
    let b = matrix[1];
    let c = matrix[4];
    let d = matrix[5];
    let tx = stage.origin[0] + stage.pixels_per_unit * matrix[3];
    let ty = stage.origin[1] + stage.pixels_per_unit * matrix[7];
    let det = a * d - b * c;
    if det == 0.0 {
        // Degenerate transform: the sprite has no area.
        return Ok(());
    }
    let inv_det = 1.0 / det;

    // Conservative canvas bounding box of the transformed
    // cell, clamped to the stage.
    let corners = [
        (0.0f32, 0.0f32),
        (cell_width as f32, 0.0),
        (0.0, cell_height as f32),
        (cell_width as f32, cell_height as f32),
    ];
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for (u, v) in corners {
        let x = a * u + b * v + tx;
        let y = c * u + d * v + ty;
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }
    let x0 = (min_x.floor() as i64).clamp(0, i64::from(stage.width));
    let y0 = (min_y.floor() as i64).clamp(0, i64::from(stage.height));
    let x1 = (max_x.ceil() as i64).clamp(0, i64::from(stage.width));
    let y1 = (max_y.ceil() as i64).clamp(0, i64::from(stage.height));

    for y in y0..y1 {
        for x in x0..x1 {
            // Inverse-map the pixel centre into cell space.
            let dx = (x as f32 + 0.5) - tx;
            let dy = (y as f32 + 0.5) - ty;
            let u = (d * dx - b * dy) * inv_det;
            let v = (-c * dx + a * dy) * inv_det;
            if !u.is_finite() || !v.is_finite() {
                continue;
            }
            if u < 0.0 || v < 0.0 || u >= cell_width as f32 || v >= cell_height as f32 {
                continue;
            }
            let texel = image.texel(cell_x + (u as u32), cell_y + (v as u32));
            let src = premultiply(texel);
            let index = ((y as usize) * (stage.width as usize) + (x as usize)) * 4;
            let keep = 1.0 - src[3];
            for channel in 0..4 {
                buffer[index + channel] = src[channel] + buffer[index + channel] * keep;
            }
        }
    }
    Ok(())
}
