//! The deterministic CPU proof rasterizer: depth-buffered,
//! flat-shaded triangles over posed draw items. Same law as
//! lumen-render — a pure function of its inputs, byte-identical
//! frames. This is the headless gate surface for the layer, not
//! a production GPU path.
//!
//! Named simplifications (they bound the proof, not the layer):
//! a triangle with any vertex behind the camera is dropped
//! whole rather than clipped; shading is one fixed directional
//! light with a 0.3 ambient floor.
//!
//! Toon finish (E4): an item whose material carries a
//! [`crate::spec::ToonFinish`] binding shades by band instead
//! of the continuous term — the lit value is quantized at the
//! binding's two ramp thresholds into shadow / mid / highlight
//! bands, the shadow and highlight bands are multiplied by
//! their tints, a banded rim (face normal vs the view
//! direction to the face centroid, past a grazing threshold)
//! adds the highlight tint,
//! and a post pass draws lines where the depth buffer breaks
//! (silhouette and internal edges) in the binding's shadow
//! tint darkened. Items without a binding take the legacy
//! path below, byte-identical to before.

use sha2::{Digest, Sha256};
use std::ops::{Mul, Sub};

use crate::anim::DrawItem;
use crate::math::{Mat4, Vec3};

#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    /// Row-major RGB, `width * height * 3` bytes.
    pub rgb: Vec<u8>,
}

impl Frame {
    pub fn sha256_hex(&self) -> String {
        let mut h = Sha256::new();
        h.update(&self.rgb);
        h.finalize().iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Count of pixels that differ from the clear colour — the
    /// "something is on screen" measure the gates use.
    pub fn lit_pixels(&self) -> usize {
        self.rgb
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|p| *p != CLEAR.as_slice())
            .count()
    }
}

pub(crate) const CLEAR: [u8; 3] = [14, 16, 22];
pub(crate) const LIGHT_DIR: Vec3 = Vec3 {
    x: -0.4,
    y: 0.85,
    z: 0.45,
};

/// Render `items` through `view` and `proj` into a
/// `width` x `height` frame.
pub fn render(items: &[DrawItem], view: Mat4, proj: Mat4, width: usize, height: usize) -> Frame {
    let mut rgb = vec![0u8; width * height * 3];
    for px in rgb.as_chunks_mut::<3>().0 {
        px.copy_from_slice(&CLEAR);
    }
    let mut depth = vec![f64::INFINITY; width * height];
    // Per-pixel line colour for toon-bound items (E4); only
    // read by the line pass, and only where a toon item won
    // the pixel.
    let mut line = vec![[0u8; 3]; width * height];
    let mut any_toon = false;
    let mvp = proj.mul(view);
    let light = LIGHT_DIR.normalize();
    // Camera eye in world space, for the rim term.
    let eye = view.inverse().map(|inv| inv.translation());
    for item in items {
        for tri in item.indices.as_chunks::<3>().0 {
            let w0 = item.positions[tri[0] as usize];
            let w1 = item.positions[tri[1] as usize];
            let w2 = item.positions[tri[2] as usize];
            let c0 = mvp.transform_vec4(w0.x, w0.y, w0.z, 1.0);
            let c1 = mvp.transform_vec4(w1.x, w1.y, w1.z, 1.0);
            let c2 = mvp.transform_vec4(w2.x, w2.y, w2.z, 1.0);
            if c0[3] <= 1e-6 || c1[3] <= 1e-6 || c2[3] <= 1e-6 {
                continue; // behind the camera: dropped whole (named above)
            }
            let ndc = [c0, c1, c2].map(|c| [c[0] / c[3], c[1] / c[3], c[2] / c[3]]);
            let scr = ndc.map(|n| {
                [
                    (n[0] * 0.5 + 0.5) * width as f64,
                    (1.0 - (n[1] * 0.5 + 0.5)) * height as f64,
                    n[2],
                ]
            });
            // Flat shading from the world-space face normal.
            let n = w1.sub(w0).cross(w2.sub(w0)).normalize();
            let (col, tri_line) = match (&item.toon, eye) {
                (Some(toon), Some(eye)) => {
                    any_toon = true;
                    let lit = n.dot(light);
                    // Band the lit value at the binding's
                    // thresholds; the band's centre is its
                    // level, the band's tint its colour.
                    let (level, tint) = if lit < toon.ramp_low {
                        (toon.ramp_low * 0.5, toon.shadow_tint)
                    } else if lit < toon.ramp_high {
                        ((toon.ramp_low + toon.ramp_high) * 0.5, [1.0, 1.0, 1.0])
                    } else {
                        ((toon.ramp_high + 1.0) * 0.5, toon.highlight_tint)
                    };
                    // Rim: grazing faces pick up the
                    // highlight tint, scaled by the binding.
                    let centroid = Vec3 {
                        x: (w0.x + w1.x + w2.x) / 3.0,
                        y: (w0.y + w1.y + w2.y) / 3.0,
                        z: (w0.z + w1.z + w2.z) / 3.0,
                    };
                    let view_dir = eye.sub(centroid).normalize();
                    // Rim is a band too, not a gradient: past
                    // the grazing threshold the face takes the
                    // binding's full rim strength, else none —
                    // so a toon frame's colours stay countable.
                    let rim = if n.dot(view_dir).abs() < 0.35 {
                        toon.rim_strength
                    } else {
                        0.0
                    };
                    let col = [0usize, 1, 2].map(|k| {
                        let base = item.color[k] * tint[k] * level;
                        let glow = item.color[k] * toon.highlight_tint[k] * rim;
                        ((base + glow) * 255.0).clamp(0.0, 255.0) as u8
                    });
                    let line_col = [0usize, 1, 2]
                        .map(|k| (toon.shadow_tint[k] * 0.3 * 255.0).clamp(0.0, 255.0) as u8);
                    (col, Some(line_col))
                }
                _ => {
                    let shade = 0.3 + 0.7 * n.dot(light).max(0.0);
                    let col = [
                        (item.color[0] * shade * 255.0).clamp(0.0, 255.0) as u8,
                        (item.color[1] * shade * 255.0).clamp(0.0, 255.0) as u8,
                        (item.color[2] * shade * 255.0).clamp(0.0, 255.0) as u8,
                    ];
                    (col, None)
                }
            };
            raster_tri(
                &mut rgb, &mut depth, &mut line, width, height, scr, col, tri_line,
            );
        }
    }
    if any_toon {
        draw_lines(&mut rgb, &depth, &line, width, height);
    }
    Frame { width, height, rgb }
}

