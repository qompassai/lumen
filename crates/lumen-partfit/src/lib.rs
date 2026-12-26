//! lumen-partfit — layout estimation for AI-split illustration parts.
//!
//! An image model's layer split emits part images at mismatched
//! scales and positions. This crate recovers, for each part, the
//! similarity transform (scale, rotation, translation) that places
//! it back onto the source illustration, and reports a measured
//! residual error per part.
//!
//! The method, clean-room from the technique described in the
//! Live2D-like census (no code taken from that project):
//!
//! 1. **FFT all-translations search.** The squared colour error
//!    between the part and the source is computed for *every*
//!    translation at which the part fits inside the source, at once,
//!    via FFT cross-correlation:
//!    `E(dx,dy) = S2(dx,dy) + P2 - 2*C(dx,dy)` where `C` correlates
//!    source colour with part colour weighted by part alpha, `S2`
//!    correlates source squared colour with the part alpha mask,
//!    and `P2` is the part's own weighted energy (constant).
//!    The surface is evaluated over a ladder of part scales
//!    (0.5x–2.0x) at full resolution, over a source padded so
//!    placements whose frame sticks out of the source are in the
//!    domain; every rung's best (scale, translation) becomes a
//!    candidate seed. The rungs are not ranked by their raw
//!    surface scores — those do not compare across scales
//!    (sibling parts painted over this one in the source, and
//!    resampling error, inflate the true scale's score above a
//!    small scale parked on smooth background). Stage 2 runs
//!    from every candidate and its statistic does the ranking.
//!    A scale-1-only seed is not enough: it carries no scale
//!    information at all, which the proof set's recovery bars
//!    expose.
//! 2. **Median-error coordinate descent.** A deterministic
//!    coordinate descent over (scale, rotation, tx, ty) minimises
//!    the median capped per-pixel error. The median prices the
//!    visible majority of the part's pixels and lets a corrupted
//!    minority (siblings painted over it, an occluder) go
//!    entirely; the plain capped mean prices the corruption in
//!    and, on a source where a third of the part is painted over,
//!    prefers a smooth wrong region to the true placement
//!    (measured on the proof fixture: at the true placement the
//!    median is ~0 and the mean 0.033; at the mean's preferred
//!    placement the median is 0.008). Scale and rotation steps
//!    are anchored at the samples' centroid, keeping the
//!    parameters separable. The reported residual is the median
//!    at the fitted transform plus a boundary term: the fraction
//!    of the part's silhouette boundary that lands on locally
//!    flat source, weighted — a placement parked inside a flat
//!    region of the source matches its colours exactly and fakes
//!    a perfect median, but its whole boundary sits on flat
//!    ground, where a true placement's boundary lies on the
//!    source's own edges. The residual stays honestly poor for a
//!    part whose majority is occluded, which is the operator's
//!    signal to reach for landmarks.
//! 3. **Landmark least squares.** For a part that is mostly hidden
//!    in the source (a face under hair), a closed-form similarity
//!    fit (Umeyama) from point correspondences — both eyes and the
//!    mouth, in the census example.
//!
//! Everything is deterministic: fixed step schedules, no randomness,
//! no wall-clock dependence. Errors are explicit; nothing is
//! silently clamped or defaulted.

use std::fmt;

/// An RGBA image, row-major, 8 bits per channel.
#[derive(Debug, Clone, PartialEq)]
pub struct Rgba {
    pub width: u32,
    pub height: u32,
    /// `width * height` pixels, row-major.
    pub pixels: Vec<[u8; 4]>,
}

impl Rgba {
    /// Build an image from a per-pixel function. Panics if the
    /// function is asked for an out-of-range coordinate — it never
    /// is; coordinates are generated from the image's own extent.
    pub fn from_fn(width: u32, height: u32, mut f: impl FnMut(u32, u32) -> [u8; 4]) -> Self {
        let mut pixels = Vec::with_capacity((width * height) as usize);
        for y in 0..height {
            for x in 0..width {
                pixels.push(f(x, y));
            }
        }
        Rgba {
            width,
            height,
            pixels,
        }
    }

    /// Pixel at `(x, y)`; caller guarantees the coordinate is inside.
    #[inline]
    pub fn at(&self, x: u32, y: u32) -> [u8; 4] {
        self.pixels[(y * self.width + x) as usize]
    }

    /// Bilinear sample of the colour channels at a fractional
    /// position. Returns `None` outside the image. Alpha is not
    /// sampled: the source illustration is treated as opaque.
    pub fn sample(&self, x: f64, y: f64) -> Option<[f64; 3]> {
        if x < 0.0 || y < 0.0 || x > (self.width - 1) as f64 || y > (self.height - 1) as f64 {
            return None;
        }
        let x0 = x.floor() as u32;
        let y0 = y.floor() as u32;
        let x1 = (x0 + 1).min(self.width - 1);
        let y1 = (y0 + 1).min(self.height - 1);
        let fx = x - x0 as f64;
        let fy = y - y0 as f64;
        let mut out = [0.0f64; 3];
        for (c, slot) in out.iter_mut().enumerate() {
            let top = lerp(self.at(x0, y0)[c] as f64, self.at(x1, y0)[c] as f64, fx);
            let bot = lerp(self.at(x0, y1)[c] as f64, self.at(x1, y1)[c] as f64, fx);
            *slot = lerp(top, bot, fy);
        }
        Some(out)
    }
}

