//! `lumen-veval` — the visual-evaluator shared core, bundled
//! by lumen: deterministic standard-conformance checks for
//! characters and animation over `eval-input/1` documents,
//! emitting `verdict-pack/1` documents.
//!
//! The evaluator core's home is the shared-core crate of
//! record, `visual-evaluator-core` (visual-evaluator
//! programme, 2026-12-07): one implementation, bundled
//! independently by each engine (the independence ruling —
//! lumen never depends on torogao). This crate is lumen's
//! bundle, lifted 2026-12-07 under the vendored terms the
//! other shared-core crates use. The lift is mechanical and
//! its substitutions are named: the crate is `lumen-veval`
//! (lib `lumen_veval`), and the `veval` binary's imports
//! follow the lib name. Everything else — the 11 checks,
//! verdict strings, canonical pack bytes — is the shared
//! surface, unchanged. The crate's golden suite re-proves
//! the verdict packs over the same fixture bytes the crate
//! of record and torogao-land's bundle gate on, so drift
//! between the engines' bundles fails a gate instead of
//! shipping.
//!
//! Input is an `eval-input/1` JSON document: measured facts
//! about an artefact (produced by the estate's existing
//! instruments — A10 census, intersection census, bind
//! instruments, evaldrv, panelbar) plus the governing spec.
//! Output is a `verdict-pack/1` document.
//!
//! HARD DOCTRINE: this core never carries the look verdict.
//! Every pack states that the look verdict is the Owner's
//! eye. A check whose inputs are absent reports
//! NOT_MEASURABLE — a first-class verdict, never a silent
//! pass.

pub mod json;

use json::Json;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Fail,
    NotMeasurable,
}

impl Verdict {
    pub fn as_str(&self) -> &'static str {
        match self {
            Verdict::Pass => "PASS",
            Verdict::Fail => "FAIL",
            Verdict::NotMeasurable => "NOT_MEASURABLE",
        }
    }
}

#[derive(Debug, Clone)]
pub struct CheckResult {
    pub id: &'static str,
    pub standard: &'static str,
    pub verdict: Verdict,
    pub measured: String,
    pub threshold: String,
    pub detail: String,
    /// GATE = reliability demonstrated on the banked corpus;
    /// ADVISORY = ships labelled, must not gate on its own.
    pub reliability: &'static str,
}

fn obj(pairs: Vec<(&str, Json)>) -> Json {
    Json::Obj(
        pairs
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect::<BTreeMap<_, _>>(),
    )
}
fn s(v: &str) -> Json {
    Json::Str(v.to_string())
}
fn n(v: f64) -> Json {
    Json::Num(v)
}

/// Run every check against an eval-input/1 document.
pub fn evaluate(input: &Json) -> Vec<CheckResult> {
    vec![
        check_proportions(input),
        check_head_fraction(input),
        check_rom(input),
        check_loop_closure(input),
        check_rotation_centre(input),
        check_intersections(input),
        check_secondary_motion(input),
        check_expression_travel(input),
        check_panel_completeness(input),
        check_weight_leak(input),
        check_seam_continuity(input),
    ]
}

