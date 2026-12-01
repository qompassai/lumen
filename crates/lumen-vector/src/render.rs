//! The deterministic rasterizer for `lumen-vector-level/1`.
//!
//! # The rasterization contract (what determinism means here)
//!
//! Rendering is a pure function of (level, target size,
//! background). The same level renders at any target
//! resolution — that resolution independence is the point of
//! the medium — and two renders of the same inputs produce
//! byte-identical RGBA8 on any IEEE-754 platform, because all
//! arithmetic is plain `f64` geometry / `f32` compositing in a
//! fixed operation order (Rust never contracts or
//! reassociates float operations).
//!
//! 1. The canvas is mapped into the target by the uniform
//!    scale `s = min(tw / cw, th / ch)`, centered: canvas
//!    point `(x, y)` lands at pixel `(ox + s*x, oy + s*y)`.
//!    Stroke widths scale by `s`.
//! 2. Every cubic segment is flattened into
//!    [`FLATTEN_STEPS`] equal-`t` subsegments. Fills are the
//!    flattened closed outline under the even-odd rule;
//!    strokes are the flattened polyline swept as capsules
//!    with the width interpolated between anchor widths.
//! 3. Anti-aliasing is fixed-rule supersampling: coverage is
//!    binary at [`SUPER_SAMPLE`]×[`SUPER_SAMPLE`] subpixels
//!    (a subpixel center inside the shape is covered), and
//!    each output pixel is the box average of its subpixels.
//!    No other AA rule exists in this renderer.
//! 4. Strokes composite in document (painter's) order,
//!    source-over in premultiplied `f32`, over the background
//!    (also premultiplied).
//! 5. Quantization unpremultiplies (`c / a` when `a > 0`,
//!    else 0), clamps to `[0, 1]`, and rounds `v * 255` with
//!    `f32::round` (half away from zero) — the same rule
//!    `lumen-render` states for its frames.
//! 6. Processing walks the frame in horizontal bands purely
//!    as a memory bound; banding does not change any value,
//!    because compositing is per-subpixel and strokes are
//!    applied in full order within every band.
//!
//! The frame hash is the lowercase hex SHA-256 of the final
//! RGBA8 bytes, row-major, no padding.

use crate::canonical::sha256_hex;
use crate::level::{Stroke, StrokeKind, VectorError, VectorLevel, VectorResult};

/// Supersampling factor per axis (fixed AA rule).
pub const SUPER_SAMPLE: u32 = 4;
/// Flattening subdivisions per cubic segment.
pub const FLATTEN_STEPS: usize = 24;
/// Maximum target axis length, in pixels.
pub const RENDER_AXIS_MAX: u32 = 16_384;
/// Output rows per processing band (memory bound only).
const BAND_ROWS: u32 = 32;

/// One rendered frame: RGBA8, row-major, no padding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedFrame {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl RenderedFrame {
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
        sha256_hex(&self.rgba)
    }
}

struct FlatPoint {
    x: f64,
    y: f64,
    w: f64,
}

/// Flattens a stroke into pixel-space polyline points with
/// per-point widths (width 0 for fills).
fn flatten(stroke: &Stroke, scale: f64, origin: [f64; 2]) -> Vec<FlatPoint> {
    let n = stroke.points.len();
    let segments = n - 1 + usize::from(stroke.closed);
    let map = |p: [f64; 2]| (origin[0] + p[0] * scale, origin[1] + p[1] * scale);
    let width_at = |index: usize| -> f64 {
        stroke
            .widths
            .as_ref()
            .map(|widths| widths[index % n] * scale)
            .unwrap_or(0.0)
    };
    let mut out: Vec<FlatPoint> = Vec::new();
    for seg in 0..segments {
        let p0 = stroke.points[seg % n];
        let p3 = stroke.points[(seg + 1) % n];
        let [c1, c2] = stroke.controls[seg];
        for step in 0..FLATTEN_STEPS {
            let t = step as f64 / FLATTEN_STEPS as f64;
            let (x, y) = cubic(p0, c1, c2, p3, t);
            let (mx, my) = map([x, y]);
            out.push(FlatPoint {
                x: mx,
                y: my,
                w: width_at(seg) + (width_at(seg + 1) - width_at(seg)) * t,
            });
        }
        let (ex, ey) = map(p3);
        out.push(FlatPoint {
            x: ex,
            y: ey,
            w: width_at(seg + 1),
        });
    }
    out
}

