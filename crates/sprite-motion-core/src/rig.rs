//! Rig construction: joint inference from art, per-pixel part
//! segmentation, island reconnection, bind offsets, and the skinning
//! mesh. (SPEC-RE §1.)
//!
//! The starter-content paths of the reference (built-in cel atlases and
//! their hand-authored pivots) are not ported: the estate route builds
//! rigs from uploaded single images, layered part images, or a
//! photographed-pose estimate. Everything else follows the reference
//! constants exactly.
//!
//! Clippy adjudication for this module (L2 cure): the cast and
//! single-char-name pedantic families are allowed module-wide because
//! this is a faithful port of JavaScript pixel mathematics — every
//! number in the reference is an `f64`, pixel coordinates are bounded
//! by the canvas dimensions by construction (an image holds at most
//! `width * height` pixels, and intake refuses oversized art), and the
//! short names (`l`/`r`/`t`/`b`, `u`/`v`) mirror the spec's own
//! notation. All other pedantic findings were fixed in the code.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::many_single_char_names
)]

use std::collections::HashMap;

use crate::geom::{Point, angle, clamp01, distance, midpoint, smoothstep};
use crate::image::Image;
use crate::pose::{KAI, PARENTS, solve};
use crate::{CoreError, CoreResult};

/// Layered-part names, in part-index order.
pub const PARTS: [&str; 20] = [
    "Auto",
    "Head",
    "Torso",
    "Left arm",
    "Right arm",
    "Left leg",
    "Right leg",
    "Left upper arm",
    "Left forearm",
    "Left hand",
    "Right upper arm",
    "Right forearm",
    "Right hand",
    "Left thigh",
    "Left shin",
    "Left foot",
    "Right thigh",
    "Right shin",
    "Right foot",
    "Back accessory",
];

/// First joint driven by each part.
pub const ASSIGNED: [usize; 20] = [
    0, 2, 1, 4, 8, 12, 16, 4, 5, 6, 8, 9, 10, 12, 13, 14, 16, 17, 18, 1,
];

/// Draw group per part (0 = auto-segment).
pub const GROUPS: [u8; 20] = [0, 2, 1, 3, 4, 5, 6, 3, 3, 3, 4, 4, 4, 5, 5, 5, 6, 6, 6, 7];

/// Mesh draw order for single-layer rigs.
pub const DRAW_ORDER: [u8; 7] = [7, 4, 6, 5, 1, 3, 2];

/// Limb joints whose bind offsets are computed against the stance.
/// Retarget exactness (census A03) is a property of exactly these
/// joints' bones; spine, head, ankle, and foot bones keep the target
/// rig's own bind orientation, as in the reference.
pub const OFFSET_JOINTS: [usize; 10] = [4, 5, 6, 8, 9, 10, 12, 13, 16, 17];

/// JavaScript `Math.round` (half toward positive infinity).
#[must_use]
pub fn js_round(v: f64) -> i64 {
    (v + 0.5).floor() as i64
}

/// Alpha bounds of an image: pixels with alpha > 72. `cx`/`cy` are the
/// bound centres. An empty image yields `l > r`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    pub l: i64,
    pub r: i64,
    pub t: i64,
    pub b: i64,
    pub cx: f64,
    pub cy: f64,
}

/// Compute the alpha bounds of an image.
#[must_use]
pub fn bounds(image: &Image) -> Bounds {
    let w = image.width as i64;
    let h = image.height as i64;
    let (mut l, mut r, mut t, mut b) = (w, 0i64, h, 0i64);
    for y in 0..image.height {
        for x in 0..image.width {
            if image.alpha(x, y) > 72 {
                l = l.min(x as i64);
                r = r.max(x as i64);
                t = t.min(y as i64);
                b = b.max(y as i64);
            }
        }
    }
    Bounds {
        l,
        r,
        t,
        b,
        cx: (l + r) as f64 / 2.0,
        cy: (t + b) as f64 / 2.0,
    }
}

