//! Stroke correspondence between two key levels.
//!
//! Matching is by style ID first: a stroke can only match a
//! stroke bound to the same style, of the same kind, with the
//! same closed flag. Within that eligible set, pairs are
//! chosen greedily by geometry cost — the globally cheapest
//! available pair first, ties broken by stroke index — where
//! cost is the symmetric mean distance between the two
//! strokes' sampled polylines (each cubic segment sampled at
//! the renderer's flattening density, so the number measures
//! the drawn curve, not the control polygon).
//!
//! Every stroke ends the pass either in a named pair or in
//! the unmatched list with a named reason. A stroke with no
//! match is never silently dropped or mangled; what happens
//! to it at generation time is the `unmatched` parameter.

use lumen_vector::{Stroke, VectorLevel};

use crate::params::{InbetweenParams, InbetweenResult, err};

/// Flattening density per cubic segment for cost sampling —
/// the same fixed density the vector renderer flattens at,
/// so correspondence measures the rendered curve.
pub const SAMPLES_PER_SEGMENT: usize = 24;

/// Which key a stroke or pair member belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The first key (the `t = 0` side).
    A,
    /// The second key (the `t = 1` side).
    B,
}

impl Side {
    /// The recorded name of the side.
    pub fn name(self) -> &'static str {
        match self {
            Side::A => "a",
            Side::B => "b",
        }
    }
}

/// How a matched pair will be interpolated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchPath {
    /// Equal segment counts: anchors interpolate directly.
    Direct,
    /// Segment counts differ: both strokes are resampled to
    /// the parameter's anchor count first.
    Resampled,
}

impl MatchPath {
    /// The recorded name of the path.
    pub fn name(self) -> &'static str {
        match self {
            MatchPath::Direct => "direct",
            MatchPath::Resampled => "resampled",
        }
    }
}

/// Why a stroke has no match.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnmatchedReason {
    /// The stroke's style id does not exist in the other
    /// key's palette at all.
    StyleAbsentInOther,
    /// No stroke on the other side shares the style, kind,
    /// and closed flag.
    NoEligiblePartner,
    /// The cheapest eligible partner's cost exceeds the
    /// match threshold.
    CostAboveThreshold,
    /// A partner within threshold existed but was matched to
    /// a cheaper pair first.
    PartnerTaken,
    /// The pair matched geometrically but the segment counts
    /// differ and resampling is not enabled.
    SegmentCountMismatch,
}

impl UnmatchedReason {
    /// The recorded name of the reason.
    pub fn name(self) -> &'static str {
        match self {
            UnmatchedReason::StyleAbsentInOther => "style-absent-in-other",
            UnmatchedReason::NoEligiblePartner => "no-eligible-partner",
            UnmatchedReason::CostAboveThreshold => "cost-above-threshold",
            UnmatchedReason::PartnerTaken => "partner-taken",
            UnmatchedReason::SegmentCountMismatch => "segment-count-mismatch",
        }
    }
}

/// One matched pair of strokes, by index into each key.
#[derive(Debug, Clone, PartialEq)]
pub struct MatchedPair {
    /// Index into key A's strokes.
    pub a_index: usize,
    /// Index into key B's strokes.
    pub b_index: usize,
    /// The correspondence cost of the pair (canvas units).
    pub cost: f64,
    /// The interpolation path the pair will take.
    pub path: MatchPath,
}

/// One unmatched stroke, named by side and index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnmatchedStroke {
    /// Which key the stroke belongs to.
    pub side: Side,
    /// Index into that key's strokes.
    pub index: usize,
    /// The stroke's style id.
    pub style: String,
    /// Why it has no match.
    pub reason: UnmatchedReason,
}

/// The full correspondence between two keys: every stroke of
/// both keys is accounted for exactly once.
#[derive(Debug, Clone, PartialEq)]
pub struct CorrespondenceReport {
    /// Matched pairs, in A-index order.
    pub pairs: Vec<MatchedPair>,
    /// Unmatched strokes of key A, in index order.
    pub unmatched_a: Vec<UnmatchedStroke>,
    /// Unmatched strokes of key B, in index order.
    pub unmatched_b: Vec<UnmatchedStroke>,
}