fn cubic(p0: [f64; 2], c1: [f64; 2], c2: [f64; 2], p3: [f64; 2], t: f64) -> (f64, f64) {
    let u = 1.0 - t;
    let a = u * u * u;
    let b = 3.0 * u * u * t;
    let c = 3.0 * u * t * t;
    let d = t * t * t;
    (
        a * p0[0] + b * c1[0] + c * c2[0] + d * p3[0],
        a * p0[1] + b * c1[1] + c * c2[1] + d * p3[1],
    )
}

fn point_segment_distance(px: f64, py: f64, a: &FlatPoint, b: &FlatPoint) -> (f64, f64) {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 {
        0.0
    } else {
        (((px - a.x) * dx + (py - a.y) * dy) / len2).clamp(0.0, 1.0)
    };
    let cx = a.x + dx * t;
    let cy = a.y + dy * t;
    let d = ((px - cx) * (px - cx) + (py - cy) * (py - cy)).sqrt();
    (d, t)
}

/// Renders a level at the requested target size over the
/// given background color (straight RGBA, components in
/// `[0, 1]`).
pub fn render(
    level: &VectorLevel,
    width: u32,
    height: u32,
    background: [f32; 4],
) -> VectorResult<RenderedFrame> {
    if width == 0 || height == 0 || width > RENDER_AXIS_MAX || height > RENDER_AXIS_MAX {
        return Err(VectorError {
            code: "LVL-301",
            message: format!("target {width}x{height} is outside the render bound"),
        });
    }
    let scale = (width as f64 / level.canvas[0]).min(height as f64 / level.canvas[1]);
    let origin = [
        (width as f64 - level.canvas[0] * scale) / 2.0,
        (height as f64 - level.canvas[1] * scale) / 2.0,
    ];
    let ss = SUPER_SAMPLE as usize;
    let sub_width = width as usize * ss;
    let mut rgba = vec![0u8; width as usize * height as usize * 4];
    let bg_premult = [
        background[0] * background[3],
        background[1] * background[3],
        background[2] * background[3],
        background[3],
    ];

    // Flatten every stroke once, in document order.
    let flattened: Vec<(usize, Vec<FlatPoint>)> = level
        .strokes
        .iter()
        .enumerate()
        .map(|(i, stroke)| (i, flatten(stroke, scale, origin)))
        .collect();

    let mut band_start = 0u32;
    while band_start < height {
        let band_rows = BAND_ROWS.min(height - band_start);
        let sub_rows = band_rows as usize * ss;
        let mut fb = vec![0f32; sub_width * sub_rows * 4];
        for i in (0..fb.len()).step_by(4) {
            fb[i..i + 4].copy_from_slice(&bg_premult);
        }
        let band_y0 = band_start as f64;
        let band_y1 = (band_start + band_rows) as f64;

        for (stroke_index, points) in &flattened {
            let stroke = &level.strokes[*stroke_index];
            let color64 = level
                .style_color(&stroke.style)
                .expect("parser resolved every style id");
            let color = [
                color64[0] as f32,
                color64[1] as f32,
                color64[2] as f32,
                color64[3] as f32,
            ];
            match stroke.kind {
                StrokeKind::Fill => {
                    apply_fill(&mut fb, sub_width, band_start, points, color);
                }
                StrokeKind::Stroke => {
                    apply_stroke(
                        &mut fb, sub_width, band_start, band_y0, band_y1, points, color,
                    );
                }
            }
        }

        // Downsample the band into the output frame.
        for row in 0..band_rows as usize {
            for x in 0..width as usize {
                let mut acc = [0f32; 4];
                for sy in 0..ss {
                    for sx in 0..ss {
                        let sub_index = ((row * ss + sy) * sub_width + (x * ss + sx)) * 4;
                        for c in 0..4 {
                            acc[c] += fb[sub_index + c];
                        }
                    }
                }
                let n = (ss * ss) as f32;
                let a = acc[3] / n;
                let out_index = (((band_start as usize + row) * width as usize) + x) * 4;
                for c in 0..3 {
                    let straight = if a > 0.0 { (acc[c] / n) / a } else { 0.0 };
                    rgba[out_index + c] = (straight.clamp(0.0, 1.0) * 255.0).round() as u8;
                }
                rgba[out_index + 3] = (a.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
        band_start += band_rows;
    }

    Ok(RenderedFrame {
        width,
        height,
        rgba,
    })
}

fn composite(fb: &mut [f32], sub_width: usize, sx: usize, sy: usize, color: [f32; 4]) {
    let index = (sy * sub_width + sx) * 4;
    let src_a = color[3];
    let inv = 1.0 - src_a;
    for c in 0..3 {
        fb[index + c] = color[c] * src_a + fb[index + c] * inv;
    }
    fb[index + 3] = src_a + fb[index + 3] * inv;
}

fn apply_fill(
    fb: &mut [f32],
    sub_width: usize,
    band_start: u32,
    polygon: &[FlatPoint],
    color: [f32; 4],
) {
    let ss = SUPER_SAMPLE as f64;
    let sub_rows = fb.len() / 4 / sub_width;
    let first_sub_row = band_start as usize * SUPER_SAMPLE as usize;
    for local_row in 0..sub_rows {
        let global_row = first_sub_row + local_row;
        let yc = (global_row as f64 + 0.5) / ss;
        let mut crossings: Vec<f64> = Vec::new();
        for i in 0..polygon.len() {
            let a = &polygon[i];
            let b = &polygon[(i + 1) % polygon.len()];
            if (a.y <= yc && b.y > yc) || (b.y <= yc && a.y > yc) {
                crossings.push(a.x + (yc - a.y) * (b.x - a.x) / (b.y - a.y));
            }
        }
        if crossings.len() < 2 {
            continue;
        }
        crossings.sort_by(|a, b| a.partial_cmp(b).expect("crossings are finite"));
        for pair in crossings.windows(2).step_by(2) {
            let sx_from = ((pair[0] * ss - 0.5).ceil() as i64).max(0) as usize;
            let sx_to = ((pair[1] * ss - 0.5).ceil() as i64).max(0) as usize;
            for sx in sx_from..sx_to.min(sub_width) {
                composite(fb, sub_width, sx, local_row, color);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_stroke(
    fb: &mut [f32],
    sub_width: usize,
    band_start: u32,
    band_y0: f64,
    band_y1: f64,
    polyline: &[FlatPoint],
    color: [f32; 4],
) {
    let ss = SUPER_SAMPLE as f64;
    let sub_rows = fb.len() / 4 / sub_width;
    let first_sub_row = band_start as usize * SUPER_SAMPLE as usize;
    for seg in 0..polyline.len().saturating_sub(1) {
        let a = &polyline[seg];
        let b = &polyline[seg + 1];
        let half = (a.w.max(b.w) / 2.0).max(0.5 / ss);
        let min_x = a.x.min(b.x) - half - 1.0 / ss;
        let max_x = a.x.max(b.x) + half + 1.0 / ss;
        let min_y = a.y.min(b.y) - half - 1.0 / ss;
        let max_y = a.y.max(b.y) + half + 1.0 / ss;
        if max_y < band_y0 || min_y > band_y1 {
            continue;
        }
        let sx_from = ((min_x * ss - 0.5).ceil() as i64).max(0) as usize;
        let sx_to = ((max_x * ss - 0.5).ceil() as i64).max(0) as usize;
        let sy_from = ((min_y * ss - 0.5).ceil() as i64).max(first_sub_row as i64) as usize;
        let sy_to = ((max_y * ss - 0.5).ceil() as i64).max(0) as usize;
        for global_sy in sy_from..sy_to.min(first_sub_row + sub_rows) {
            let local_sy = global_sy - first_sub_row;
            let cy = (global_sy as f64 + 0.5) / ss;
            for sx in sx_from..sx_to.min(sub_width) {
                let cx = (sx as f64 + 0.5) / ss;
                let (d, t) = point_segment_distance(cx, cy, a, b);
                let w_at = a.w + (b.w - a.w) * t;
                if d <= w_at / 2.0 {
                    composite(fb, sub_width, sx, local_sy, color);
                }
            }
        }
    }
}