/// A user paint stroke over the auto-segmentation.
#[derive(Debug, Clone, PartialEq)]
pub struct Stroke {
    pub part: u8,
    pub radius: f64,
    pub points: Vec<Point>,
}

/// One imported layer: a part index plus its pixels, aligned with the
/// composite canvas.
#[derive(Debug, Clone)]
pub struct LayerImage {
    pub part: usize,
    pub image: Image,
}

/// A skinning-mesh vertex: bind position `(u, v)` in image pixels, the
/// two joint transforms it blends between, and the smoothstepped blend.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Node {
    pub u: f64,
    pub v: f64,
    pub i: usize,
    pub j: usize,
    pub t: f64,
}

/// One draw group's textured mesh.
#[derive(Debug, Clone)]
pub struct Mesh {
    pub group: u8,
    pub data: Image,
    pub nodes: Vec<Node>,
    pub tris: Vec<[usize; 3]>,
}

/// A bound rig: joints, bind offsets, floor bookkeeping, and meshes.
#[derive(Debug, Clone)]
pub struct RigData {
    /// Current (user-editable) joint positions, image pixel space.
    pub joints: Vec<Point>,
    /// The inferred/estimated joints the rig was built from.
    pub base: Vec<Point>,
    pub width: usize,
    pub height_px: usize,
    /// Character height in pixels (alpha-bounds height).
    pub height: f64,
    pub foot_line: f64,
    pub upright: f64,
    pub ankle_shift: f64,
    pub bounds: Bounds,
    /// Per-joint bind offsets (radians); nonzero only for limb joints.
    pub offsets: Vec<f64>,
    /// Final per-pixel group labels (single-layer rigs only).
    pub labels: Vec<u8>,
    pub meshes: Vec<Mesh>,
    /// True when the joints came from a pose estimate (selects the
    /// estimate segmentation variant).
    pub has_estimate: bool,
    pub animal: bool,
}

struct Run {
    l: i64,
    r: i64,
    c: f64,
    w: i64,
}

