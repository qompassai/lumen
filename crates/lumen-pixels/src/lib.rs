//! lumen-pixels — deterministic sprite pixel operations (shared core).
//!
//! A small, self-contained crate of pixel-exact operations over
//! bounded RGBA rasters, for the estate's sprite pipeline. Every
//! operation is a pure function of its inputs (D-1397): the same
//! image and parameters always yield byte-identical output, with no
//! clocks, randomness, or hash-map iteration anywhere on the path.
//!
//! # Home and independence
//!
//! This crate depends on no engine crate, on the lumen-composite /
//! boneguide / lumen-parallax precedent: lumen owns the tree, and
//! lumen and torogao each bundle and consume the crate on their
//! own; neither engine is a runtime dependency of the other. The
//! crate is the sprite-tooling home for the run-2 Aseprite-extension
//! ports: [`clean_rotate`] landed first; the Adopt Pixels denoise
//! port composes here as a sibling module when its lane lands
//! (composition is a separate act — the two ports take independent
//! branches off lumen main).
//!
//! # Surface
//!
//! - [`RgbaImage`] — a bounded, validated RGBA raster.
//! - [`clean_rotate`] — the CleanEdge cluster-preserving rotation
//!   (RUN2-31), a Rust re-authoring of the Clean Rotate Aseprite
//!   extension's mechanism from its Lua behavioural spec.

#![forbid(unsafe_code)]

pub mod clean_rotate;

pub use clean_rotate::{CleanRotateParams, RotatedImage, clean_rotate};

/// One RGBA pixel: 8 bits per channel, straight (non-premultiplied)
/// alpha, in `[r, g, b, a]` order.
pub type Rgba = [u8; 4];

/// The fully transparent pixel; also the value out-of-bounds samples
/// read as, matching the source tools' sampling convention.
pub const TRANSPARENT: Rgba = [0, 0, 0, 0];

/// Maximum pixel count accepted for any image this crate touches
/// (input or output). Bounds allocation and per-pixel work for every
/// operation: at most `IMAGE_PIXEL_COUNT_MAX` texels are ever held
/// or produced by one call.
pub const IMAGE_PIXEL_COUNT_MAX: usize = 1 << 26;

/// A bounded RGBA raster, row-major, top row first.
///
/// Construction validates the shape contract (non-zero dimensions,
/// pixel count within [`IMAGE_PIXEL_COUNT_MAX`], buffer length
/// exactly `width * height`), so every value of this type is safe
/// to index by construction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RgbaImage {
    width: u32,
    height: u32,
    pixels: Vec<Rgba>,
}

impl RgbaImage {
    /// Builds an image from parts, validating the shape contract.
    ///
    /// # Errors
    ///
    /// Returns [`PixelsError`] on a zero dimension, a pixel count
    /// over [`IMAGE_PIXEL_COUNT_MAX`], or a buffer whose length is
    /// not exactly `width * height`.
    pub fn new(width: u32, height: u32, pixels: Vec<Rgba>) -> Result<Self, PixelsError> {
        if width == 0 || height == 0 {
            return Err(PixelsError::EmptyImage);
        }
        let expected = usize::try_from(width)
            .ok()
            .and_then(|w| usize::try_from(height).ok().and_then(|h| w.checked_mul(h)))
            .ok_or(PixelsError::PixelBudgetExceeded {
                pixels: usize::MAX,
                max: IMAGE_PIXEL_COUNT_MAX,
            })?;
        if expected > IMAGE_PIXEL_COUNT_MAX {
            return Err(PixelsError::PixelBudgetExceeded {
                pixels: expected,
                max: IMAGE_PIXEL_COUNT_MAX,
            });
        }
        if pixels.len() != expected {
            return Err(PixelsError::PixelCountMismatch {
                expected,
                actual: pixels.len(),
            });
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    /// Image width in pixels.
    #[must_use]
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Image height in pixels.
    #[must_use]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The pixel buffer, row-major, top row first.
    #[must_use]
    pub fn pixels(&self) -> &[Rgba] {
        &self.pixels
    }

    /// The pixel at `(x, y)`.
    ///
    /// # Panics
    ///
    /// Panics if `x >= width` or `y >= height`; coordinates are an
    /// internal contract, validated by callers before the call.
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> Rgba {
        assert!(
            x < self.width && y < self.height,
            "pixel coordinate out of bounds"
        );
        let index = (y as usize) * (self.width as usize) + (x as usize);
        self.pixels[index]
    }
}

/// Failures the crate's operations can return. Every variant is an
/// input-validation failure: the operations themselves are total
/// over validated inputs.
#[derive(Clone, Debug, PartialEq)]
pub enum PixelsError {
    /// A zero width or height was supplied.
    EmptyImage,
    /// The pixel buffer length did not match `width * height`.
    PixelCountMismatch {
        /// The length the shape requires.
        expected: usize,
        /// The length supplied.
        actual: usize,
    },
    /// The image exceeds the crate's pixel budget.
    PixelBudgetExceeded {
        /// The offending pixel count.
        pixels: usize,
        /// The budget it exceeded.
        max: usize,
    },
    /// The rotation angle was NaN or infinite.
    NonFiniteAngle {
        /// The offending angle, in degrees.
        angle_deg: f64,
    },
}

impl core::fmt::Display for PixelsError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::EmptyImage => write!(f, "image has a zero dimension"),
            Self::PixelCountMismatch { expected, actual } => {
                write!(
                    f,
                    "pixel buffer length {actual} does not match shape {expected}"
                )
            }
            Self::PixelBudgetExceeded { pixels, max } => {
                write!(f, "pixel count {pixels} exceeds budget {max}")
            }
            Self::NonFiniteAngle { angle_deg } => {
                write!(f, "rotation angle {angle_deg} degrees is not finite")
            }
        }
    }
}

impl std::error::Error for PixelsError {}
