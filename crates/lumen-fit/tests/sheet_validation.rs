//! L4 gate: stylised-sheet matching. A stylised character
//! fitted from a synthetic drawing set holds its marks (head
//! ratio, eye line, jaw taper, lock shapes) across front and
//! profile projections, measured by the L1 refgap instrument;
//! register separation is enforced as three recorded decisions
//! that must agree on one stylised register.

use lumen_fit::sheet::{
    DrawingMarks, RegisterDecision, RegisterDecisions, fit_from_drawing, verify_fit,
};

fn marks() -> DrawingMarks {
    DrawingMarks {
        head_ratio: 6.5,
        eye_line_frac: 0.52,
        jaw_taper: 0.62,
        lock_shapes: vec!["twin-swept".into(), "front-fringe".into(), "side-lock-long".into()],
    }
}

fn decisions(register: &str) -> RegisterDecisions {
    let d = |aspect: &str, decision: &str| RegisterDecision {
        aspect: aspect.into(),
        register: register.into(),
        decision: decision.into(),
    };
    RegisterDecisions {
        head: d("head", "drawing head marks adopted verbatim"),
        proportions: d("proportions", "6.5-head proportion from the drawing"),
        fill: d("fill", "flat cel fill, two-band shadow"),
    }
}

#[test]
fn stylised_character_holds_marks_across_views() {
    let m = marks();
    let fit = fit_from_drawing(&m, &decisions("cel")).unwrap();
    let report = verify_fit(&fit, &m).unwrap();
    assert_eq!(report.register, "cel");
    assert!((report.front.head_ratio - 6.5).abs() < 0.05);
    assert!((report.profile.head_ratio - 6.5).abs() < 0.05);
    assert!((report.front.eye_line_frac - 0.52).abs() < 0.02);
    assert!((report.profile.eye_line_frac - 0.52).abs() < 0.02);
    assert!((report.front.jaw_taper - 0.62).abs() < 0.03);
    assert_eq!(report.lock_shapes, m.lock_shapes);
    assert!(report.front_gap_p95_mm <= 1.0 && report.profile_gap_p95_mm <= 1.0);
}

#[test]
fn stylised_real_register_also_lawful() {
    let m = marks();
    let fit = fit_from_drawing(&m, &decisions("stylised-real")).unwrap();
    assert_eq!(verify_fit(&fit, &m).unwrap().register, "stylised-real");
}

#[test]
fn drifted_character_fails_by_name() {
    let m = marks();
    let mut fit = fit_from_drawing(&m, &decisions("cel")).unwrap();
    fit.landmarks[6][1] -= 0.03; // eye L drops 30 mm
    fit.landmarks[7][1] -= 0.03;
    let err = verify_fit(&fit, &m).unwrap_err().0;
    assert!(err.contains("eye line"), "{err}");
}

#[test]
fn register_disagreement_refused_by_name() {
    let mut dec = decisions("cel");
    dec.fill.register = "stylised-real".into();
    let err = fit_from_drawing(&marks(), &dec).unwrap_err().0;
    assert!(err.contains("register disagreement"), "{err}");
}

#[test]
fn non_stylised_register_refused_by_name() {
    let err = fit_from_drawing(&marks(), &decisions("photoreal")).unwrap_err().0;
    assert!(err.contains("photoreal"), "{err}");
}

#[test]
fn lock_shape_drift_refused_by_name() {
    let m = marks();
    let mut fit = fit_from_drawing(&m, &decisions("cel")).unwrap();
    fit.lock_shapes[0] = "bob".into();
    let err = verify_fit(&fit, &m).unwrap_err().0;
    assert!(err.contains("lock shapes drifted"), "{err}");
}