impl CorrespondenceReport {
    /// The pair containing A-stroke `a_index`, if matched.
    pub fn pair_for_a(&self, a_index: usize) -> Option<&MatchedPair> {
        self.pairs.iter().find(|p| p.a_index == a_index)
    }

    /// The pair containing B-stroke `b_index`, if matched.
    pub fn pair_for_b(&self, b_index: usize) -> Option<&MatchedPair> {
        self.pairs.iter().find(|p| p.b_index == b_index)
    }
}

fn segments(stroke: &Stroke) -> usize {
    stroke.points.len() - 1 + usize::from(stroke.closed)
}

fn cubic(p0: [f64; 2], c1: [f64; 2], c2: [f64; 2], p3: [f64; 2], t: f64) -> [f64; 2] {
    let u = 1.0 - t;
    let a = u * u * u;
    let b = 3.0 * u * u * t;
    let c = 3.0 * u * t * t;
    let d = t * t * t;
    [
        a * p0[0] + b * c1[0] + c * c2[0] + d * p3[0],
        a * p0[1] + b * c1[1] + c * c2[1] + d * p3[1],
    ]
}

/// Samples a stroke's drawn curve: per segment, the cubic at
/// `SAMPLES_PER_SEGMENT` equal steps plus the segment end —
/// the renderer's flattening, restated for measurement.
pub fn sample_points(stroke: &Stroke) -> Vec<[f64; 2]> {
    let n = stroke.points.len();
    let segs = segments(stroke);
    let mut out = Vec::with_capacity(segs * (SAMPLES_PER_SEGMENT + 1));
    for seg in 0..segs {
        let p0 = stroke.points[seg % n];
        let p3 = stroke.points[(seg + 1) % n];
        let [c1, c2] = stroke.controls[seg];
        for step in 0..SAMPLES_PER_SEGMENT {
            let t = step as f64 / SAMPLES_PER_SEGMENT as f64;
            out.push(cubic(p0, c1, c2, p3, t));
        }
        out.push(p3);
    }
    out
}

/// The correspondence cost of two strokes: the symmetric
/// mean, over each stroke's sampled points, of the distance
/// to the other stroke's nearest sampled point. Canvas units.
pub fn stroke_cost(a: &Stroke, b: &Stroke) -> f64 {
    let pa = sample_points(a);
    let pb = sample_points(b);
    let mean_min = |from: &[[f64; 2]], to: &[[f64; 2]]| -> f64 {
        let mut total = 0.0f64;
        for p in from {
            let mut best = f64::INFINITY;
            for q in to {
                let dx = p[0] - q[0];
                let dy = p[1] - q[1];
                let d = (dx * dx + dy * dy).sqrt();
                if d < best {
                    best = d;
                }
            }
            total += best;
        }
        total / from.len() as f64
    };
    (mean_min(&pa, &pb) + mean_min(&pb, &pa)) / 2.0
}

