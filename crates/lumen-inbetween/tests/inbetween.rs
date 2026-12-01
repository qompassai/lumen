//! Gates for `lumen-inbetween`, including the planted
//! controls the verifier clause requires: a deliberately
//! unmatched stroke must be named in the report, endpoints
//! must reproduce the keys exactly, and a mid-`t` render must
//! match the stated interpolation math.

use lumen_inbetween::{
    Easing, InbetweenParams, MatchPath, UnmatchedHandling, UnmatchedReason, correspondence,
    inbetween, interpolate_pair, resample_stroke, run,
};
use lumen_vector::canonical::to_canonical_json;
use lumen_vector::level::level_to_value;
use lumen_vector::{Stroke, StrokeKind, Style, VectorLevel, render};

fn straight_controls(points: &[[f64; 2]], closed: bool) -> Vec<[[f64; 2]; 2]> {
    let n = points.len();
    let segments = n - 1 + usize::from(closed);
    (0..segments)
        .map(|i| {
            let a = points[i % n];
            let b = points[(i + 1) % n];
            [
                [a[0] + (b[0] - a[0]) / 3.0, a[1] + (b[1] - a[1]) / 3.0],
                [
                    a[0] + 2.0 * (b[0] - a[0]) / 3.0,
                    a[1] + 2.0 * (b[1] - a[1]) / 3.0,
                ],
            ]
        })
        .collect()
}

fn stroke(style: &str, points: &[[f64; 2]], width: f64) -> Stroke {
    Stroke {
        style: style.to_string(),
        kind: StrokeKind::Stroke,
        closed: false,
        controls: straight_controls(points, false),
        points: points.to_vec(),
        widths: Some(vec![width; points.len()]),
    }
}

fn level(name: &str, canvas: [f64; 2], styles: &[Style], strokes: &[Stroke]) -> VectorLevel {
    let value = level_to_value(name, canvas, styles, strokes);
    let text = to_canonical_json(&value);
    VectorLevel::parse(&text).expect("authored level parses")
}

fn ink() -> Style {
    Style {
        id: "ink".to_string(),
        color: [0.08, 0.08, 0.1, 1.0],
    }
}

/// One stroke per key, differing only in the end anchor.
fn keys_simple() -> (VectorLevel, VectorLevel) {
    let styles = vec![ink()];
    let a = level(
        "simple",
        [200.0, 200.0],
        &styles,
        &[stroke("ink", &[[20.0, 100.0], [100.0, 100.0]], 6.0)],
    );
    let b = level(
        "simple",
        [200.0, 200.0],
        &styles,
        &[stroke("ink", &[[20.0, 100.0], [100.0, 40.0]], 6.0)],
    );
    (a, b)
}

fn head_stroke() -> Stroke {
    let points = vec![[100.0, 45.0], [145.0, 90.0], [100.0, 135.0], [55.0, 90.0]];
    let controls = vec![
        [[124.85, 45.0], [145.0, 65.15]],
        [[145.0, 114.85], [124.85, 135.0]],
        [[75.15, 135.0], [55.0, 114.85]],
        [[55.0, 65.15], [75.15, 45.0]],
    ];
    Stroke {
        style: "ink".to_string(),
        kind: StrokeKind::Stroke,
        closed: true,
        controls,
        points,
        widths: Some(vec![4.0; 4]),
    }
}