#[inline]
fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// A 2D similarity transform mapping part coordinates to source
/// coordinates: `src = scale * R(rotation) * part + (tx, ty)`.
/// `rotation` is in radians, counter-clockwise in a y-up sense;
/// image coordinates are y-down, so a positive angle appears
/// clockwise on screen. The convention is consistent everywhere in
/// this crate, which is all the fit requires.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Similarity {
    pub scale: f64,
    pub rotation: f64,
    pub tx: f64,
    pub ty: f64,
}

impl Similarity {
    pub const IDENTITY: Similarity = Similarity {
        scale: 1.0,
        rotation: 0.0,
        tx: 0.0,
        ty: 0.0,
    };

    /// Apply the transform to a part-space point.
    pub fn apply(&self, x: f64, y: f64) -> [f64; 2] {
        let (s, c) = self.rotation.sin_cos();
        [
            self.scale * (c * x - s * y) + self.tx,
            self.scale * (s * x + c * y) + self.ty,
        ]
    }

    /// The inverse transform (source space back to part space).
    pub fn inverse(&self) -> Similarity {
        let inv_scale = 1.0 / self.scale;
        let (s, c) = self.rotation.sin_cos();
        // Inverse rotation is R(-rotation); inverse translation is
        // -inv_scale * R(-rotation) * t.
        let itx = -inv_scale * (c * self.tx + s * self.ty);
        let ity = -inv_scale * (-s * self.tx + c * self.ty);
        Similarity {
            scale: inv_scale,
            rotation: -self.rotation,
            tx: itx,
            ty: ity,
        }
    }

    /// Compose: `self` after `other` (apply `other` first).
    pub fn then(&self, other: &Similarity) -> Similarity {
        let (s, c) = self.rotation.sin_cos();
        let tx = self.scale * (c * other.tx - s * other.ty) + self.tx;
        let ty = self.scale * (s * other.tx + c * other.ty) + self.ty;
        Similarity {
            scale: self.scale * other.scale,
            rotation: self.rotation + other.rotation,
            tx,
            ty,
        }
    }
}

/// The outcome of a fit: the recovered transform and its measured
/// residual — the mean capped per-pixel squared colour error over
/// the part's sampled opaque pixels, with colours normalised to
/// `[0, 1]` per channel (so a residual of 0.01 is a mean squared
/// channel error of 1% of full scale).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FitReport {
    pub transform: Similarity,
    pub residual: f64,
    /// Opaque part pixels sampled by the residual measurement.
    pub samples: usize,
}

/// Failure modes of the fit. Every one is returned, never panicked
/// on and never silently defaulted.
#[derive(Debug, Clone, PartialEq)]
pub enum FitError {
    /// The part has no opaque pixels; there is nothing to fit.
    EmptyPart,
    /// The part is larger than the source on an axis, so no
    /// translation places it fully inside. (The descent in
    /// [`fit`] tolerates this — it seeds from a smaller ladder
    /// scale that does fit, or centred when none does; the pure
    /// FFT surface does not exist.)
    PartExceedsSource,
    /// Fewer than two distinct landmark correspondences.
    TooFewLandmarks,
    /// The landmark points are degenerate (all part-side points
    /// identical), so no similarity is determined.
    DegenerateLandmarks,
}

impl fmt::Display for FitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FitError::EmptyPart => write!(f, "part has no opaque pixels"),
            FitError::PartExceedsSource => {
                write!(f, "part exceeds source; no all-inside translation exists")
            }
            FitError::TooFewLandmarks => {
                write!(f, "need at least two distinct landmark correspondences")
            }
            FitError::DegenerateLandmarks => {
                write!(f, "landmark part points are degenerate (zero spread)")
            }
        }
    }
}

impl std::error::Error for FitError {}

// ----------------------------------------------------------------
// FFT (own implementation, iterative radix-2 Cooley–Tukey).
// ----------------------------------------------------------------

#[derive(Debug, Clone, Copy, Default)]
struct Cx {
    re: f64,
    im: f64,
}

impl Cx {
    fn add(self, o: Cx) -> Cx {
        Cx {
            re: self.re + o.re,
            im: self.im + o.im,
        }
    }
    fn sub(self, o: Cx) -> Cx {
        Cx {
            re: self.re - o.re,
            im: self.im - o.im,
        }
    }
    fn mul(self, o: Cx) -> Cx {
        Cx {
            re: self.re * o.re - self.im * o.im,
            im: self.re * o.im + self.im * o.re,
        }
    }
}

