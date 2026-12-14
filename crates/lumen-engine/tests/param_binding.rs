//! Parameter-binding gate (lumen side of A-3): the
//! 22-parameter clip grammar is bound to named mechanisms,
//! and the binding evaluates identically to the contract of
//! record — the torogao G-3 lane's frame-180 arc, whose
//! input state and read-back outputs are stated in its
//! record (2026-12-11). The timeline artefact itself is not
//! copied into this tree (Bloch); the test authors its
//! inputs from the recorded values and asserts the recorded
//! outputs.

use std::collections::BTreeMap;

use lumen_engine::param_binding::{
    BindingKind, FrameDrive, LEGACY_FAC_PARAMS, PARAM_BINDINGS, blink_envelope, evaluate, is_bound,
    require_bound,
};

fn params(pairs: &[(&str, f64)]) -> BTreeMap<String, f64> {
    pairs
        .iter()
        .map(|(name, value)| (name.to_string(), *value))
        .collect()
}

fn close(actual: f64, expected: f64) -> bool {
    (actual - expected).abs() <= 1e-9
}

/// The 17 parameters the Solenne hand-off named as unbound,
/// verbatim from the record of record.
const HANDED_OFF_UNBOUND: [&str; 17] = [
    "pupil_dilate",
    "pupil_shape",
    "eye_gloss",
    "tear_sheen",
    "blush_intensity",
    "blush_spread",
    "skin_flush",
    "skin_sheen",
    "breath_rate",
    "breath_depth",
    "tremble_amp",
    "arch",
    "tense",
    "recoil",
    "settle",
    "breath_wave",
    "tremble_wave",
];

#[test]
fn table_covers_all_22_in_grammar_order() {
    assert_eq!(PARAM_BINDINGS.len(), 22, "the grammar has 22 parameters");
    let names: Vec<&str> = PARAM_BINDINGS.iter().map(|b| b.param).collect();
    // Grammar order: the legacy five first, then the
    // hand-off's seventeen in the hand-off's own order.
    let mut expected: Vec<&str> = LEGACY_FAC_PARAMS.to_vec();
    expected.extend(HANDED_OFF_UNBOUND);
    assert_eq!(names, expected);
    for name in expected {
        assert!(is_bound(name), "{name} is bound");
    }
    // Every mechanism class is exercised by the table.
    for kind in [
        BindingKind::Morph,
        BindingKind::MorphInverse,
        BindingKind::Material,
        BindingKind::BoneOffset,
        BindingKind::RootOffset,
        BindingKind::Derived,
        BindingKind::CanonHeld,
    ] {
        assert!(
            PARAM_BINDINGS.iter().any(|b| b.kind == kind),
            "binding kind {kind:?} is exercised"
        );
    }
}

#[test]
fn legacy_five_bind_to_their_panel_morphs() {
    let drive = evaluate(
        &params(&[
            ("eyelid_aperture", 250.0),
            ("brow_raise", 500.0),
            ("brow_angle", 750.0),
            ("mouth_open", 1000.0),
            ("mouth_shape", 125.0),
        ]),
        0,
        24,
    )
    .expect("legacy five evaluate");
    assert_eq!(drive.morphs["Fac_Eye_HalfClose"], 0.25);
    assert_eq!(drive.morphs["Fac_Ebr_Up"], 0.5);
    assert_eq!(drive.morphs["Fac_Ebr_Angry"], 0.75);
    assert_eq!(drive.morphs["Fac_Mth_Open"], 1.0);
    assert_eq!(drive.morphs["Fac_Mth_Smile"], 0.125);
}