/// PROP-SEGMENTS (S-A1): per-segment bindpose lengths vs spec.
/// When a base control is supplied, residuals are read
/// DIFFERENTIALLY — (measured − spec) − (base_measured − base_spec) —
/// per lesson L-308 (S2 tables are a fleet grammar, not the chassis's
/// measure; Pell 3D's raw 0.6521 vs the base's own 0.6472).
fn check_proportions(input: &Json) -> CheckResult {
    let id = "PROP-SEGMENTS";
    let standard = "S-A1";
    let fail = |measured: String, threshold: String, detail: String| CheckResult {
        id,
        standard,
        verdict: Verdict::Fail,
        measured,
        threshold,
        detail,
        reliability: "GATE",
    };
    let (Some(spec), Some(measured)) = (
        input.get("spec").and_then(|x| x.get("segments")),
        input.get("measured").and_then(|x| x.get("segments")),
    ) else {
        return not_measurable(
            id,
            standard,
            "spec.segments or measured.segments absent",
            "GATE",
        );
    };
    let (Json::Obj(spec_map), Json::Obj(meas_map)) = (spec, measured) else {
        return not_measurable(id, standard, "segments are not objects", "GATE");
    };
    let base = input
        .get("base_control")
        .and_then(|b| b.get("segments"))
        .and_then(|x| match x {
            Json::Obj(m) => Some(m),
            _ => None,
        });
    let mut worst = 0.0f64;
    let mut worst_name = String::new();
    let mut counted = 0usize;
    for (name, spec_v) in spec_map {
        let (Some(spec_len), Some(tol)) = (spec_v.num("len"), spec_v.num("tol")) else {
            continue;
        };
        let Some(meas_len) = meas_map.get(name).and_then(|m| m.num("len")) else {
            return fail(
                format!("segment {name} unmeasured"),
                "every spec segment measured".into(),
                "a spec segment with no measurement is a FAIL, not a skip".into(),
            );
        };
        let mut residual = (meas_len - spec_len).abs();
        let base_pair = base.and_then(|base_map| {
            base_map
                .get(name)
                .and_then(|m| m.num("len"))
                .zip(base_map.get(name).and_then(|m| m.num("spec_len")))
        });
        if let Some((b_meas, b_spec)) = base_pair {
            residual = ((meas_len - spec_len) - (b_meas - b_spec)).abs();
        }
        counted += 1;
        if residual / tol > worst {
            worst = residual / tol;
            worst_name = name.clone();
        }
        if residual > tol {
            return fail(
                format!("{name} differential residual {residual:.4} m"),
                format!("tol {tol:.4} m per segment"),
                format!("segment {name} outside tolerance"),
            );
        }
    }
    if counted == 0 {
        return not_measurable(id, standard, "no segment carried len+tol", "GATE");
    }
    CheckResult {
        id,
        standard,
        verdict: Verdict::Pass,
        measured: format!("worst {worst_name} at {worst:.2}x tol over {counted} segments"),
        threshold: "residual <= tol per segment (differential vs base control when supplied)"
            .into(),
        detail: String::new(),
        reliability: "GATE",
    }
}

fn check_head_fraction(input: &Json) -> CheckResult {
    let id = "PROP-HEAD-FRACTION";
    let standard = "S-A1";
    let (Some(spec), Some(meas)) = (
        input.get("spec").and_then(|x| x.num("head_fraction")),
        input.get("measured").and_then(|x| x.num("head_fraction")),
    ) else {
        return not_measurable(
            id,
            standard,
            "head_fraction absent from spec or measured",
            "GATE",
        );
    };
    let tol = input
        .get("spec")
        .and_then(|x| x.num("head_fraction_tol"))
        .unwrap_or(0.005);
    let d = (meas - spec).abs();
    CheckResult {
        id,
        standard,
        verdict: if d <= tol {
            Verdict::Pass
        } else {
            Verdict::Fail
        },
        measured: format!("head fraction {meas:.4} (delta {d:.4})"),
        threshold: format!("spec {spec:.4} +/- {tol:.4}"),
        detail: String::new(),
        reliability: "GATE",
    }
}

fn check_rom(input: &Json) -> CheckResult {
    let id = "MOVE-ROM";
    let standard = "S-M4";
    let Some(rows) = input
        .get("clip")
        .and_then(|c| c.get("rom"))
        .and_then(Json::as_arr)
    else {
        return not_measurable(id, standard, "clip.rom absent", "GATE");
    };
    if rows.is_empty() {
        return not_measurable(id, standard, "clip.rom empty", "GATE");
    }
    for row in rows {
        let (Some(joint), Some(mn), Some(mx), Some(lmn), Some(lmx)) = (
            row.get("joint").and_then(Json::as_str),
            row.num("min_deg"),
            row.num("max_deg"),
            row.num("limit_min_deg"),
            row.num("limit_max_deg"),
        ) else {
            return not_measurable(id, standard, "a rom row lacks joint/limits", "GATE");
        };
        if mn < lmn || mx > lmx {
            return CheckResult {
                id,
                standard,
                verdict: Verdict::Fail,
                measured: format!("{joint} range [{mn:.1}, {mx:.1}] deg"),
                threshold: format!("limits [{lmn:.1}, {lmx:.1}] deg"),
                detail: format!("joint {joint} violates its range of motion"),
                reliability: "GATE",
            };
        }
    }
    CheckResult {
        id,
        standard,
        verdict: Verdict::Pass,
        measured: format!("{} joints inside limits", rows.len()),
        threshold: "every joint inside its declared limits".into(),
        detail: String::new(),
        reliability: "GATE",
    }
}

