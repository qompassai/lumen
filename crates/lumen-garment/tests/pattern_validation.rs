//! L3 gate: garment pattern system, SFW classes only.
//! A two-panel garment authored in-test (sleeve pair, absolute
//! millimetre outlines), sewn along matched edges, fitted on
//! a posed figure whose elbow bends 35 degrees — bend-at-joint
//! checks green; a panel without its bend line, a mismatched
//! sew, and an out-of-vocabulary class are each refused by name.

use lumen_garment::pattern::{
    Assignment, ChainSegment, PatternDoc, PosedChain, PosedFigure,
};

fn sleeve_panel(name: &str, bend: Option<f64>) -> String {
    // Rectangle panel 120 mm wide x 545 mm long; side edges
    // run the full length; bend line at the elbow (280 mm).
    let bend_json = match bend {
        Some(b) => format!(", \"bend_line_mm\": {b}"),
        None => String::new(),
    };
    format!(
        r#"{{"name": "{name}", "class": "sleeve", "placement": "bind",
            "outline_mm": [[0,0],[120,0],[120,545],[0,545]],
            "edges": [{{"name":"side-a","from":0,"to":3}},{{"name":"side-b","from":1,"to":2}},{{"name":"hem","from":0,"to":1}}]{bend_json}}}"#
    )
}

fn doc(panels: &[String], sew: bool) -> String {
    let sews = if sew {
        r#"[{"a":"sleeve-left.side-a","b":"sleeve-right.side-b"}]"#
    } else {
        "[]"
    };
    format!(
        r#"{{"format":"garment-pattern/1","id":"gate-sleeve-pair","panels":[{}],"sews":{sews}}}"#,
        panels.join(",")
    )
}

fn figure() -> PosedFigure {
    PosedFigure {
        chains: vec![PosedChain {
            name: "left-arm".into(),
            segments: vec![
                ChainSegment { joint: "elbow".into(), len_mm: 280.0, bend_after_deg: 35.0 },
                ChainSegment { joint: "wrist".into(), len_mm: 250.0, bend_after_deg: 0.0 },
            ],
        }],
    }
}

#[test]
fn two_panel_garment_end_to_end_on_posed_figure() {
    let text = doc(
        &[sleeve_panel("sleeve-left", Some(280.0)), sleeve_panel("sleeve-right", Some(280.0))],
        true,
    );
    let pattern = PatternDoc::parse(&text).unwrap();
    let sew = pattern.sew_report().unwrap();
    assert_eq!(sew.checks.len(), 1);
    assert!((sew.checks[0].len_mm - 545.0).abs() < 1e-9);
    let fit = pattern
        .fit(
            &figure(),
            &[
                Assignment { panel: "sleeve-left".into(), chain: "left-arm".into(), ease_mm: 15.0 },
                Assignment { panel: "sleeve-right".into(), chain: "left-arm".into(), ease_mm: 15.0 },
            ],
        )
        .unwrap();
    assert_eq!(fit.bend_checks.len(), 2);
    assert!(fit.bend_checks.iter().all(|c| c.joint == "elbow" && (c.joint_at_mm - 280.0).abs() < 1e-9));
    // Twin parse: canonical bytes are a fixpoint.
    let again = PatternDoc::parse(&text).unwrap();
    assert_eq!(pattern.canonical(), again.canonical());
}

#[test]
fn missing_bend_line_refused_by_name() {
    let text = doc(&[sleeve_panel("sleeve-left", None), sleeve_panel("sleeve-right", Some(280.0))], true);
    let pattern = PatternDoc::parse(&text).unwrap();
    let err = pattern
        .fit(&figure(), &[Assignment { panel: "sleeve-left".into(), chain: "left-arm".into(), ease_mm: 15.0 }])
        .unwrap_err();
    assert_eq!(err.code, "GTM-PATTERN-BEND");
    assert!(err.message.contains("elbow"), "{}", err.message);
}

#[test]
fn misplaced_bend_line_refused_by_name() {
    let text = doc(&[sleeve_panel("sleeve-left", Some(200.0)), sleeve_panel("sleeve-right", Some(280.0))], true);
    let pattern = PatternDoc::parse(&text).unwrap();
    let err = pattern
        .fit(&figure(), &[Assignment { panel: "sleeve-left".into(), chain: "left-arm".into(), ease_mm: 15.0 }])
        .unwrap_err();
    assert_eq!(err.code, "GTM-PATTERN-BEND");
}

#[test]
fn sew_length_mismatch_refused_by_name() {
    let mut short = sleeve_panel("sleeve-right", Some(280.0));
    short = short.replace("545", "500");
    let text = doc(&[sleeve_panel("sleeve-left", Some(280.0)), short], true);
    let err = PatternDoc::parse(&text).unwrap_err();
    assert_eq!(err.code, "GTM-PATTERN-SEW");
}

#[test]
fn out_of_vocabulary_class_refused_by_name() {
    let bad = sleeve_panel("sleeve-left", Some(280.0)).replace("\"sleeve\"", "\"harness\"");
    let text = doc(&[bad, sleeve_panel("sleeve-right", Some(280.0))], true);
    let err = PatternDoc::parse(&text).unwrap_err();
    assert_eq!(err.code, "GTM-PATTERN-CLASS");
    assert!(err.message.contains("harness"), "{}", err.message);
}
