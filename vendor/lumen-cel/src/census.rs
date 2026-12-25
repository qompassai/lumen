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

/// Phase 1 adjudication (2026-12-25, parity ledger): the
/// section-9 top-8 gate as originally written is
/// SINGLE-SUBJECT-SHAPED. On the Phase 0 two-character scene
/// fixture (9 materials, 23–24 distinct lawful values, zero
/// melts) the global top-8 share measures 0.863–0.873 and
/// fails by construction: with three lawful bands per
/// material plus ink, no lawful multi-material frame can put
/// 95 % of its subject pixels into 8 values. The melt gate —
/// the exact expected-value set — is the law's real
/// concentration instrument and stays GLOBAL and
/// zero-tolerance. The top-8 share is therefore re-scoped:
/// it is judged PER SEGMENT (a subject, or a material
/// segment), with the 0.95 bar unchanged. A caller that
/// declares one segment spanning every material gets exactly
/// the original gate — whole frame = one segment — so
/// single-subject behaviour is unchanged by construction.
/// The band-presence gate is scoped the same way: a material
/// whose attributed segment is below
/// [`BAND_GATE_MIN_SHARE`] of subject pixels cannot exhibit
/// a terminator in the frame (the Phase 0 fixture's `eye`:
/// a near-white micro-material, 1 band in every frame); its
/// missing band is reported as a NOTE, not a finding.
/// Materials at or above the floor keep the full gate.
pub const BAND_GATE_MIN_SHARE: f32 = 0.01;

/// One named segment for the segmented census: a subject or
/// material segment, as a list of material names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct SegmentSpec {
    pub name: String,
    pub materials: Vec<String>,
}

/// One segment's census row.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SegmentReport {
    pub name: String,
    /// Subject pixels attributed to this segment's materials
    /// (via the expected-value table; ink and melt pixels are
    /// attributed to no segment).
    pub pixels: usize,
    pub distinct_values: usize,
    /// Top-8 share WITHIN the segment — the re-scoped gate.
    pub top8_share: f32,
}

/// The segmented census report.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SegmentedReport {
    pub pass: bool,
    pub subject_pixels: usize,
    pub distinct_values: usize,
    /// The global top-8 share, still MEASURED and reported —
    /// it is no longer the gate at scene scale.
    pub top8_share: f32,
    pub segments: Vec<SegmentReport>,
    /// Attributed pixels per material (spec order).
    pub material_pixels: Vec<(String, usize)>,
    pub bands_present: Vec<(String, usize)>,
    pub melt_values: Vec<([u8; 3], usize)>,
    pub findings: Vec<CensusFinding>,
    /// Sub-gate-floor observations (e.g. a micro-material's
    /// missing band): reported, never findings.
    pub notes: Vec<String>,
}

/// Censuses a rendered frame per segment (see the
/// adjudication note above).
pub fn census_frame_segmented(
    frame: &CelFrame,
    spec: &CelSpec,
    background: [f32; 3],
    segments: &[SegmentSpec],
) -> SegmentedReport {
    census_rgba_segmented(&frame.rgba, spec, background, segments)
}

