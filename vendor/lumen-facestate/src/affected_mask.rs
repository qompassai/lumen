//! Affected-vertex thumbnail mask — the DFEC mechanism of
//! SPEC.md Part B (Dayzuke Facial Expression Creator lane,
//! Owner ruling D14, 2026-12-19).
//!
//! Given a blendshape's per-vertex delta positions, the base
//! mesh, and per-vertex viewport projections (all host-side
//! data), this module computes the per-vertex weights, the
//! barycentric mask field over the thumbnail, the darkening
//! composite, the affected viewport rect, and the zoom rect.
//! Capturing the thumbnail and projecting world points are
//! host responsibilities (SPEC §B.8).
//!
//! This is lumen's own implementation of the shared spec,
//! written for this crate under the engine separation
//! doctrine (2026-12-19): the spec is the shared contract,
//! the implementations are separate, and nothing here
//! depends on any other engine's tree. The arithmetic is
//! the spec's arithmetic in the spec's order — agreement
//! with the independent oracle is bit-exact, and that
//! agreement is the equivalence proof.

use crate::error::{FacestateError, FacestateResult};
use crate::limits::{DFEC_PIXELS_MAX, DFEC_TRIANGLES_MAX, DFEC_VERTICES_MAX};

/// Malformed-input code for a shape violation (SPEC §B.1).
const MALFORMED: &str = "TG-FACESTATE-MALFORMED";

/// SPEC §B.2: a vertex reaches full weight at this fraction
/// of the peak delta magnitude.
pub const FULL_WEIGHT_FRACTION: f32 = 0.2;
/// SPEC §B.2: raw weights below this are zeroed (dead zone).
pub const WEIGHT_DEAD_ZONE: f32 = 0.01;
/// SPEC §B.6: a vertex counts toward the affected rect when
/// its delta magnitude exceeds this fraction of the peak.
pub const RECT_FRACTION: f32 = 0.01;
/// SPEC §B.5: the darkening floor for unaffected pixels.
pub const DARKEN_FLOOR: f32 = 0.25;
/// SPEC §B.4: degenerate-triangle area cutoff (on the signed
/// double area).
pub const MIN_DOUBLE_AREA: f32 = 1e-5;
/// SPEC §B.4: barycentric inside tolerance.
pub const INSIDE_TOLERANCE: f32 = -0.001;
/// SPEC §B.7: padding added to the affected rect's larger
/// side before zooming.
pub const ZOOM_PADDING: f32 = 0.06;

fn malformed(message: String) -> FacestateError {
    FacestateError::new(MALFORMED, message)
}

/// A viewport-space rectangle: min/max corners, viewport
/// units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewportRect {
    /// Minimum x.
    pub min_x: f32,
    /// Minimum y.
    pub min_y: f32,
    /// Maximum x.
    pub max_x: f32,
    /// Maximum y.
    pub max_y: f32,
}

impl ViewportRect {
    /// The full frame.
    pub const FULL: ViewportRect = ViewportRect {
        min_x: 0.0,
        min_y: 0.0,
        max_x: 1.0,
        max_y: 1.0,
    };

    /// Width (max_x − min_x).
    pub fn width(&self) -> f32 {
        self.max_x - self.min_x
    }

    /// Height (max_y − min_y).
    pub fn height(&self) -> f32 {
        self.max_y - self.min_y
    }

    /// Centre point.
    pub fn centre(&self) -> (f32, f32) {
        (
            (self.min_x + self.max_x) * 0.5,
            (self.min_y + self.max_y) * 0.5,
        )
    }
}

/// The computed mask field over a thumbnail, row-major in
/// viewport-pixel coordinates: `values[y * width + x]`.
#[derive(Debug, Clone, PartialEq)]
pub struct MaskField {
    /// Thumbnail width in pixels.
    pub width: usize,
    /// Thumbnail height in pixels.
    pub height: usize,
    /// Mask values in [0, 1] (values are barycentric blends
    /// of vertex weights; the blend itself is not
    /// re-clamped, matching the source — see SPEC §B.4).
    pub values: Vec<f32>,
}