fn check_loop_closure(input: &Json) -> CheckResult {
    let id = "MOVE-LOOP-CLOSURE";
    let standard = "S-M2";
    let Some(d) = input
        .get("clip")
        .and_then(|c| c.get("loop"))
        .and_then(|l| l.num("pose_distance"))
    else {
        return not_measurable(id, standard, "clip.loop.pose_distance absent", "GATE");
    };
    let tol = input
        .get("clip")
        .and_then(|c| c.get("loop"))
        .and_then(|l| l.num("tol"))
        .unwrap_or(0.0);
    CheckResult {
        id,
        standard,
        verdict: if d <= tol {
            Verdict::Pass
        } else {
            Verdict::Fail
        },
        measured: format!("first/last pose distance {d:.6}"),
        threshold: format!("<= {tol:.6} (0 = exact loop)"),
        detail: String::new(),
        reliability: "GATE",
    }
}

/// MOVE-ROTATION-CENTRE: the turn's centre of rotation must lie
/// inside the body volume. Exists because the Owner's eye caught
/// Lana t2 rotating "as if she had a stick attached beneath her"
/// while every numeric gate passed — the pivot was never measured.
fn check_rotation_centre(input: &Json) -> CheckResult {
    let id = "MOVE-ROTATION-CENTRE";
    let standard = "S-M4";
    let Some(rot) = input.get("clip").and_then(|c| c.get("rotation")) else {
        return not_measurable(id, standard, "clip.rotation absent", "ADVISORY");
    };
    let (Some(centre), Some(vol)) = (
        rot.get("centre").and_then(Json::as_arr),
        rot.get("body_aabb"),
    ) else {
        return not_measurable(
            id,
            standard,
            "rotation centre or body_aabb absent",
            "ADVISORY",
        );
    };
    let (Some(mn), Some(mx)) = (
        vol.get("min").and_then(Json::as_arr),
        vol.get("max").and_then(Json::as_arr),
    ) else {
        return not_measurable(id, standard, "body_aabb lacks min/max", "ADVISORY");
    };
    if centre.len() != 3 || mn.len() != 3 || mx.len() != 3 {
        return not_measurable(id, standard, "centre/aabb are not 3-vectors", "ADVISORY");
    }
    let margin = rot.num("margin_m").unwrap_or(0.0);
    let mut outside = 0.0f64;
    let mut axis = "";
    for i in 0..3 {
        let (c, lo, hi) = (
            centre[i].as_f64().unwrap_or(0.0),
            mn[i].as_f64().unwrap_or(0.0),
            mx[i].as_f64().unwrap_or(0.0),
        );
        let over = (lo - margin - c).max(c - (hi + margin)).max(0.0);
        if over > outside {
            outside = over;
            axis = ["x", "y", "z"][i];
        }
    }
    CheckResult {
        id,
        standard,
        verdict: if outside == 0.0 {
            Verdict::Pass
        } else {
            Verdict::Fail
        },
        measured: format!("centre outside body volume by {outside:.4} m on {axis}"),
        threshold: format!("centre inside body AABB (+{margin:.3} m margin)"),
        detail: if outside > 0.0 {
            "rotation pivot outside the body reads as rotation about an external pole".into()
        } else {
            String::new()
        },
        reliability: "ADVISORY",
    }
}

fn check_intersections(input: &Json) -> CheckResult {
    let id = "MOVE-INTERSECTION";
    let standard = "S4";
    let Some(rows) = input
        .get("clip")
        .and_then(|c| c.get("intersections"))
        .and_then(Json::as_arr)
    else {
        return not_measurable(
            id,
            standard,
            "clip.intersections absent (no per-frame census supplied)",
            "GATE",
        );
    };
    let mut bad: Vec<String> = Vec::new();
    for row in rows {
        let crossings = row.num("crossings").unwrap_or(0.0);
        if crossings > 0.0 {
            bad.push(format!(
                "f{} {} depth {:.3} mm",
                row.num("frame").unwrap_or(-1.0) as i64,
                row.get("pair").and_then(Json::as_str).unwrap_or("?"),
                row.num("max_depth_mm").unwrap_or(0.0)
            ));
        }
    }
    CheckResult {
        id,
        standard,
        verdict: if bad.is_empty() {
            Verdict::Pass
        } else {
            Verdict::Fail
        },
        measured: if bad.is_empty() {
            format!("0 crossings over {} pair-frames", rows.len())
        } else {
            bad.join("; ")
        },
        threshold: "0 crossings at every frame (per-region census, clothing S4)".into(),
        detail: String::new(),
        reliability: "GATE",
    }
}

