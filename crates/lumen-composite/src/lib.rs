//! lumen-composite — the shared-core composite graph.
//!
//! OpenToonz adaptation Item 5 (INVENTORY §2.5): a small, frozen,
//! node-graph composite stage that sits after the evaluator and
//! gives every 2D and hybrid scene one finishing language. The
//! graph model and a curated node subset are clean-roomed; the
//! OpenToonz 100+ node library is deliberately not cloned.
//!
//! # Independence
//!
//! This crate depends on no engine crate. Lumen and torogao each
//! bundle and consume it on their own; neither engine is a runtime
//! dependency of the other. Scenes are authored as data: a
//! `composite` block (JSON, format `lumen-composite/1`) names ops
//! with typed parameters and layer routing edges, and is evaluated
//! at render time by whoever renders.
//!
//! # Determinism contract
//!
//! Evaluation is a pure function of (graph, input frames). Every
//! rule below is normative; two runs over the same inputs produce
//! byte-identical output frames on any IEEE-754 platform, because
//! the arithmetic is plain f32 in a fixed order (Rust never
//! contracts or reassociates float operations), iteration is over
//! vectors and `BTreeMap`s only, and no op reads a clock, a random
//! source, or the environment. The one noise-taking op
//! ([`graph::Op::Grain`]) derives its noise from an explicit
//! `seed` parameter by integer hash — there is no unseeded
//! randomness anywhere in this crate.
//!
//! # Colour and float behaviour
//!
//! Frames carry linear-light RGBA in f32, non-premultiplied.
//! Values may leave `[0, 1]` mid-graph (the pipeline is HDR until
//! export); nothing clamps except where an op's own definition
//! says so. Conversion to and from sRGB-encoded bytes uses the
//! exact piecewise sRGB transfer functions. Export to RGBA8
//! clamps to `[0, 1]`, encodes to sRGB, and rounds `v * 255` with
//! `f32::round` (half away from zero) — the same quantization rule
//! as lumen-render. The frame hash is the lowercase hex SHA-256
//! of the exported RGBA8 bytes, row-major, no padding.

#![forbid(unsafe_code)]

pub mod graph;
pub mod ops;

use std::fmt;

use sha2::{Digest, Sha256};

/// Maximum frame width or height, in pixels.
pub const FRAME_SIDE_MAX: u32 = 8192;
/// Maximum frame area, in pixels.
pub const FRAME_PIXELS_MAX: usize = 67_108_864;

/// A typed refusal: a stable code plus a human message, in the
/// lumen-engine style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompositeError {
    code: &'static str,
    message: String,
}

impl CompositeError {
    /// Builds a refusal with a stable code.
    pub fn new(code: &'static str, message: impl Into<String>) -> CompositeError {
        CompositeError {
            code,
            message: message.into(),
        }
    }

    /// The stable machine-readable code.
    pub fn code(&self) -> &'static str {
        self.code
    }
}

impl fmt::Display for CompositeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for CompositeError {}

/// One linear-light RGBA frame, row-major, non-premultiplied.
///
/// Channel values are f32 and may leave `[0, 1]` mid-graph; see
/// the crate docs for the colour contract.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    width: u32,
    height: u32,
    pixels: Vec<[f32; 4]>,
}

impl Frame {
    /// Builds a frame from row-major pixels.
    ///
    /// # Errors
    /// Returns `frame_size` when the dimensions exceed the caps or
    /// the pixel count does not match `width * height`.
    pub fn new(width: u32, height: u32, pixels: Vec<[f32; 4]>) -> Result<Frame, CompositeError> {
        if width == 0 || height == 0 || width > FRAME_SIDE_MAX || height > FRAME_SIDE_MAX {
            return Err(CompositeError::new(
                "frame_size",
                format!("frame dimensions {width}x{height} outside the supported range"),
            ));
        }
        let count = (width as usize) * (height as usize);
        if count > FRAME_PIXELS_MAX || pixels.len() != count {
            return Err(CompositeError::new(
                "frame_size",
                format!(
                    "pixel count {} does not match frame dimensions {width}x{height} (or exceeds the area cap)",
                    pixels.len()
                ),
            ));
        }
        Ok(Frame {
            width,
            height,
            pixels,
        })
    }

