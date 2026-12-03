//! Parity gate for the bundled deform-approx copy.
//!
//! The fixtures are synthetic, mechanism-only test vectors (see
//! fixtures/*/artefact.json and tools/make_fixtures.py). Expected outputs
//! were recorded from the crate of record's deform-eval binary; this test
//! proves the bundled copy reproduces them bit-exactly, refuses tampered
//! bases by name (DEFORM-HASH) on both payload classes, and enforces all
//! three DFA2 range-refusal classes while evaluating boundary poses.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn exe() -> &'static str {
    env!("CARGO_BIN_EXE_deform-eval")
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures")
}

fn tmpdir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("deform-approx-parity-{}-{}", std::process::id(), tag));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn run(args: &[&str]) -> std::process::Output {
    Command::new(exe()).args(args).output().unwrap()
}

fn run_ok(args: &[&str]) -> String {
    let o = run(args);
    assert!(o.status.success(), "expected success, got: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn expect_refusal(args: &[&str], code: &str, needle: &str) {
    let o = run(args);
    assert!(!o.status.success(), "expected refusal, command succeeded");
    let err = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(err.contains(code), "expected {code} in stderr, got: {err}");
    assert!(err.contains(needle), "expected '{needle}' in stderr, got: {err}");
}

fn copy_dir(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for e in fs::read_dir(src).unwrap() {
        let e = e.unwrap();
        fs::copy(e.path(), dst.join(e.file_name())).unwrap();
    }
}

#[test]
fn dfa1_fixture_outputs_bit_exact() {
    let fx = fixtures();
    let art = fx.join("synth1");
    let art = art.to_str().unwrap();
    let info = run_ok(&["info", art]);
    assert!(info.contains("DFA1") && info.contains("R=5"), "info: {info}");
    let tmp = tmpdir("dfa1");
    let out = tmp.join("eval.f64le");
    run_ok(&["eval", art, "45", out.to_str().unwrap()]);
    assert_eq!(fs::read(&out).unwrap(),
               fs::read(fx.join("expected/eval1-45.f64le")).unwrap());
    let out = tmp.join("sweep.f64le");
    run_ok(&["sweep", art, fx.join("grid1.txt").to_str().unwrap(), out.to_str().unwrap()]);
    assert_eq!(fs::read(&out).unwrap(),
               fs::read(fx.join("expected/sweep1.f64le")).unwrap());
}

#[test]
fn dfa2_fixture_outputs_bit_exact() {
    let fx = fixtures();
    let art = fx.join("synth2");
    let art = art.to_str().unwrap();
    let info = run_ok(&["info2", art]);
    assert!(info.contains("DFA2") && info.contains("R=4") && info.contains("R=3"), "info: {info}");
    let tmp = tmpdir("dfa2");
    let out = tmp.join("eval.f64le");
    run_ok(&["eval2", art, "90", "30", out.to_str().unwrap()]);
    assert_eq!(fs::read(&out).unwrap(),
               fs::read(fx.join("expected/eval2-90-30.f64le")).unwrap());
    // sweep grid includes coupled-envelope boundary poses (118,-45) and
    // (131.5,135), which must evaluate, not refuse.
    let out = tmp.join("sweep.f64le");
    run_ok(&["sweep2", art, fx.join("grid2.txt").to_str().unwrap(), out.to_str().unwrap()]);
    assert_eq!(fs::read(&out).unwrap(),
               fs::read(fx.join("expected/sweep2.f64le")).unwrap());
}

#[test]
fn tampered_basis_refuses_deform_hash_both_payloads() {
    let fx = fixtures();
    for (name, sub) in [("synth1", "eval"), ("synth2", "eval2")] {
        let tmp = tmpdir(name);
        let art = tmp.join("art");
        copy_dir(&fx.join(name), &art);
        let bp = art.join("basis.f64le");
        let mut b = fs::read(&bp).unwrap();
        b[10] ^= 0xFF;
        fs::write(&bp, b).unwrap();
        let out = tmp.join("o.f64le");
        let art_s = art.to_str().unwrap();
        let out_s = out.to_str().unwrap();
        if sub == "eval" {
            expect_refusal(&["eval", art_s, "45", out_s], "DEFORM-HASH", "sha256");
        } else {
            expect_refusal(&["eval2", art_s, "45", "30", out_s], "DEFORM-HASH", "sha256");
        }
    }
}

#[test]
fn range_refusals_by_name_and_coupled_envelope() {
    let fx = fixtures();
    let tmp = tmpdir("range");
    let out = tmp.join("o.f64le");
    let out = out.to_str().unwrap();
    let a1 = fx.join("synth1");
    let a1 = a1.to_str().unwrap();
    expect_refusal(&["eval", a1, "160", out], "DEFORM-RANGE", "outside trained range");
    let a2 = fx.join("synth2");
    let a2 = a2.to_str().unwrap();
    expect_refusal(&["eval2", a2, "160", "0", out], "DEFORM-RANGE", "elbow_flexion_deg");
    expect_refusal(&["eval2", a2, "0", "160", out], "DEFORM-RANGE", "shoulder_flexion_deg");
    // (140,-45): inside both per-joint ranges, beyond the coupled limit
    // 145 - 0.9*(45-15) = 118 -> coupled-envelope refusal.
    expect_refusal(&["eval2", a2, "140", "-45", out], "DEFORM-RANGE", "coupled envelope");
    // Non-finite input refuses rather than evaluating.
    expect_refusal(&["eval2", a2, "NaN", "0", out], "DEFORM-RANGE", "non-finite");
}