fn check_secondary_motion(input: &Json) -> CheckResult {
    let id = "MOVE-SECONDARY";
    let standard = "S-M5";
    let Some(rows) = input
        .get("clip")
        .and_then(|c| c.get("secondary"))
        .and_then(Json::as_arr)
    else {
        return not_measurable(id, standard, "clip.secondary absent", "ADVISORY");
    };
    if rows.is_empty() {
        return not_measurable(id, standard, "clip.secondary empty", "ADVISORY");
    }
    for row in rows {
        let (Some(name), Some(travel), Some(min)) = (
            row.get("name").and_then(Json::as_str),
            row.num("travel_mm"),
            row.num("min_travel_mm"),
        ) else {
            return not_measurable(
                id,
                standard,
                "a secondary row lacks travel bounds",
                "ADVISORY",
            );
        };
        if travel < min {
            return CheckResult {
                id,
                standard,
                verdict: Verdict::Fail,
                measured: format!("{name} tip travel {travel:.1} mm"),
                threshold: format!(">= {min:.1} mm (declared secondary layer must move)"),
                detail: format!("{name} reads rigid: secondary motion absent in the clip"),
                reliability: "ADVISORY",
            };
        }
    }
    CheckResult {
        id,
        standard,
        verdict: Verdict::Pass,
        measured: format!("{} secondary chains moving", rows.len()),
        threshold: "each declared chain at or above its minimum travel".into(),
        detail: String::new(),
        reliability: "ADVISORY",
    }
}

/// FACE-EXPRESSION-TRAVEL (rule 10 / STD-F1): an expression channel
/// counts only if it moves geometry measurably AND its mechanism is
/// named. A channel with travel but no named mechanism is
/// NOT_MEASURABLE — a morph's name is never evidence of what it moves.
fn check_expression_travel(input: &Json) -> CheckResult {
    let id = "FACE-EXPRESSION-TRAVEL";
    let standard = "STD-F1";
    let Some(rows) = input
        .get("clip")
        .and_then(|c| c.get("expression"))
        .and_then(Json::as_arr)
    else {
        return not_measurable(id, standard, "clip.expression absent", "ADVISORY");
    };
    if rows.is_empty() {
        return not_measurable(id, standard, "clip.expression empty", "ADVISORY");
    }
    for row in rows {
        let name = row.get("channel").and_then(Json::as_str).unwrap_or("?");
        let mechanism = row.get("mechanism").and_then(Json::as_str).unwrap_or("");
        if mechanism.is_empty() {
            return CheckResult {
                id,
                standard,
                verdict: Verdict::NotMeasurable,
                measured: format!("{name}: mechanism unnamed"),
                threshold: "rule 10: mechanism named and probe-verified".into(),
                detail: "a channel name is not evidence of what it moves".into(),
                reliability: "ADVISORY",
            };
        }
        let (Some(travel), Some(min)) = (row.num("travel"), row.num("min_travel")) else {
            return not_measurable(
                id,
                standard,
                "an expression row lacks travel bounds",
                "ADVISORY",
            );
        };
        if travel < min {
            return CheckResult {
                id,
                standard,
                verdict: Verdict::Fail,
                measured: format!("{name} geometry travel {travel:.4}"),
                threshold: format!(">= {min:.4} at judged size (mechanism: {mechanism})"),
                detail: format!("{name} does not read: travel below the judged-size floor"),
                reliability: "ADVISORY",
            };
        }
    }
    CheckResult {
        id,
        standard,
        verdict: Verdict::Pass,
        measured: format!("{} expression channels move geometry", rows.len()),
        threshold: "each channel at/above its judged-size travel floor, mechanism named".into(),
        detail: String::new(),
        reliability: "ADVISORY",
    }
}

