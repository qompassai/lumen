//! Classical optical flow: multiscale template matching, propagation,
//! correction fusion, and point snapping.
//!
//! Clean-room port of the mechanism verified line-by-line in RE-2 §6
//! against OpenSprite `src/flow.ts:1-160` at the pinned commit. There
//! is **no learned component**: the upstream file imports only math
//! helpers, and neither does this port. Constants below are the
//! verified ones; where the upstream relies on browser canvas
//! resampling (the initial ≤512 px scale), this port uses a
//! deterministic area-average box downscale and says so — the pyramid,
//! matching, scoring, propagation, fusion, and snapping arithmetic is
//! the verified arithmetic.
//!
//! Flow is a fallback and filler: it propagates solver points across
//! frames where a detector is absent or weak. It never produces pose
//! channels directly; its points re-enter through the solver.

use sprite_motion_core::CoreError;
use sprite_motion_core::geom::Point;

/// A frame pair dimension bound: pyramid level 0's long edge.
pub const MAX_LONG_EDGE: usize = 512;
/// Smallest dimension kept when scaling a frame into the pyramid.
pub const MIN_DIMENSION: usize = 32;
/// Maximum pyramid depth ("4-level" upstream is a maximum, not a
/// guarantee: construction stops when the next level would be < 23 px
/// in either dimension).
pub const MAX_LEVELS: usize = 4;
/// A level whose next halving would drop below this size is the last.
pub const MIN_LEVEL_SIZE: usize = 23;
/// Patch radius at pyramid level 0; coarser levels use 5.
pub const FINE_RADIUS: i32 = 7;
/// Patch radius at pyramid levels above 0.
pub const COARSE_RADIUS: i32 = 5;
/// Search span at the coarsest level searched.
pub const COARSE_SPAN: i32 = 5;
/// Search span at finer levels.
pub const FINE_SPAN: i32 = 2;
/// A patch whose contrast (`max − min`) is below this is skipped:
/// there is nothing to match against.
pub const MIN_CONTRAST: u8 = 6;
/// Prior penalty weight in the match cost: `2·(dx² + dy²)`.
pub const PRIOR_WEIGHT: f64 = 2.0;
/// Score normaliser: `score = clamp(1 − best/((2r+1)²·58), 0, 0.99)`.
pub const SCORE_DIVISOR: f64 = 58.0;
/// Score ceiling.
pub const SCORE_MAX: f64 = 0.99;
/// A match scoring below this falls back to the inherited prior delta.
pub const FALLBACK_SCORE: f64 = 0.42;
/// The root joint's prior score.
pub const ROOT_PRIOR_SCORE: f64 = 0.55;
/// A fallback match's score is capped at this.
pub const FALLBACK_SCORE_CAP: f64 = 0.52;
/// Placed joints are clamped to `[0.68, 1.25] ×` the reference
/// (confirmed-frame) bind length from their parent.
pub const MIN_LENGTH_RATIO: f64 = 0.68;
/// See [`MIN_LENGTH_RATIO`].
pub const MAX_LENGTH_RATIO: f64 = 1.25;
/// Detection must score above this gate for fusion to use it.
pub const FUSION_GATE: f64 = 0.35;

/// A grayscale frame: row-major, `width × height` samples.
#[derive(Debug, Clone, PartialEq)]
pub struct GrayFrame {
    pub width: usize,
    pub height: usize,
    pub px: Vec<u8>,
}

/// An RGB frame for the gradient snapping stage: row-major RGB triples.
#[derive(Debug, Clone, PartialEq)]
pub struct RgbFrame {
    pub width: usize,
    pub height: usize,
    pub px: Vec<u8>,
}

/// A matched displacement with its confidence score.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Delta {
    pub dx: f64,
    pub dy: f64,
    pub score: f64,
}

fn intake_err(message: impl Into<String>) -> CoreError {
    CoreError::Shape(format!("intake flow: {}", message.into()))
}