/// Infer the 19 joint positions from a single character image plus any
/// layered parts.
///
/// # Errors
/// Returns [`CoreError::Shape`] when the art has no visible character
/// (its alpha bounds are under 3 px wide or 4 px tall).
#[allow(clippy::too_many_lines)] // one faithful port of the reference routine
pub fn infer(source: &Image, layers: &[LayerImage]) -> CoreResult<Vec<Point>> {
    let b = bounds(source);
    let (l, r, t, bot) = (b.l, b.r, b.t, b.b);
    let w = r - l + 1;
    let h = bot - t + 1;
    if w < 3 || h < 4 {
        return Err(CoreError::Shape(
            "Choose a visible character on a transparent background.".to_string(),
        ));
    }
    let at = |frac: f64| js_round(t as f64 + frac * (h - 1) as f64);
    let runs = |y: i64| -> Vec<Run> {
        let mut out = Vec::new();
        if y < 0 || y as usize >= source.height {
            return out;
        }
        let y = y as usize;
        let mut x = l;
        while x <= r {
            if source.alpha(x as usize, y) < 80 {
                x += 1;
                continue;
            }
            let st = x;
            x += 1;
            while x <= r && source.alpha(x as usize, y) >= 80 {
                x += 1;
            }
            if x - st >= (1.0f64).max(h as f64 * 0.009) as i64 {
                out.push(Run {
                    l: st,
                    r: x - 1,
                    c: (st + x - 1) as f64 / 2.0,
                    w: x - st,
                });
            }
        }
        out
    };
    let mut center = b.cx;
    let mid = runs(at(0.49))
        .into_iter()
        .reduce(|best, run| if run.w > best.w { run } else { best });
    if let Some(m) = &mid
        && m.w as f64 > w as f64 * 0.17
    {
        center = m.c;
    }
    let mut neck = 0.225f64;
    let mut span = f64::INFINITY;
    let mut tee = -1.0f64;
    for i in 13..35 {
        let frac = f64::from(i) / 100.0;
        let a = runs(at(frac))
            .into_iter()
            .find(|run| run.l as f64 <= center && run.r as f64 >= center);
        if let Some(a) = a {
            if a.w as f64 > h as f64 * 0.7 {
                tee = frac;
            }
            if (a.w as f64) < span {
                neck = frac;
                span = a.w as f64;
            }
        }
    }
    let mut split = 0.56f64;
    for i in 43..72 {
        let frac = f64::from(i) / 100.0;
        let n = runs(at(frac));
        let has_left = n.iter().any(|v| v.c < center);
        let has_right = n.iter().any(|v| v.c > center);
        let covers = n
            .iter()
            .any(|v| center >= v.l as f64 && center <= v.r as f64);
        if has_left && has_right && !covers {
            split = frac;
            break;
        }
    }
    let hip = split - 0.057;
    let sh = if tee > 0.0 {
        tee - 0.02
    } else {
        (hip - 0.07).min(neck + 0.08)
    };
    let body = {
        let v = mid.as_ref().map_or(h as f64 * 0.19, |m| m.w as f64);
        let lo = (h as f64 * 0.13).min(w as f64 * 0.48);
        let hi = (w as f64 * 0.61).min(h as f64 * 0.29);
        v.max(lo).min(hi)
    };
    let mut rig = vec![
        Point::new(center, at(hip) as f64),
        Point::new(center, at(neck) as f64),
        Point::new(center, at(neck * 0.49) as f64),
    ];
    for sign in [-1.0f64, 1.0] {
        let arm = |d: f64, rig_runs: &dyn Fn(i64) -> Vec<Run>| -> Option<Run> {
            rig_runs(at(d))
                .into_iter()
                .filter(|s| (s.c - center) * sign > body * 0.48)
                .reduce(|best, run| {
                    if sign * run.c > sign * best.c {
                        run
                    } else {
                        best
                    }
                })
        };
        let mut tip = hip + 0.06;
        let mut hand = center + sign * (w as f64 * 0.42).min(h as f64 * 0.22);
        let lo_i = js_round(sh * 100.0);
        let hi_i = 72.min(js_round(hip * 100.0 + 18.0));
        let mut i = lo_i;
        while i <= hi_i {
            if let Some(a) = arm(i as f64 / 100.0, &runs)
                && (a.c - center) * sign > body * 0.63
            {
                tip = i as f64 / 100.0;
                hand = a.c;
            }
            i += 1;
        }
        let shoulder = Point::new(center + sign * body * 0.49, at(sh) as f64);
        if tee > 0.0 {
            tip = sh;
            hand = if sign < 0.0 {
                l as f64 + w as f64 * 0.04
            } else {
                r as f64 - w as f64 * 0.04
            };
        }
        let palm = Point::new(hand, at(tip - 0.016) as f64);
        let mut elbow = midpoint(shoulder, palm);
        if let Some(side) = arm(f64::midpoint(sh, tip), &runs)
            && (side.c - elbow.x).abs() < h as f64 * 0.093
            && tip - sh > 0.14
        {
            elbow.x = side.c;
        }
        rig.push(shoulder);
        rig.push(elbow);
        rig.push(Point::new(
            0.72 * palm.x + 0.28 * elbow.x,
            0.72 * palm.y + 0.28 * elbow.y,
        ));
        rig.push(palm);
    }
    for sign in [-1.0f64, 1.0] {
        let side = |d: f64| -> f64 {
            runs(at(d))
                .into_iter()
                .find(|a| (a.c - center) * sign > 0.0)
                .map_or(
                    center + sign * (w as f64 * 0.25).min(h as f64 * 0.124),
                    |a| a.c,
                )
        };
        let knee = f64::midpoint(split, 0.932);
        rig.push(Point::new(center + sign * body * 0.26, at(hip) as f64));
        rig.push(Point::new(side(knee), at(knee) as f64));
        rig.push(Point::new(side(0.918), at(0.918) as f64));
        rig.push(Point::new(
            side(0.97) + sign * 0.022 * h as f64,
            at(0.97) as f64,
        ));
    }
    for layer in layers {
        let lb = bounds(&layer.image);
        let part = layer.part;
        let i = ASSIGNED[part];
        if part == 0 || part == 19 || lb.r < lb.l {
            continue;
        }
        if part == 1 {
            rig[2] = Point::new(lb.cx, lb.cy);
            rig[1] = Point::new(lb.cx, lb.b as f64);
        } else if part == 2 {
            rig[0] = Point::new(lb.cx, lb.b as f64);
            rig[1] = Point::new(lb.cx, lb.t as f64);
        } else if part <= 6 {
            let horizontal = (lb.r - lb.l) > (lb.b - lb.t);
            let sign = if lb.cx < center { -1.0 } else { 1.0 };
            for (j, a) in [0.1f64, 0.49, 0.84, 0.95].iter().enumerate() {
                rig[i - 1 + j] = if horizontal {
                    Point::new(
                        if sign > 0.0 {
                            lb.l as f64 + a * (lb.r - lb.l) as f64
                        } else {
                            lb.r as f64 - a * (lb.r - lb.l) as f64
                        },
                        lb.cy,
                    )
                } else {
                    Point::new(lb.cx, lb.t as f64 + a * (lb.b - lb.t) as f64)
                };
            }
        } else if i % 4 == 2 {
            rig[i] = Point::new(lb.cx, lb.cy);
        } else {
            let horizontal = (lb.r - lb.l) > (lb.b - lb.t);
            let sign = if lb.cx < center { -1.0 } else { 1.0 };
            rig[i - 1] = if horizontal {
                Point::new(if sign > 0.0 { lb.l as f64 } else { lb.r as f64 }, lb.cy)
            } else {
                Point::new(lb.cx, lb.t as f64)
            };
            rig[i] = if horizontal {
                Point::new(if sign > 0.0 { lb.r as f64 } else { lb.l as f64 }, lb.cy)
            } else {
                Point::new(lb.cx, lb.b as f64)
            };
        }
    }
    Ok(rig)
}

