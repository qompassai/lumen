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
fn dfa3_fixture_outputs_bit_exact() {
    let fx = fixtures();
    let art = fx.join("synth3");
    let art = art.to_str().unwrap();
    let info = run_ok(&["info3", art]);
    assert!(info.contains("DFA3") && info.contains("R=5"), "info: {info}");
    let tmp = tmpdir("dfa3");
    let out = tmp.join("eval.f64le");
    run_ok(&["eval3", art, "45", "0.5", out.to_str().unwrap()]);
    assert_eq!(fs::read(&out).unwrap(),
               fs::read(fx.join("expected/eval3-45-05.f64le")).unwrap());
    let out = tmp.join("sweep.f64le");
    run_ok(&["sweep3", art, fx.join("grid3.txt").to_str().unwrap(), out.to_str().unwrap()]);
    assert_eq!(fs::read(&out).unwrap(),
               fs::read(fx.join("expected/sweep3.f64le")).unwrap());
}

#[test]
fn dfa4_fixture_outputs_bit_exact() {
    let fx = fixtures();
    let art = fx.join("synth4");
    let art = art.to_str().unwrap();
    let info = run_ok(&["info4", art]);
    assert!(info.contains("DFA4") && info.contains("exemplars=6"), "info: {info}");
    let tmp = tmpdir("dfa4");
    let out = tmp.join("eval.f64le");
    run_ok(&["eval4", art, "60", "30", out.to_str().unwrap()]);
    assert_eq!(fs::read(&out).unwrap(),
               fs::read(fx.join("expected/eval4-60-30.f64le")).unwrap());
    let out = tmp.join("sweep.f64le");
    run_ok(&["sweep4", art, fx.join("grid4.txt").to_str().unwrap(), out.to_str().unwrap()]);
    assert_eq!(fs::read(&out).unwrap(),
               fs::read(fx.join("expected/sweep4.f64le")).unwrap());
}

#[test]
fn tampered_basis_refuses_deform_hash_dfa3_dfa4() {
    let fx = fixtures();
    for name in ["synth3", "synth4"] {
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
        if name == "synth3" {
            expect_refusal(&["eval3", art_s, "45", "0.5", out_s], "DEFORM-HASH", "sha256");
        } else {
            expect_refusal(&["eval4", art_s, "60", "30", out_s], "DEFORM-HASH", "sha256");
        }
    }
}

#[test]
fn dfa3_range_refusals_name_pose_and_contact() {
    let fx = fixtures();
    let tmp = tmpdir("range3");
    let out = tmp.join("o.f64le");
    let out = out.to_str().unwrap();
    let a3 = fx.join("synth3");
    let a3 = a3.to_str().unwrap();
    expect_refusal(&["eval3", a3, "160", "0.5", out], "DEFORM-RANGE", "pose_deg");
    expect_refusal(&["eval3", a3, "45", "1.5", out], "DEFORM-RANGE", "contact_phase");
    expect_refusal(&["eval3", a3, "45", "-0.1", out], "DEFORM-RANGE", "contact_phase");
    expect_refusal(&["eval3", a3, "45", "NaN", out], "DEFORM-RANGE", "non-finite");
}

#[test]
fn dfa4_range_refusal_and_tie_break_lowest_index() {
    let fx = fixtures();
    let tmp = tmpdir("dfa4tie");
    let out = tmp.join("o.f64le");
    let out_s = out.to_str().unwrap();
    let a4 = fx.join("synth4");
    let a4 = a4.to_str().unwrap();
    expect_refusal(&["eval4", a4, "200", "0", out_s], "DEFORM-RANGE", "input_0");
    expect_refusal(&["eval4", a4, "60", "200", out_s], "DEFORM-RANGE", "input_1");

    // Tie-break: build a minimal 1-input, 2-exemplar DFA4 artefact in
    // the test; a query exactly midway must return exemplar 0's field.
    let art = tmp.join("tie");
    fs::create_dir_all(&art).unwrap();
    let basis: Vec<f64> = vec![1.0, 0.0, 0.0, 2.0, 0.0, 0.0]; // R=1 per exemplar
    let mut basis_bytes = Vec::new();
    for v in &basis {
        basis_bytes.extend_from_slice(&v.to_le_bytes());
    }
    // sha256 of the basis, computed with the std-only approach: the
    // evaluator verifies it, so compute via the fixture manifest path --
    // instead, shell out to the binary is not possible pre-verification;
    // use a tiny inline SHA-256 (FIPS 180-4) implementation.
    let digest = sha256(&basis_bytes);
    let mut mb = Vec::new();
    mb.extend_from_slice(b"DFA4");
    mb.extend_from_slice(&4u32.to_le_bytes());
    mb.extend_from_slice(&1u32.to_le_bytes());
    mb.extend_from_slice(&0.0f64.to_le_bytes());
    mb.extend_from_slice(&10.0f64.to_le_bytes());
    mb.extend_from_slice(&0.1f64.to_le_bytes());
    mb.extend_from_slice(&2u32.to_le_bytes());
    mb.extend_from_slice(&1u32.to_le_bytes());
    mb.extend_from_slice(&1u32.to_le_bytes());
    mb.extend_from_slice(&0.0f64.to_le_bytes());
    mb.extend_from_slice(&10.0f64.to_le_bytes());
    mb.extend_from_slice(&digest);
    fs::write(art.join("basis.f64le"), &basis_bytes).unwrap();
    fs::write(art.join("model.bin"), &mb).unwrap();
    let art_s = art.to_str().unwrap();
    run_ok(&["eval4", art_s, "5", out_s]);
    let got: Vec<f64> = fs::read(&out).unwrap()
        .chunks_exact(8)
        .map(|c| f64::from_le_bytes(c.try_into().unwrap()))
        .collect();
    assert_eq!(got, vec![1.0, 0.0, 0.0], "tie must break to lowest index");
}

fn sha256(data: &[u8]) -> [u8; 32] {
    // Minimal SHA-256 (FIPS 180-4) for the tie-break fixture only.
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
                           0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let mut msg = data.to_vec();
    let bitlen = (data.len() as u64) * 8;
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bitlen.to_be_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g; g = f; f = e; e = d.wrapping_add(t1);
            d = c; c = b; b = a; a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a); h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c); h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e); h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g); h[7] = h[7].wrapping_add(hh);
    }
    let mut out = [0u8; 32];
    for i in 0..8 {
        out[i * 4..i * 4 + 4].copy_from_slice(&h[i].to_be_bytes());
    }
    out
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