fn check_finite(p: Point, what: &str) -> Result<(), CoreError> {
    if p.x.is_finite() && p.y.is_finite() {
        Ok(())
    } else {
        Err(intake_err(format!("{what} is not finite: {p:?}")))
    }
}

/// Grayscale conversion, upstream-exact: `g = (3R + 4G + B) / 8`,
/// integer-truncated.
pub fn to_gray(rgb: &RgbFrame) -> Result<GrayFrame, CoreError> {
    if rgb.width == 0 || rgb.height == 0 || rgb.px.len() != rgb.width * rgb.height * 3 {
        return Err(intake_err("RGB frame dimensions do not match its data"));
    }
    let mut px = Vec::with_capacity(rgb.width * rgb.height);
    for t in rgb.px.as_chunks::<3>().0 {
        let g = (3 * u32::from(t[0]) + 4 * u32::from(t[1]) + u32::from(t[2])) / 8;
        px.push(g as u8);
    }
    Ok(GrayFrame {
        width: rgb.width,
        height: rgb.height,
        px,
    })
}

/// Area-average box downscale by an integer factor (deterministic).
/// A factor of 1 returns a clone.
fn box_downscale(src: &GrayFrame, factor: usize) -> GrayFrame {
    if factor <= 1 {
        return src.clone();
    }
    let w = src.width / factor;
    let h = src.height / factor;
    let mut px = vec![0u8; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut sum = 0u32;
            for dy in 0..factor {
                for dx in 0..factor {
                    sum += u32::from(src.px[(y * factor + dy) * src.width + x * factor + dx]);
                }
            }
            px[y * w + x] = (sum / (factor * factor) as u32) as u8;
        }
    }
    GrayFrame {
        width: w,
        height: h,
        px,
    }
}

/// Halve a level by 2×2 box average (odd tails dropped, as upstream's
/// canvas halving drops them).
fn halve(src: &GrayFrame) -> GrayFrame {
    box_downscale(src, 2)
}

/// Build the pyramid for one frame: level 0 is the frame scaled so its
/// long edge is ≤ [`MAX_LONG_EDGE`] (and no dimension below
/// [`MIN_DIMENSION`] unless the source is smaller); successive levels
/// halve by 2×2 box average, up to [`MAX_LEVELS`], stopping early if
/// the next level would be < [`MIN_LEVEL_SIZE`] in either dimension.
pub fn pyramid(frame: &GrayFrame) -> Result<Vec<GrayFrame>, CoreError> {
    if frame.width == 0 || frame.height == 0 || frame.px.len() != frame.width * frame.height {
        return Err(intake_err("gray frame dimensions do not match its data"));
    }
    let long = frame.width.max(frame.height);
    let mut level0 = frame.clone();
    if long > MAX_LONG_EDGE {
        // Smallest integer factor bringing the long edge to ≤ 512
        // while keeping both dimensions ≥ 32 where the source allows.
        let mut factor = 2usize;
        while long / factor > MAX_LONG_EDGE {
            factor += 1;
        }
        while factor > 2
            && (frame.width / (factor - 1) < MIN_DIMENSION
                || frame.height / (factor - 1) < MIN_DIMENSION)
        {
            factor -= 1;
        }
        level0 = box_downscale(frame, factor);
    }
    let mut levels = vec![level0];
    while levels.len() < MAX_LEVELS {
        let last = levels.last().expect("pyramid is non-empty");
        if last.width / 2 < MIN_LEVEL_SIZE || last.height / 2 < MIN_LEVEL_SIZE {
            break;
        }
        levels.push(halve(last));
    }
    Ok(levels)
}

/// Sample a level at integer coordinates, clamped to the frame.
fn at(level: &GrayFrame, x: i32, y: i32) -> u8 {
    let cx = x.clamp(0, level.width as i32 - 1) as usize;
    let cy = y.clamp(0, level.height as i32 - 1) as usize;
    level.px[cy * level.width + cx]
}

