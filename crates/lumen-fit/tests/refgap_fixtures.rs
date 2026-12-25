//! L1 gate: the refgap instrument on the shared synthetic
//! fixtures (data files, banked with the intake record; the
//! sibling engine's instrument reads the same files). Expected
//! values in each fixture were computed independently of this
//! implementation (analytic nearest-neighbour arithmetic).

use lumen_fit::refgap::{DensityCaveat, refgap};
use serde_json::Value;

fn load(name: &str) -> Value {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    let raw = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    serde_json::from_str(&raw).unwrap()
}

fn points(v: &Value) -> Vec<[f32; 3]> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|p| {
            let a = p.as_array().unwrap();
            [
                a[0].as_f64().unwrap() as f32,
                a[1].as_f64().unwrap() as f32,
                a[2].as_f64().unwrap() as f32,
            ]
        })
        .collect()
}

fn check(stats: &lumen_fit::refgap::GapStats, expect: &Value) {
    let tol = 0.01_f64; // mm; fixture expectations are analytic
    assert_eq!(stats.samples, expect["samples"].as_u64().unwrap() as usize);
    for (got, key) in [
        (stats.mean_mm, "mean_mm"),
        (stats.rms_mm, "rms_mm"),
        (stats.p95_mm, "p95_mm"),
        (stats.max_mm, "max_mm"),
    ] {
        let want = expect[key].as_f64().unwrap();
        assert!((got - want).abs() <= tol, "{key}: got {got}, want {want}");
    }
}

#[test]
fn perfect_fit_is_zero() {
    let f = load("perfect-fit.json");
    let r = refgap(&points(&f["candidate"]), &points(&f["reference"])).unwrap();
    check(&r.forward, &f["expect_forward"]);
    check(&r.reverse, &f["expect_reverse"]);
    assert_eq!(r.forward.max_mm, 0.0);
    // 16 samples: the result type itself must carry the sparse caveat
    assert_eq!(r.density_caveat, DensityCaveat::Sparse);
    assert!(r.density_note.contains("lower bound"));
}

#[test]
fn offset_plane_reads_its_offset_both_directions() {
    let f = load("offset-plane-2mm.json");
    let r = refgap(&points(&f["candidate"]), &points(&f["reference"])).unwrap();
    check(&r.forward, &f["expect_forward"]);
    check(&r.reverse, &f["expect_reverse"]);
    assert_eq!(r.density_caveat, DensityCaveat::Adequate);
}

#[test]
fn single_outlier_forward_max_without_reverse_alarm() {
    // The falsifier shape: one bad point must show in forward
    // max/RMS, stay out of forward p95, and leave reverse at 0 —
    // a one-direction instrument would report this fit as clean
    // or as broken depending on which direction it read.
    let f = load("single-outlier-10mm.json");
    let r = refgap(&points(&f["candidate"]), &points(&f["reference"])).unwrap();
    check(&r.forward, &f["expect_forward"]);
    check(&r.reverse, &f["expect_reverse"]);
    assert!((r.forward.max_mm - 10.0).abs() < 0.01);
    assert_eq!(r.forward.p95_mm, 0.0);
    assert_eq!(r.reverse.max_mm, 0.0);
}

#[test]
fn empty_sets_refused_by_name() {
    assert!(refgap(&[], &[[0.0, 0.0, 0.0]]).unwrap_err().0.contains("candidate"));
    assert!(refgap(&[[0.0, 0.0, 0.0]], &[]).unwrap_err().0.contains("reference"));
}
