//! CPU rasterisation: steps walk the pieces, dots/stamps accumulate
//! into an f32 brush mask, and one alpha-over composite pass per
//! stroke colour writes the mask into the canvas (SPEC.md).

use crate::brush::BrushType;
use crate::prng::{SALT_JITTER, SALT_ROTATE, SALT_SCATTER_A, SALT_SCATTER_R, hash01};
use crate::spec::{PaintError, StrokeSpec};

const SALT_GRAIN: u64 = 77;
const SALT_TIP: u64 = 78;
/// Extra steps per end for marker/custom/image end caps.
pub const END_CAP_STEPS: u64 = 9;

/// One instanced step: the single data shape for dots and stamps.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub pos: [f64; 2],
    pub heading: f64,
    pub radius: f64,
    pub alpha: f64,
    pub index: u64,
    pub cap: bool,
}

/// Generate all steps for a stroke at density 1, in deterministic
/// order: start end-cap steps, walked steps, end end-cap steps.
pub fn generate_steps(spec: &StrokeSpec) -> Result<Vec<Step>, PaintError> {
    spec.validate()?;
    let total = spec.total_length();
    let dist = spec.step_distance();
    let base_radius = spec.brush.tip_diameter() / 2.0;
    let mut steps: Vec<Step> = Vec::new();
    let mut index: u64 = 0;

    let pressure_at = |spec: &StrokeSpec, d: f64, piece_pressure: f64| -> f64 {
        let t = if total > 0.0 { d / total } else { 0.0 };
        spec.pressure.value_at(d, total) * piece_pressure * spec.envelope_at(t)
    };

    if spec.brush.has_end_caps() && !spec.pieces.is_empty() {
        let first = &spec.pieces[0];
        let (pos, heading) = first.point_at(0.0);
        let p = pressure_at(spec, 0.0, first.piece_pressure());
        push_caps(&mut steps, &mut index, spec, pos, heading, p, base_radius);
    }

    let mut d_off = 0.0f64;
    for piece in &spec.pieces {
        let len = piece.length();
        if len > 0.0 {
            let n = ((len / dist).round() as u64).max(1);
            for i in 0..n {
                let s = (i as f64) * dist;
                let (pos, heading) = piece.point_at(s.min(len));
                let d = d_off + s.min(len);
                let p = pressure_at(spec, d, piece.piece_pressure());
                steps.push(make_step(spec, pos, heading, p, base_radius, index, false));
                index += 1;
            }
        }
        d_off += len;
    }

    if spec.brush.has_end_caps() && !spec.pieces.is_empty() {
        let last = &spec.pieces[spec.pieces.len() - 1];
        let (pos, heading) = last.point_at(last.length());
        let p = pressure_at(spec, total, last.piece_pressure());
        push_caps(&mut steps, &mut index, spec, pos, heading, p, base_radius);
    }

    Ok(steps)
}

fn push_caps(
    steps: &mut Vec<Step>,
    index: &mut u64,
    spec: &StrokeSpec,
    pos: [f64; 2],
    heading: f64,
    pressure: f64,
    base_radius: f64,
) {
    for j in 0..END_CAP_STEPS {
        // Linear ramp 0.85 .. 1.15 across the 9 cap steps.
        let ramp = 0.85 + 0.0375 * (j as f64);
        let mut step = make_step(
            spec,
            pos,
            heading,
            pressure * ramp,
            base_radius,
            *index,
            true,
        );
        step.alpha = (spec.brush.base_alpha() * 8.0).clamp(0.0, 1.0);
        steps.push(step);
        *index += 1;
    }
}

fn make_step(
    spec: &StrokeSpec,
    pos: [f64; 2],
    heading: f64,
    pressure: f64,
    base_radius: f64,
    index: u64,
    cap: bool,
) -> Step {
    let seed = spec.seed;
    let radius = (base_radius * pressure).max(0.0);
    // Scatter offset, hashed from (seed, step index).
    let u1 = hash01(seed, index, SALT_SCATTER_R);
    let u2 = hash01(seed, index, SALT_SCATTER_A);
    let off_r = spec.brush.scatter * radius * u1.sqrt();
    let off_a = u2 * std::f64::consts::TAU;
    let centre = [pos[0] + off_r * off_a.cos(), pos[1] + off_r * off_a.sin()];
    // Alpha: base rule x jitter (grain-scaled) x pressure presence.
    let jitter = 1.0 + (hash01(seed, index, SALT_JITTER) - 0.5) * spec.brush.grain;
    let mut alpha = spec.brush.base_alpha() * jitter;
    if spec.brush.brush_type == BrushType::Spray {
        alpha *= 0.35;
    }
    Step {
        pos: centre,
        heading,
        radius,
        alpha: alpha.clamp(0.0, 1.0),
        index,
        cap,
    }
}

fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    if e1 <= e0 {
        return if x < e0 { 0.0 } else { 1.0 };
    }
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The deterministic procedural stamp tip: 32x32, alpha = ink density.
pub fn tip_texture(seed: u64) -> [[f32; 32]; 32] {
    let mut tip = [[0f32; 32]; 32];
    for (j, row) in tip.iter_mut().enumerate() {
        for (i, cell) in row.iter_mut().enumerate() {
            let x = (i as f64 + 0.5) / 16.0 - 1.0;
            let y = (j as f64 + 0.5) / 16.0 - 1.0;
            let r = (x * x + y * y).sqrt();
            let base = (1.0 - r).clamp(0.0, 1.0);
            let noise = 0.65 + 0.35 * hash01(seed, (j * 32 + i) as u64, SALT_TIP);
            *cell = (base * noise) as f32;
        }
    }
    tip
}

/// An RGBA8 canvas surface.
#[derive(Debug, Clone, PartialEq)]
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Canvas {
    pub fn new(width: u32, height: u32) -> Self {
        Canvas {
            width,
            height,
            pixels: vec![0; (width * height * 4) as usize],
        }
    }

    /// SHA-256 of the raw RGBA bytes.
    pub fn hash(&self) -> String {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        h.update(&self.pixels);
        format!("{:x}", h.finalize())
    }

    /// Write the canvas as a PNG (RGBA8).
    pub fn to_png(&self) -> Result<Vec<u8>, PaintError> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, self.width, self.height);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc
                .write_header()
                .map_err(|e| PaintError::Json(e.to_string()))?;
            w.write_image_data(&self.pixels)
                .map_err(|e| PaintError::Json(e.to_string()))?;
        }
        Ok(out)
    }
}

/// Render one stroke into a fresh mask and composite it onto the
/// canvas with one alpha-over pass in the stroke's colour.
pub fn render_stroke(canvas: &mut Canvas, spec: &StrokeSpec) -> Result<(), PaintError> {
    let steps = generate_steps(spec)?;
    let (w, h) = (canvas.width as usize, canvas.height as usize);
    let mut mask = vec![0f32; w * h];
    let tip = if spec.brush.uses_stamps() {
        Some(tip_texture(spec.seed))
    } else {
        None
    };
    for step in &steps {
        match (spec.brush.brush_type, &tip) {
            (BrushType::Custom | BrushType::Image, Some(tip)) => {
                raster_stamp(&mut mask, w, h, spec, step, tip)
            }
            (BrushType::Marker, _) => raster_marker(&mut mask, w, h, spec, step),
            _ => raster_dot(&mut mask, w, h, spec, step),
        }
    }
    composite(canvas, &mask, spec.colour);
    Ok(())
}

fn raster_dot(mask: &mut [f32], w: usize, h: usize, spec: &StrokeSpec, step: &Step) {
    if step.radius <= 0.0 || step.alpha <= 0.0 {
        return;
    }
    let dot_r = if spec.brush.brush_type == BrushType::Spray {
        step.radius * 0.3
    } else {
        step.radius
    };
    if dot_r <= 0.0 {
        return;
    }
    let (x0, x1) = bbox(step.pos[0], dot_r, w);
    let (y0, y1) = bbox(step.pos[1], dot_r, h);
    let inner = spec.brush.sharpness;
    for py in y0..y1 {
        for px in x0..x1 {
            let dx = px as f64 + 0.5 - step.pos[0];
            let dy = py as f64 + 0.5 - step.pos[1];
            let q = (dx * dx + dy * dy).sqrt() / dot_r;
            if q > 1.0 {
                continue;
            }
            let mut a = 1.0 - smoothstep(inner, 1.0, q);
            // Paper specks: per-pixel hashed grain soaks up ink.
            let speck = hash01(
                spec.seed,
                ((py as u64) << 32) | (px as u64),
                SALT_GRAIN ^ step.index,
            );
            a *= 1.0 - spec.brush.grain * speck;
            let a = (a * step.alpha).clamp(0.0, 1.0) as f32;
            let cell = &mut mask[py * w + px];
            *cell += a * (1.0 - *cell);
        }
    }
}