/// Match one point from frame A to frame B, coarse-to-fine over the
/// two pyramids. The returned delta is in level-0 pixels.
///
/// Per level `l` (searched top → 0, stride `2^l` in level-0 units):
/// the template is the square patch of radius `r` (`r = 7` at level 0,
/// else 5) around the point in A; a level is skipped when the patch
/// contrast `max − min < 6`. Candidate offsets around the inherited
/// guess span ±5 at the coarsest level, ±2 at finer levels. Cost is
/// the sum of absolute differences over the patch plus the prior
/// penalty `2·(dx² + dy²)` from the guess offset. The score is
/// `clamp(1 − best / ((2r+1)² · 58), 0, 0.99)` at the finest level
/// that searched.
pub fn match_point(
    pyr_a: &[GrayFrame],
    pyr_b: &[GrayFrame],
    point: Point,
    prior: Delta,
) -> Result<Delta, CoreError> {
    check_finite(point, "match point")?;
    if pyr_a.is_empty() || pyr_a.len() != pyr_b.len() {
        return Err(intake_err("pyramids are empty or mismatched"));
    }
    // The guess is carried in level-0 pixels, seeded by the prior.
    let mut guess = (prior.dx, prior.dy);
    let mut score = 0.0f64;
    let mut searched = false;
    for l in (0..pyr_a.len()).rev() {
        let stride = 1usize << l;
        let (a, b) = (&pyr_a[l], &pyr_b[l]);
        if a.width != b.width || a.height != b.height {
            return Err(intake_err("pyramid levels are mismatched"));
        }
        let r = if l == 0 { FINE_RADIUS } else { COARSE_RADIUS };
        let cx = (point.x / stride as f64).round() as i32;
        let cy = (point.y / stride as f64).round() as i32;
        // Patch contrast gate.
        let (mut lo, mut hi) = (u8::MAX, u8::MIN);
        for dy in -r..=r {
            for dx in -r..=r {
                let v = at(a, cx + dx, cy + dy);
                lo = lo.min(v);
                hi = hi.max(v);
            }
        }
        if hi - lo < MIN_CONTRAST {
            continue;
        }
        let span = if l == pyr_a.len() - 1 {
            COARSE_SPAN
        } else {
            FINE_SPAN
        };
        let gx = (guess.0 / stride as f64).round() as i32;
        let gy = (guess.1 / stride as f64).round() as i32;
        let area = f64::from((2 * r + 1) * (2 * r + 1));
        let mut best = f64::INFINITY;
        let mut best_off = (gx, gy);
        for oy in -span..=span {
            for ox in -span..=span {
                let cand = (gx + ox, gy + oy);
                let mut sad = 0.0f64;
                for dy in -r..=r {
                    for dx in -r..=r {
                        let va = at(a, cx + dx, cy + dy);
                        let vb = at(b, cx + cand.0 + dx, cy + cand.1 + dy);
                        sad += f64::from(va.abs_diff(vb));
                    }
                }
                let prior_cost = PRIOR_WEIGHT * (f64::from(ox * ox) + f64::from(oy * oy));
                let cost = sad + prior_cost;
                if cost < best {
                    best = cost;
                    best_off = cand;
                }
            }
        }
        guess = (
            f64::from(best_off.0) * stride as f64,
            f64::from(best_off.1) * stride as f64,
        );
        score = (1.0 - best / (area * SCORE_DIVISOR)).clamp(0.0, SCORE_MAX);
        searched = true;
    }
    if !searched {
        // Every level was contrast-flat: no evidence of motion.
        return Ok(Delta {
            dx: 0.0,
            dy: 0.0,
            score: 0.0,
        });
    }
    Ok(Delta {
        dx: guess.0,
        dy: guess.1,
        score,
    })
}

