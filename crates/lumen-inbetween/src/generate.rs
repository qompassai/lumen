//! Interpolation and generation: turning a correspondence
//! into output levels, and a run of parameters into a run
//! record.
//!
//! Interpolation is anchor-wise: two strokes with equal
//! segment counts interpolate their anchors, control points,
//! and widths directly (`a + (b - a) * e` per component,
//! where `e` is the eased parameter). A pair whose segment
//! counts differ is interpolated only when resampling is
//! enabled: both strokes are first resampled to the
//! parameter's anchor count (see [`resample_stroke`]), and
//! the resampled pair interpolates the same way.
//!
//! At `t = 0` the output is key A itself, byte for byte; at
//! `t = 1`, key B. The in-between at a key is the key — the
//! correspondence report is still computed and returned, so
//! the endpoints are inspectable like any other output.

use lumen_vector::canonical::{sha256_hex, to_canonical_json};
use lumen_vector::level::level_to_value;
use lumen_vector::{Stroke, Style, VectorLevel};
use serde_json::{Value, json};

use crate::correspond::{CorrespondenceReport, correspondence};
use crate::params::{InbetweenParams, InbetweenResult, RUN_RECORD_FORMAT, UnmatchedHandling, err};

fn lerp(x: f64, y: f64, e: f64) -> f64 {
    x + (y - x) * e
}