impl MaskField {
    /// The mask value at pixel (x, y).
    pub fn get(&self, x: usize, y: usize) -> f32 {
        assert!(x < self.width && y < self.height, "pixel out of range");
        self.values[y * self.width + x]
    }
}

fn magnitude(v: [f32; 3]) -> f32 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn check_finite(input: &'static str, values: &[[f32; 3]]) -> FacestateResult<()> {
    for (index, v) in values.iter().enumerate() {
        if !v[0].is_finite() || !v[1].is_finite() || !v[2].is_finite() {
            return Err(malformed(format!(
                "non-finite value in {input} at vertex {index}"
            )));
        }
    }
    Ok(())
}

fn too_large(what: &'static str, size: usize, cap: usize) -> FacestateError {
    malformed(format!("{what} size {size} exceeds cap {cap}"))
}

/// SPEC §B.2: per-vertex weights from delta positions.
///
/// Returns `Ok(None)` when the peak delta magnitude is
/// zero — there is no mask. Returns `Ok(Some(weights))`
/// otherwise.
pub fn vertex_weights(deltas: &[[f32; 3]]) -> FacestateResult<Option<Vec<f32>>> {
    if deltas.len() > DFEC_VERTICES_MAX {
        return Err(too_large("vertices", deltas.len(), DFEC_VERTICES_MAX));
    }
    check_finite("deltas", deltas)?;
    let mut peak = 0.0f32;
    for d in deltas {
        peak = peak.max(magnitude(*d));
    }
    if peak <= 0.0 {
        return Ok(None);
    }
    let scale = FULL_WEIGHT_FRACTION * peak;
    let mut weights = Vec::with_capacity(deltas.len());
    for d in deltas {
        let raw = magnitude(*d) / scale;
        weights.push(if raw < WEIGHT_DEAD_ZONE {
            0.0
        } else {
            raw.min(1.0)
        });
    }
    Ok(Some(weights))
}

/// Inputs for [`compute_mask`], borrowed (SPEC §B.1).
#[derive(Debug, Clone, Copy)]
pub struct MaskInput<'a> {
    /// Base-mesh vertex positions.
    pub positions: &'a [[f32; 3]],
    /// Triangle indices, flat triples.
    pub triangles: &'a [u32],
    /// Last-frame blendshape delta positions.
    pub deltas: &'a [[f32; 3]],
    /// Per-vertex viewport projections (x, y, depth).
    pub viewport: &'a [[f32; 3]],
    /// Thumbnail width in pixels.
    pub width: usize,
    /// Thumbnail height in pixels.
    pub height: usize,
}

fn validate_shape(input: &MaskInput) -> FacestateResult<usize> {
    let n = input.positions.len();
    if input.deltas.len() != n || input.viewport.len() != n {
        return Err(malformed(format!(
            "vertex count mismatch: positions {}, deltas {}, viewport {}",
            n,
            input.deltas.len(),
            input.viewport.len()
        )));
    }
    if n > DFEC_VERTICES_MAX {
        return Err(too_large("vertices", n, DFEC_VERTICES_MAX));
    }
    if !input.triangles.len().is_multiple_of(3) {
        return Err(malformed(format!(
            "triangle index list length {} is not a multiple of 3",
            input.triangles.len()
        )));
    }
    if input.triangles.len() / 3 > DFEC_TRIANGLES_MAX {
        return Err(too_large(
            "triangles",
            input.triangles.len() / 3,
            DFEC_TRIANGLES_MAX,
        ));
    }
    for &index in input.triangles {
        let index = index as usize;
        if index >= n {
            return Err(malformed(format!(
                "triangle index {index} out of range for {n} vertices"
            )));
        }
    }
    if input.width == 0 || input.height == 0 {
        return Err(malformed("thumbnail width or height is zero".to_string()));
    }
    if input.width * input.height > DFEC_PIXELS_MAX {
        return Err(too_large(
            "pixels",
            input.width * input.height,
            DFEC_PIXELS_MAX,
        ));
    }
    check_finite("positions", input.positions)?;
    check_finite("deltas", input.deltas)?;
    check_finite("viewport", input.viewport)?;
    Ok(n)
}