/// Propagate `points` from frame A to frame B (`warpPoints`,
/// `flow.ts:84-108`). Joints are matched in index order; each joint's
/// prior guess is its parent's delta from this same frame pair (the
/// root's prior is `{0, 0, score 0.55}`). A match scoring
/// `< 0.42` falls back to the prior delta with score
/// `min(prior.score, 0.52)`. After placement, every non-root joint's
/// distance to its already-placed parent is clamped to
/// `[0.68, 1.25] ×` its reference bind length.
///
/// `parents[i]` is the parent index of joint `i` (or `i` itself for
/// the root); `ref_lengths[i]` is joint `i`'s reference distance to
/// its parent (unused for the root).
pub fn warp_points(
    frame_a: &GrayFrame,
    frame_b: &GrayFrame,
    points: &[Point],
    parents: &[usize],
    ref_lengths: &[f64],
) -> Result<Vec<(Point, Delta)>, CoreError> {
    if points.len() != parents.len() || points.len() != ref_lengths.len() {
        return Err(intake_err("points, parents, and lengths disagree"));
    }
    if points.is_empty() {
        return Err(intake_err("no points to warp"));
    }
    for (i, &parent) in parents.iter().enumerate() {
        if parent > i {
            return Err(intake_err(format!(
                "parent of joint {i} is {parent}: joints must be in parent-first order"
            )));
        }
        if ref_lengths[i] < 0.0 || !ref_lengths[i].is_finite() {
            return Err(intake_err(format!("reference length {i} is invalid")));
        }
        check_finite(points[i], "warp point")?;
    }
    let pyr_a = pyramid(frame_a)?;
    let pyr_b = pyramid(frame_b)?;
    if pyr_a.len() != pyr_b.len() {
        return Err(intake_err("frame pyramids disagree in depth"));
    }
    let mut placed: Vec<Point> = Vec::with_capacity(points.len());
    let mut deltas: Vec<Delta> = Vec::with_capacity(points.len());
    for i in 0..points.len() {
        let prior = if parents[i] == i {
            Delta {
                dx: 0.0,
                dy: 0.0,
                score: ROOT_PRIOR_SCORE,
            }
        } else {
            deltas[parents[i]]
        };
        // The parent's delta seeds the match as its prior guess.
        let found = match_point(&pyr_a, &pyr_b, points[i], prior)?;
        let delta = if found.score < FALLBACK_SCORE {
            Delta {
                dx: prior.dx,
                dy: prior.dy,
                score: prior.score.min(FALLBACK_SCORE_CAP),
            }
        } else {
            found
        };
        let mut p = Point::new(points[i].x + delta.dx, points[i].y + delta.dy);
        if parents[i] != i {
            let parent_pos = placed[parents[i]];
            let want = ref_lengths[i];
            let dx = p.x - parent_pos.x;
            let dy = p.y - parent_pos.y;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist > 1e-9 && want > 0.0 {
                let clamped = dist.clamp(MIN_LENGTH_RATIO * want, MAX_LENGTH_RATIO * want);
                if (clamped - dist).abs() > 1e-12 {
                    p = Point::new(
                        parent_pos.x + dx / dist * clamped,
                        parent_pos.y + dy / dist * clamped,
                    );
                }
            }
        }
        placed.push(p);
        deltas.push(delta);
    }
    Ok(placed.into_iter().zip(deltas).collect())
}

/// The user's confirmed-frame correction re-expressed in a segment's
/// rotated frame: rotate `correction` by
/// `(detected segment angle − reference segment angle)`.
pub fn rotate_correction(
    correction: Point,
    ref_from: Point,
    ref_to: Point,
    det_from: Point,
    det_to: Point,
) -> Point {
    let ref_ang = (ref_to.y - ref_from.y).atan2(ref_to.x - ref_from.x);
    let det_ang = (det_to.y - det_from.y).atan2(det_to.x - det_from.x);
    let a = det_ang - ref_ang;
    let (s, c) = a.sin_cos();
    Point::new(
        correction.x * c - correction.y * s,
        correction.x * s + correction.y * c,
    )
}