/// Projection parameter of `(x, y)` onto segment `a→b`, clamped to
/// `[0, 1]`, with the denominator floored at 1 (the reference `dot`).
fn proj(x: f64, y: f64, a: Point, b: Point) -> f64 {
    let denom = ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).max(1.0);
    clamp01(((x - a.x) * (b.x - a.x) + (y - a.y) * (b.y - a.y)) / denom)
}

/// Squared distance from `(x, y)` to segment `a→b` (the reference
/// `dist`, despite the name, returns the squared distance).
fn dist2(x: f64, y: f64, a: Point, b: Point) -> f64 {
    let t = proj(x, y, a, b);
    (x - a.x - t * (b.x - a.x)).powi(2) + (y - a.y - t * (b.y - a.y)).powi(2)
}

/// Reconnect small label islands to their strongest shared boundary.
/// Components smaller than 0.42× their group's largest component are
/// relabelled to the neighbouring group with the longest shared border;
/// disconnected accessories with no neighbours stay intact.
pub fn reconnect(labels: &mut [u8], w: usize) {
    let n = labels.len();
    let mut ids = vec![0i32; n];
    let mut queue = vec![0i32; n];
    let mut sizes: Vec<usize> = vec![0];
    let mut largest = [0i32; 8];
    let mut neighbors: Vec<[i64; 8]> = vec![[0; 8]];
    let steps: [i64; 4] = [-1, 1, -(w as i64), w as i64];
    for k in 0..n {
        if labels[k] == 0 || ids[k] != 0 {
            continue;
        }
        let g = labels[k];
        let id = sizes.len() as i32;
        let mut touch = [0i64; 8];
        let mut start = 0usize;
        let mut end = 1usize;
        queue[0] = k as i32;
        ids[k] = id;
        while start < end {
            let pos = queue[start] as usize;
            start += 1;
            for (si, &step) in steps.iter().enumerate() {
                if (si == 0 && pos.is_multiple_of(w)) || (si == 1 && pos % w == w - 1) {
                    continue;
                }
                let v = pos as i64 + step;
                if v < 0 || v as usize >= n {
                    continue;
                }
                let v = v as usize;
                let value = labels[v];
                if value != 0 && value != g {
                    touch[value as usize] += 1;
                }
                if value == g && ids[v] == 0 {
                    ids[v] = id;
                    queue[end] = v as i32;
                    end += 1;
                }
            }
        }
        sizes.push(end);
        neighbors.push(touch);
        if sizes[largest[g as usize] as usize] < end {
            largest[g as usize] = id;
        }
    }
    let relabel: Vec<i64> = neighbors
        .iter()
        .map(|row| {
            let max = row.iter().copied().max().unwrap_or(0);
            row.iter().position(|&v| v == max).map_or(-1, |p| p as i64)
        })
        .collect();
    for k in 0..n {
        let g = labels[k];
        if g == 0 {
            continue;
        }
        let id = ids[k];
        let to = relabel[id as usize];
        if id != largest[g as usize]
            && to > 0
            && (sizes[id as usize] as f64) < sizes[largest[g as usize] as usize] as f64 * 0.42
        {
            labels[k] = to as u8;
        }
    }
}