/// The edge function of SPEC §B.4.
fn edge(a: [f32; 2], b: [f32; 2], q: [f32; 2]) -> f32 {
    (q[0] - a[0]) * (b[1] - a[1]) - (q[1] - a[1]) * (b[0] - a[0])
}

/// SPEC §B.3–B.4: rasterize the mask field.
///
/// Returns `Ok(None)` when the blendshape moves nothing
/// (peak delta zero) — there is no mask.
pub fn compute_mask(input: &MaskInput) -> FacestateResult<Option<MaskField>> {
    let n = validate_shape(input)?;
    let weights = match vertex_weights(input.deltas)? {
        None => return Ok(None),
        Some(w) => w,
    };

    // SPEC §B.3 — project to pixel space, keep depth.
    let scale_x = (input.width - 1) as f32;
    let scale_y = (input.height - 1) as f32;
    let mut projected: Vec<[f32; 3]> = Vec::with_capacity(n);
    for v in input.viewport {
        projected.push([v[0] * scale_x, v[1] * scale_y, v[2]]);
    }

    let mut values = vec![0.0f32; input.width * input.height];
    let max_x = (input.width - 1) as i64;
    let max_y = (input.height - 1) as i64;

    // Length was validated as a multiple of 3, so the
    // as_chunks remainder is empty.
    for tri in input.triangles.as_chunks::<3>().0 {
        let (ia, ib, ic) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        let (wa, wb, wc) = (weights[ia], weights[ib], weights[ic]);
        if wa.max(wb).max(wc) <= 0.0 {
            continue;
        }
        let pa = projected[ia];
        let pb = projected[ib];
        let pc = projected[ic];
        if pa[2] <= 0.0 || pb[2] <= 0.0 || pc[2] <= 0.0 {
            continue;
        }
        let a = [pa[0], pa[1]];
        let b = [pb[0], pb[1]];
        let c = [pc[0], pc[1]];
        let area = edge(a, b, c);
        if area.abs() <= MIN_DOUBLE_AREA {
            continue;
        }
        let lo_x = (a[0].min(b[0]).min(c[0]).floor() as i64).clamp(0, max_x);
        let hi_x = (a[0].max(b[0]).max(c[0]).ceil() as i64).clamp(0, max_x);
        let lo_y = (a[1].min(b[1]).min(c[1]).floor() as i64).clamp(0, max_y);
        let hi_y = (a[1].max(b[1]).max(c[1]).ceil() as i64).clamp(0, max_y);
        for y in lo_y..=hi_y {
            for x in lo_x..=hi_x {
                let q = [x as f32 + 0.5, y as f32 + 0.5];
                let la = edge(b, c, q) / area;
                let lb = edge(c, a, q) / area;
                let lc = edge(a, b, q) / area;
                if la < INSIDE_TOLERANCE || lb < INSIDE_TOLERANCE || lc < INSIDE_TOLERANCE {
                    continue;
                }
                let value = la * wa + lb * wb + lc * wc;
                let idx = y as usize * input.width + x as usize;
                if value > values[idx] {
                    values[idx] = value;
                }
            }
        }
    }

    Ok(Some(MaskField {
        width: input.width,
        height: input.height,
        values,
    }))
}