fn lerp_point(a: [f64; 2], b: [f64; 2], e: f64) -> [f64; 2] {
    [lerp(a[0], b[0], e), lerp(a[1], b[1], e)]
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

/// Evaluates a stroke's spline at parameter `s`, in segment
/// units over `[0, segments]`, and its width there.
fn sample_at(stroke: &Stroke, s: f64) -> ([f64; 2], Option<f64>) {
    let n = stroke.points.len();
    let segs = segments(stroke);
    let seg = (s.floor() as usize).min(segs - 1);
    let local = if s >= segs as f64 {
        1.0
    } else {
        s - seg as f64
    };
    let p0 = stroke.points[seg % n];
    let p3 = stroke.points[(seg + 1) % n];
    let [c1, c2] = stroke.controls[seg];
    let point = cubic(p0, c1, c2, p3, local);
    let width = stroke.widths.as_ref().map(|widths| {
        let w0 = widths[seg % n];
        let w1 = widths[(seg + 1) % n];
        lerp(w0, w1, local)
    });
    (point, width)
}

/// Resamples a stroke to `count` anchors spread uniformly
/// over its segment parameter range, represented as
/// straight-line cubic segments between the sampled anchors.
/// The drawn curve of the resample follows the original
/// spline's samples; the representation is exact data, and
/// resampling the same stroke at the same count is
/// byte-identical every time.
pub fn resample_stroke(stroke: &Stroke, count: usize) -> InbetweenResult<Stroke> {
    if count < 2 {
        return Err(err(
            "IBT-101",
            format!("resample anchor count = {count} is below 2"),
        ));
    }
    let segs = segments(stroke) as f64;
    let mut points: Vec<[f64; 2]> = Vec::with_capacity(count);
    let mut widths: Vec<f64> = Vec::with_capacity(count);
    for j in 0..count {
        let s = if stroke.closed {
            (j as f64 / count as f64) * segs
        } else {
            (j as f64 / (count - 1) as f64) * segs
        };
        let (point, width) = sample_at(stroke, s);
        points.push(point);
        if let Some(w) = width {
            widths.push(w);
        }
    }
    let out_segments = count - 1 + usize::from(stroke.closed);
    let mut controls: Vec<[[f64; 2]; 2]> = Vec::with_capacity(out_segments);
    for seg in 0..out_segments {
        let a = points[seg % count];
        let b = points[(seg + 1) % count];
        controls.push([
            [a[0] + (b[0] - a[0]) / 3.0, a[1] + (b[1] - a[1]) / 3.0],
            [
                a[0] + 2.0 * (b[0] - a[0]) / 3.0,
                a[1] + 2.0 * (b[1] - a[1]) / 3.0,
            ],
        ]);
    }
    Ok(Stroke {
        style: stroke.style.clone(),
        kind: stroke.kind,
        closed: stroke.closed,
        points,
        controls,
        widths: if stroke.widths.is_some() {
            Some(widths)
        } else {
            None
        },
    })
}

fn lerp_strokes(a: &Stroke, b: &Stroke, e: f64) -> Stroke {
    debug_assert_eq!(a.points.len(), b.points.len());
    debug_assert_eq!(a.controls.len(), b.controls.len());
    Stroke {
        style: a.style.clone(),
        kind: a.kind,
        closed: a.closed,
        points: a
            .points
            .iter()
            .zip(b.points.iter())
            .map(|(x, y)| lerp_point(*x, *y, e))
            .collect(),
        controls: a
            .controls
            .iter()
            .zip(b.controls.iter())
            .map(|(x, y)| [lerp_point(x[0], y[0], e), lerp_point(x[1], y[1], e)])
            .collect(),
        widths: match (&a.widths, &b.widths) {
            (Some(wa), Some(wb)) => Some(
                wa.iter()
                    .zip(wb.iter())
                    .map(|(x, y)| lerp(*x, *y, e))
                    .collect(),
            ),
            _ => None,
        },
    }
}

/// Interpolates one matched pair at the *eased* parameter
/// `e`. The pair must share style, kind, and closed flag;
/// segment counts must be equal, or resampling must be
/// enabled in `params`. This is the precision surface the
/// generator itself uses, exposed so a caller can drive one
/// pair at one exact parameter without a whole run.
pub fn interpolate_pair(
    a: &Stroke,
    b: &Stroke,
    e: f64,
    params: &InbetweenParams,
) -> InbetweenResult<Stroke> {
    params.validate()?;
    if a.style != b.style || a.kind != b.kind || a.closed != b.closed {
        return Err(err(
            "IBT-105",
            format!(
                "pair is not interpolable: style/kind/closed differ ({:?} vs {:?})",
                (a.style.as_str(), a.kind, a.closed),
                (b.style.as_str(), b.kind, b.closed)
            ),
        ));
    }
    if segments(a) == segments(b) {
        return Ok(lerp_strokes(a, b, e));
    }
    match params.resample_points {
        Some(n) => {
            let ra = resample_stroke(a, n)?;
            let rb = resample_stroke(b, n)?;
            Ok(lerp_strokes(&ra, &rb, e))
        }
        None => Err(err(
            "IBT-105",
            format!(
                "segment counts differ ({} vs {}) and resampling is not enabled",
                segments(a),
                segments(b)
            ),
        )),
    }
}

/// One generated level with its correspondence and the exact
/// parameters that produced it.
#[derive(Debug, Clone)]
pub struct GeneratedLevel {
    /// The generated level — an ordinary vector level,
    /// marked as a candidate by the run record, never by a
    /// forked format field.
    pub level: VectorLevel,
    /// The correspondence the generation used.
    pub report: CorrespondenceReport,
    /// The requested parameter.
    pub t: f64,
    /// The eased parameter actually interpolated at.
    pub eased_t: f64,
}

/// Generates the in-between of two keys at parameter `t`
/// under `params`.
pub fn inbetween(
    a: &VectorLevel,
    b: &VectorLevel,
    t: f64,
    params: &InbetweenParams,
) -> InbetweenResult<GeneratedLevel> {
    params.validate()?;
    if !t.is_finite() || !(0.0..=1.0).contains(&t) {
        return Err(err("IBT-103", format!("t = {t} is outside [0, 1]")));
    }
    let report = correspondence(a, b, params)?;
    let eased_t = params.easing.apply(t);

    // The in-between at a key is the key, byte for byte.
    if t == 0.0 {
        return Ok(GeneratedLevel {
            level: a.clone(),
            report,
            t,
            eased_t,
        });
    }
    if t == 1.0 {
        return Ok(GeneratedLevel {
            level: b.clone(),
            report,
            t,
            eased_t,
        });
    }

    // Output palette: A's styles, then B-only styles, then
    // fade-derived styles — each in deterministic order.
    let mut styles: Vec<Style> = a.styles.clone();
    for style in &b.styles {
        if !styles.iter().any(|s| s.id == style.id) {
            styles.push(style.clone());
        }
    }

    let fade_id = |side: char, index: usize| format!("__ib_fade_{side}_{index}");
    if params.unmatched == UnmatchedHandling::Fade {
        let mut derived: Vec<Style> = Vec::new();
        for unmatched in report.unmatched_a.iter().chain(report.unmatched_b.iter()) {
            let (source, factor) = match unmatched.side {
                crate::correspond::Side::A => (a, 1.0 - eased_t),
                crate::correspond::Side::B => (b, eased_t),
            };
            let color = source.style_color(&unmatched.style).ok_or_else(|| {
                err(
                    "IBT-105",
                    format!(
                        "unmatched stroke references style {:?} absent from its own key",
                        unmatched.style
                    ),
                )
            })?;
            let mut faded = color;
            faded[3] *= factor;
            let id = fade_id(
                match unmatched.side {
                    crate::correspond::Side::A => 'a',
                    crate::correspond::Side::B => 'b',
                },
                unmatched.index,
            );
            if styles.iter().any(|s| s.id == id) || derived.iter().any(|s: &Style| s.id == id) {
                return Err(err(
                    "IBT-104",
                    format!("fade-derived style id {id:?} collides with an existing palette id"),
                ));
            }
            derived.push(Style { id, color: faded });
        }
        styles.extend(derived);
    }

    let mut strokes: Vec<Stroke> = Vec::new();
    for (ai, sa) in a.strokes.iter().enumerate() {
        if let Some(pair) = report.pair_for_a(ai) {
            strokes.push(interpolate_pair(
                sa,
                &b.strokes[pair.b_index],
                eased_t,
                params,
            )?);
        } else {
            match params.unmatched {
                UnmatchedHandling::Exclude => {}
                UnmatchedHandling::Hold => strokes.push(sa.clone()),
                UnmatchedHandling::Fade => {
                    let mut held = sa.clone();
                    held.style = fade_id('a', ai);
                    strokes.push(held);
                }
            }
        }
    }
    for (bi, sb) in b.strokes.iter().enumerate() {
        if report.pair_for_b(bi).is_some() {
            continue;
        }
        match params.unmatched {
            UnmatchedHandling::Exclude => {}
            UnmatchedHandling::Hold => strokes.push(sb.clone()),
            UnmatchedHandling::Fade => {
                let mut held = sb.clone();
                held.style = fade_id('b', bi);
                strokes.push(held);
            }
        }
    }

    let name = format!("{}__inbetween", a.name);
    let value = level_to_value(&name, a.canvas, &styles, &strokes);
    let text = to_canonical_json(&value);
    let level = VectorLevel::parse(&text).map_err(|e| {
        err(
            "IBT-105",
            format!("generated level failed the format's own validation: {e}"),
        )
    })?;

    Ok(GeneratedLevel {
        level,
        report,
        t,
        eased_t,
    })
}

/// A completed run: the generated levels and their record.
#[derive(Debug, Clone)]
pub struct RunOutput {
    /// The generated levels, in the order of the requested
    /// parameters.
    pub levels: Vec<VectorLevel>,
    /// The correspondence every output shares.
    pub report: CorrespondenceReport,
    /// The run record as a JSON value
    /// (`lumen-inbetween-run/1`).
    pub record: Value,
    /// The record in canonical byte form.
    pub record_canonical: String,
    /// SHA-256 of the canonical record bytes.
    pub record_hash: String,
}

/// Runs a span of in-betweens and builds the run record:
/// input hashes, the exact parameters, the full
/// correspondence, and every output marked
/// `generated: true, accepted: false` by document hash.
pub fn run(
    a: &VectorLevel,
    b: &VectorLevel,
    ts: &[f64],
    params: &InbetweenParams,
) -> InbetweenResult<RunOutput> {
    params.validate()?;
    let mut levels: Vec<VectorLevel> = Vec::with_capacity(ts.len());
    let mut outputs: Vec<Value> = Vec::with_capacity(ts.len());
    let mut shared_report: Option<CorrespondenceReport> = None;
    for &t in ts {
        let generated = inbetween(a, b, t, params)?;
        if shared_report.is_none() {
            shared_report = Some(generated.report.clone());
        }
        outputs.push(json!({
            "accepted": false,
            "document_hash": generated.level.document_hash(),
            "eased_t": generated.eased_t,
            "generated": true,
            "name": generated.level.name,
            "t": t,
        }));
        levels.push(generated.level);
    }
    let report = match shared_report {
        Some(report) => report,
        None => correspondence(a, b, params)?,
    };

    let record = json!({
        "correspondence": {
            "pairs": report.pairs.iter().map(|p| json!({
                "a_index": p.a_index,
                "b_index": p.b_index,
                "cost": p.cost,
                "path": p.path.name(),
            })).collect::<Vec<_>>(),
            "unmatched_a": report.unmatched_a.iter().map(|u| json!({
                "index": u.index,
                "reason": u.reason.name(),
                "style": u.style,
            })).collect::<Vec<_>>(),
            "unmatched_b": report.unmatched_b.iter().map(|u| json!({
                "index": u.index,
                "reason": u.reason.name(),
                "style": u.style,
            })).collect::<Vec<_>>(),
        },
        "format": RUN_RECORD_FORMAT,
        "inputs": {
            "a": { "document_hash": a.document_hash(), "name": a.name },
            "b": { "document_hash": b.document_hash(), "name": b.name },
        },
        "outputs": outputs,
        "parameters": {
            "easing": params.easing.name(),
            "match_threshold": params.match_threshold,
            "resample_points": params.resample_points,
            "unmatched": params.unmatched.name(),
        },
        "tool": "lumen-inbetween",
        "tool_version": env!("CARGO_PKG_VERSION"),
    });
    let record_canonical = to_canonical_json(&record);
    let record_hash = sha256_hex(record_canonical.as_bytes());

    Ok(RunOutput {
        levels,
        report,
        record,
        record_canonical,
        record_hash,
    })
}