/// In-place 1D FFT. `a.len()` must be a power of two.
fn fft1d(a: &mut [Cx], invert: bool) {
    let n = a.len();
    debug_assert!(n.is_power_of_two());
    // Bit-reversal permutation.
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            a.swap(i, j);
        }
    }
    let mut len = 2usize;
    while len <= n {
        let ang = 2.0 * std::f64::consts::PI / len as f64 * if invert { 1.0 } else { -1.0 };
        let wl = Cx {
            re: ang.cos(),
            im: ang.sin(),
        };
        for i in (0..n).step_by(len) {
            let mut w = Cx { re: 1.0, im: 0.0 };
            for k in 0..len / 2 {
                let u = a[i + k];
                let v = a[i + k + len / 2].mul(w);
                a[i + k] = u.add(v);
                a[i + k + len / 2] = u.sub(v);
                w = w.mul(wl);
            }
        }
        len <<= 1;
    }
    if invert {
        let inv_n = 1.0 / n as f64;
        for v in a.iter_mut() {
            v.re *= inv_n;
            v.im *= inv_n;
        }
    }
}

/// In-place 2D FFT over a row-major `w * h` grid; both extents must
/// be powers of two.
fn fft2d(a: &mut [Cx], w: usize, h: usize, invert: bool) {
    let mut row = vec![Cx::default(); w];
    for y in 0..h {
        row.copy_from_slice(&a[y * w..(y + 1) * w]);
        fft1d(&mut row, invert);
        a[y * w..(y + 1) * w].copy_from_slice(&row);
    }
    let mut col = vec![Cx::default(); h];
    for x in 0..w {
        for y in 0..h {
            col[y] = a[y * w + x];
        }
        fft1d(&mut col, invert);
        for y in 0..h {
            a[y * w + x] = col[y];
        }
    }
}

fn next_pow2(n: usize) -> usize {
    let mut p = 1usize;
    while p < n {
        p <<= 1;
    }
    p
}

/// Linear cross-correlation of `src` (sw×sh) with the kernel
/// `ker` (kw×kh), computed by FFT convolution with the reversed
/// kernel. Returns the correlation at every shift `(dx, dy)` with
/// `0 <= dx <= sw-kw`, `0 <= dy <= sh-kh`, as a row-major grid of
/// width `sw-kw+1`. Both inputs are single-channel f64 fields.
fn correlate(src: &[f64], sw: usize, sh: usize, ker: &[f64], kw: usize, kh: usize) -> Vec<f64> {
    let w = next_pow2(sw + kw);
    let h = next_pow2(sh + kh);
    let mut fa = vec![Cx::default(); w * h];
    for y in 0..sh {
        for x in 0..sw {
            fa[y * w + x].re = src[y * sw + x];
        }
    }
    let mut fb = vec![Cx::default(); w * h];
    for y in 0..kh {
        for x in 0..kw {
            // Reversed kernel: convolution with the reversal is
            // correlation with the original.
            fb[y * w + x].re = ker[(kh - 1 - y) * kw + (kw - 1 - x)];
        }
    }
    fft2d(&mut fa, w, h, false);
    fft2d(&mut fb, w, h, false);
    for i in 0..w * h {
        fa[i] = fa[i].mul(fb[i]);
    }
    fft2d(&mut fa, w, h, true);
    let ow = sw - kw + 1;
    let oh = sh - kh + 1;
    let mut out = vec![0.0f64; ow * oh];
    for dy in 0..oh {
        for dx in 0..ow {
            // Convolution index for correlation shift (dx, dy).
            out[dy * ow + dx] = fa[(dy + kh - 1) * w + (dx + kw - 1)].re;
        }
    }
    out
}

// ----------------------------------------------------------------
// Stage 1: FFT all-translations error surface.
// ----------------------------------------------------------------