    /// A frame filled with one colour.
    ///
    /// # Errors
    /// Propagates [`Frame::new`]'s `frame_size` refusal.
    pub fn filled(width: u32, height: u32, colour: [f32; 4]) -> Result<Frame, CompositeError> {
        let count = (width as usize) * (height as usize);
        Frame::new(width, height, vec![colour; count])
    }

    /// Frame width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Frame height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The row-major pixels.
    pub fn pixels(&self) -> &[[f32; 4]] {
        &self.pixels
    }

    /// One pixel by `(x, y)`; callers keep coordinates in range.
    pub fn pixel(&self, x: u32, y: u32) -> [f32; 4] {
        self.pixels[(y as usize) * (self.width as usize) + (x as usize)]
    }

    /// Bilinear sample at continuous coordinates, edge-clamped.
    /// Coordinates are in pixel units, pixel centres on integers.
    pub fn sample_bilinear(&self, sx: f32, sy: f32) -> [f32; 4] {
        let max_x = (self.width - 1) as f32;
        let max_y = (self.height - 1) as f32;
        let cx = sx.clamp(0.0, max_x);
        let cy = sy.clamp(0.0, max_y);
        let x0 = cx.floor() as u32;
        let y0 = cy.floor() as u32;
        let x1 = (x0 + 1).min(self.width - 1);
        let y1 = (y0 + 1).min(self.height - 1);
        let fx = cx - x0 as f32;
        let fy = cy - y0 as f32;
        let mut out = [0.0f32; 4];
        for (c, slot) in out.iter_mut().enumerate() {
            let top = self.pixel(x0, y0)[c] * (1.0 - fx) + self.pixel(x1, y0)[c] * fx;
            let bottom = self.pixel(x0, y1)[c] * (1.0 - fx) + self.pixel(x1, y1)[c] * fx;
            *slot = top * (1.0 - fy) + bottom * fy;
        }
        out
    }

    /// Exports to sRGB-encoded RGBA8 bytes (see the crate docs
    /// for the quantization rule).
    pub fn to_rgba8(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.pixels.len() * 4);
        for px in &self.pixels {
            for (i, &v) in px.iter().enumerate() {
                let encoded = if i == 3 {
                    v.clamp(0.0, 1.0)
                } else {
                    linear_to_srgb(v.clamp(0.0, 1.0))
                };
                bytes.push((encoded * 255.0).round() as u8);
            }
        }
        bytes
    }

    /// The frame hash: lowercase hex SHA-256 of the RGBA8 bytes.
    pub fn hash(&self) -> String {
        let bytes = self.to_rgba8();
        let digest = Sha256::digest(&bytes);
        let mut out = String::with_capacity(64);
        for byte in digest {
            out.push_str(&format!("{byte:02x}"));
        }
        out
    }

    /// Builds a frame from sRGB-encoded RGBA8 bytes, decoding RGB
    /// to linear light; alpha passes through unencoded.
    ///
    /// # Errors
    /// Returns `frame_size` on bad dimensions or byte count.
    pub fn from_rgba8(width: u32, height: u32, bytes: &[u8]) -> Result<Frame, CompositeError> {
        let count = (width as usize) * (height as usize);
        if bytes.len() != count * 4 {
            return Err(CompositeError::new(
                "frame_size",
                format!(
                    "byte count {} does not match frame dimensions {width}x{height}",
                    bytes.len()
                ),
            ));
        }
        let mut pixels = Vec::with_capacity(count);
        let (chunks, _remainder) = bytes.as_chunks::<4>();
        for chunk in chunks {
            pixels.push([
                srgb_to_linear(chunk[0] as f32 / 255.0),
                srgb_to_linear(chunk[1] as f32 / 255.0),
                srgb_to_linear(chunk[2] as f32 / 255.0),
                chunk[3] as f32 / 255.0,
            ]);
        }
        Frame::new(width, height, pixels)
    }
}

/// The exact sRGB electro-optical transfer function (decode).
pub fn srgb_to_linear(v: f32) -> f32 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// The exact inverse sRGB transfer function (encode).
pub fn linear_to_srgb(v: f32) -> f32 {
    if v <= 0.0031308 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// Rec.709 luma of a linear RGB triple.
pub fn luma(rgb: [f32; 3]) -> f32 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}