impl RigData {
    /// Build a humanoid rig from a composite image and its layers.
    /// `joints` overrides the inferred bind joints when non-empty;
    /// `estimate` supplies normalised pose-estimate joints (which also
    /// select the estimate segmentation variant); `strokes` are the
    /// user's segmentation corrections (single-layer rigs only).
    ///
    /// # Errors
    /// Returns [`CoreError::Shape`] when a layer's canvas differs from
    /// the composite's (the reference's aligned-canvas refusal, census
    /// A04), or when the art has no visible character (see [`infer`]).
    pub fn from_art(
        composite: &Image,
        layers: &[LayerImage],
        joints: Vec<Point>,
        estimate: Option<&[Point]>,
        strokes: &[Stroke],
    ) -> CoreResult<RigData> {
        for layer in layers {
            if layer.image.width != composite.width || layer.image.height != composite.height {
                return Err(CoreError::Shape(
                    "All layers must share the same canvas size and alignment.".to_string(),
                ));
            }
        }
        let bbox = bounds(composite);
        let has_estimate = estimate.is_some();
        let base = match estimate {
            Some(points) => points
                .iter()
                .map(|p| Point::new(p.x * composite.width as f64, p.y * composite.height as f64))
                .collect::<Vec<Point>>(),
            None => infer(composite, layers)?,
        };
        let joints = if joints.is_empty() {
            base.clone()
        } else {
            joints
        };
        let mut rig = RigData {
            joints,
            base,
            width: composite.width,
            height_px: composite.height,
            height: (bbox.b - bbox.t + 1) as f64,
            foot_line: 0.0,
            upright: 0.0,
            ankle_shift: 0.0,
            bounds: bbox,
            offsets: vec![0.0; 19],
            labels: Vec::new(),
            meshes: Vec::new(),
            has_estimate,
            animal: false,
        };
        rig.bind(layers, strokes);
        Ok(rig)
    }

    /// Build a bare rig from joints and a height alone: zero offsets,
    /// no meshes, no art. This is the shape solver/dynamics work needs
    /// (and the shape the upstream test fixtures use).
    #[must_use]
    pub fn bare(joints: Vec<Point>, height: f64) -> RigData {
        RigData {
            base: joints.clone(),
            joints,
            width: 0,
            height_px: 0,
            height,
            foot_line: 0.0,
            upright: 0.0,
            ankle_shift: 0.0,
            bounds: Bounds {
                l: 0,
                r: 0,
                t: 0,
                b: 0,
                cx: 0.0,
                cy: 0.0,
            },
            offsets: vec![0.0; 19],
            labels: Vec::new(),
            meshes: Vec::new(),
            has_estimate: false,
            animal: false,
        }
    }

