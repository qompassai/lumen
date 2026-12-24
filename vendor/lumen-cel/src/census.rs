//! The section-9 value census: the gate a cel frame
//! must pass to be called cel.
//!
//! The census measures the delivered frame's subject
//! values (subject = pixels differing from the scene's
//! background) against the values the spec alone predicts:
//! every material's band colours, its rim and spec band
//! colours where enabled, and the outline ink. PASS
//! requires all of:
//!
//! - at most 40 distinct subject values;
//! - the top 8 values cover at least 95 % of subject
//!   pixels;
//! - at least 2 band colours present per material;
//! - zero values outside the expected set — any other
//!   value is an intermediate, a melt, named and counted
//!   by the `cel_census_melt` finding.
//!
//! This route has no display transform, so expectations
//! are exact bytes computed by the same crate code the
//! renderer uses — there is no tolerance window for a
//! melt to hide in.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::cel_error::{CelResult, err};
use crate::law;
use crate::render::CelFrame;
use crate::spec::CelSpec;

/// The gate's distinct-value ceiling (SK-0702 section 9).
pub const DISTINCT_MAX: usize = 40;
/// The gate's top-8 share floor.
pub const TOP8_SHARE_MIN: f32 = 0.95;
/// The gate's per-material band-presence floor.
pub const BANDS_PER_MATERIAL_MIN: usize = 2;
/// How many melt values a report lists individually.
pub const MELT_LIST_MAX: usize = 16;

/// One census finding: a stable name plus detail, in the
/// fleet's findings idiom.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CensusFinding {
    /// Finding name, e.g. `cel_census_melt`.
    pub code: &'static str,
    /// What was measured.
    pub message: String,
}

/// The census report: the verdict and everything it was
/// computed from.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CensusReport {
    /// True iff there are no findings.
    pub pass: bool,
    /// Subject pixel count (differs from background).
    pub subject_pixels: usize,
    /// Distinct subject values seen.
    pub distinct_values: usize,
    /// Share of subject pixels covered by the 8 most
    /// common values.
    pub top8_share: f32,
    /// Per material (spec order): how many of its band
    /// colours are present in the frame.
    pub bands_present: Vec<(String, usize)>,
    /// The melt values seen (value, pixel count), most
    /// common first, capped at [`MELT_LIST_MAX`].
    pub melt_values: Vec<([u8; 3], usize)>,
    /// All findings; empty on PASS.
    pub findings: Vec<CensusFinding>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Expect {
    Band(usize, usize),
    Rim(usize),
    Spec(usize),
    Ink,
}

/// The expected value table: every byte value a lawful
/// frame may carry on its subject, and what each means.
fn expected_table(spec: &CelSpec) -> Vec<([u8; 3], Expect)> {
    let mut table = Vec::new();
    for m in 0..spec.materials.len() {
        for band in 0..spec.band_count() {
            table.push((
                law::colour_bytes(spec.band_colour(m, band)),
                Expect::Band(m, band),
            ));
        }
        if let Some(c) = spec.rim_colour(m) {
            table.push((law::colour_bytes(c), Expect::Rim(m)));
        }
        if let Some(c) = spec.spec_colour(m) {
            table.push((law::colour_bytes(c), Expect::Spec(m)));
        }
    }
    if let Some(o) = &spec.outline {
        table.push((law::colour_bytes(o.ink), Expect::Ink));
    }
    table
}

/// Censuses a rendered frame in memory.
pub fn census_frame(frame: &CelFrame, spec: &CelSpec, background: [f32; 3]) -> CensusReport {
    census_rgba(&frame.rgba, spec, background)
}

/// Censuses a delivered PNG's bytes.
pub fn census_png(png: &[u8], spec: &CelSpec, background: [f32; 3]) -> CelResult<CensusReport> {
    let img = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .map_err(|e| err("LMN-CEL-301", format!("census input is not a PNG: {e}")))?;
    let rgba = img.to_rgba8();
    Ok(census_rgba(rgba.as_raw(), spec, background))
}