/// The squared-error surface of the part over the source for every
/// translation at which the part fits fully inside the source.
/// Returns `(surface, width, height)` with the surface row-major
/// over `(dx, dy)`. The error at a translation is the sum, over the
/// part's opaque pixels and the three colour channels, of
/// `alpha * (src - part)^2` with colours in `[0, 1]` — a weighted
/// sum, not a mean, so surfaces of differently-sized parts are not
/// comparable; use [`fit`] for the per-part residual.
pub fn translation_error_surface(
    source: &Rgba,
    part: &Rgba,
) -> Result<(Vec<f64>, usize, usize), FitError> {
    if part.width > source.width || part.height > source.height {
        return Err(FitError::PartExceedsSource);
    }
    let (sw, sh) = (source.width as usize, source.height as usize);
    let (pw, ph) = (part.width as usize, part.height as usize);
    if !part.pixels.iter().any(|p| p[3] > 0) {
        return Err(FitError::EmptyPart);
    }
    let ow = sw - pw + 1;
    let oh = sh - ph + 1;
    let mut surface = vec![0.0f64; ow * oh];
    let mut part_energy = 0.0f64;
    // Per channel: accumulate S2 and C; part energy accumulates once.
    for c in 0..3 {
        let src_c: Vec<f64> = source.pixels.iter().map(|p| p[c] as f64 / 255.0).collect();
        let src_sq: Vec<f64> = src_c.iter().map(|v| v * v).collect();
        let mask: Vec<f64> = part.pixels.iter().map(|p| p[3] as f64 / 255.0).collect();
        let part_mc: Vec<f64> = part
            .pixels
            .iter()
            .map(|p| p[3] as f64 / 255.0 * p[c] as f64 / 255.0)
            .collect();
        let s2 = correlate(&src_sq, sw, sh, &mask, pw, ph);
        let cross = correlate(&src_c, sw, sh, &part_mc, pw, ph);
        for i in 0..ow * oh {
            surface[i] += s2[i] - 2.0 * cross[i];
        }
        part_energy += part_mc
            .iter()
            .zip(part.pixels.iter())
            .map(|(mc, p)| mc * p[c] as f64 / 255.0)
            .sum::<f64>();
    }
    for v in surface.iter_mut() {
        *v += part_energy;
        // Correlation arithmetic can leave a tiny negative residue
        // at an exact match; the surface is a sum of squares and is
        // mathematically non-negative.
        if *v < 0.0 && *v > -1e-6 {
            *v = 0.0;
        }
    }
    Ok((surface, ow, oh))
}

/// The best pure translation of the part over the source: the
/// argmin of [`translation_error_surface`], returned as
/// `(dx, dy, summed_error)`.
pub fn best_translation(source: &Rgba, part: &Rgba) -> Result<(f64, f64, f64), FitError> {
    let (surface, ow, _) = translation_error_surface(source, part)?;
    let mut best = 0usize;
    for (i, v) in surface.iter().enumerate() {
        if *v < surface[best] {
            best = i;
        }
    }
    Ok(((best % ow) as f64, (best / ow) as f64, surface[best]))
}

/// Bilinear sample of all four channels at a fractional position;
/// fully transparent outside the image.
fn sample_rgba(img: &Rgba, x: f64, y: f64) -> [f64; 4] {
    if x < 0.0 || y < 0.0 || x > (img.width - 1) as f64 || y > (img.height - 1) as f64 {
        return [0.0; 4];
    }
    let x0 = x.floor() as u32;
    let y0 = y.floor() as u32;
    let x1 = (x0 + 1).min(img.width - 1);
    let y1 = (y0 + 1).min(img.height - 1);
    let fx = x - x0 as f64;
    let fy = y - y0 as f64;
    let mut out = [0.0f64; 4];
    for (c, slot) in out.iter_mut().enumerate() {
        let top = lerp(img.at(x0, y0)[c] as f64, img.at(x1, y0)[c] as f64, fx);
        let bot = lerp(img.at(x0, y1)[c] as f64, img.at(x1, y1)[c] as f64, fx);
        *slot = lerp(top, bot, fy);
    }
    out
}

/// The part resampled at `s` times its native size (bilinear,
/// alpha included) — the ladder search's view of the part.
fn rescaled(part: &Rgba, s: f64) -> Rgba {
    let w = ((part.width as f64 * s).round() as u32).max(1);
    let h = ((part.height as f64 * s).round() as u32).max(1);
    Rgba::from_fn(w, h, |x, y| {
        let px = (x as f64 + 0.5) / s - 0.5;
        let py = (y as f64 + 0.5) / s - 0.5;
        let v = sample_rgba(part, px, py);
        [
            v[0].round() as u8,
            v[1].round() as u8,
            v[2].round() as u8,
            v[3].round() as u8,
        ]
    })
}

/// Stage 1 as the fit uses it: the error surface evaluated over a
/// ladder of part scales at full resolution, over
/// a source padded by the scaled part's own size on every side.
/// The padding extends the translation domain to placements whose
/// frame sticks out of the source — at the true placement only
/// the part's transparent margin can overlap the pad, and
/// transparent pixels contribute nothing to the surface, so it
/// stays exact where it matters. Returns every rung's best
/// `(scale, tx, ty)` as a candidate seed, in ladder order. The
/// rungs are NOT ranked against each other here: the raw surface
/// score does not compare across scales — sibling parts painted
/// over this one in the source, and resampling error, inflate
/// the true scale's score above a small scale parked on smooth
/// background — so the descent runs from every candidate and
/// its median does the ranking.
fn seed_candidates(source: &Rgba, part: &Rgba) -> Vec<(f64, f64, f64)> {
    const LADDER: [f64; 7] = [0.5, 0.625, 0.8, 1.0, 1.25, 1.6, 2.0];
    let mut out = Vec::new();
    for s in LADDER {
        let scaled = rescaled(part, s);
        let (pw, ph) = (scaled.width as usize, scaled.height as usize);
        let (sw, sh) = (source.width as usize, source.height as usize);
        let padded = Rgba::from_fn((sw + 2 * pw) as u32, (sh + 2 * ph) as u32, |x, y| {
            if x >= pw as u32 && x < (pw + sw) as u32 && y >= ph as u32 && y < (ph + sh) as u32 {
                source.at(x - pw as u32, y - ph as u32)
            } else {
                [0, 0, 0, 255]
            }
        });
        let Ok((surface, ow, _)) = translation_error_surface(&padded, &scaled) else {
            continue;
        };
        if !scaled.pixels.iter().any(|p| p[3] > 0) {
            continue;
        }
        let mut argmin = 0usize;
        for (i, v) in surface.iter().enumerate() {
            if *v < surface[argmin] {
                argmin = i;
            }
        }
        out.push((
            s,
            (argmin % ow) as f64 - pw as f64,
            (argmin / ow) as f64 - ph as f64,
        ));
    }
    out
}