    /// Build an animal rig (no mesh; the estate renders animal
    /// characters from their own art through the same pose machinery).
    /// `joints` are the 19 body points of the 23-joint animal topology
    /// (the four tail links are appended by FK at solve time); an empty
    /// vector selects the rest stance.
    ///
    /// # Errors
    /// Returns [`CoreError::Shape`] when a non-empty `joints` does not
    /// hold exactly 19 points, or when any coordinate is non-finite.
    /// (Before L2 this constructor indexed the vector unchecked and a
    /// wrong-length input panicked; the refusal is now named.)
    pub fn animal(joints: Vec<Point>) -> CoreResult<RigData> {
        let base = crate::animal::animal_rest();
        if !joints.is_empty() && joints.len() != base.len() {
            return Err(CoreError::Shape(format!(
                "animal rig takes {} body joints (or none for the rest stance), got {}",
                base.len(),
                joints.len()
            )));
        }
        if joints.iter().any(|p| !p.x.is_finite() || !p.y.is_finite()) {
            return Err(CoreError::Shape(
                "animal rig joints must be finite".to_string(),
            ));
        }
        let joints = if joints.is_empty() {
            base.clone()
        } else {
            joints
        };
        let foot_line = (joints[6]
            .y
            .max(joints[10].y)
            .max(joints[14].y)
            .max(joints[18].y)
            + 2.0)
            - joints[0].y;
        Ok(RigData {
            joints,
            base,
            width: 0,
            height_px: 0,
            height: crate::animal::SPAN,
            foot_line,
            upright: 2.0 * foot_line,
            ankle_shift: 0.0,
            bounds: Bounds {
                l: 0,
                r: 0,
                t: 0,
                b: 0,
                cx: 0.0,
                cy: 0.0,
            },
            offsets: vec![0.0; 19],
            labels: Vec::new(),
            meshes: Vec::new(),
            has_estimate: false,
            animal: true,
        })
    }

    /// Segment one pixel into a draw group (1..=7), following the
    /// reference `segment`: stance-aware rules, or bone-distance
    /// ranking when the joints came from a pose estimate.
    #[must_use]
    pub fn segment(&self, x: f64, y: f64) -> u8 {
        let r = &self.joints;
        let height = self.height;
        if self.has_estimate {
            let mut d = dist2(x, y, r[0], r[1]) * 0.5;
            let mut g = 1u8;
            let head_mid = midpoint(r[2], r[1]);
            let head = dist2(x, y, r[2], head_mid);
            if head < d {
                d = head;
                g = 2;
            }
            for start in [4usize, 8, 12, 16] {
                for i in start..start + 3 {
                    let cost = dist2(x, y, r[i - 1], r[i]);
                    if cost < d {
                        d = cost;
                        g = 2 + (start / 4) as u8;
                    }
                }
            }
            return g;
        }
        let upper = y < r[4].y.min(r[8].y) + height * 0.06;
        for (arm, sign) in [(3usize, -1.0f64), (7, 1.0)] {
            let a = r[arm];
            let el = r[arm + 1];
            let hand = r[arm + 3];
            if upper && hand.y - a.y > height * 0.18 && sign * (x - el.x) > 0.1 * height {
                return 7;
            }
        }
        if y < r[1].y && (x - r[2].x).abs() < (height * 0.15).max(distance(r[1], r[2]) * 1.27) {
            return 2;
        }
        let mut best = dist2(x, y, r[0], r[1]) * 0.74;
        let mut part = 1u8;
        if y >= r[1].y && y < r[0].y && x >= r[3].x && x <= r[7].x {
            best *= 0.39;
        }
        if y > r[0].y + height * 0.046 {
            best = f64::INFINITY;
        }
        for j in [4usize, 8, 12, 16] {
            if j < 12 && y > r[j - 1].y.max(r[j].y).max(r[j + 1].y).max(r[j + 2].y) + height * 0.075
            {
                continue;
            }
            if j >= 12 && y < r[0].y - height * 0.035 {
                continue;
            }
            let mut d = f64::INFINITY;
            for k in j..=j + 2 {
                d = d.min(dist2(x, y, r[k - 1], r[k]));
            }
            if d < best {
                best = d;
                part = 2 + (j / 4) as u8;
            }
        }
        part
    }