fn census_rgba(rgba: &[u8], spec: &CelSpec, background: [f32; 3]) -> CensusReport {
    let bg = law::colour_bytes(background);
    let table = expected_table(spec);
    // value -> expectation entries (a value may serve
    // several entries if derivations collide; presence
    // attribution is generous, stated in the crate docs
    // of the seat record).
    let mut by_value: BTreeMap<[u8; 3], Vec<Expect>> = BTreeMap::new();
    for (bytes, expect) in &table {
        by_value.entry(*bytes).or_default().push(*expect);
    }

    let mut counts: BTreeMap<[u8; 3], usize> = BTreeMap::new();
    let mut subject = 0usize;
    for px in rgba.as_chunks::<4>().0 {
        let rgb = [px[0], px[1], px[2]];
        if rgb != bg {
            subject += 1;
            *counts.entry(rgb).or_insert(0) += 1;
        }
    }

    let mut findings: Vec<CensusFinding> = Vec::new();
    if subject == 0 {
        findings.push(CensusFinding {
            code: "cel_census_no_subject",
            message: "the frame carries no subject pixels (every pixel is the background)"
                .to_string(),
        });
        return CensusReport {
            pass: false,
            subject_pixels: 0,
            distinct_values: 0,
            top8_share: 0.0,
            bands_present: spec.materials.iter().map(|m| (m.name.clone(), 0)).collect(),
            melt_values: Vec::new(),
            findings,
        };
    }

    // Band presence per material.
    let mut bands_seen: Vec<Vec<bool>> = spec
        .materials
        .iter()
        .map(|_| vec![false; spec.band_count()])
        .collect();
    let mut melts: Vec<([u8; 3], usize)> = Vec::new();
    for (value, count) in &counts {
        match by_value.get(value) {
            Some(expects) => {
                for e in expects {
                    if let Expect::Band(m, b) = e {
                        bands_seen[*m][*b] = true;
                    }
                }
            }
            None => melts.push((*value, *count)),
        }
    }
    melts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));

    let bands_present: Vec<(String, usize)> = spec
        .materials
        .iter()
        .enumerate()
        .map(|(i, m)| (m.name.clone(), bands_seen[i].iter().filter(|&&s| s).count()))
        .collect();

    let mut sorted_counts: Vec<usize> = counts.values().copied().collect();
    sorted_counts.sort_by(|a, b| b.cmp(a));
    let top8: usize = sorted_counts.iter().take(8).sum();
    let top8_share = top8 as f32 / subject as f32;

    if counts.len() > DISTINCT_MAX {
        findings.push(CensusFinding {
            code: "cel_census_too_many_values",
            message: format!(
                "{} distinct subject values exceed the gate's {DISTINCT_MAX}",
                counts.len()
            ),
        });
    }
    if top8_share < TOP8_SHARE_MIN {
        findings.push(CensusFinding {
            code: "cel_census_top8_share",
            message: format!("top-8 share {top8_share:.4} is below the gate's {TOP8_SHARE_MIN}"),
        });
    }
    for (name, present) in &bands_present {
        if *present < BANDS_PER_MATERIAL_MIN {
            findings.push(CensusFinding {
                code: "cel_census_band_missing",
                message: format!(
                    "material {name:?} shows {present} band colours (gate wants >= {BANDS_PER_MATERIAL_MIN}) — a band is missing, so its terminator does not exist in the frame"
                ),
            });
        }
    }
    if !melts.is_empty() {
        let melt_pixels: usize = melts.iter().map(|(_, c)| c).sum();
        findings.push(CensusFinding {
            code: "cel_census_melt",
            message: format!(
                "{} subject values ({melt_pixels} pixels) are outside the spec's expected set — intermediate values, a gradient melt",
                melts.len()
            ),
        });
    }

    CensusReport {
        pass: findings.is_empty(),
        subject_pixels: subject,
        distinct_values: counts.len(),
        top8_share,
        bands_present,
        melt_values: melts.into_iter().take(MELT_LIST_MAX).collect(),
        findings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::{CelMaterial, CelSpec, Outline};

    fn spec() -> CelSpec {
        let mut s = CelSpec::law_default(
            3,
            0.99,
            vec![
                CelMaterial {
                    name: "cloth".into(),
                    base: [0.30, 0.42, 0.80],
                },
                CelMaterial {
                    name: "skin".into(),
                    base: [0.92, 0.72, 0.58],
                },
            ],
        );
        s.outline = Some(Outline {
            width_pct: 0.6,
            ink: [0.04, 0.03, 0.07],
        });
        s
    }

    const BG: [f32; 3] = [0.93, 0.94, 0.96];

    fn frame_with(blocks: &[([u8; 3], usize)]) -> CelFrame {
        // 100x100 frame: background, then horizontal runs
        // of the given colours.
        let bg = law::colour_bytes(BG);
        let mut rgba = Vec::new();
        let mut total = 0usize;
        for (rgb, n) in blocks {
            for _ in 0..*n {
                rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
                total += 1;
            }
        }
        while total < 100 * 100 {
            rgba.extend_from_slice(&[bg[0], bg[1], bg[2], 255]);
            total += 1;
        }
        CelFrame {
            width: 100,
            height: 100,
            rgba,
        }
    }

    #[test]
    fn flat_banded_control_passes() {
        let s = spec();
        let b = |m: usize, band: usize| law::colour_bytes(s.band_colour(m, band));
        let frame = frame_with(&[
            (b(0, 2), 3000),
            (b(0, 1), 1500),
            (b(0, 0), 1000),
            (b(1, 2), 2000),
            (b(1, 1), 800),
            (b(1, 0), 500),
            (law::colour_bytes(s.outline.unwrap().ink), 200),
        ]);
        let report = census_frame(&frame, &s, BG);
        assert!(report.pass, "findings: {:?}", report.findings);
        assert_eq!(report.distinct_values, 7);
        assert_eq!(report.top8_share, 1.0);
    }

    #[test]
    fn gradient_control_fails_with_the_melt_named() {
        let s = spec();
        // A smooth ramp across the cloth base's value range:
        // hundreds of values, almost none of them expected.
        let mut blocks = Vec::new();
        for i in 0..200usize {
            let v = 0.2 + (i as f32) * 0.003;
            blocks.push((law::colour_bytes([v, v, v]), 40));
        }
        let frame = frame_with(&blocks);
        let report = census_frame(&frame, &s, BG);
        assert!(!report.pass);
        assert!(
            report.findings.iter().any(|f| f.code == "cel_census_melt"),
            "the melt is named: {:?}",
            report.findings
        );
    }

    #[test]
    fn missing_band_is_named_per_material() {
        let s = spec();
        let b = |m: usize, band: usize| law::colour_bytes(s.band_colour(m, band));
        // Skin shows only its lit band: no terminator.
        let frame = frame_with(&[(b(0, 2), 3000), (b(0, 1), 1500), (b(1, 2), 2000)]);
        let report = census_frame(&frame, &s, BG);
        assert!(!report.pass);
        assert!(
            report
                .findings
                .iter()
                .any(|f| f.code == "cel_census_band_missing" && f.message.contains("skin")),
            "skin's missing band is named: {:?}",
            report.findings
        );
    }

    #[test]
    fn blank_frame_reports_no_subject() {
        let s = spec();
        let frame = frame_with(&[]);
        let report = census_frame(&frame, &s, BG);
        assert!(!report.pass);
        assert_eq!(report.findings[0].code, "cel_census_no_subject");
    }
}