/// The G-3 record's frame-180 parameter state (step-sampled
/// from its drive timeline) and its recorded outputs: the
/// sibling engine's binding, evaluated on the same inputs,
/// must land on the same numbers — including the Spine2
/// breath value the G-3 rendered proof read back at 0.036
/// rad and the canon-held pupil_shape reported at 300.
#[test]
fn record_frame_180_arc_reproduced() {
    let drive = evaluate(
        &params(&[
            ("pupil_dilate", 650.0),
            ("pupil_shape", 300.0),
            ("eye_gloss", 700.0),
            ("tear_sheen", 450.0),
            ("blush_intensity", 700.0),
            ("blush_spread", 500.0),
            ("skin_flush", 400.0),
            ("skin_sheen", 100.0),
            ("breath_rate", 180.0),
            ("breath_depth", 600.0),
            ("tremble_amp", 250.0),
            ("arch", 420.0),
            ("tense", 60.0),
            ("recoil", 0.0),
            ("settle", 500.0),
        ]),
        180,
        24,
    )
    .expect("the recorded arc evaluates");
    assert_eq!(drive.morphs["Fac_Pupil_Shrink"], -0.65);
    assert_eq!(drive.material["blush"], 0.7);
    assert_eq!(drive.material["tear_sheen"], 0.45);
    assert_eq!(drive.material["eye_gloss"], 0.7);
    assert_eq!(drive.material["blush_spread"], 0.5);
    assert_eq!(drive.material["flush"], 0.4);
    assert_eq!(drive.material["skin_sheen"], 0.1);
    assert!(close(drive.bones["mixamorig:Spine"][0], -0.126));
    assert!(close(drive.bones["mixamorig:LeftShoulder"][0], 0.012));
    assert!(close(drive.bones["mixamorig:RightShoulder"][0], 0.012));
    assert!(
        close(drive.bones["mixamorig:Spine2"][0], 0.036),
        "breath at frame 180: {}",
        drive.bones["mixamorig:Spine2"][0]
    );
    assert!(close(drive.bones["mixamorig:Head"][0], 0.0));
    assert_eq!(drive.root_offset[1], -0.015);
    assert_eq!(drive.root_offset[2], 0.0);
    assert_eq!(drive.held["pupil_shape"], 300.0);
    assert_eq!(drive.held.len(), 1);
}

#[test]
fn breath_synthesis_period_closure() {
    // 120 = 12 breaths/min at 24 fps: one cycle is 120
    // frames; quarter-period peaks at depth.
    let input = params(&[("breath_rate", 120.0), ("breath_depth", 500.0)]);
    let spine2 = |frame: i64| {
        evaluate(&input, frame, 24).expect("breath evaluates").bones["mixamorig:Spine2"][0]
    };
    assert!(close(spine2(0), 0.0));
    assert!(close(spine2(30), 0.03), "quarter period: {}", spine2(30));
    assert!(close(spine2(60), 0.0));
    assert!(close(spine2(120), 0.0), "period closes: {}", spine2(120));
}

#[test]
fn authored_waves_win_over_synthesis() {
    let input = params(&[
        ("breath_wave", -400.0),
        ("breath_rate", 180.0),
        ("breath_depth", 600.0),
        ("tremble_wave", 250.0),
        ("tremble_amp", 900.0),
    ]);
    for frame in [0, 77] {
        let drive = evaluate(&input, frame, 24).expect("authored waves evaluate");
        assert!(close(drive.bones["mixamorig:Spine2"][0], -0.024));
        assert!(close(drive.bones["mixamorig:Head"][0], 0.005));
    }
}

/// A deterministic serialisation of one drive, for the
/// twin-run comparison.
fn serialise(drive: &FrameDrive) -> String {
    let mut out = String::new();
    for (name, value) in &drive.morphs {
        out.push_str(&format!("m{name}={value:?};"));
    }
    for (name, value) in &drive.material {
        out.push_str(&format!("u{name}={value:?};"));
    }
    for (name, value) in &drive.bones {
        out.push_str(&format!("b{name}={value:?};"));
    }
    out.push_str(&format!("r{:?};", drive.root_offset));
    for (name, value) in &drive.held {
        out.push_str(&format!("h{name}={value:?};"));
    }
    out
}

#[test]
fn twin_run_byte_identical() {
    let arc = params(&[
        ("pupil_dilate", 650.0),
        ("pupil_shape", 300.0),
        ("blush_intensity", 700.0),
        ("breath_rate", 180.0),
        ("breath_depth", 600.0),
        ("tremble_amp", 250.0),
        ("arch", 420.0),
        ("settle", 500.0),
    ]);
    let run = || {
        let mut out = String::new();
        for frame in 0..240 {
            let drive = evaluate(&arc, frame, 24).expect("arc evaluates");
            out.push_str(&serialise(&drive));
        }
        out
    };
    let first = run();
    let second = run();
    assert_eq!(first, second, "240-frame twin run is byte-identical");
    // Control: the serialisation is not vacuous — frames
    // inside the run actually differ (the breath wave
    // moves).
    let f0 = serialise(&evaluate(&arc, 0, 24).expect("frame 0"));
    let f45 = serialise(&evaluate(&arc, 45, 24).expect("frame 45"));
    assert_ne!(f0, f45, "the drive moves across frames");
}