    /// Paint one user stroke over a label map.
    fn paint(labels: &mut [u8], w: usize, h: usize, stroke: &Stroke) {
        let r = stroke.radius;
        for q in &stroke.points {
            let y_lo = (q.y - r).floor().max(0.0) as i64;
            let y_hi = (q.y + r).min((h - 1) as f64);
            let mut y = y_lo;
            while (y as f64) <= y_hi {
                let x_lo = (q.x - r).floor().max(0.0) as i64;
                let x_hi = (q.x + r).min((w - 1) as f64);
                let mut x = x_lo;
                while (x as f64) <= x_hi {
                    let idx = y as usize * w + x as usize;
                    if labels[idx] != 0
                        && (x as f64 - q.x).powi(2) + (y as f64 - q.y).powi(2) <= r * r
                    {
                        labels[idx] = stroke.part;
                    }
                    x += 1;
                }
                y += 1;
            }
        }
    }

    /// (Re)compute bind offsets, floor bookkeeping, labels, and meshes
    /// from the current joints. Called on construction and after any
    /// joint edit.
    ///
    /// # Panics
    /// Panics only if an internal invariant is broken: the per-group
    /// image lookup unwraps an entry that was inserted immediately
    /// before the lookup, so it cannot be absent.
    pub fn bind(&mut self, layers: &[LayerImage], strokes: &[Stroke]) {
        if self.animal {
            return;
        }
        let (w, h) = (self.width, self.height_px);
        let r = self.joints.clone();
        let height = self.height;
        self.offsets = (0..19)
            .map(|i| {
                if !OFFSET_JOINTS.contains(&i) {
                    return 0.0;
                }
                let j = PARENTS[i];
                let a = KAI[i];
                let b = KAI[j];
                (a[1] - b[1]).atan2(a[0] - b[0]) - angle(r[j], r[i])
            })
            .collect();
        let mut stance_pose = self.offsets.clone();
        stance_pose.push(0.0);
        stance_pose.push(0.0);
        let stance = solve(&r, &stance_pose, height);
        self.ankle_shift = (stance[13].y - r[13].y).max(stance[17].y - r[17].y);
        self.foot_line = self.bounds.b as f64 - r[0].y + self.ankle_shift;
        self.upright = (0.65 * height).max(r[0].y - self.bounds.t as f64 + self.foot_line);
        let step = ((height / 55.0).floor() as usize).max(1);
        self.meshes = Vec::new();
        for layer in layers {
            let group = GROUPS[layer.part];
            let fixed = if layer.part >= 7 && layer.part != 19 {
                ASSIGNED[layer.part]
            } else {
                0
            };
            let mut labels = vec![0u8; w * h];
            for y in 0..h {
                for x in 0..w {
                    let i = y * w + x;
                    if layer.image.alpha(x, y) < 14 {
                        continue;
                    }
                    labels[i] = if group != 0 {
                        group
                    } else {
                        self.segment(x as f64, y as f64)
                    };
                }
            }
            if group == 0 {
                reconnect(&mut labels, w);
            }
            if layers.len() == 1 {
                for stroke in strokes {
                    Self::paint(&mut labels, w, h, stroke);
                }
                labels.clone_into(&mut self.labels);
            }
            // Split the layer into per-group images, in first-occurrence
            // scan order (the reference's insertion-ordered map order).
            let mut group_images: Vec<(u8, Image)> = Vec::new();
            for (i, &g) in labels.iter().enumerate() {
                if g == 0 {
                    continue;
                }
                if group_images.iter().all(|(key, _)| *key != g) {
                    group_images.push((g, Image::new(w, h)));
                }
                let entry = group_images.iter_mut().find(|(key, _)| *key == g).unwrap();
                entry.1.set_pixel_u32(i, layer.image.pixel_u32(i));
            }
            for (g, data) in group_images {
                let mesh = build_mesh(g, &data, &r, height, fixed, step, w, h);
                self.meshes.push(mesh);
            }
        }
        if layers.len() == 1 {
            self.meshes.sort_by_key(|m| {
                DRAW_ORDER
                    .iter()
                    .position(|&g| g == m.group)
                    .unwrap_or(usize::MAX)
            });
        }
    }
}

