//! Gate controls for the builder's refusal and dialect
//! machinery (design §7 T-G1/T-G3, unit level), generic
//! fixtures only. The GLB-level controls (T-G6 byte
//! agreement with the torogao builder on fixture F1) run in
//! the tranche runner against the fixture set.

use lumen_garment_build::canonical::{fmt_f64_a, freeze_a, parse_exact};
use lumen_garment_build::inputs::{verify_freeze, BodyDoc, ResolvedDoc};
use lumen_garment_build::GwbResult;

fn expect_code<T>(result: GwbResult<T>, code: &str) {
    match result {
        Ok(_) => panic!("expected refusal {code}, got success"),
        Err(e) => assert_eq!(e.code, code, "wrong refusal: {e}"),
    }
}

#[test]
fn dialect_a_float_forms() {
    assert_eq!(fmt_f64_a(0.8438460000000001), "0.8438460000000001");
    assert_eq!(fmt_f64_a(2.0), "2.0");
    assert_eq!(fmt_f64_a(0.0001), "0.0001");
    assert_eq!(fmt_f64_a(0.00001), "1e-05");
    assert_eq!(fmt_f64_a(1e16), "1e+16");
    assert_eq!(fmt_f64_a(-0.5), "-0.5");
    assert_eq!(fmt_f64_a(123456789.25), "123456789.25");
}

#[test]
fn parse_exact_is_correctly_rounded() {
    // The token the garment corpus caught serde_json parsing
    // one ulp high; std's parser is the correctly rounded one.
    let v = parse_exact("{\"x\": 0.36800000000000005}").unwrap();
    let x = v["x"].as_f64().unwrap();
    assert_eq!(x, "0.36800000000000005".parse::<f64>().unwrap());
    // And the canonical form reproduces the token exactly.
    assert_eq!(freeze_a(&v), freeze_a(&parse_exact("{\"x\":0.36800000000000005}").unwrap()));
}

#[test]
fn raw_template_is_refused_input_kind() {
    // Any garment-template/1 document refuses: the builder
    // consumes resolved documents only, never re-resolves.
    let text = "{\"format\":\"garment-template/1\",\"id\":\"x\",\"version\":1}";
    let loaded = lumen_garment_build::inputs::load_unpinned(text).unwrap();
    expect_code(ResolvedDoc::parse(loaded), "GWB-INPUT-KIND");
}

#[test]
fn tampered_freeze_is_refused() {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/fixtures/seed-body-generic.json"
    ))
    .unwrap();
    expect_code(
        verify_freeze(
            &text,
            "0000000000000000000000000000000000000000000000000000000000000000",
            "seed-body-generic",
        ),
        "GWB-FREEZE",
    );
}

#[test]
fn seed_body_verifies_and_carries_stations() {
    let text = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/fixtures/seed-body-generic.json"
    ))
    .unwrap();
    // The generic seed body is a dialect-B artefact of the
    // garment crates: its freeze of record is the dialect-B
    // freeze (the same value the F1 resolved document pins).
    let loaded = verify_freeze(
        &text,
        "e78bfe58d756dda32ad8f54aac3a21a078c78caac406f5bf3489931a09719cfe",
        "seed-body-generic",
    )
    .unwrap();
    assert_eq!(loaded.dialect, "B");
    let body = BodyDoc::parse(loaded).unwrap();
    assert_eq!(body.id, "seed-body-generic");
    for station in ["circumference:bust", "circumference:hip", "circumference:waist"] {
        body.station_z(station, "panel").unwrap();
    }
    // The seed body carries no station_z for the thigh station.
    expect_code(body.station_z("circumference:thigh", "panel"), "GWB-STATION-Z");
}
