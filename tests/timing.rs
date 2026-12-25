//! Shot-timing instruments (src/timing.rs): validation and
//! adversarial tests over the pure library functions. The MCP and
//! CLI faces share these functions; face parity is pinned in
//! tests/cli_parity.rs.

use lumen::timing::{
    HoldSpan, MAX_SPANS, ShotTimingCheckReq, ShotTimingPresetReq, check_timing, timing_preset,
};

fn span(drawing: u32, from_frame: u32, frames: u32, role: Option<&str>) -> HoldSpan {
    HoldSpan {
        drawing,
        from_frame,
        frames,
        role: role.map(str::to_string),
    }
}

fn on_twos_shot() -> ShotTimingCheckReq {
    // 48 frames at 24 fps, 24 drawings each held on twos.
    let spans = (0..24).map(|i| span(i + 1, i * 2, 2, None)).collect();
    ShotTimingCheckReq {
        fps: 24,
        shot_frames: 48,
        spans,
    }
}

// ---------------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------------

#[test]
fn conforming_on_twos_shot_passes() {
    let report = check_timing(&on_twos_shot()).expect("conforming shot checks");
    assert_eq!(report.verdict, "PASS");
    assert!(report.arithmetic_pass);
    assert!(report.arithmetic_contiguous);
    assert!(report.arithmetic_sum_matches);
    assert_eq!(report.span_sum, 48);
    assert_eq!(report.span_count, 24);
    assert!(report.vocabulary_pass);
    assert!(report.vocabulary.is_empty());
}

#[test]
fn hit_34_expands_to_exactly_34_frames() {
    let report = timing_preset(&ShotTimingPresetReq {
        name: "HIT_34".to_string(),
    })
    .expect("HIT_34 is a known preset");
    assert_eq!(report.total_frames, 34);
    let lengths: Vec<u32> = report.segments.iter().map(|s| s.frames).collect();
    assert_eq!(lengths, [8, 1, 2, 6, 17]);
    let roles: Vec<&str> = report.segments.iter().map(|s| s.role).collect();
    assert_eq!(
        roles,
        ["wind-up", "smear", "impact", "freeze", "debris-settle"]
    );
    // Segments tile from frame 0.
    let starts: Vec<u32> = report.segments.iter().map(|s| s.from_frame).collect();
    assert_eq!(starts, [0, 8, 9, 11, 17]);
}

#[test]
fn blink_and_talk_threes_totals() {
    let blink = timing_preset(&ShotTimingPresetReq {
        name: "BLINK".to_string(),
    })
    .expect("BLINK is a known preset");
    assert_eq!(blink.total_frames, 7);
    let lengths: Vec<u32> = blink.segments.iter().map(|s| s.frames).collect();
    assert_eq!(lengths, [2, 2, 3]);

    let talk = timing_preset(&ShotTimingPresetReq {
        name: "TALK_THREES".to_string(),
    })
    .expect("TALK_THREES is a known preset");
    assert_eq!(talk.total_frames, 9);
    assert!(talk.segments.iter().all(|s| s.frames == 3));
}

#[test]
fn lawful_vocabulary_roles_pass() {
    let req = ShotTimingCheckReq {
        fps: 24,
        shot_frames: 34,
        spans: vec![
            span(1, 0, 8, Some("wind-up")),
            span(2, 8, 1, Some("smear")),
            span(3, 9, 2, Some("impact")),
            span(4, 11, 6, Some("freeze")),
            span(5, 17, 17, None),
        ],
    };
    let report = check_timing(&req).expect("lawful hit checks");
    assert_eq!(report.verdict, "PASS");
    assert_eq!(report.vocabulary.len(), 4);
    assert!(report.vocabulary.iter().all(|f| f.pass));
}

// ---------------------------------------------------------------------------
// Adversarial
// ---------------------------------------------------------------------------

#[test]
fn sum_mismatch_fails_the_arithmetic_leg() {
    let mut req = on_twos_shot();
    req.shot_frames = 50; // spans still sum to 48
    let report = check_timing(&req).expect("well-formed table checks");
    assert_eq!(report.verdict, "FAIL");
    assert!(!report.arithmetic_pass);
    assert!(!report.arithmetic_sum_matches);
    assert!(report.arithmetic_contiguous);
    assert_eq!(report.span_sum, 48);
}

#[test]
fn contiguity_gap_fails_the_arithmetic_leg() {
    let req = ShotTimingCheckReq {
        fps: 24,
        shot_frames: 7,
        spans: vec![span(1, 0, 4, None), span(2, 5, 3, None)],
    };
    let report = check_timing(&req).expect("well-formed table checks");
    assert_eq!(report.verdict, "FAIL");
    assert!(!report.arithmetic_contiguous);
    // The sum still matches; contiguity is the failing half.
    assert!(report.arithmetic_sum_matches);
}

#[test]
fn impact_span_of_three_frames_fails_the_vocabulary_leg() {
    let req = ShotTimingCheckReq {
        fps: 24,
        shot_frames: 12,
        spans: vec![
            span(1, 0, 6, Some("wind-up")),
            span(2, 6, 3, Some("impact")),
            span(3, 9, 3, None),
        ],
    };
    let report = check_timing(&req).expect("well-formed table checks");
    assert_eq!(report.verdict, "FAIL");
    assert!(report.arithmetic_pass);
    assert!(!report.vocabulary_pass);
    let finding = report
        .vocabulary
        .iter()
        .find(|f| f.role == "impact")
        .expect("impact finding present");
    assert!(!finding.pass);
    assert_eq!((finding.min_frames, finding.max_frames), (1, 2));
}

#[test]
fn unknown_preset_is_refused_by_name() {
    let err = timing_preset(&ShotTimingPresetReq {
        name: "HIT_35".to_string(),
    })
    .expect_err("unknown preset refuses");
    assert!(err.contains("E_TIMING_PRESET"), "{err}");
    assert!(err.contains("HIT_35"), "{err}");
}

#[test]
fn unknown_role_is_refused_by_name() {
    let req = ShotTimingCheckReq {
        fps: 24,
        shot_frames: 4,
        spans: vec![span(1, 0, 4, Some("dramatic-pause"))],
    };
    let err = check_timing(&req).expect_err("unknown role refuses");
    assert!(err.contains("E_TIMING_ROLE"), "{err}");
    assert!(err.contains("dramatic-pause"), "{err}");
}

#[test]
fn malformed_requests_are_refused() {
    // fps of 0.
    let mut req = on_twos_shot();
    req.fps = 0;
    assert!(check_timing(&req).unwrap_err().contains("E_TIMING_FPS"));

    // Zero-length span.
    let req = ShotTimingCheckReq {
        fps: 24,
        shot_frames: 4,
        spans: vec![span(1, 0, 0, None)],
    };
    assert!(
        check_timing(&req)
            .unwrap_err()
            .contains("E_TIMING_SPAN_FRAMES")
    );

    // Over the span bound.
    let req = ShotTimingCheckReq {
        fps: 24,
        shot_frames: 48,
        spans: (0..=MAX_SPANS)
            .map(|i| span(1, i as u32, 1, None))
            .collect(),
    };
    assert!(
        check_timing(&req)
            .unwrap_err()
            .contains("E_TIMING_SPAN_COUNT")
    );

    // A shot longer than the accounted bound (601 s at 24 fps).
    let req = ShotTimingCheckReq {
        fps: 24,
        shot_frames: 24 * 601,
        spans: vec![span(1, 0, 4, None)],
    };
    assert!(
        check_timing(&req)
            .unwrap_err()
            .contains("E_TIMING_SHOT_FRAMES")
    );
}