/// Build one group's grid mesh: vertices on a `step` grid over cells
/// that contain at least one opaque pixel of the group image, with
/// two-bone blend assignments per the reference `bind`.
#[allow(clippy::too_many_arguments)]
fn build_mesh(
    g: u8,
    data: &Image,
    r: &[Point],
    height: f64,
    fixed: usize,
    step: usize,
    w: usize,
    h: usize,
) -> Mesh {
    let mut nodes: Vec<Node> = Vec::new();
    let mut map: HashMap<usize, usize> = HashMap::new();
    let vertex =
        |x: usize, y: usize, nodes: &mut Vec<Node>, map: &mut HashMap<usize, usize>| -> usize {
            let idx = y * (w + 1) + x;
            if let Some(&existing) = map.get(&idx) {
                return existing;
            }
            let (xf, yf) = (x as f64, y as f64);
            let mut i = if fixed != 0 {
                fixed
            } else if g <= 2 {
                g as usize
            } else if g == 7 {
                1
            } else {
                (g as usize - 2) * 4
            };
            let mut j = i;
            let mut t = 0.0f64;
            if fixed == 0 {
                if g == 1 {
                    // Let the spine twist between the pelvis and collarbone.
                    i = 11;
                    j = 3;
                    t = clamp01((proj(xf, yf, r[0], r[1]) - 0.12) / 0.7);
                } else if g == 2 {
                    i = 1;
                    j = 2;
                    t = clamp01((r[1].y - yf) / (height * 0.063).max(1.0));
                } else if (3..=6).contains(&g) {
                    let near = proj(xf, yf, r[i - 1], r[i]);
                    let far = proj(xf, yf, r[i], r[i + 1]);
                    // Spread shoulder and hip load, keeping the shaft rigid.
                    let root_blend = if g >= 5 { 0.44 } else { 0.39 };
                    if near < root_blend {
                        j = i;
                        t = near / root_blend;
                        i -= 1;
                    } else if far > 0.7 {
                        i += 1;
                        j = i + 1;
                        t = clamp01((far - 0.7) / 0.3);
                    } else {
                        j = i + 1;
                        t = clamp01(0.5 + (if g >= 5 { 1.85 } else { 2.05 }) * (far + near - 1.0));
                    }
                }
            }
            let node = Node {
                u: xf,
                v: yf,
                i,
                j,
                t: smoothstep(t),
            };
            map.insert(idx, nodes.len());
            nodes.push(node);
            nodes.len() - 1
        };
    let mut tris: Vec<[usize; 3]> = Vec::new();
    let mut y = 0usize;
    while y < h {
        let y2 = (y + step).min(h);
        let mut x = 0usize;
        while x < w {
            let x2 = (x + step).min(w);
            let mut used = false;
            'scan: for v in y..y2 {
                for u in x..x2 {
                    if data.pixel_u32(v * w + u) != 0 {
                        used = true;
                        break 'scan;
                    }
                }
            }
            if used {
                let a = vertex(x, y, &mut nodes, &mut map);
                let b = vertex(x2, y, &mut nodes, &mut map);
                let c = vertex(x, y2, &mut nodes, &mut map);
                let d = vertex(x2, y2, &mut nodes, &mut map);
                tris.push([a, b, c]);
                tris.push([c, b, d]);
            }
            x += step;
        }
        y += step;
    }
    Mesh {
        group: g,
        data: data.clone(),
        nodes,
        tris,
    }
}
