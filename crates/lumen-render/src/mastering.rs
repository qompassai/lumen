//! The float mastering entry point for the render stage
//! (OpenToonz walk Item 14, Owner ruling 2026-12-01).
//!
//! The stage's standing route quantizes to RGBA8 for
//! delivery (contract rule 6 in the crate docs). This module
//! is the mastering route alongside it: the same evaluated
//! pose renders into the renderer's premultiplied f32
//! buffer, unpremultiplies, and hands a [`FloatFrame`] to
//! `lumen-exr` — no RGBA8 quantization and no transfer
//! function anywhere on the path. The renderer's working
//! values are the values it composites in (texel values
//! normalized to `[0, 1]`, composited source-over); the
//! mastering path treats them as scene-linear and preserves
//! them at float precision, which is exactly the §2.5/§2.14
//! requirement (linear-space evaluation, float
//! intermediates, float sequence out).
//!
//! Integration point, stated honestly: this writer consumes
//! the render path's frames. When a scene is finished
//! through `lumen-composite`, that crate's output frames are
//! already linear-light f32 RGBA in the identical layout and
//! feed `lumen_exr::write_frame` directly — no conversion
//! and no forked renderer either way.
//!
//! Dual surfaces: [`MasteringSettings`] and
//! [`FrameMetadata`] are plain data — the engines' render
//! configuration constructs them by hand with named fields,
//! and code drives them at full precision; the `lumen-exr`
//! CLI exposes the same parameters as flags.

use lumen_engine::eval::Pose;
use lumen_engine::rig::Rig;

pub use lumen_exr::{
    FloatDepth, FloatFrame, FrameMetadata, MasterCompression, MasteringSettings, SequenceEntry,
    read_frame, sha256_hex, write_frame, write_sequence,
};

use crate::{RenderError, RenderResult, Scene};

impl Scene {
    /// Renders one evaluated pose to a float mastering
    /// frame: the premultiplied f32 buffer behind
    /// [`Scene::render`], unpremultiplied (`c / a` when
    /// `a > 0`, else 0), with no quantization and no
    /// transfer function applied.
    pub fn render_float(&self, rig: &Rig, pose: &Pose) -> RenderResult<FloatFrame> {
        let buffer = self.render_premultiplied(rig, pose)?;
        let mut pixels = Vec::with_capacity(buffer.len() / 4);
        for pixel in buffer.as_chunks::<4>().0 {
            let alpha = pixel[3];
            if alpha <= 0.0 {
                pixels.push([0.0, 0.0, 0.0, 0.0]);
            } else {
                pixels.push([pixel[0] / alpha, pixel[1] / alpha, pixel[2] / alpha, alpha]);
            }
        }
        FloatFrame::new(self.stage.width, self.stage.height, pixels).map_err(|error| {
            RenderError::new(
                "LMN-RND-006",
                format!("float mastering frame refused: {error}"),
            )
        })
    }

    /// Renders one evaluated pose and writes it as a
    /// mastering EXR (bytes), under the given metadata and
    /// settings.
    pub fn render_mastering_exr(
        &self,
        rig: &Rig,
        pose: &Pose,
        metadata: &FrameMetadata,
        settings: &MasteringSettings,
    ) -> RenderResult<Vec<u8>> {
        let frame = self.render_float(rig, pose)?;
        write_frame(&frame, metadata, settings).map_err(|error| {
            RenderError::new(
                "LMN-RND-006",
                format!("float mastering write refused: {error}"),
            )
        })
    }
}