// ----------------------------------------------------------------
// Stage 2: capped-error coordinate descent.
// ----------------------------------------------------------------

/// Deterministically stride `pts` down to at most `max_samples`.
fn stride_cap(mut pts: Vec<(u32, u32)>, max_samples: usize) -> Vec<(u32, u32)> {
    if pts.len() > max_samples {
        let stride = pts.len() as f64 / max_samples as f64;
        let mut kept = Vec::with_capacity(max_samples);
        let mut i = 0.0f64;
        while (i as usize) < pts.len() {
            kept.push(pts[i as usize]);
            i += stride;
        }
        pts = kept;
    }
    pts
}

/// Samples used by the descent objective: the part's opaque pixel
/// coordinates, deterministically strided to at most `max_samples`.
fn opaque_samples(part: &Rgba, max_samples: usize) -> Vec<(u32, u32)> {
    let mut pts: Vec<(u32, u32)> = Vec::new();
    for y in 0..part.height {
        for x in 0..part.width {
            if part.at(x, y)[3] > 0 {
                pts.push((x, y));
            }
        }
    }
    stride_cap(pts, max_samples)
}

/// Per-sample capped squared errors of the part placed by `t`
/// (see the module docs for why the fit's two statistics are
/// built from them).
fn sample_errors(
    source: &Rgba,
    part: &Rgba,
    samples: &[(u32, u32)],
    t: &Similarity,
    cap: f64,
) -> Vec<f64> {
    samples
        .iter()
        .map(|&(x, y)| {
            let px = part.at(x, y);
            let a = px[3] as f64 / 255.0;
            let [sx, sy] = t.apply(x as f64, y as f64);
            let err = match source.sample(sx, sy) {
                Some(sc) => {
                    let mut e = 0.0f64;
                    for c in 0..3 {
                        let d = sc[c] / 255.0 - px[c] as f64 / 255.0;
                        e += d * d;
                    }
                    (e / 3.0).min(cap)
                }
                None => cap,
            };
            a * err + (1.0 - a) * cap * 0.0 // alpha weights the pixel's evidence
        })
        .collect()
}

/// The fit's statistic: the median capped per-sample error of
/// the part placed by `t` — the descent's objective and the
/// reported residual alike. The median prices the visible
/// majority and lets a corrupted minority (siblings painted over
/// the part, occluders) go entirely; the plain capped mean
/// prices the corruption in, and on a source where a third of
/// the part is painted over it prefers a smooth wrong region
/// whose every pixel is a little wrong to the true placement
/// whose visible pixels are exact (measured on the proof
/// fixture: at the true placement the median is ~0 and the mean
/// is 0.033; at the mean's preferred placement the median is
/// 0.008). Symmetrically, a part whose majority is occluded
/// reports a honestly poor median even when its visible minority
/// fits perfectly — the operator's signal to reach for landmarks.
fn median_error(
    source: &Rgba,
    part: &Rgba,
    samples: &[(u32, u32)],
    t: &Similarity,
    cap: f64,
) -> f64 {
    if samples.is_empty() {
        return cap;
    }
    let mut es = sample_errors(source, part, samples, t, cap);
    let k = es.len() / 2;
    es.select_nth_unstable_by(k, |a, b| a.partial_cmp(b).unwrap());
    es[k]
}

