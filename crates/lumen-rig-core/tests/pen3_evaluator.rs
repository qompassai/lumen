//! Evaluator tests for posed-envelope/3, including the
//! planted controls that belong to the evaluator level:
//! tampered payload -> PEN3-HASH, out-of-range pose ->
//! PEN3-RANGE, wrong pins -> PEN3-PIN, and the structural
//! rest-vanishing property (weights and field exactly zero
//! at the rest pose).

use lumen_rig_core::pen3::{verify_pins, Pen3Artefact, Pen3Error};
use std::fs;
use std::path::{Path, PathBuf};

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/pen3-synth")
}

fn read_f64le(path: &Path) -> Vec<f64> {
    fs::read(path)
        .unwrap()
        .chunks_exact(8)
        .map(|c| f64::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

fn witness_pose() -> [f64; 9] {
    let text = fs::read_to_string(fixture_dir().join("pose.txt")).unwrap();
    let mut x = [0.0f64; 9];
    for (i, p) in text.split_whitespace().enumerate() {
        x[i] = p.parse().unwrap();
    }
    x
}

fn scratch_copy(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "pen3-test-{}-{}",
        std::process::id(),
        tag
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    for name in ["artefact.json", "basis.f64le", "model.bin", "garment.glb"] {
        fs::copy(fixture_dir().join(name), dir.join(name)).unwrap();
    }
    dir
}

#[test]
fn loads_and_matches_fixture_expectations() {
    let a = Pen3Artefact::load(&fixture_dir()).unwrap();
    assert_eq!(a.region_verts, 4);
    assert_eq!(a.k, 2);
    let x = witness_pose();
    let w = a.weights(&x).unwrap();
    let expected_w = read_f64le(&fixture_dir().join("expected-weights.f64le"));
    assert_eq!(w.len(), expected_w.len());
    for (got, want) in w.iter().zip(expected_w.iter()) {
        assert!((got - want).abs() < 1e-9, "weight {got} vs expected {want}");
    }
    let field = a.evaluate(&x).unwrap();
    let expected_f = read_f64le(&fixture_dir().join("expected-field.f64le"));
    assert_eq!(field.len(), expected_f.len());
    for (got, want) in field.iter().zip(expected_f.iter()) {
        assert!((got - want).abs() < 1e-9, "field {got} vs expected {want}");
    }
}

#[test]
fn rest_pose_is_exactly_zero() {
    let a = Pen3Artefact::load(&fixture_dir()).unwrap();
    let w = a.weights(&[0.0; 9]).unwrap();
    assert!(w.iter().all(|v| *v == 0.0), "weights at rest: {w:?}");
    let field = a.evaluate(&[0.0; 9]).unwrap();
    assert!(
        field.iter().all(|v| *v == 0.0),
        "field at rest must be exactly zero"
    );
}

#[test]
fn twin_evaluation_is_byte_identical() {
    let a = Pen3Artefact::load(&fixture_dir()).unwrap();
    let x = witness_pose();
    let f1 = a.evaluate(&x).unwrap();
    let f2 = a.evaluate(&x).unwrap();
    assert_eq!(f1, f2);
    let h1 = lumen_rig_core::pen3::replay_hash(&[a.weights(&x).unwrap()]);
    let h2 = lumen_rig_core::pen3::replay_hash(&[a.weights(&x).unwrap()]);
    assert_eq!(h1, h2);
}

#[test]
fn tampered_basis_refuses_pen3_hash() {
    let dir = scratch_copy("tamper");
    let mut bytes = fs::read(dir.join("basis.f64le")).unwrap();
    bytes[0] ^= 0x01;
    fs::write(dir.join("basis.f64le"), bytes).unwrap();
    match Pen3Artefact::load(&dir) {
        Err(e) => assert_eq!(e.code(), "PEN3-HASH", "got: {e}"),
        Ok(_) => panic!("tampered basis must refuse"),
    }
}

#[test]
fn out_of_range_pose_refuses_pen3_range() {
    let a = Pen3Artefact::load(&fixture_dir()).unwrap();
    let mut x = witness_pose();
    x[0] = 2.0; // fixture range is [-1, 1]
    match a.weights(&x) {
        Err(e) => assert_eq!(e.code(), "PEN3-RANGE", "got: {e}"),
        Ok(_) => panic!("out-of-range pose must refuse"),
    }
    let mut x = witness_pose();
    x[3] = f64::NAN;
    match a.weights(&x) {
        Err(e) => assert_eq!(e.code(), "PEN3-RANGE", "got: {e}"),
        Ok(_) => panic!("non-finite pose must refuse"),
    }
}

#[test]
fn verify_pins_accepts_and_refuses_by_name() {
    let dir = fixture_dir();
    let garment = fs::read(dir.join("garment.glb")).unwrap();
    // The fixture's delta pin is computed by the fixture maker;
    // read it from the manifest rather than hard-coding it.
    let pins = lumen_rig_core::pen3::manifest_pins(&dir).unwrap();
    let ok = verify_pins(&dir, &garment, &pins.base_delta_sha256);
    assert!(ok.is_ok(), "fixture pins must verify: {ok:?}");
    match verify_pins(&dir, &garment, "deadbeef") {
        Err(e) => assert_eq!(e.code(), "PEN3-PIN", "got: {e}"),
        Ok(_) => panic!("wrong delta pin must refuse"),
    }
    match verify_pins(&dir, b"some other garment", &pins.base_delta_sha256) {
        Err(e) => assert_eq!(e.code(), "PEN3-PIN", "got: {e}"),
        Ok(_) => panic!("wrong garment must refuse"),
    }
    let _ = Pen3Error::Format("x".into()); // keep the import live
}
