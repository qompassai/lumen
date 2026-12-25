//! groom — strand groom authoring as frozen spec data.
//!
//! A groom is a set of named locks. Each lock carries a guide
//! polyline (points in metres, anchored on the factory head),
//! a strand count, curl parameters (turns over the lock length
//! and helix radius in millimetres), and a tint named as a
//! style id (colour lives in the style system, never here).
//! Building a groom expands every lock into its strands by a
//! fixed deterministic construction — golden-angle radial
//! offsets around the guide, rotated by the curl — so the same
//! spec always builds the same strands, byte for byte
//! (D-1397 twin-run discipline), and the build's digest is the
//! groom's identity.
//!
//! The Class A envelope check reads a built groom against the
//! construction envelope of the estate's reference census
//! (hair geometry of the reference class: 5,951–14,975
//! triangles of hair per character): a groom whose emitted
//! segment count falls outside that band is refused by name,
//! so an under- or over-built groom cannot pass as in-class.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::FactoryError;

type R<T> = Result<T, FactoryError>;

/// Segments sampled along each emitted strand.
pub const STRAND_POINTS: usize = 9;
/// Class A hair-geometry envelope (segments as the triangle
/// proxy): lower bound from the reference census.
pub const CLASS_A_SEGMENTS_MIN: usize = 5_951;
/// Class A hair-geometry envelope: upper bound.
pub const CLASS_A_SEGMENTS_MAX: usize = 14_975;
/// Hard bound on locks per groom.
pub const MAX_LOCKS: usize = 256;
/// Hard bound on strands per lock.
pub const MAX_STRANDS_PER_LOCK: u32 = 4_096;
/// Hard bound on guide points per lock.
pub const MAX_GUIDE_POINTS: usize = 16;

/// One lock of a groom: guide, population, curl, tint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LockSpec {
    pub name: String,
    /// Guide polyline, metres, head-anchored world space.
    pub guide: Vec<[f32; 3]>,
    pub strands: u32,
    /// Helix turns over the lock's length.
    pub curl_turns: f32,
    /// Helix radius, millimetres.
    pub curl_radius_mm: f32,
    /// Tint as a style id in the style system; never a colour.
    pub tint: String,
}

/// A frozen groom spec: the authoring record of record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroomSpec {
    pub name: String,
    pub locks: Vec<LockSpec>,
}