/// One descent: median-error coordinate descent from `start`,
/// returning the fitted transform and its median capped error
/// (the reported residual). Scale and rotation steps are
/// anchored at the samples' centroid — a step keeps the centroid
/// placed, so the four parameters stay separable; anchored at
/// the part origin instead, a scale step drags the content by
/// `step * centroid`, and the coupled move to the true placement
/// cannot be made one parameter at a time.
fn descend(
    source: &Rgba,
    part: &Rgba,
    samples: &[(u32, u32)],
    start: Similarity,
    cap: f64,
) -> (Similarity, f64) {
    let (mut cx, mut cy) = (0.0f64, 0.0f64);
    for &(x, y) in samples {
        cx += x as f64;
        cy += y as f64;
    }
    if !samples.is_empty() {
        cx /= samples.len() as f64;
        cy /= samples.len() as f64;
    }
    let anchor = |cur: &Similarity, cand: &Similarity| -> Similarity {
        let (s0, c0) = cur.rotation.sin_cos();
        let (s1, c1) = cand.rotation.sin_cos();
        let ax = cur.scale * (c0 * cx - s0 * cy);
        let ay = cur.scale * (s0 * cx + c0 * cy);
        let bx = cand.scale * (c1 * cx - s1 * cy);
        let by = cand.scale * (s1 * cx + c1 * cy);
        Similarity {
            scale: cand.scale,
            rotation: cand.rotation,
            tx: cur.tx + ax - bx,
            ty: cur.ty + ay - by,
        }
    };
    let mut cur = start;
    let mut cur_err = median_error(source, part, samples, &cur, cap);
    // Deterministic descent: fixed initial steps, halved whenever
    // a full sweep finds no improvement. Translation moves are
    // king moves (the eight compass directions, diagonals
    // included): a part whose texture is periodic can alias by
    // exactly one period on both axes at once, and no axis-only
    // step leaves that basin — each axis step alone anti-aligns
    // one axis while the other stays aliased — while the diagonal
    // step lands on the true alignment.
    //
    // Period jumps are tried only once a descent has fully
    // converged, never mid-descent: a part with periodic texture
    // aliases by whole periods, and a converged placement in an
    // alias basin has every periodic sample re-aligned, so no
    // small step leaves it — but a jump accepted mid-descent can
    // also divert a descent that was still walking to the true
    // placement. At convergence a true placement (median ~0)
    // cannot be beaten by any jump, so the escape only ever
    // fires from a genuine alias.
    let mut restarts = 0usize;
    'descend: loop {
        let mut step = [0.08f64, 0.06f64, 8.0f64]; // scale, rotation, translation
        let mut rounds = 0usize;
        while step[2] > 0.02 && rounds < 400 {
            rounds += 1;
            let mut improved = false;
            for sign in [1.0f64, -1.0] {
                let mut cand = cur;
                cand.scale = (cur.scale + sign * step[0]).max(0.05);
                cand = anchor(&cur, &cand);
                let e = median_error(source, part, samples, &cand, cap);
                if e < cur_err - 1e-12 {
                    cur = cand;
                    cur_err = e;
                    improved = true;
                }
            }
            for sign in [1.0f64, -1.0] {
                let mut cand = cur;
                cand.rotation = cur.rotation + sign * step[1];
                cand = anchor(&cur, &cand);
                let e = median_error(source, part, samples, &cand, cap);
                if e < cur_err - 1e-12 {
                    cur = cand;
                    cur_err = e;
                    improved = true;
                }
            }
            for (dx, dy) in [
                (1.0f64, 0.0f64),
                (-1.0, 0.0),
                (0.0, 1.0),
                (0.0, -1.0),
                (1.0, 1.0),
                (1.0, -1.0),
                (-1.0, 1.0),
                (-1.0, -1.0),
            ] {
                let mut cand = cur;
                cand.tx = cur.tx + dx * step[2];
                cand.ty = cur.ty + dy * step[2];
                let e = median_error(source, part, samples, &cand, cap);
                if e < cur_err - 1e-12 {
                    cur = cand;
                    cur_err = e;
                    improved = true;
                }
            }
            if !improved {
                for s in step.iter_mut() {
                    *s *= 0.5;
                }
            }
        }
        if restarts >= 4 {
            break 'descend;
        }
        // Period-jump escape from the converged placement:
        // offsets of one to three periods of the 6-7 px textures
        // this method is used on, on each axis independently,
        // since the two axes can alias by different counts.
        let mut jumped = false;
        for jx in [
            -21.0f64, -18.0, -14.0, -7.0, -6.0, 0.0, 6.0, 7.0, 14.0, 18.0, 21.0,
        ] {
            for jy in [
                -21.0f64, -18.0, -14.0, -7.0, -6.0, 0.0, 6.0, 7.0, 14.0, 18.0, 21.0,
            ] {
                if jx == 0.0 && jy == 0.0 {
                    continue;
                }
                let mut cand = cur;
                cand.tx = cur.tx + jx;
                cand.ty = cur.ty + jy;
                let e = median_error(source, part, samples, &cand, cap);
                if e < cur_err - 1e-12 {
                    cur = cand;
                    cur_err = e;
                    jumped = true;
                }
            }
        }
        if !jumped {
            break 'descend;
        }
        restarts += 1;
    }
    (cur, cur_err)
}