fn smoothstep01(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// SPEC §B.5: the per-pixel darkening factor for a mask
/// value.
pub fn darken_factor(mask_value: f32) -> f32 {
    DARKEN_FLOOR + (1.0 - DARKEN_FLOOR) * smoothstep01(mask_value)
}

/// SPEC §B.5: apply the mask to thumbnail RGB bytes in
/// place.
///
/// `pixels` must be exactly `field.width * field.height * 3`
/// bytes, RGB order. The multiplication is f32 and the cast
/// to byte truncates toward zero, as in the source.
pub fn composite_in_place(pixels: &mut [u8], field: &MaskField) -> FacestateResult<()> {
    let expected = field.width * field.height * 3;
    if pixels.len() != expected {
        return Err(malformed(format!(
            "pixel buffer length {}, expected {expected}",
            pixels.len()
        )));
    }
    for (i, value) in field.values.iter().enumerate() {
        let factor = darken_factor(*value);
        for channel in 0..3 {
            let idx = i * 3 + channel;
            pixels[idx] = (f32::from(pixels[idx]) * factor) as u8;
        }
    }
    Ok(())
}

/// SPEC §B.6: the affected viewport rect for a blendshape.
///
/// Returns `Ok(None)` when the shape moves nothing, when no
/// vertex clears the rect threshold in front of the camera,
/// or when the qualifying points span no extent on either
/// axis.
pub fn affected_rect(
    deltas: &[[f32; 3]],
    viewport: &[[f32; 3]],
) -> FacestateResult<Option<ViewportRect>> {
    if deltas.len() != viewport.len() {
        return Err(malformed(format!(
            "vertex count mismatch: positions {}, deltas {}, viewport {}",
            deltas.len(),
            deltas.len(),
            viewport.len()
        )));
    }
    if deltas.len() > DFEC_VERTICES_MAX {
        return Err(too_large("vertices", deltas.len(), DFEC_VERTICES_MAX));
    }
    check_finite("deltas", deltas)?;
    check_finite("viewport", viewport)?;
    let mut peak = 0.0f32;
    for d in deltas {
        peak = peak.max(magnitude(*d));
    }
    if peak <= 0.0 {
        return Ok(None);
    }
    let threshold = RECT_FRACTION * peak;
    let mut rect = ViewportRect {
        min_x: f32::INFINITY,
        min_y: f32::INFINITY,
        max_x: f32::NEG_INFINITY,
        max_y: f32::NEG_INFINITY,
    };
    let mut any = false;
    for (d, v) in deltas.iter().zip(viewport.iter()) {
        if magnitude(*d) > threshold && v[2] > 0.0 {
            any = true;
            rect.min_x = rect.min_x.min(v[0]);
            rect.min_y = rect.min_y.min(v[1]);
            rect.max_x = rect.max_x.max(v[0]);
            rect.max_y = rect.max_y.max(v[1]);
        }
    }
    if !any {
        return Ok(None);
    }
    rect.min_x = rect.min_x.clamp(0.0, 1.0);
    rect.min_y = rect.min_y.clamp(0.0, 1.0);
    rect.max_x = rect.max_x.clamp(0.0, 1.0);
    rect.max_y = rect.max_y.clamp(0.0, 1.0);
    if rect.width() > 0.0 || rect.height() > 0.0 {
        Ok(Some(rect))
    } else {
        Ok(None)
    }
}

/// SPEC §B.7: the zoom rect for an affected rect at zoom
/// `zoom` (0 = full frame, 1 = fully zoomed to the affected
/// area). Programmer contract: `zoom` is finite; it is
/// clamped to [0, 1].
pub fn zoom_rect(rect: Option<ViewportRect>, zoom: f32) -> ViewportRect {
    assert!(zoom.is_finite(), "zoom must be finite");
    let t = zoom.clamp(0.0, 1.0);
    let rect = match rect {
        Some(r) if t > 0.0 => r,
        _ => return ViewportRect::FULL,
    };
    let side0 = (rect.width().max(rect.height()) + ZOOM_PADDING).clamp(ZOOM_PADDING, 1.0);
    let side = 1.0 + (side0 - 1.0) * t;
    let (rcx, rcy) = rect.centre();
    let half = side * 0.5;
    let cx = (0.5 + (rcx - 0.5) * t).clamp(half, 1.0 - half);
    let cy = (0.5 + (rcy - 0.5) * t).clamp(half, 1.0 - half);
    ViewportRect {
        min_x: cx - half,
        min_y: cy - half,
        max_x: cx + half,
        max_y: cy + half,
    }
}