/// A built groom: every strand as a polyline of
/// [`STRAND_POINTS`] points, in spec order.
#[derive(Debug, Clone, PartialEq)]
pub struct Groom {
    pub strands: Vec<Vec<[f32; 3]>>,
    /// Total emitted segments (points − 1, summed over strands).
    pub segment_count: usize,
    /// Total strand length, metres.
    pub total_length_m: f64,
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn scale(a: [f32; 3], s: f32) -> [f32; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn norm(a: [f32; 3]) -> f32 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}
fn normalize(a: [f32; 3]) -> [f32; 3] {
    let n = norm(a);
    if n <= f32::EPSILON { [0.0, 1.0, 0.0] } else { scale(a, 1.0 / n) }
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Point at arc parameter `t` (0..=1) along a guide polyline,
/// by linear interpolation over cumulative segment lengths.
fn guide_at(guide: &[[f32; 3]], t: f32) -> ([f32; 3], [f32; 3]) {
    let mut total = 0.0f32;
    for w in guide.windows(2) {
        total += norm(sub(w[1], w[0]));
    }
    if total <= f32::EPSILON {
        return (guide[0], [0.0, -1.0, 0.0]);
    }
    let mut want = t * total;
    for w in guide.windows(2) {
        let seg = norm(sub(w[1], w[0]));
        if want <= seg || seg <= f32::EPSILON {
            let f = if seg <= f32::EPSILON { 0.0 } else { want / seg };
            return (
                add(w[0], scale(sub(w[1], w[0]), f)),
                normalize(sub(w[1], w[0])),
            );
        }
        want -= seg;
    }
    let last = *guide.last().unwrap();
    let prev = guide[guide.len() - 2];
    (last, normalize(sub(last, prev)))
}

fn validate(spec: &GroomSpec) -> R<()> {
    if spec.locks.is_empty() || spec.locks.len() > MAX_LOCKS {
        return Err(FactoryError::BadParam(format!(
            "groom {}: lock count {} outside 1..={MAX_LOCKS}",
            spec.name,
            spec.locks.len()
        )));
    }
    for lock in &spec.locks {
        if lock.guide.len() < 2 || lock.guide.len() > MAX_GUIDE_POINTS {
            return Err(FactoryError::BadParam(format!(
                "groom lock {}: guide points {} outside 2..={MAX_GUIDE_POINTS}",
                lock.name,
                lock.guide.len()
            )));
        }
        if lock.strands == 0 || lock.strands > MAX_STRANDS_PER_LOCK {
            return Err(FactoryError::BadParam(format!(
                "groom lock {}: strands {} outside 1..={MAX_STRANDS_PER_LOCK}",
                lock.name, lock.strands
            )));
        }
        if !(0.0..=64.0).contains(&lock.curl_turns) || !(0.0..=25.0).contains(&lock.curl_radius_mm)
        {
            return Err(FactoryError::BadParam(format!(
                "groom lock {}: curl turns {} / radius {} mm out of bounds",
                lock.name, lock.curl_turns, lock.curl_radius_mm
            )));
        }
        if lock.tint.is_empty() {
            return Err(FactoryError::BadParam(format!(
                "groom lock {}: tint must name a style id",
                lock.name
            )));
        }
    }
    Ok(())
}

/// Build a groom from its frozen spec. Pure and ordered: the
/// same spec always builds the same strands.
pub fn build_groom(spec: &GroomSpec) -> R<Groom> {
    validate(spec)?;
    let mut strands = Vec::new();
    let mut segment_count = 0usize;
    let mut total_length_m = 0.0f64;
    for lock in &spec.locks {
        // Lock cross-section radius grows with population:
        // strands pack a disc of radius sqrt(n) * 0.35 mm.
        let disc_r = (lock.strands as f32).sqrt() * 0.000_35;
        for s in 0..lock.strands {
            let golden = 2.399_963_2_f32;
            let frac = (s as f32 + 0.5) / lock.strands as f32;
            let ang = s as f32 * golden;
            let rad = disc_r * frac.sqrt();
            let mut pts = Vec::with_capacity(STRAND_POINTS);
            for i in 0..STRAND_POINTS {
                let t = i as f32 / (STRAND_POINTS - 1) as f32;
                let (base, tangent) = guide_at(&lock.guide, t);
                // Deterministic frame around the tangent.
                let helper = if tangent[1].abs() < 0.9 {
                    [0.0, 1.0, 0.0]
                } else {
                    [1.0, 0.0, 0.0]
                };
                let n1 = normalize(cross(tangent, helper));
                let n2 = cross(tangent, n1);
                let curl_ang = ang + t * lock.curl_turns * std::f32::consts::TAU;
                let curl_r = lock.curl_radius_mm / 1000.0 * t;
                let off = add(
                    add(scale(n1, rad * ang.cos()), scale(n2, rad * ang.sin())),
                    add(
                        scale(n1, curl_r * curl_ang.cos()),
                        scale(n2, curl_r * curl_ang.sin()),
                    ),
                );
                pts.push(add(base, off));
            }
            for w in pts.windows(2) {
                total_length_m += norm(sub(w[1], w[0])) as f64;
            }
            segment_count += pts.len() - 1;
            strands.push(pts);
        }
    }
    Ok(Groom {
        strands,
        segment_count,
        total_length_m,
    })
}

/// Canonical digest of a built groom: SHA-256 over the strand
/// points in build order, as raw f32 bit patterns. Twin builds
/// of one spec digest identically.
pub fn groom_digest(groom: &Groom) -> String {
    let mut h = Sha256::new();
    for strand in &groom.strands {
        for p in strand {
            for v in p {
                h.update(v.to_bits().to_le_bytes());
            }
        }
    }
    format!("{:x}", h.finalize())
}

/// The Class A envelope reading for a built groom.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct EnvelopeReport {
    pub strand_count: usize,
    pub segment_count: usize,
    pub total_length_m: f64,
    pub class_a_min_segments: usize,
    pub class_a_max_segments: usize,
    pub within_class_a: bool,
}

/// Read a built groom against the Class A envelope. Refuses
/// by name (returns the report with `within_class_a: false`
/// and a typed error) when the groom is out of class.
pub fn envelope_check(groom: &Groom) -> R<EnvelopeReport> {
    let report = EnvelopeReport {
        strand_count: groom.strands.len(),
        segment_count: groom.segment_count,
        total_length_m: groom.total_length_m,
        class_a_min_segments: CLASS_A_SEGMENTS_MIN,
        class_a_max_segments: CLASS_A_SEGMENTS_MAX,
        within_class_a: (CLASS_A_SEGMENTS_MIN..=CLASS_A_SEGMENTS_MAX)
            .contains(&groom.segment_count),
    };
    if !report.within_class_a {
        return Err(FactoryError::BadParam(format!(
            "groom envelope: {} segments outside the Class A band {CLASS_A_SEGMENTS_MIN}..={CLASS_A_SEGMENTS_MAX}",
            groom.segment_count
        )));
    }
    Ok(report)
}

/// Anchor a groom spec on a factory character: translate every
/// guide by the character's Head joint position (head-local
/// guides become world-space guides).
pub fn anchor_on_head(spec: &GroomSpec, head: [f32; 3]) -> GroomSpec {
    let mut out = spec.clone();
    for lock in &mut out.locks {
        for p in &mut lock.guide {
            *p = add(*p, head);
        }
    }
    out
}