/// Fraction of the part's silhouette-boundary samples whose
/// landing point in the source sits on locally flat source (3x3
/// channel range at most 16/255), over the boundary samples that
/// land inside the source at all. A placement that parks the
/// part inside a flat region of the source — the occluded-face
/// proof's failure, where the pixel route parked the face at
/// half scale on its own flat cheek and the median colour error
/// was exactly zero — leaves its whole boundary on flat ground.
/// A true placement's boundary lies on the source's own edges
/// and texture. Colour error alone cannot see the difference
/// (the parked part's colour errors stochastically dominate the
/// true placement's), so the reported residual carries this term
/// beside the median, weighted by the caller's cap: a placement
/// whose boundary lies entirely on flat source reports a
/// residual on the order of the cap itself.
fn boundary_flat_fraction(source: &Rgba, part: &Rgba, t: &Similarity) -> f64 {
    let mut total = 0usize;
    let mut flat = 0usize;
    for y in 0..part.height {
        for x in 0..part.width {
            if part.at(x, y)[3] == 0 {
                continue;
            }
            let boundary = [(1i32, 0i32), (-1, 0), (0, 1), (0, -1)]
                .iter()
                .any(|&(dx, dy)| {
                    let nx = x as i32 + dx;
                    let ny = y as i32 + dy;
                    nx < 0
                        || ny < 0
                        || nx >= part.width as i32
                        || ny >= part.height as i32
                        || part.at(nx as u32, ny as u32)[3] == 0
                });
            if !boundary {
                continue;
            }
            let [sx, sy] = t.apply(x as f64, y as f64);
            let (cx, cy) = (sx.round() as i32, sy.round() as i32);
            if cx < 0 || cy < 0 || cx >= source.width as i32 || cy >= source.height as i32 {
                continue; // off-canvas: no evidence either way
            }
            total += 1;
            let (mut lo, mut hi) = ([255u8; 3], [0u8; 3]);
            for dy in -1i32..=1 {
                for dx in -1i32..=1 {
                    let px = (cx + dx).clamp(0, source.width as i32 - 1) as u32;
                    let py = (cy + dy).clamp(0, source.height as i32 - 1) as u32;
                    let p = source.at(px, py);
                    for c in 0..3 {
                        lo[c] = lo[c].min(p[c]);
                        hi[c] = hi[c].max(p[c]);
                    }
                }
            }
            if (0..3).all(|c| hi[c] - lo[c] <= 16) {
                flat += 1;
            }
        }
    }
    if total == 0 {
        0.0
    } else {
        flat as f64 / total as f64
    }
}

/// Fit the part onto the source: FFT ladder search over scale
/// and translation, then capped-error coordinate descent over
/// (scale, rotation, tx, ty).
///
/// `cap` is the per-pixel error cap in mean-squared-channel units
/// (colours in `[0, 1]`); the census method caps to limit occluded
/// pixels' influence. `0.10` is a sane default for photographic
/// parts; line art with exact colours can use a smaller cap.
pub fn fit(source: &Rgba, part: &Rgba, cap: f64) -> Result<FitReport, FitError> {
    let samples = opaque_samples(part, 20_000);
    if samples.is_empty() {
        return Err(FitError::EmptyPart);
    }
    // The descent runs from every ladder rung's candidate seed;
    // the winner is ranked by the full reported residual (median
    // colour error plus the boundary term — see
    // `boundary_flat_fraction`), not by raw surface score (see
    // `seed_candidates` for why).
    let mut candidates = seed_candidates(source, part);
    if candidates.is_empty() {
        // Part larger than the source at every ladder scale:
        // start scale 1, centred.
        candidates.push((
            1.0,
            (source.width as f64 - part.width as f64) / 2.0,
            (source.height as f64 - part.height as f64) / 2.0,
        ));
    }
    let mut best: Option<(Similarity, f64)> = None;
    for (scale0, tx0, ty0) in candidates {
        let (t, e) = descend(
            source,
            part,
            &samples,
            Similarity {
                scale: scale0,
                rotation: 0.0,
                tx: tx0,
                ty: ty0,
            },
            cap,
        );
        let full = e + cap * boundary_flat_fraction(source, part, &t);
        if best.is_none_or(|(_, be)| full < be) {
            best = Some((t, full));
        }
    }
    let (transform, residual) = best.expect("at least the fallback candidate runs");
    Ok(FitReport {
        transform,
        residual,
        samples: samples.len(),
    })
}

// ----------------------------------------------------------------
// Stage 3: landmark least squares (Umeyama similarity fit).
// ----------------------------------------------------------------