#[test]
fn blink_envelope_shape() {
    assert_eq!(blink_envelope(20, 20, 5), 1.0);
    assert_eq!(blink_envelope(10, 20, 5), 0.0);
    assert!(close(blink_envelope(19, 20, 5), 0.6));
    assert_eq!(blink_envelope(20, 20, 0), 0.0);
}

// -- Adversarial half -------------------------------------

#[test]
fn unbound_parameter_refused_by_name() {
    let input = params(&[("not_a_parameter", 100.0)]);
    let error = evaluate(&input, 0, 24).expect_err("unbound refuses");
    assert_eq!(error.code(), "LMN-EVAL-PARAM-UNBOUND");
    assert!(
        error.message().contains("not_a_parameter"),
        "the refusal names the parameter: {}",
        error.message()
    );
    let error = require_bound(&input).expect_err("require_bound refuses");
    assert_eq!(error.code(), "LMN-EVAL-PARAM-UNBOUND");
}

#[test]
fn nonfinite_values_refused() {
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let input = params(&[("blush_intensity", bad)]);
        let error = evaluate(&input, 0, 24).expect_err("non-finite refuses");
        assert_eq!(error.code(), "LMN-EVAL-NONFINITE");
        assert!(error.message().contains("blush_intensity"));
    }
}

#[test]
fn canon_held_reported_never_applied() {
    let drive = evaluate(&params(&[("pupil_shape", 300.0)]), 0, 24).expect("held evaluates");
    assert_eq!(drive.held["pupil_shape"], 300.0);
    assert!(
        !drive.morphs.contains_key("Fac_Pupil_Heart"),
        "a held parameter never reaches its morph"
    );
    let drive = evaluate(&params(&[("pupil_shape", 0.0)]), 0, 24).expect("zero held evaluates");
    assert!(drive.held.is_empty(), "a zero authored value holds nothing");
}

#[test]
fn material_values_clamp() {
    let drive = evaluate(
        &params(&[("blush_intensity", 1400.0), ("skin_flush", -100.0)]),
        0,
        24,
    )
    .expect("out-of-range per-mille evaluates");
    assert_eq!(drive.material["blush"], 1.0);
    assert_eq!(drive.material["flush"], 0.0);
}

#[test]
fn pupil_inverse_sign_control() {
    let drive = evaluate(&params(&[("pupil_dilate", 650.0)]), 0, 24).expect("dilate evaluates");
    assert_eq!(drive.morphs["Fac_Pupil_Shrink"], -0.65);
    let drive = evaluate(&params(&[("pupil_dilate", -200.0)]), 0, 24).expect("negative evaluates");
    assert_eq!(drive.morphs["Fac_Pupil_Shrink"], 0.2);
}

#[test]
fn empty_input_is_zero_drive() {
    let drive = evaluate(&BTreeMap::new(), 42, 24).expect("empty evaluates");
    assert!(drive.morphs.values().all(|v| *v == 0.0));
    assert!(drive.material.values().all(|v| *v == 0.0));
    assert!(drive.bones.values().all(|v| v.iter().all(|x| *x == 0.0)));
    assert_eq!(drive.root_offset, [0.0, 0.0, 0.0]);
    assert!(drive.held.is_empty());
}

#[test]
fn zero_rate_silences_waves_without_panic() {
    let input = params(&[
        ("breath_rate", 180.0),
        ("breath_depth", 600.0),
        ("tremble_amp", 250.0),
    ]);
    let drive = evaluate(&input, 100, 0).expect("zero rate evaluates");
    assert_eq!(drive.bones["mixamorig:Spine2"], [0.0, 0.0, 0.0]);
    assert_eq!(drive.bones["mixamorig:Head"], [0.0, 0.0, 0.0]);
}