/// A face + arm in two poses; key B adds a tuft in a style
/// key A does not carry.
fn keys_arm_face() -> (VectorLevel, VectorLevel) {
    let tuft = Style {
        id: "tuft".to_string(),
        color: [0.85, 0.25, 0.2, 1.0],
    };
    let mouth_a = Stroke {
        style: "ink".to_string(),
        kind: StrokeKind::Stroke,
        closed: false,
        points: vec![[82.0, 110.0], [100.0, 122.0], [118.0, 110.0]],
        controls: vec![
            [[88.0, 118.0], [94.0, 122.0]],
            [[106.0, 122.0], [112.0, 118.0]],
        ],
        widths: Some(vec![3.5; 3]),
    };
    let mouth_b = Stroke {
        style: "ink".to_string(),
        kind: StrokeKind::Stroke,
        closed: false,
        points: vec![[82.0, 114.0], [100.0, 116.0], [118.0, 114.0]],
        controls: vec![
            [[88.0, 115.0], [94.0, 116.0]],
            [[106.0, 116.0], [112.0, 115.0]],
        ],
        widths: Some(vec![3.5; 3]),
    };
    let common = |mouth: Stroke, forearm: Stroke| -> Vec<Stroke> {
        vec![
            head_stroke(),
            stroke("ink", &[[84.0, 86.0], [93.0, 86.0]], 3.5),
            stroke("ink", &[[107.0, 86.0], [116.0, 86.0]], 3.5),
            mouth,
            stroke("ink", &[[58.0, 158.0], [92.0, 150.0]], 7.0),
            forearm,
        ]
    };
    let a = level(
        "face",
        [200.0, 200.0],
        &[ink()],
        &common(
            mouth_a,
            stroke("ink", &[[92.0, 150.0], [124.0, 124.0]], 7.0),
        ),
    );
    let mut b_strokes = common(
        mouth_b,
        stroke("ink", &[[92.0, 150.0], [128.0, 168.0]], 7.0),
    );
    b_strokes.push(stroke(
        "tuft",
        &[[108.0, 38.0], [114.0, 26.0], [120.0, 38.0]],
        2.5,
    ));
    let b = level("face", [200.0, 200.0], &[ink(), tuft], &b_strokes);
    (a, b)
}

#[test]
fn endpoint_identity_is_exact() {
    // PLANTED CONTROL (verifier): interpolation at t = 0 and
    // t = 1 reproduces the key levels exactly — document
    // hash equality, not a tolerance.
    let (a, b) = keys_simple();
    let params = InbetweenParams::default();
    let at0 = inbetween(&a, &b, 0.0, &params).expect("t=0 generates");
    let at1 = inbetween(&a, &b, 1.0, &params).expect("t=1 generates");
    assert_eq!(at0.level.document_hash(), a.document_hash());
    assert_eq!(at0.level.to_canonical_json(), a.to_canonical_json());
    assert_eq!(at1.level.document_hash(), b.document_hash());
    assert_eq!(at1.level.to_canonical_json(), b.to_canonical_json());
}

#[test]
fn twin_run_is_byte_identical() {
    let (a, b) = keys_arm_face();
    let params = InbetweenParams::default();
    let first = run(&a, &b, &[0.25, 0.5, 0.75], &params).expect("first run");
    let second = run(&a, &b, &[0.25, 0.5, 0.75], &params).expect("second run");
    for (x, y) in first.levels.iter().zip(second.levels.iter()) {
        assert_eq!(x.to_canonical_json(), y.to_canonical_json());
        assert_eq!(x.document_hash(), y.document_hash());
    }
    assert_eq!(first.record_canonical, second.record_canonical);
    assert_eq!(first.record_hash, second.record_hash);
}

#[test]
fn unmatched_stroke_is_named_and_excluded() {
    // PLANTED CONTROL (verifier): key B's tuft has a style
    // key A does not carry — it must be named in the report
    // and absent from the output under Exclude.
    let (a, b) = keys_arm_face();
    let params = InbetweenParams::default();
    let report = correspondence(&a, &b, &params).expect("correspondence");
    assert_eq!(report.pairs.len(), 6);
    assert!(report.unmatched_a.is_empty());
    assert_eq!(report.unmatched_b.len(), 1);
    let unmatched = &report.unmatched_b[0];
    assert_eq!(unmatched.index, 6);
    assert_eq!(unmatched.style, "tuft");
    assert_eq!(unmatched.reason, UnmatchedReason::StyleAbsentInOther);

    let out = inbetween(&a, &b, 0.5, &params).expect("generates");
    assert_eq!(out.level.strokes.len(), 6);
    assert!(out.level.strokes.iter().all(|s| s.style != "tuft"));
}

