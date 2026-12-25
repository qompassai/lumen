//! L2 gate: strand groom authoring on factory output.
//! Twin-run byte-identical build (digest equality over two
//! independent builds and over a spec freeze/thaw roundtrip),
//! and the Class A envelope reading (reference census band:
//! 5,951–14,975 hair triangles per character).

use lumen_factory::base::build_base_mesh;
use lumen_factory::groom::{
    CLASS_A_SEGMENTS_MAX, CLASS_A_SEGMENTS_MIN, GroomSpec, LockSpec, anchor_on_head, build_groom,
    envelope_check, groom_digest,
};

fn spec() -> GroomSpec {
    // 12 locks x 100 strands x 8 segments = 9,600 segments,
    // inside the Class A band. Guides are head-local: roots on
    // the cap, tips falling past the neck.
    let mut locks = Vec::new();
    for i in 0..12 {
        let a = (i as f32 / 12.0) * std::f32::consts::TAU;
        let root = [0.07 * a.cos(), 0.09, 0.07 * a.sin()];
        locks.push(LockSpec {
            name: format!("lock-{i:02}"),
            guide: vec![
                root,
                [root[0] * 1.15, 0.02, root[2] * 1.15],
                [root[0] * 1.2, -0.10, root[2] * 1.2],
                [root[0] * 1.2, -0.22, root[2] * 1.2],
            ],
            strands: 100,
            curl_turns: 1.5,
            curl_radius_mm: 3.0,
            tint: "hair-main".into(),
        });
    }
    GroomSpec {
        name: "gate-groom".into(),
        locks,
    }
}

#[test]
fn groom_on_factory_head_twin_run_byte_identical() {
    let base = build_base_mesh().unwrap();
    let head = base
        .joints
        .iter()
        .find(|j| j.name == "Head")
        .unwrap()
        .position;
    let anchored = anchor_on_head(&spec(), head);
    let a = build_groom(&anchored).unwrap();
    let b = build_groom(&anchored).unwrap();
    assert_eq!(groom_digest(&a), groom_digest(&b));
    assert_eq!(a, b);
    // Freeze/thaw: the spec is data; a JSON roundtrip rebuilds
    // the identical groom.
    let frozen = serde_json::to_string(&anchored).unwrap();
    let thawed: GroomSpec = serde_json::from_str(&frozen).unwrap();
    let c = build_groom(&thawed).unwrap();
    assert_eq!(groom_digest(&a), groom_digest(&c));
}

#[test]
fn groom_reads_at_class_a_envelope() {
    let base = build_base_mesh().unwrap();
    let head = base.joints.iter().find(|j| j.name == "Head").unwrap().position;
    let groom = build_groom(&anchor_on_head(&spec(), head)).unwrap();
    let report = envelope_check(&groom).unwrap();
    assert!(report.within_class_a);
    assert_eq!(report.strand_count, 1_200);
    assert!((CLASS_A_SEGMENTS_MIN..=CLASS_A_SEGMENTS_MAX).contains(&report.segment_count));
    assert!(report.total_length_m > 100.0, "hair mass: {}", report.total_length_m);
}

#[test]
fn sparse_groom_refused_by_envelope_by_name() {
    let mut sparse = spec();
    for lock in &mut sparse.locks {
        lock.strands = 2;
    }
    let groom = build_groom(&sparse).unwrap();
    let err = envelope_check(&groom).unwrap_err().to_string();
    assert!(err.contains("Class A"), "{err}");
}

#[test]
fn groom_refusals_are_named() {
    let mut bad = spec();
    bad.locks[0].strands = 0;
    assert!(build_groom(&bad).unwrap_err().to_string().contains("strands"));
    let mut bad2 = spec();
    bad2.locks[0].tint = String::new();
    assert!(build_groom(&bad2).unwrap_err().to_string().contains("tint"));
}