/// Fuse one joint (`guide()` in `flow.ts:111-137`): when a detection
/// exists and scores above the caller's gate, the joint is the
/// corrected detection point blended toward the flow point with
/// weight `clamp((score − threshold)·2.6, 0.45, 1)` on the
/// corrected-detection side. Below the gate the flow point alone is
/// the sample.
pub fn fuse_joint(
    detection: Option<Point>,
    corrected_detection: Option<Point>,
    flow_point: Point,
    score: f64,
    threshold: f64,
) -> Point {
    if let (Some(_), Some(corrected)) = (detection, corrected_detection)
        && score > FUSION_GATE
    {
        let w = ((score - threshold) * 2.6).clamp(0.45, 1.0);
        return Point::new(
            corrected.x * w + flow_point.x * (1.0 - w),
            corrected.y * w + flow_point.y * (1.0 - w),
        );
    }
    flow_point
}

/// Snap a corrected handle (`snapPoint`, `flow.ts:138-160`): the
/// nearest supplied landmark within `tol` (in frame-height units)
/// wins; otherwise the strongest local image-gradient point, with
/// central differences over RGB, gradient threshold 38, search radius
/// `clamp(floor(tol·h·0.65), 2, 22)` px, distance-attenuated.
pub fn snap_point(
    frame: &RgbFrame,
    point: Point,
    landmarks: &[Point],
    tol: f64,
) -> Result<Point, CoreError> {
    check_finite(point, "snap point")?;
    if frame.width == 0 || frame.height == 0 || frame.px.len() != frame.width * frame.height * 3 {
        return Err(intake_err("RGB frame dimensions do not match its data"));
    }
    let h = frame.height as f64;
    let tol_px = tol * h;
    let mut best_landmark: Option<(f64, Point)> = None;
    for &lm in landmarks {
        check_finite(lm, "snap landmark")?;
        let d = ((lm.x - point.x).powi(2) + (lm.y - point.y).powi(2)).sqrt();
        if d <= tol_px && best_landmark.is_none_or(|(bd, _)| d < bd) {
            best_landmark = Some((d, lm));
        }
    }
    if let Some((_, lm)) = best_landmark {
        return Ok(lm);
    }
    let radius = ((tol * h * 0.65).floor() as i32).clamp(2, 22);
    let cx = point.x.round() as i32;
    let cy = point.y.round() as i32;
    let grad = |x: i32, y: i32| -> f64 {
        let sample = |xx: i32, yy: i32| -> [f64; 3] {
            let xx = xx.clamp(0, frame.width as i32 - 1) as usize;
            let yy = yy.clamp(0, frame.height as i32 - 1) as usize;
            let o = (yy * frame.width + xx) * 3;
            [
                f64::from(frame.px[o]),
                f64::from(frame.px[o + 1]),
                f64::from(frame.px[o + 2]),
            ]
        };
        let (l, r) = (sample(x - 1, y), sample(x + 1, y));
        let (u, d) = (sample(x, y - 1), sample(x, y + 1));
        let mut g: f64 = 0.0;
        for c in 0..3 {
            g = g
                .max(((r[c] - l[c]) / 2.0).abs())
                .max(((d[c] - u[c]) / 2.0).abs());
        }
        g
    };
    let mut best: Option<(f64, Point)> = None;
    for oy in -radius..=radius {
        for ox in -radius..=radius {
            let (x, y) = (cx + ox, cy + oy);
            if x < 0 || y < 0 || x >= frame.width as i32 || y >= frame.height as i32 {
                continue;
            }
            let g = grad(x, y);
            if g < 38.0 {
                continue;
            }
            let dist = (f64::from(ox * ox + oy * oy)).sqrt();
            let attenuated = g / (1.0 + dist / radius as f64);
            if best.is_none_or(|(bg, _)| attenuated > bg) {
                best = Some((attenuated, Point::new(f64::from(x), f64::from(y))));
            }
        }
    }
    Ok(best.map_or(point, |(_, p)| p))
}
