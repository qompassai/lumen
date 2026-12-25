//! refgap — the reference-fit gap instrument.
//!
//! Forward+reverse nearest-sample gap measurement between a
//! candidate point set (samples on a factory character) and a
//! reference point set (samples on a reference mesh or drawing
//! set): each direction reports p95 / max / RMS / mean with its
//! sample count, and the report type itself carries the density
//! caveat — unsigned nearest-sample distances cannot prove
//! correspondence or likeness, and sparse sampling understates
//! the true surface gap. The caveat is a field of the result,
//! not a doc note, so every consumer of a report sees it.
//!
//! Clean-room implementation in lumen's own idiom (pure
//! functions, deterministic order, fail-closed bounds). Point
//! sets are synthetic-fixture sized by design: the pairwise
//! bound below refuses sets whose product exceeds the cap
//! rather than silently sampling them down.

use serde::Serialize;

use crate::FitError;

type R<T> = Result<T, FitError>;

/// Hard cap on candidate×reference pairs per measurement.
pub const MAX_PAIRS: usize = 25_000_000;
/// Sample count at or above which a direction is `Adequate`.
pub const ADEQUATE_SAMPLES: usize = 256;

/// Gap statistics for one direction, distances in millimetres.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct GapStats {
    pub samples: usize,
    pub mean_mm: f64,
    pub rms_mm: f64,
    pub p95_mm: f64,
    pub max_mm: f64,
}

/// The density caveat, carried in the result type.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum DensityCaveat {
    /// Both directions carry at least [`ADEQUATE_SAMPLES`].
    Adequate,
    /// At least one direction is below [`ADEQUATE_SAMPLES`]:
    /// gaps are lower bounds on the true surface gap.
    Sparse,
}

impl DensityCaveat {
    pub fn note(self) -> &'static str {
        match self {
            DensityCaveat::Adequate => {
                "unsigned nearest-sample distances cannot prove correspondence or likeness"
            }
            DensityCaveat::Sparse => {
                "unsigned nearest-sample distances cannot prove correspondence or likeness; \
                 sparse sampling understates the true surface gap — read every figure as a lower bound"
            }
        }
    }
}

/// One forward+reverse gap measurement.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct GapReport {
    pub operation: &'static str,
    /// Candidate samples measured against the reference set.
    pub forward: GapStats,
    /// Reference samples measured against the candidate set.
    pub reverse: GapStats,
    pub density_caveat: DensityCaveat,
    pub density_note: &'static str,
}

fn dist(a: [f32; 3], b: [f32; 3]) -> f64 {
    let dx = (a[0] - b[0]) as f64;
    let dy = (a[1] - b[1]) as f64;
    let dz = (a[2] - b[2]) as f64;
    (dx * dx + dy * dy + dz * dz).sqrt()
}

fn direction(from: &[[f32; 3]], to: &[[f32; 3]]) -> GapStats {
    let mut ds: Vec<f64> = Vec::with_capacity(from.len());
    for p in from {
        let mut best = f64::INFINITY;
        for q in to {
            let d = dist(*p, *q);
            if d < best {
                best = d;
            }
        }
        ds.push(best);
    }
    let n = ds.len();
    let mean = ds.iter().sum::<f64>() / n as f64;
    let rms = (ds.iter().map(|d| d * d).sum::<f64>() / n as f64).sqrt();
    let mut sorted = ds.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let p95 = sorted[((0.95 * n as f64).ceil() as usize).min(n) - 1];
    let max = sorted[n - 1];
    GapStats {
        samples: n,
        mean_mm: mean * 1000.0,
        rms_mm: rms * 1000.0,
        p95_mm: p95 * 1000.0,
        max_mm: max * 1000.0,
    }
}

/// Measure both gap directions between two point sets (metres).
pub fn refgap(candidate: &[[f32; 3]], reference: &[[f32; 3]]) -> R<GapReport> {
    if candidate.is_empty() {
        return Err(FitError("refgap: candidate point set is empty".into()));
    }
    if reference.is_empty() {
        return Err(FitError("refgap: reference point set is empty".into()));
    }
    let pairs = candidate
        .len()
        .checked_mul(reference.len())
        .filter(|p| *p <= MAX_PAIRS)
        .ok_or_else(|| {
            FitError(format!(
                "refgap: {} x {} pairs exceeds the {MAX_PAIRS} pair bound",
                candidate.len(),
                reference.len()
            ))
        })?;
    let _ = pairs;
    let forward = direction(candidate, reference);
    let reverse = direction(reference, candidate);
    let caveat = if forward.samples >= ADEQUATE_SAMPLES && reverse.samples >= ADEQUATE_SAMPLES {
        DensityCaveat::Adequate
    } else {
        DensityCaveat::Sparse
    };
    Ok(GapReport {
        operation: "refgap",
        forward,
        reverse,
        density_caveat: caveat,
        density_note: caveat.note(),
    })
}

/// Measure a factory model against a reference model, sampling
/// every vertex plus every triangle centroid of each mesh (the
/// same deterministic sample set `agree` uses).
pub fn refgap_models(model: &crate::Model, reference: &crate::Model) -> R<GapReport> {
    let mut cand = Vec::new();
    for m in &model.meshes {
        cand.extend(crate::mesh_samples(m));
    }
    let mut refr = Vec::new();
    for m in &reference.meshes {
        refr.extend(crate::mesh_samples(m));
    }
    refgap(&cand, &refr)
}
