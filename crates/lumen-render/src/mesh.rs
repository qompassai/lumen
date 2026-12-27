//! Textured-triangle drawing — the mesh half of the
//! rasterization contract in the crate docs.
//!
//! The sprite route (`Scene`) draws atlas cells under affine
//! transforms; this route draws explicit triangles, for mesh
//! sources (Live2D art meshes are the first) whose geometry
//! is not a cell grid. Everything else is shared with the
//! sprite route: the framebuffer starts at the stage
//! background (premultiplied), compositing is source-over in
//! premultiplied f32 in the order draws are supplied
//! (painter's order — ordering is the caller's contract, as
//! with the rig's binding order in the sprite route), and
//! quantization is contract rule 6. The frame hash is the
//! same SHA-256 over the final RGBA8 bytes.
//!
//! Sampling is nearest-texel, as in rule 4: a canvas pixel
//! whose centre falls inside a triangle samples the texel at
//! `floor` of its barycentric-interpolated texture
//! coordinates. A pixel centre exactly on an edge counts as
//! inside (all barycentric coordinates `>= 0`); a shared edge
//! therefore draws twice with the same source, which is
//! deterministic and, for opaque texels, invisible. A
//! degenerate triangle (zero signed area) draws nothing.

use crate::{AtlasImage, FrameBuffer, RenderResult, Stage, premultiply, quantize};

/// One textured triangle: canvas-pixel vertex positions and
/// the texture-pixel coordinates they sample.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TexturedTriangle {
    /// Canvas pixel coordinates of the three vertices.
    pub canvas: [[f32; 2]; 3],
    /// Texture pixel coordinates of the three vertices.
    pub texels: [[f32; 2]; 3],
}

/// One drawable mesh: a texture, an opacity multiplier in
/// `[0, 1]` applied to the source texels, and its triangles
/// in draw order.
#[derive(Debug, Clone, PartialEq)]
pub struct MeshDraw<'a> {
    /// The texture the triangles sample.
    pub texture: &'a AtlasImage,
    /// Source opacity multiplier, clamped to `[0, 1]`.
    pub opacity: f32,
    /// The triangles, drawn in slice order.
    pub triangles: &'a [TexturedTriangle],
}

/// Renders mesh draws over the stage background into a
/// frame, under the contract described in the module docs.
pub fn render_meshes(stage: &Stage, draws: &[MeshDraw]) -> RenderResult<FrameBuffer> {
    let pixel_count = (stage.width as usize) * (stage.height as usize);
    let mut buffer = vec![0.0f32; pixel_count * 4];
    let background = premultiply(stage.background);
    for pixel in buffer.as_chunks_mut::<4>().0 {
        pixel.copy_from_slice(&background);
    }
    for draw in draws {
        let opacity = draw.opacity.clamp(0.0, 1.0);
        if opacity <= 0.0 {
            continue;
        }
        for triangle in draw.triangles {
            draw_triangle(&mut buffer, stage, draw.texture, opacity, triangle);
        }
    }
    Ok(FrameBuffer {
        width: stage.width,
        height: stage.height,
        rgba: quantize(&buffer),
    })
}

