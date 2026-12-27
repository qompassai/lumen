//! Rendering a posed model through `lumen-render`'s mesh
//! route: each posed drawable becomes one mesh draw (its
//! triangles in index order, its texture, its posed
//! opacity), and draws are supplied in render order —
//! ascending (draw order, drawable index), painter's order.
//!
//! The model-to-canvas mapping is the renderer's contract
//! rule 3 with an identity transform: canvas pixel =
//! stage origin + pixels-per-unit × model position, with
//! the stage scaled so the output width maps the canvas
//! width. Texture coordinates map directly: texel =
//! (u × texture width, v × texture height) — moc3 UVs run
//! v-down from the texture's top-left, the same orientation
//! as the decoded image rows.
//!
//! Named v1 limits: clipping masks are not applied (the
//! raster path has no mask pass) and drawable flag bits are
//! not interpreted (every draw composites normal
//! source-over).

use lumen_render::mesh::{MeshDraw, TexturedTriangle, render_meshes};
use lumen_render::{AtlasImage, FrameBuffer, Stage};

use crate::eval::{PosedDrawable, render_order};
use crate::moc3::Moc3Model;
use crate::{Live2dResult, malformed, unsupported};

/// One rendered model frame plus its non-background pixel
/// count (the gate's non-blank measure).
#[derive(Debug)]
pub struct RenderOutcome {
    /// The rendered frame.
    pub frame: FrameBuffer,
    /// Pixels differing from the stage background.
    pub non_background_pixels: usize,
}

/// Renders a posed model at an output size over a
/// background. `textures` is indexed by the drawables'
/// texture numbers (the model set's FileReferences order).
pub fn render(
    model: &Moc3Model,
    posed: &[PosedDrawable],
    textures: &[AtlasImage],
    out_width: u32,
    out_height: u32,
    background: [u8; 4],
) -> Live2dResult<RenderOutcome> {
    if posed.len() != model.drawables.len() {
        return Err(malformed(format!(
            "pose carries {} drawables but the model has {}",
            posed.len(),
            model.drawables.len()
        )));
    }
    let canvas = &model.canvas;
    if canvas.width <= 0.0 || canvas.height <= 0.0 {
        return Err(malformed(format!(
            "canvas {}x{} is not positive",
            canvas.width, canvas.height
        )));
    }
    let scale = out_width as f32 / canvas.width;
    let stage = Stage::new(
        out_width,
        out_height,
        background,
        canvas.pixels_per_unit * scale,
        [canvas.origin[0] * scale, canvas.origin[1] * scale],
    )
    .map_err(|error| unsupported(format!("stage refused: {error}")))?;
    let mut triangle_sets: Vec<Vec<TexturedTriangle>> = Vec::with_capacity(posed.len());
    let mut draw_textures: Vec<usize> = Vec::with_capacity(posed.len());
    for posed_drawable in posed {
        let drawable = &model.drawables[posed_drawable.drawable];
        let texture_index = drawable.texture as usize;
        let texture = textures.get(texture_index).ok_or_else(|| {
            malformed(format!(
                "drawable '{}' names texture {texture_index} but {} texture(s) were supplied",
                drawable.id,
                textures.len()
            ))
        })?;
        let (tex_width, tex_height) = (texture.width() as f32, texture.height() as f32);
        let mut triangles = Vec::with_capacity(drawable.indices.len() / 3);
        for triple in drawable.indices.as_chunks::<3>().0 {
            let mut canvas_points = [[0.0_f32; 2]; 3];
            let mut texel_points = [[0.0_f32; 2]; 3];
            for (corner, vertex) in triple.iter().enumerate() {
                let vertex = *vertex as usize;
                canvas_points[corner] = [
                    stage.origin[0] + stage.pixels_per_unit * posed_drawable.positions[2 * vertex],
                    stage.origin[1]
                        + stage.pixels_per_unit * posed_drawable.positions[2 * vertex + 1],
                ];
                texel_points[corner] = [
                    drawable.uvs[2 * vertex] * tex_width,
                    drawable.uvs[2 * vertex + 1] * tex_height,
                ];
            }
            triangles.push(TexturedTriangle {
                canvas: canvas_points,
                texels: texel_points,
            });
        }
        triangle_sets.push(triangles);
        draw_textures.push(texture_index);
    }
    let draws: Vec<MeshDraw> = render_order(posed)
        .iter()
        .map(|index| MeshDraw {
            texture: &textures[draw_textures[*index]],
            opacity: posed[*index].opacity,
            triangles: &triangle_sets[*index],
        })
        .collect();
    let frame = render_meshes(&stage, &draws)
        .map_err(|error| unsupported(format!("mesh render refused: {error}")))?;
    let non_background_pixels = frame
        .pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| **pixel != background)
        .count();
    Ok(RenderOutcome {
        frame,
        non_background_pixels,
    })
}