#[test]
fn unmatched_hold_carries_verbatim() {
    let (a, b) = keys_arm_face();
    let params = InbetweenParams {
        unmatched: UnmatchedHandling::Hold,
        ..InbetweenParams::default()
    };
    let out = inbetween(&a, &b, 0.5, &params).expect("generates");
    assert_eq!(out.level.strokes.len(), 7);
    assert_eq!(out.level.strokes[6], b.strokes[6]);
}

#[test]
fn cost_above_threshold_is_named() {
    // PLANTED CONTROL: the only candidate partner sits far
    // beyond the threshold — both sides report the reason.
    let styles = vec![ink()];
    let a = level(
        "far",
        [200.0, 200.0],
        &styles,
        &[stroke("ink", &[[10.0, 10.0], [20.0, 10.0]], 3.0)],
    );
    let b = level(
        "far",
        [200.0, 200.0],
        &styles,
        &[stroke("ink", &[[180.0, 180.0], [190.0, 180.0]], 3.0)],
    );
    let report = correspondence(&a, &b, &InbetweenParams::default()).expect("correspondence");
    assert!(report.pairs.is_empty());
    assert_eq!(
        report.unmatched_a[0].reason,
        UnmatchedReason::CostAboveThreshold
    );
    assert_eq!(
        report.unmatched_b[0].reason,
        UnmatchedReason::CostAboveThreshold
    );
}

#[test]
fn partner_taken_is_named() {
    // Two A strokes court one B stroke; the cheaper pair
    // wins and the loser is named partner-taken.
    let styles = vec![ink()];
    let a = level(
        "court",
        [200.0, 200.0],
        &styles,
        &[
            stroke("ink", &[[50.0, 50.0], [60.0, 50.0]], 3.0),
            stroke("ink", &[[50.0, 54.0], [60.0, 54.0]], 3.0),
        ],
    );
    let b = level(
        "court",
        [200.0, 200.0],
        &styles,
        &[stroke("ink", &[[50.0, 51.0], [60.0, 51.0]], 3.0)],
    );
    let report = correspondence(&a, &b, &InbetweenParams::default()).expect("correspondence");
    assert_eq!(report.pairs.len(), 1);
    assert_eq!(report.unmatched_a.len(), 1);
    assert_eq!(report.unmatched_a[0].reason, UnmatchedReason::PartnerTaken);
}

#[test]
fn segment_count_mismatch_reports_then_resample_recovers() {
    // PLANTED CONTROL: a 2-anchor A stroke against a
    // 3-anchor B stroke. Without resampling both are named
    // segment-count-mismatch; with it, the pair interpolates
    // and the resampled endpoints are exact.
    let styles = vec![ink()];
    let a_stroke = stroke("ink", &[[20.0, 100.0], [100.0, 100.0]], 5.0);
    let b_stroke = stroke("ink", &[[20.0, 100.0], [60.0, 60.0], [100.0, 100.0]], 5.0);
    let a = level(
        "seg",
        [200.0, 200.0],
        &styles,
        std::slice::from_ref(&a_stroke),
    );
    let b = level(
        "seg",
        [200.0, 200.0],
        &styles,
        std::slice::from_ref(&b_stroke),
    );

    let report = correspondence(&a, &b, &InbetweenParams::default()).expect("correspondence");
    assert!(report.pairs.is_empty());
    assert_eq!(
        report.unmatched_a[0].reason,
        UnmatchedReason::SegmentCountMismatch
    );
    assert_eq!(
        report.unmatched_b[0].reason,
        UnmatchedReason::SegmentCountMismatch
    );

    let params = InbetweenParams {
        resample_points: Some(8),
        ..InbetweenParams::default()
    };
    let report = correspondence(&a, &b, &params).expect("correspondence with resampling");
    assert_eq!(report.pairs.len(), 1);
    assert_eq!(report.pairs[0].path, MatchPath::Resampled);

    // Endpoint identity in the resampled space, exact.
    let at0 = interpolate_pair(&a_stroke, &b_stroke, 0.0, &params).expect("pair at 0");
    let at1 = interpolate_pair(&a_stroke, &b_stroke, 1.0, &params).expect("pair at 1");
    assert_eq!(at0, resample_stroke(&a_stroke, 8).expect("resample a"));
    assert_eq!(at1, resample_stroke(&b_stroke, 8).expect("resample b"));
    assert_eq!(at0.points.len(), 8);
}