fn raster_marker(mask: &mut [f32], w: usize, h: usize, spec: &StrokeSpec, step: &Step) {
    if step.radius <= 0.0 || step.alpha <= 0.0 {
        return;
    }
    let r = step.radius;
    let (x0, x1) = bbox(step.pos[0], r, w);
    let (y0, y1) = bbox(step.pos[1], r, h);
    // Stadium nib: axis perpendicular to travel.
    let axis = step.heading + std::f64::consts::FRAC_PI_2;
    let (ax, ay) = (axis.cos(), axis.sin());
    let half_len = r * (1.0 - spec.brush.marker_tip);
    let cap_r = (r * spec.brush.marker_tip).max(0.05);
    let feather = (1.0 - spec.brush.sharpness) * r + 0.5;
    for py in y0..y1 {
        for px in x0..x1 {
            let dx = px as f64 + 0.5 - step.pos[0];
            let dy = py as f64 + 0.5 - step.pos[1];
            let u = dx * ax + dy * ay;
            let v = -dx * ay + dy * ax;
            let du = (u.abs() - half_len).max(0.0);
            let sdf = (du * du + v * v).sqrt() - cap_r;
            let mut a = 1.0 - smoothstep(0.0, feather, sdf);
            let speck = hash01(
                spec.seed,
                ((py as u64) << 32) | (px as u64),
                SALT_GRAIN ^ step.index,
            );
            a *= 1.0 - spec.brush.grain * speck;
            let a = (a * step.alpha).clamp(0.0, 1.0) as f32;
            let cell = &mut mask[py * w + px];
            *cell += a * (1.0 - *cell);
        }
    }
}

fn raster_stamp(
    mask: &mut [f32],
    w: usize,
    h: usize,
    spec: &StrokeSpec,
    step: &Step,
    tip: &[[f32; 32]; 32],
) {
    if step.radius <= 0.0 || step.alpha <= 0.0 {
        return;
    }
    let r = step.radius;
    let rot = match spec.brush.rotate {
        crate::brush::RotateMode::None => 0.0,
        crate::brush::RotateMode::Random => {
            hash01(spec.seed, step.index, SALT_ROTATE) * std::f64::consts::TAU
        }
        crate::brush::RotateMode::Natural => step.heading,
    };
    let (x0, x1) = bbox(step.pos[0], r, w);
    let (y0, y1) = bbox(step.pos[1], r, h);
    let (c, s) = (rot.cos(), rot.sin());
    for py in y0..y1 {
        for px in x0..x1 {
            let dx = px as f64 + 0.5 - step.pos[0];
            let dy = py as f64 + 0.5 - step.pos[1];
            // Rotate the sample point back into tip space.
            let lx = (dx * c + dy * s) / r;
            let ly = (-dx * s + dy * c) / r;
            if !(-1.0..1.0).contains(&lx) || !(-1.0..1.0).contains(&ly) {
                continue;
            }
            let ti = (((lx + 1.0) / 2.0) * 32.0).floor() as usize;
            let tj = (((ly + 1.0) / 2.0) * 32.0).floor() as usize;
            let density = tip[tj.min(31)][ti.min(31)] as f64;
            let a = (density * step.alpha).clamp(0.0, 1.0) as f32;
            let cell = &mut mask[py * w + px];
            *cell += a * (1.0 - *cell);
        }
    }
}

fn bbox(centre: f64, radius: f64, limit: usize) -> (usize, usize) {
    let lo = ((centre - radius).floor() as i64).max(0) as usize;
    let hi = ((centre + radius).ceil() as i64).max(0) as usize;
    (lo, hi.min(limit))
}

/// One alpha-over composite pass: colour over canvas by mask
/// coverage (SPEC.md).
pub fn composite(canvas: &mut Canvas, mask: &[f32], colour: [u8; 4]) {
    let ca = colour[3] as f64 / 255.0;
    for (i, m) in mask.iter().enumerate() {
        if *m <= 0.0 {
            continue;
        }
        let eff = ca * (*m as f64);
        let base = i * 4;
        for ch in 0..3 {
            let dst = canvas.pixels[base + ch] as f64;
            let src = colour[ch] as f64;
            canvas.pixels[base + ch] = (src * eff + dst * (1.0 - eff)).round() as u8;
        }
        let da = canvas.pixels[base + 3] as f64 / 255.0;
        let na = eff + da * (1.0 - eff);
        canvas.pixels[base + 3] = (na * 255.0).round() as u8;
    }
}