/// Rasterizes one triangle into the premultiplied
/// framebuffer (barycentric coverage, nearest texel,
/// source-over).
fn draw_triangle(
    buffer: &mut [f32],
    stage: &Stage,
    texture: &AtlasImage,
    opacity: f32,
    triangle: &TexturedTriangle,
) {
    let [p0, p1, p2] = triangle.canvas;
    let area2 = (p1[0] - p0[0]) * (p2[1] - p0[1]) - (p2[0] - p0[0]) * (p1[1] - p0[1]);
    if area2 == 0.0 || !area2.is_finite() {
        return;
    }
    let inv_area = 1.0 / area2;
    let min_x = p0[0].min(p1[0]).min(p2[0]);
    let max_x = p0[0].max(p1[0]).max(p2[0]);
    let min_y = p0[1].min(p1[1]).min(p2[1]);
    let max_y = p0[1].max(p1[1]).max(p2[1]);
    if !min_x.is_finite() || !max_x.is_finite() || !min_y.is_finite() || !max_y.is_finite() {
        return;
    }
    let x0 = (min_x.floor() as i64).clamp(0, i64::from(stage.width));
    let y0 = (min_y.floor() as i64).clamp(0, i64::from(stage.height));
    let x1 = (max_x.ceil() as i64).clamp(0, i64::from(stage.width));
    let y1 = (max_y.ceil() as i64).clamp(0, i64::from(stage.height));
    let tex_width = texture.width() as f32;
    let tex_height = texture.height() as f32;
    for y in y0..y1 {
        for x in x0..x1 {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            // Barycentric coordinates of the pixel centre.
            let w0 = ((p1[0] - px) * (p2[1] - py) - (p2[0] - px) * (p1[1] - py)) * inv_area;
            let w1 = ((p2[0] - px) * (p0[1] - py) - (p0[0] - px) * (p2[1] - py)) * inv_area;
            let w2 = 1.0 - w0 - w1;
            if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                continue;
            }
            let u = w0 * triangle.texels[0][0]
                + w1 * triangle.texels[1][0]
                + w2 * triangle.texels[2][0];
            let v = w0 * triangle.texels[0][1]
                + w1 * triangle.texels[1][1]
                + w2 * triangle.texels[2][1];
            if !u.is_finite()
                || !v.is_finite()
                || u < 0.0
                || v < 0.0
                || u >= tex_width
                || v >= tex_height
            {
                continue;
            }
            let texel = texture.texel(u as u32, v as u32);
            let mut src = premultiply(texel);
            for channel in &mut src {
                *channel *= opacity;
            }
            let index = ((y as usize) * (stage.width as usize) + (x as usize)) * 4;
            let keep = 1.0 - src[3];
            for channel in 0..4 {
                buffer[index + channel] = src[channel] + buffer[index + channel] * keep;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Stage;

    fn stage() -> Stage {
        Stage::new(8, 8, [0, 0, 0, 0], 1.0, [0.0, 0.0]).unwrap()
    }

    fn solid_texture() -> AtlasImage {
        AtlasImage::from_rgba(2, 2, [255, 0, 0, 255].repeat(4)).unwrap()
    }

    #[test]
    fn a_full_quad_renders_and_hashes_stably() {
        let texture = solid_texture();
        let triangles = [
            TexturedTriangle {
                canvas: [[0.0, 0.0], [8.0, 0.0], [8.0, 8.0]],
                texels: [[0.0, 0.0], [2.0, 0.0], [2.0, 2.0]],
            },
            TexturedTriangle {
                canvas: [[0.0, 0.0], [8.0, 8.0], [0.0, 8.0]],
                texels: [[0.0, 0.0], [2.0, 2.0], [0.0, 2.0]],
            },
        ];
        let draw = MeshDraw {
            texture: &texture,
            opacity: 1.0,
            triangles: &triangles,
        };
        let frame = render_meshes(&stage(), &[draw]).unwrap();
        assert_eq!(frame.pixel(4, 4), [255, 0, 0, 255]);
        let again = render_meshes(
            &stage(),
            &[MeshDraw {
                texture: &texture,
                opacity: 1.0,
                triangles: &triangles,
            }],
        )
        .unwrap();
        assert_eq!(frame.hash(), again.hash());
    }

    #[test]
    fn degenerate_and_transparent_draws_paint_nothing() {
        let texture = solid_texture();
        let degenerate = [TexturedTriangle {
            canvas: [[1.0, 1.0], [2.0, 2.0], [3.0, 3.0]],
            texels: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]],
        }];
        let frame = render_meshes(
            &stage(),
            &[MeshDraw {
                texture: &texture,
                opacity: 1.0,
                triangles: &degenerate,
            }],
        )
        .unwrap();
        assert!(frame.pixels().iter().all(|byte| *byte == 0));
        let quad = [TexturedTriangle {
            canvas: [[0.0, 0.0], [8.0, 0.0], [8.0, 8.0]],
            texels: [[0.0, 0.0], [2.0, 0.0], [2.0, 2.0]],
        }];
        let frame = render_meshes(
            &stage(),
            &[MeshDraw {
                texture: &texture,
                opacity: 0.0,
                triangles: &quad,
            }],
        )
        .unwrap();
        assert!(frame.pixels().iter().all(|byte| *byte == 0));
    }
}