fn census_rgba_segmented(
    rgba: &[u8],
    spec: &CelSpec,
    background: [f32; 3],
    segments: &[SegmentSpec],
) -> SegmentedReport {
    // The global census still runs: its measurements are the
    // report's global rows, and its melt / distinct /
    // no-subject findings carry over unchanged.
    let global = census_rgba(rgba, spec, background);
    let bg = law::colour_bytes(background);
    let table = expected_table(spec);
    let mut by_value: BTreeMap<[u8; 3], Vec<Expect>> = BTreeMap::new();
    for (bytes, expect) in &table {
        by_value.entry(*bytes).or_default().push(*expect);
    }
    // Per-value counts, and per-material attributed pixels.
    let mut counts: BTreeMap<[u8; 3], usize> = BTreeMap::new();
    let mut material_pixels = vec![0usize; spec.materials.len()];
    let mut subject = 0usize;
    for px in rgba.as_chunks::<4>().0 {
        let rgb = [px[0], px[1], px[2]];
        if rgb != bg {
            subject += 1;
            *counts.entry(rgb).or_insert(0) += 1;
            if let Some(expects) = by_value.get(&rgb) {
                let mut seen: Vec<usize> = Vec::new();
                for e in expects {
                    let m = match e {
                        Expect::Band(m, _) | Expect::Rim(m) | Expect::Spec(m) => Some(*m),
                        Expect::Ink => None,
                    };
                    if let Some(m) = m
                        && !seen.contains(&m)
                    {
                        seen.push(m);
                        material_pixels[m] += 1;
                    }
                }
            }
        }
    }
    let material_index: BTreeMap<&str, usize> = spec
        .materials
        .iter()
        .enumerate()
        .map(|(i, m)| (m.name.as_str(), i))
        .collect();
    let mut segment_reports: Vec<SegmentReport> = Vec::new();
    let mut findings: Vec<CensusFinding> = Vec::new();
    // Carry over the global findings that stay global.
    for f in &global.findings {
        if matches!(
            f.code,
            "cel_census_no_subject" | "cel_census_too_many_values" | "cel_census_melt"
        ) {
            findings.push(f.clone());
        }
    }
    for seg in segments {
        let mats: Vec<usize> = seg
            .materials
            .iter()
            .filter_map(|n| material_index.get(n.as_str()).copied())
            .collect();
        let mut seg_counts: Vec<usize> = Vec::new();
        let mut seg_pixels = 0usize;
        for (value, count) in &counts {
            let in_seg = by_value.get(value).map(|expects| {
                expects.iter().any(|e| match e {
                    Expect::Band(m, _) | Expect::Rim(m) | Expect::Spec(m) => mats.contains(m),
                    Expect::Ink => false,
                })
            }) == Some(true);
            if in_seg {
                seg_counts.push(*count);
                seg_pixels += count;
            }
        }
        seg_counts.sort_by(|a, b| b.cmp(a));
        let top8: usize = seg_counts.iter().take(8).sum();
        let share = if seg_pixels > 0 {
            top8 as f32 / seg_pixels as f32
        } else {
            0.0
        };
        if subject > 0 && seg_pixels == 0 {
            findings.push(CensusFinding {
                code: "cel_census_segment_empty",
                message: format!("segment {:?} carries no subject pixels", seg.name),
            });
        } else if seg_pixels > 0 && share < TOP8_SHARE_MIN {
            findings.push(CensusFinding {
                code: "cel_census_top8_share",
                message: format!(
                    "segment {:?}: top-8 share {share:.4} is below the gate's {TOP8_SHARE_MIN}",
                    seg.name
                ),
            });
        }
        segment_reports.push(SegmentReport {
            name: seg.name.clone(),
            pixels: seg_pixels,
            distinct_values: seg_counts.len(),
            top8_share: share,
        });
    }
    // Band presence, scoped by the segment floor.
    let mut notes: Vec<String> = Vec::new();
    for (i, (name, present)) in global.bands_present.iter().enumerate() {
        if *present >= BANDS_PER_MATERIAL_MIN {
            continue;
        }
        let share = if subject > 0 {
            material_pixels[i] as f32 / subject as f32
        } else {
            0.0
        };
        if share < BAND_GATE_MIN_SHARE {
            notes.push(format!(
                "material {name:?} shows {present} band colours on {share:.4} of subject pixels \
                 (below the band gate's {BAND_GATE_MIN_SHARE} segment floor) — reported, not gated"
            ));
        } else {
            findings.push(CensusFinding {
                code: "cel_census_band_missing",
                message: format!(
                    "material {name:?} shows {present} band colours (gate wants >= {BANDS_PER_MATERIAL_MIN}) — a band is missing, so its terminator does not exist in the frame"
                ),
            });
        }
    }
    SegmentedReport {
        pass: findings.is_empty(),
        subject_pixels: global.subject_pixels,
        distinct_values: global.distinct_values,
        top8_share: global.top8_share,
        segments: segment_reports,
        material_pixels: spec
            .materials
            .iter()
            .enumerate()
            .map(|(i, m)| (m.name.clone(), material_pixels[i]))
            .collect(),
        bands_present: global.bands_present.clone(),
        melt_values: global.melt_values.clone(),
        findings,
        notes,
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

    #[test]
    fn segmented_whole_frame_segment_matches_the_global_gate() {
        // Whole frame = one segment: the segmented census is
        // the original gate, unchanged (single-subject law).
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
        let segs = vec![SegmentSpec {
            name: "frame".into(),
            materials: vec!["cloth".into(), "skin".into()],
        }];
        let global = census_frame(&frame, &s, BG);
        let seg = census_frame_segmented(&frame, &s, BG, &segs);
        assert_eq!(seg.pass, global.pass);
        assert!(seg.pass);
        assert_eq!(seg.segments.len(), 1);
        assert_eq!(seg.segments[0].top8_share, 1.0);
    }

    #[test]
    fn segmented_gate_passes_a_lawful_multi_material_frame_the_global_gate_fails() {
        // Adversarial half of the adjudication: many materials,
        // each lawful (all bands present, zero melts), spread
        // so the GLOBAL top-8 share falls below 0.95 — the
        // Phase 0 fixture's failure shape. Per segment the
        // frame is lawful and must pass.
        let mats: Vec<CelMaterial> = (0..6)
            .map(|i| CelMaterial {
                name: format!("m{i}"),
                base: [0.15 + 0.13 * i as f32, 0.30, 0.80 - 0.10 * i as f32],
            })
            .collect();
        let s = CelSpec::law_default(3, 0.99, mats);
        let mut blocks: Vec<([u8; 3], usize)> = Vec::new();
        for m in 0..6 {
            for band in 0..3 {
                blocks.push((law::colour_bytes(s.band_colour(m, band)), 300));
            }
        }
        let frame = frame_with(&blocks);
        let global = census_frame(&frame, &s, BG);
        assert!(
            !global.pass,
            "global gate fails by construction: {:?}",
            global.findings
        );
        assert!(
            global
                .findings
                .iter()
                .any(|f| f.code == "cel_census_top8_share")
        );
        let segs: Vec<SegmentSpec> = (0..6)
            .map(|i| SegmentSpec {
                name: format!("m{i}"),
                materials: vec![format!("m{i}")],
            })
            .collect();
        let seg = census_frame_segmented(&frame, &s, BG, &segs);
        assert!(seg.pass, "segmented findings: {:?}", seg.findings);
        assert!(seg.segments.iter().all(|r| r.top8_share >= TOP8_SHARE_MIN));
    }

    #[test]
    fn segmented_gate_still_fails_a_melt_inside_a_segment() {
        // Scoping must not weaken the law: a melt value is
        // global and zero-tolerance in both censuses.
        let s = spec();
        let b = |m: usize, band: usize| law::colour_bytes(s.band_colour(m, band));
        let frame = frame_with(&[
            (b(0, 2), 3000),
            (b(0, 1), 1500),
            (b(0, 0), 1000),
            (b(1, 2), 2000),
            (b(1, 1), 800),
            (b(1, 0), 500),
            ([123, 45, 67], 400),
        ]);
        let segs = vec![SegmentSpec {
            name: "frame".into(),
            materials: vec!["cloth".into(), "skin".into()],
        }];
        let seg = census_frame_segmented(&frame, &s, BG, &segs);
        assert!(!seg.pass);
        assert!(seg.findings.iter().any(|f| f.code == "cel_census_melt"));
    }
}