fn check_panel_completeness(input: &Json) -> CheckResult {
    let id = "FACE-PANEL-COMPLETENESS";
    let standard = "STD-F5";
    let (Some(spec), Some(present)) = (
        input
            .get("panel")
            .and_then(|p| p.get("spec_channels"))
            .and_then(Json::as_arr),
        input
            .get("panel")
            .and_then(|p| p.get("present_channels"))
            .and_then(Json::as_arr),
    ) else {
        return not_measurable(id, standard, "panel census absent", "GATE");
    };
    if spec.is_empty() {
        return not_measurable(id, standard, "spec declares no channels", "GATE");
    }
    let present_set: Vec<&str> = present.iter().filter_map(Json::as_str).collect();
    let missing: Vec<&str> = spec
        .iter()
        .filter_map(Json::as_str)
        .filter(|c| !present_set.contains(c))
        .collect();
    CheckResult {
        id,
        standard,
        verdict: if missing.is_empty() {
            Verdict::Pass
        } else {
            Verdict::Fail
        },
        measured: if missing.is_empty() {
            format!("{}/{} channels present", spec.len(), spec.len())
        } else {
            format!("missing: {}", missing.join(", "))
        },
        threshold: "every spec-declared channel present (absences must be declared facts, STD-F5)"
            .into(),
        detail: String::new(),
        reliability: "GATE",
    }
}

/// MOVE-WEIGHT-LEAK: skinning weight sums. Pell 3D's A10.1 first read
/// FAIL 1.338% and was cured to 0.0% — the gate form of M-6/S-A5.
fn check_weight_leak(input: &Json) -> CheckResult {
    let id = "MOVE-WEIGHT-LEAK";
    let standard = "M-6";
    let Some(leak) = input.get("measured").and_then(|m| m.num("weight_leak_pct")) else {
        return not_measurable(id, standard, "measured.weight_leak_pct absent", "GATE");
    };
    let tol = input
        .get("spec")
        .and_then(|sp| sp.num("weight_leak_tol_pct"))
        .unwrap_or(0.0);
    CheckResult {
        id,
        standard,
        verdict: if leak <= tol {
            Verdict::Pass
        } else {
            Verdict::Fail
        },
        measured: format!("weight leak {leak:.3}%"),
        threshold: format!("<= {tol:.3}%"),
        detail: String::new(),
        reliability: "GATE",
    }
}

/// PROP-SEAM-CONTINUITY: a named junction (e.g. head/neck ring) must
/// show zero gap at rest and across sampled poses. Exists because the
/// Owner's eye caught Pell 3D's detached head after A10.1/A10.2 PASS.
fn check_seam_continuity(input: &Json) -> CheckResult {
    let id = "PROP-SEAM-CONTINUITY";
    let standard = "M-4";
    let Some(rows) = input
        .get("measured")
        .and_then(|m| m.get("seams"))
        .and_then(Json::as_arr)
    else {
        return not_measurable(
            id,
            standard,
            "measured.seams absent (no junction census supplied)",
            "ADVISORY",
        );
    };
    if rows.is_empty() {
        return not_measurable(id, standard, "measured.seams empty", "ADVISORY");
    }
    for row in rows {
        let name = row.get("name").and_then(Json::as_str).unwrap_or("?");
        let gap = row.num("max_gap_mm").unwrap_or(0.0);
        let tol = row.num("tol_mm").unwrap_or(0.0);
        if gap > tol {
            return CheckResult {
                id,
                standard,
                verdict: Verdict::Fail,
                measured: format!("{name} max gap {gap:.3} mm"),
                threshold: format!("<= {tol:.3} mm at rest and across sampled poses"),
                detail: format!("junction {name} separates: parts read unattached"),
                reliability: "ADVISORY",
            };
        }
    }
    CheckResult {
        id,
        standard,
        verdict: Verdict::Pass,
        measured: format!("{} junctions continuous", rows.len()),
        threshold: "every named junction within its gap tolerance".into(),
        detail: String::new(),
        reliability: "ADVISORY",
    }
}

