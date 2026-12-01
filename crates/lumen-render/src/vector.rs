//! Vector levels as a frame source for the render stage.
//!
//! The stage's standing route rasterizes evaluated sprite
//! poses; the vector route (OpenToonz walk Item 2, Owner
//! ruling 2026-12-01) enters alongside it through this
//! module: a `lumen-vector-level/1` document renders to the
//! same [`FrameBuffer`] the sprite route produces, so
//! downstream consumers see one frame type whichever route
//! drew it. Consumption is through the render stage — the
//! existing asset path — because the exposure track (Item 1)
//! has not landed in the clip model yet; when it does, a
//! vector level becomes an exposable asset behind the same
//! frame type without a second format.
//!
//! All rasterization rules are `lumen-vector`'s own contract
//! (fixed supersampling AA, painter's order, premultiplied
//! source-over); this module only adapts the frame type.

use lumen_vector::{VectorLevel, render as render_vector};

use crate::{FrameBuffer, RenderResult, malformed};

/// Renders a vector level to a frame of the requested size
/// over the given background (straight RGBA, `[0, 1]`).
pub fn render_vector_level(
    level: &VectorLevel,
    width: u32,
    height: u32,
    background: [f32; 4],
) -> RenderResult<FrameBuffer> {
    let frame = render_vector(level, width, height, background)
        .map_err(|e| malformed(format!("vector level refused at render: {e}")))?;
    FrameBuffer::from_rgba(frame.width(), frame.height(), frame.pixels().to_vec())
}
