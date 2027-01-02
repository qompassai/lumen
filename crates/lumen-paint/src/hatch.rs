//! Scanline hatching: rotate the polygon into scan space, build one
//! flat edge list across all contours, sweep scanlines at the hatch
//! spacing, pair crossings by the fill rule, rotate segments back,
//! and emit each segment as a stroke op (SPEC.md).

use crate::brush::Brush;
use crate::oplog::OpLog;
use crate::path::PathPiece;
use crate::pressure::PressureModel;
use crate::spec::{PaintError, StrokeSpec};

/// Smallest hatch spacing that still advances the sweep.
pub const MIN_HATCH_SPACING: f64 = 1e-6;
/// Scanline cap for one hatch sweep.
pub const MAX_HATCH_LINES: usize = 100_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FillRule {
    EvenOdd,
    NonZero,
}

#[derive(Debug, Clone)]
pub struct HatchOptions {
    /// Hatch angle in radians (direction of the hatch lines).
    pub angle: f64,
    /// Scanline spacing in scan space.
    pub spacing: f64,
    /// Per-line spacing growth factor: next spacing is multiplied by
    /// `1 + gradient`.
    pub gradient: f64,
    pub rule: FillRule,
    /// Per-line random offset (seeded), as a fraction of spacing.
    pub jitter: bool,
    pub seed: u64,
}

impl Default for HatchOptions {
    fn default() -> Self {
        HatchOptions {
            angle: 0.0,
            spacing: 4.0,
            gradient: 0.0,
            rule: FillRule::EvenOdd,
            jitter: false,
            seed: 0,
        }
    }
}

struct Edge {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    winding: i32,
}

/// Sweep the polygon and return hatch segments in original space.
pub fn hatch_segments(
    contours: &[Vec<[f64; 2]>],
    opts: &HatchOptions,
) -> Result<Vec<[[f64; 2]; 2]>, PaintError> {
    if !opts.spacing.is_finite() || opts.spacing < MIN_HATCH_SPACING {
        return Err(PaintError::HatchSpacingTooSmall(opts.spacing));
    }
    if !opts.angle.is_finite() || !opts.gradient.is_finite() || opts.gradient <= -1.0 {
        return Err(PaintError::OutOfRange(
            "hatch angle/gradient must be finite, gradient > -1".into(),
        ));
    }
    for contour in contours {
        for p in contour {
            if !p[0].is_finite() || !p[1].is_finite() {
                return Err(PaintError::NonFinite("hatch polygon point".into()));
            }
        }
    }
    let (ca, sa) = (opts.angle.cos(), opts.angle.sin());
    // Rotate into scan space by -angle: hatch lines run along +x.
    let rot = |p: [f64; 2]| -> [f64; 2] { [p[0] * ca + p[1] * sa, -p[0] * sa + p[1] * ca] };
    let unrot = |p: [f64; 2]| -> [f64; 2] { [p[0] * ca - p[1] * sa, p[0] * sa + p[1] * ca] };

    // One flat edge list across all contours.
    let mut edges: Vec<Edge> = Vec::new();
    let mut ymin = f64::INFINITY;
    let mut ymax = f64::NEG_INFINITY;
    for contour in contours {
        if contour.len() < 2 {
            continue;
        }
        for i in 0..contour.len() {
            let a = rot(contour[i]);
            let b = rot(contour[(i + 1) % contour.len()]);
            ymin = ymin.min(a[1]);
            ymax = ymax.max(a[1]);
            if (a[1] - b[1]).abs() < 1e-12 {
                continue; // horizontal edges never cross a scanline
            }
            edges.push(Edge {
                x0: a[0],
                y0: a[1],
                x1: b[0],
                y1: b[1],
                winding: if b[1] > a[1] { 1 } else { -1 },
            });
        }
    }
    if edges.is_empty() || !ymin.is_finite() {
        return Ok(Vec::new());
    }

    let mut segments = Vec::new();
    let mut y = ymin + opts.spacing;
    let mut line_idx: u64 = 0;
    let mut spacing = opts.spacing;
    while y < ymax {
        if line_idx as usize >= MAX_HATCH_LINES {
            return Err(PaintError::HatchLineCapExceeded);
        }
        // Crossings of the flat edge list with this scanline.
        let mut crossings: Vec<(f64, i32)> = Vec::new();
        for e in &edges {
            let (lo, hi) = if e.y0 < e.y1 {
                (e.y0, e.y1)
            } else {
                (e.y1, e.y0)
            };
            if y >= lo && y < hi {
                let t = (y - e.y0) / (e.y1 - e.y0);
                crossings.push((e.x0 + (e.x1 - e.x0) * t, e.winding));
            }
        }
        crossings.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        let offset = if opts.jitter {
            (crate::prng::hash01(opts.seed, line_idx, 55) - 0.5) * spacing
        } else {
            0.0
        };
        match opts.rule {
            FillRule::EvenOdd => {
                for pair in crossings.as_chunks::<2>().0 {
                    segments.push([
                        unrot([pair[0].0 + offset, y]),
                        unrot([pair[1].0 + offset, y]),
                    ]);
                }
            }
            FillRule::NonZero => {
                let mut winding = 0i32;
                let mut start: Option<f64> = None;
                for (x, w) in &crossings {
                    let before = winding;
                    winding += w;
                    if before == 0 && winding != 0 {
                        start = Some(*x);
                    } else if before != 0
                        && winding == 0
                        && let Some(sx) = start.take()
                    {
                        segments.push([unrot([sx + offset, y]), unrot([*x + offset, y])]);
                    }
                }
            }
        }
        line_idx += 1;
        spacing *= 1.0 + opts.gradient;
        if spacing < MIN_HATCH_SPACING {
            return Err(PaintError::HatchSpacingTooSmall(spacing));
        }
        y += spacing;
    }
    Ok(segments)
}

/// Emit hatch segments as stroke ops in a fresh op-log: every hatch
/// segment becomes a line piece of one stroke op carrying the given
/// brush, colour and seed.
pub fn hatch_to_oplog(
    width: u32,
    height: u32,
    contours: &[Vec<[f64; 2]>],
    opts: &HatchOptions,
    brush: Brush,
    colour: [u8; 4],
    seed: u64,
) -> Result<OpLog, PaintError> {
    let segments = hatch_segments(contours, opts)?;
    let pieces: Vec<PathPiece> = segments
        .iter()
        .map(|s| PathPiece::line(s[0], s[1]))
        .collect();
    let mut stroke = StrokeSpec::new(seed, colour, brush, pieces);
    stroke.pressure = PressureModel::Linear { min: 0.8, max: 1.0 };
    let mut log = OpLog::new(width, height);
    log.push_stroke(stroke);
    log.validate()?;
    Ok(log)
}