/// Computes the correspondence between two key levels under
/// the given parameters. The keys must share a canvas —
/// correspondence across different canvases is not defined.
pub fn correspondence(
    a: &VectorLevel,
    b: &VectorLevel,
    params: &InbetweenParams,
) -> InbetweenResult<CorrespondenceReport> {
    params.validate()?;
    if a.canvas != b.canvas {
        return Err(err(
            "IBT-102",
            format!(
                "canvas mismatch: a is {:?}, b is {:?}; correspondence is defined on a shared canvas",
                a.canvas, b.canvas
            ),
        ));
    }

    let a_styles: Vec<&str> = a.styles.iter().map(|s| s.id.as_str()).collect();
    let b_styles: Vec<&str> = b.styles.iter().map(|s| s.id.as_str()).collect();

    // Eligibility: same style (present in both palettes),
    // same kind, same closed flag.
    let eligible = |sa: &Stroke, sb: &Stroke| -> bool {
        sa.style == sb.style
            && sa.kind == sb.kind
            && sa.closed == sb.closed
            && a_styles.contains(&sa.style.as_str())
            && b_styles.contains(&sb.style.as_str())
    };

    // Cost matrix over eligible pairs.
    let mut candidates: Vec<(f64, usize, usize)> = Vec::new();
    for (ai, sa) in a.strokes.iter().enumerate() {
        for (bi, sb) in b.strokes.iter().enumerate() {
            if eligible(sa, sb) {
                candidates.push((stroke_cost(sa, sb), ai, bi));
            }
        }
    }
    // Cheapest first; ties by (a_index, b_index). Costs are
    // finite (validated coordinates), so the order is total.
    candidates.sort_by(|x, y| {
        x.0.partial_cmp(&y.0)
            .expect("costs are finite")
            .then_with(|| x.1.cmp(&y.1))
            .then_with(|| x.2.cmp(&y.2))
    });

    let mut a_taken = vec![false; a.strokes.len()];
    let mut b_taken = vec![false; b.strokes.len()];
    let mut pairs: Vec<MatchedPair> = Vec::new();
    // Pairs the greedy pass picked but set aside because the
    // segment counts differ and resampling is off — recorded
    // so the unmatched reason below is exact, not inferred.
    let mut segment_unpicked: Vec<(usize, usize)> = Vec::new();
    for (cost, ai, bi) in &candidates {
        if *cost > params.match_threshold {
            break;
        }
        if a_taken[*ai] || b_taken[*bi] {
            continue;
        }
        let path = if segments(&a.strokes[*ai]) == segments(&b.strokes[*bi]) {
            MatchPath::Direct
        } else if params.resample_points.is_some() {
            MatchPath::Resampled
        } else {
            // Cheapest available pair, but not interpolable
            // without resampling: set it aside and let both
            // strokes try their next-best partners.
            segment_unpicked.push((*ai, *bi));
            continue;
        };
        a_taken[*ai] = true;
        b_taken[*bi] = true;
        pairs.push(MatchedPair {
            a_index: *ai,
            b_index: *bi,
            cost: *cost,
            path,
        });
    }

    pairs.sort_by_key(|p| p.a_index);

    let reason_for = |side: Side, index: usize| -> UnmatchedReason {
        let (own, other, other_styles) = match side {
            Side::A => (&a.strokes[index], &b.strokes, &b_styles),
            Side::B => (&b.strokes[index], &a.strokes, &a_styles),
        };
        if !other_styles.contains(&own.style.as_str()) {
            return UnmatchedReason::StyleAbsentInOther;
        }
        // A pair this stroke was picked for and set aside on
        // segment counts is the proximate cause, exactly.
        let was_segment_unpicked = segment_unpicked.iter().any(|(ai, bi)| match side {
            Side::A => *ai == index,
            Side::B => *bi == index,
        });
        if was_segment_unpicked {
            return UnmatchedReason::SegmentCountMismatch;
        }
        let mut best: Option<f64> = None;
        let mut any_eligible = false;
        for other_stroke in other.iter() {
            let (sa, sb) = match side {
                Side::A => (own, other_stroke),
                Side::B => (other_stroke, own),
            };
            if eligible(sa, sb) {
                any_eligible = true;
                let cost = stroke_cost(sa, sb);
                best = Some(best.map_or(cost, |b0: f64| b0.min(cost)));
            }
        }
        if !any_eligible {
            return UnmatchedReason::NoEligiblePartner;
        }
        let best = best.expect("an eligible partner has a cost");
        if best > params.match_threshold {
            return UnmatchedReason::CostAboveThreshold;
        }
        UnmatchedReason::PartnerTaken
    };

    let mut unmatched_a = Vec::new();
    for (ai, sa) in a.strokes.iter().enumerate() {
        if !a_taken[ai] {
            unmatched_a.push(UnmatchedStroke {
                side: Side::A,
                index: ai,
                style: sa.style.clone(),
                reason: reason_for(Side::A, ai),
            });
        }
    }
    let mut unmatched_b = Vec::new();
    for (bi, sb) in b.strokes.iter().enumerate() {
        if !b_taken[bi] {
            unmatched_b.push(UnmatchedStroke {
                side: Side::B,
                index: bi,
                style: sb.style.clone(),
                reason: reason_for(Side::B, bi),
            });
        }
    }

    Ok(CorrespondenceReport {
        pairs,
        unmatched_a,
        unmatched_b,
    })
}