fn not_measurable(
    id: &'static str,
    standard: &'static str,
    why: &str,
    reliability: &'static str,
) -> CheckResult {
    CheckResult {
        id,
        standard,
        verdict: Verdict::NotMeasurable,
        measured: why.to_string(),
        threshold: "inputs required".into(),
        detail: String::new(),
        reliability,
    }
}

/// Render a verdict-pack/1 document. Canonical JSON: sorted keys,
/// fixed float precision — twin runs are byte-identical.
pub fn verdict_pack(input: &Json, results: &[CheckResult]) -> Json {
    let character = input
        .get("character")
        .and_then(Json::as_str)
        .unwrap_or("unnamed");
    let mut checks = Vec::new();
    let (mut pass, mut fail, mut nm) = (0u32, 0u32, 0u32);
    for r in results {
        match r.verdict {
            Verdict::Pass => pass += 1,
            Verdict::Fail => fail += 1,
            Verdict::NotMeasurable => nm += 1,
        }
        checks.push(obj(vec![
            ("check", s(r.id)),
            ("detail", s(&r.detail)),
            ("measured", s(&r.measured)),
            ("reliability", s(r.reliability)),
            ("standard", s(r.standard)),
            ("threshold", s(&r.threshold)),
            ("verdict", s(r.verdict.as_str())),
        ]));
    }
    obj(vec![
        ("character", s(character)),
        ("checks", Json::Arr(checks)),
        ("format", s("verdict-pack/1")),
        (
            "look_verdict",
            s("NOT CARRIED — measured conformance only; the look verdict is the Owner's eye"),
        ),
        (
            "summary",
            obj(vec![
                ("fail", n(f64::from(fail))),
                ("not_measurable", n(f64::from(nm))),
                ("pass", n(f64::from(pass))),
            ]),
        ),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inp(text: &str) -> Json {
        json::parse(text).expect("test input parses")
    }

    const GOOD: &str = r#"{
      "character": "control-good",
      "spec": { "head_fraction": 0.2304, "head_fraction_tol": 0.005,
                "segments": { "thigh": {"len": 0.4150, "tol": 0.010} } },
      "measured": { "head_fraction": 0.2301, "weight_leak_pct": 0.0,
                    "segments": { "thigh": {"len": 0.4155} },
                    "seams": [ {"name":"neck_ring","max_gap_mm":0.0,"tol_mm":0.1} ] },
      "clip": { "rom": [ {"joint":"elbow.L","min_deg":-5.0,"max_deg":130.0,"limit_min_deg":-10.0,"limit_max_deg":145.0} ],
                "loop": {"pose_distance": 0.0, "tol": 0.0},
                "rotation": {"centre":[0.0,0.95,0.0], "body_aabb":{"min":[-0.25,0.0,-0.15],"max":[0.25,1.81,0.15]}},
                "intersections": [ {"frame":0,"pair":"body/thong","crossings":0,"max_depth_mm":0.0} ],
                "secondary": [ {"name":"hair_tip","travel_mm":91.7,"min_travel_mm":5.0} ],
                "expression": [ {"channel":"mouth_shape","mechanism":"morph target Fac_mouth_shape","travel":0.47,"min_travel":0.05} ] },
      "panel": { "spec_channels": ["mouth_open","mouth_shape"], "present_channels": ["mouth_open","mouth_shape"] }
    }"#;

    fn verdict_of(results: &[CheckResult], id: &str) -> Verdict {
        results
            .iter()
            .find(|r| r.id == id)
            .expect("check exists")
            .verdict
    }

    // ---- validation half ----

    #[test]
    fn good_input_passes_everything() {
        let results = evaluate(&inp(GOOD));
        assert!(
            results.iter().all(|r| r.verdict == Verdict::Pass),
            "{results:?}"
        );
    }

    #[test]
    fn differential_reading_rescues_a_raw_miss() {
        // L-308: the base itself misses its spec by the same offset;
        // differentially the candidate conforms.
        let doc = inp(r#"{"character":"diff",
                "spec":{"segments":{"spine":{"len":0.500,"tol":0.010}}},
                "measured":{"segments":{"spine":{"len":0.540}}},
                "base_control":{"segments":{"spine":{"len":0.538,"spec_len":0.500}}}}"#);
        assert_eq!(verdict_of(&evaluate(&doc), "PROP-SEGMENTS"), Verdict::Pass);
        // Without the base control the same candidate fails raw.
        let doc2 = inp(r#"{"character":"raw",
                "spec":{"segments":{"spine":{"len":0.500,"tol":0.010}}},
                "measured":{"segments":{"spine":{"len":0.540}}}}"#);
        assert_eq!(verdict_of(&evaluate(&doc2), "PROP-SEGMENTS"), Verdict::Fail);
    }

    #[test]
    fn twin_run_byte_identical() {
        let doc = inp(GOOD);
        let a = json::to_canonical(&verdict_pack(&doc, &evaluate(&doc)));
        let b = json::to_canonical(&verdict_pack(&doc, &evaluate(&doc)));
        assert_eq!(a, b);
        assert!(a.contains("NOT CARRIED"));
    }

    // ---- adversarial half: planted controls must trip by name ----

    #[test]
    fn planted_penetration_trips() {
        let doc = inp(r#"{"character":"bad-pen",
                "clip":{"intersections":[{"frame":42,"pair":"body/thong","crossings":3,"max_depth_mm":1.25}]}}"#);
        let results = evaluate(&doc);
        assert_eq!(verdict_of(&results, "MOVE-INTERSECTION"), Verdict::Fail);
        let r = results
            .iter()
            .find(|r| r.id == "MOVE-INTERSECTION")
            .unwrap();
        assert!(
            r.measured.contains("f42"),
            "frame named in the verdict: {}",
            r.measured
        );
    }

    #[test]
    fn planted_pole_rotation_trips() {
        // Rotation centre 0.6 m beneath the body volume (Owner's
        // "stick attached beneath her" on Lana t2).
        let doc = inp(r#"{"character":"bad-rot",
                "clip":{"rotation":{"centre":[0.0,-0.6,0.0],
                "body_aabb":{"min":[-0.25,0.0,-0.15],"max":[0.25,1.81,0.15]}}}}"#);
        assert_eq!(
            verdict_of(&evaluate(&doc), "MOVE-ROTATION-CENTRE"),
            Verdict::Fail
        );
    }

    #[test]
    fn planted_invisible_expression_trips() {
        let doc = inp(r#"{"character":"bad-face",
                "clip":{"expression":[{"channel":"mouth_shape","mechanism":"morph target Fac_mouth_shape","travel":0.001,"min_travel":0.05}]}}"#);
        assert_eq!(
            verdict_of(&evaluate(&doc), "FACE-EXPRESSION-TRAVEL"),
            Verdict::Fail
        );
    }

    #[test]
    fn unnamed_mechanism_is_not_measurable_never_pass() {
        let doc = inp(r#"{"character":"unnamed",
                "clip":{"expression":[{"channel":"mouth_shape","travel":0.9,"min_travel":0.05}]}}"#);
        assert_eq!(
            verdict_of(&evaluate(&doc), "FACE-EXPRESSION-TRAVEL"),
            Verdict::NotMeasurable
        );
    }

    #[test]
    fn planted_detached_head_trips() {
        let doc = inp(r#"{"character":"bad-seam",
                "measured":{"seams":[{"name":"neck_ring","max_gap_mm":2.4,"tol_mm":0.1}]}}"#);
        assert_eq!(
            verdict_of(&evaluate(&doc), "PROP-SEAM-CONTINUITY"),
            Verdict::Fail
        );
    }

    #[test]
    fn planted_weight_leak_and_open_loop_trip() {
        let doc = inp(
            r#"{"character":"bad-misc","measured":{"weight_leak_pct":1.338},
                "clip":{"loop":{"pose_distance":0.02,"tol":0.0}}}"#,
        );
        let results = evaluate(&doc);
        assert_eq!(verdict_of(&results, "MOVE-WEIGHT-LEAK"), Verdict::Fail);
        assert_eq!(verdict_of(&results, "MOVE-LOOP-CLOSURE"), Verdict::Fail);
    }

    #[test]
    fn absent_inputs_are_not_measurable_not_pass() {
        let results = evaluate(&inp(r#"{"character":"empty"}"#));
        assert!(results.iter().all(|r| r.verdict == Verdict::NotMeasurable));
    }
}