#[test]
fn mid_t_render_matches_stated_math() {
    // PLANTED CONTROL (verifier): at t = 0.5 linear, the
    // interpolated stroke is the anchor-wise midpoint; a
    // hand-built level carrying exactly that stroke renders
    // to the identical frame.
    let (a, b) = keys_simple();
    let out = inbetween(&a, &b, 0.5, &InbetweenParams::default()).expect("generates");
    let expected = level(
        "expected",
        [200.0, 200.0],
        &[ink()],
        &[stroke("ink", &[[20.0, 100.0], [100.0, 70.0]], 6.0)],
    );
    assert_eq!(out.level.strokes, expected.strokes);
    let got = render(&out.level, 200, 200, [1.0, 1.0, 1.0, 1.0]).expect("render output");
    let want = render(&expected, 200, 200, [1.0, 1.0, 1.0, 1.0]).expect("render expected");
    assert_eq!(got.hash(), want.hash());
    assert_eq!(got.pixels(), want.pixels());
}

#[test]
fn easing_is_applied_as_data() {
    // EaseIn at t = 0.5 eases to exactly 0.125; the moving
    // anchor must sit at the 0.125 lerp, not the 0.5 lerp.
    let (a, b) = keys_simple();
    let params = InbetweenParams {
        easing: Easing::EaseIn,
        ..InbetweenParams::default()
    };
    let out = inbetween(&a, &b, 0.5, &params).expect("generates");
    assert_eq!(out.eased_t, 0.125);
    assert_eq!(out.level.strokes[0].points[1], [100.0, 92.5]);
}

#[test]
fn fade_derives_alpha_styles() {
    let (a, b) = keys_arm_face();
    let params = InbetweenParams {
        unmatched: UnmatchedHandling::Fade,
        ..InbetweenParams::default()
    };
    let out = inbetween(&a, &b, 0.5, &params).expect("generates");
    let tuft = out
        .level
        .strokes
        .iter()
        .find(|s| s.style == "__ib_fade_b_6")
        .expect("tuft carried under a derived fade style");
    assert_eq!(tuft.points, b.strokes[6].points);
    let color = out
        .level
        .style_color("__ib_fade_b_6")
        .expect("derived style in palette");
    assert_eq!(color, [0.85, 0.25, 0.2, 0.5]);
}

#[test]
fn canvas_mismatch_is_refused() {
    let (a, _) = keys_simple();
    let b = level(
        "simple",
        [100.0, 100.0],
        &[ink()],
        &[stroke("ink", &[[20.0, 50.0], [80.0, 50.0]], 6.0)],
    );
    let error = inbetween(&a, &b, 0.5, &InbetweenParams::default()).expect_err("must refuse");
    assert_eq!(error.code, "IBT-102");
}

#[test]
fn run_record_marks_generated_unaccepted() {
    let (a, b) = keys_arm_face();
    let out = run(&a, &b, &[0.5], &InbetweenParams::default()).expect("run");
    assert_eq!(out.record["format"], "lumen-inbetween-run/1");
    assert_eq!(out.record["parameters"]["unmatched"], "exclude");
    assert_eq!(out.record["parameters"]["easing"], "linear");
    let outputs = out.record["outputs"].as_array().expect("outputs array");
    assert_eq!(outputs.len(), 1);
    assert_eq!(outputs[0]["generated"], true);
    assert_eq!(outputs[0]["accepted"], false);
    assert_eq!(
        outputs[0]["document_hash"],
        out.levels[0].document_hash().as_str()
    );
    assert_eq!(
        out.record["correspondence"]["unmatched_b"][0]["reason"],
        "style-absent-in-other"
    );
    // The record's canonical form hashes to the record hash.
    let recomputed = lumen_vector::canonical::sha256_hex(out.record_canonical.as_bytes());
    assert_eq!(recomputed, out.record_hash);
}
