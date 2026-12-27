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

const CLEAR: [u8; 3] = [14, 16, 22];
const LIGHT_DIR: Vec3 = Vec3 {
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
    let mvp = proj.mul(view);
    let light = LIGHT_DIR.normalize();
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
            let shade = 0.3 + 0.7 * n.dot(light).max(0.0);
            let col = [
                (item.color[0] * shade * 255.0).clamp(0.0, 255.0) as u8,
                (item.color[1] * shade * 255.0).clamp(0.0, 255.0) as u8,
                (item.color[2] * shade * 255.0).clamp(0.0, 255.0) as u8,
            ];
            raster_tri(&mut rgb, &mut depth, width, height, scr, col);
        }
    }
    Frame { width, height, rgb }
}

fn edge(ax: f64, ay: f64, bx: f64, by: f64, px: f64, py: f64) -> f64 {
    (px - ax) * (by - ay) - (py - ay) * (bx - ax)
}

fn raster_tri(
    rgb: &mut [u8],
    depth: &mut [f64],
    width: usize,
    height: usize,
    s: [[f64; 3]; 3],
    col: [u8; 3],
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
            }
        }
    }
}