/// The line pass (E4): a foreground pixel whose right or
/// down neighbour is background, or nearer by more than the
/// depth-break threshold, takes its line colour. Deterministic
/// by construction — a pure function of the depth buffer.
fn draw_lines(rgb: &mut [u8], depth: &[f64], line: &[[u8; 3]], width: usize, height: usize) {
    // Neighbour offsets: right, down. A break is a neighbour
    // behind this pixel by >3% + 0.005 in NDC depth.
    for y in 0..height {
        for x in 0..width {
            let at = y * width + x;
            let d = depth[at];
            if !d.is_finite() || line[at] == [0, 0, 0] {
                continue;
            }
            let mut breaks = false;
            for (nx, ny) in [(x + 1, y), (x, y + 1)] {
                if nx >= width || ny >= height {
                    breaks = true; // frame edge is a silhouette
                    continue;
                }
                let nd = depth[ny * width + nx];
                if !nd.is_finite() || nd > d * 1.03 + 0.005 {
                    breaks = true;
                }
            }
            if breaks {
                rgb[at * 3..at * 3 + 3].copy_from_slice(&line[at]);
            }
        }
    }
}

fn edge(ax: f64, ay: f64, bx: f64, by: f64, px: f64, py: f64) -> f64 {
    (px - ax) * (by - ay) - (py - ay) * (bx - ax)
}

#[allow(clippy::too_many_arguments)]
fn raster_tri(
    rgb: &mut [u8],
    depth: &mut [f64],
    line: &mut [[u8; 3]],
    width: usize,
    height: usize,
    s: [[f64; 3]; 3],
    col: [u8; 3],
    tri_line: Option<[u8; 3]>,
) {
    let area = edge(s[0][0], s[0][1], s[1][0], s[1][1], s[2][0], s[2][1]);
    if area == 0.0 {
        return;
    }
    let min_x = s[0][0].min(s[1][0]).min(s[2][0]).floor().max(0.0) as usize;
    let min_y = s[0][1].min(s[1][1]).min(s[2][1]).floor().max(0.0) as usize;
    let max_x = s[0][0].max(s[1][0]).max(s[2][0]).ceil().min(width as f64) as usize;
    let max_y = s[0][1].max(s[1][1]).max(s[2][1]).ceil().min(height as f64) as usize;
    for y in min_y..max_y {
        for x in min_x..max_x {
            let (px, py) = (x as f64 + 0.5, y as f64 + 0.5);
            let w0 = edge(s[1][0], s[1][1], s[2][0], s[2][1], px, py) / area;
            let w1 = edge(s[2][0], s[2][1], s[0][0], s[0][1], px, py) / area;
            let w2 = edge(s[0][0], s[0][1], s[1][0], s[1][1], px, py) / area;
            if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                continue;
            }
            let z = w0 * s[0][2] + w1 * s[1][2] + w2 * s[2][2];
            let at = y * width + x;
            if z < depth[at] {
                depth[at] = z;
                rgb[at * 3..at * 3 + 3].copy_from_slice(&col);
                // The winning item owns the line colour;
                // a legacy winner clears it.
                line[at] = tri_line.unwrap_or([0, 0, 0]);
            }
        }
    }
}