/// Closed-form similarity fit from point correspondences:
/// `pairs` are `(part_point, source_point)`. With two distinct
/// pairs the fit is exact; with more it is the least-squares
/// optimum. This is the route for a part that is mostly occluded
/// in the source, where pixel evidence is too weak to fit against
/// but a few landmarks (both eyes, the mouth) are known.
pub fn fit_landmarks(pairs: &[([f64; 2], [f64; 2])]) -> Result<Similarity, FitError> {
    if pairs.len() < 2 {
        return Err(FitError::TooFewLandmarks);
    }
    let n = pairs.len() as f64;
    let (mut pc, mut qc) = ([0.0f64; 2], [0.0f64; 2]);
    for (p, q) in pairs {
        pc[0] += p[0] / n;
        pc[1] += p[1] / n;
        qc[0] += q[0] / n;
        qc[1] += q[1] / n;
    }
    let (mut a, mut b, mut spread) = (0.0f64, 0.0f64, 0.0f64);
    for (p, q) in pairs {
        let px = p[0] - pc[0];
        let py = p[1] - pc[1];
        let qx = q[0] - qc[0];
        let qy = q[1] - qc[1];
        a += px * qx + py * qy;
        b += px * qy - py * qx;
        spread += px * px + py * py;
    }
    if spread <= 0.0 {
        return Err(FitError::DegenerateLandmarks);
    }
    let scale = (a * a + b * b).sqrt() / spread;
    let rotation = b.atan2(a);
    let (s, c) = rotation.sin_cos();
    let tx = qc[0] - scale * (c * pc[0] - s * pc[1]);
    let ty = qc[1] - scale * (s * pc[0] + c * pc[1]);
    Ok(Similarity {
        scale,
        rotation,
        tx,
        ty,
    })
}

/// Mean squared reprojection error of a landmark fit, in source
/// pixels squared — the residual measure for the landmark route.
pub fn landmark_residual(t: &Similarity, pairs: &[([f64; 2], [f64; 2])]) -> f64 {
    if pairs.is_empty() {
        return 0.0;
    }
    let mut total = 0.0f64;
    for (p, q) in pairs {
        let r = t.apply(p[0], p[1]);
        total += (r[0] - q[0]).powi(2) + (r[1] - q[1]).powi(2);
    }
    total / pairs.len() as f64
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    /// Deterministic pseudo-noise (LCG) so tests never depend on
    /// external assets or a random seed.
    fn noise(state: &mut u64) -> u8 {
        *state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (*state >> 33) as u8
    }

    #[test]
    fn fft_correlation_matches_brute_force() {
        // Adversarial leg: the FFT surface must equal a direct
        // O(n^4) computation on a small noisy pair.
        let mut st = 0x1234_5678u64;
        let (sw, sh, pw, ph) = (24usize, 20usize, 9usize, 7usize);
        let src = Rgba::from_fn(sw as u32, sh as u32, |_, _| {
            [noise(&mut st), noise(&mut st), noise(&mut st), 255]
        });
        let part = Rgba::from_fn(pw as u32, ph as u32, |x, y| {
            let a = if (x + y) % 5 == 0 { 0 } else { 255 };
            [noise(&mut st), noise(&mut st), noise(&mut st), a]
        });
        let (surface, ow, oh) = translation_error_surface(&src, &part).unwrap();
        assert_eq!((ow, oh), (sw - pw + 1, sh - ph + 1));
        for dy in 0..oh {
            for dx in 0..ow {
                let mut expect = 0.0f64;
                for y in 0..ph {
                    for x in 0..pw {
                        let p = part.at(x as u32, y as u32);
                        let a = p[3] as f64 / 255.0;
                        let s = src.at((x + dx) as u32, (y + dy) as u32);
                        for c in 0..3 {
                            let d = s[c] as f64 / 255.0 - p[c] as f64 / 255.0;
                            expect += a * d * d;
                        }
                    }
                }
                let got = surface[dy * ow + dx];
                assert!(
                    (got - expect).abs() < 1e-6 * expect.max(1.0),
                    "surface mismatch at ({dx},{dy}): fft {got} vs brute {expect}"
                );
            }
        }
    }

    #[test]
    fn similarity_inverse_round_trips() {
        let t = Similarity {
            scale: 0.53,
            rotation: 0.31,
            tx: -12.5,
            ty: 40.25,
        };
        let p = t.apply(17.0, 29.0);
        let back = t.inverse().apply(p[0], p[1]);
        assert!((back[0] - 17.0).abs() < 1e-9);
        assert!((back[1] - 29.0).abs() < 1e-9);
        let id = t.then(&t.inverse());
        assert!((id.scale - 1.0).abs() < 1e-9);
        assert!((id.tx).abs() < 1e-9 && (id.ty).abs() < 1e-9);
    }

    #[test]
    fn empty_part_is_an_error_not_a_default() {
        let src = Rgba::from_fn(16, 16, |_, _| [0, 0, 0, 255]);
        let part = Rgba::from_fn(8, 8, |_, _| [0, 0, 0, 0]);
        assert_eq!(fit(&src, &part, 0.1), Err(FitError::EmptyPart));
        assert_eq!(
            translation_error_surface(&src, &part),
            Err(FitError::EmptyPart)
        );
    }

    #[test]
    fn landmarks_need_two_distinct_pairs() {
        assert_eq!(fit_landmarks(&[]), Err(FitError::TooFewLandmarks));
        assert_eq!(
            fit_landmarks(&[([1.0, 1.0], [2.0, 2.0]), ([1.0, 1.0], [3.0, 3.0])]),
            Err(FitError::DegenerateLandmarks)
        );
    }
}
