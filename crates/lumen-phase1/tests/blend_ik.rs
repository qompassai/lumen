//! Blending + IK battery (D-1397): double-compile
//! byte-identical, continuity metric bounded at transition
//! boundaries, IK against known geometry.
use lumen_phase1::blend::{BlendSpec, CONTINUITY_MAX_STEP_MILLI};
use lumen_phase1::ik::{ChainConstraint, TwoBoneConstraint, dist, solve_chain, solve_two_bone};

fn multi() -> BlendSpec {
    let text = std::fs::read_to_string("tests/fixtures/blend-multi.json").unwrap();
    BlendSpec::parse(&text).unwrap()
}

#[test]
fn double_compile_byte_identical_multi_clip_multi_track() {
    let spec = multi();
    let a = spec.compile().unwrap();
    let b = spec.compile().unwrap();
    assert_eq!(a.canonical_bytes(), b.canonical_bytes());
    assert_eq!(a.hash(), b.hash());
    // Reparse from text and compile again: still identical.
    let c = multi().compile().unwrap();
    assert_eq!(a.hash(), c.hash());
    assert!(a.channels.contains_key("root.x"));
    assert!(a.channels.contains_key("arm.l"));
    assert!(a.channels.contains_key("head.y"));
    assert_eq!(a.ik.len(), 2);
}

#[test]
fn continuity_at_transition_boundaries_is_bounded() {
    let frozen = multi().compile().unwrap();
    assert!(
        frozen.boundary_max_step_milli <= CONTINUITY_MAX_STEP_MILLI,
        "boundary step {} exceeds named threshold {CONTINUITY_MAX_STEP_MILLI}",
        frozen.boundary_max_step_milli
    );
}

#[test]
fn blend_refusals_are_named() {
    let mut s = multi();
    s.tracks[0].clip = "nope".into();
    assert_eq!(s.validate().unwrap_err().code, "BlendUnknownClip");
    let mut s = multi();
    s.tracks[0].weight[0].v_milli = 1001;
    assert_eq!(s.validate().unwrap_err().code, "BlendWeightOutOfRange");
}

#[test]
fn two_bone_reaches_target_within_epsilon() {
    let c = TwoBoneConstraint {
        root: [0.0, 0.0, 0.0],
        len_a: 1.0,
        len_b: 1.0,
        target: [1.0, 1.0, 0.0],
        pole: [0.0, 0.0, 1.0],
    };
    let s = solve_two_bone(&c);
    assert!(
        dist(s.end, c.target) < 1e-9,
        "end {:?} vs target {:?}",
        s.end,
        c.target
    );
    assert!((dist(s.mid, c.root) - 1.0).abs() < 1e-9);
    assert!((dist(s.end, s.mid) - 1.0).abs() < 1e-9);
    assert!(s.residual < 1e-12);
    // Deterministic: solving again is bit-identical.
    assert_eq!(s, solve_two_bone(&c));
    // Unreachable target: clamped to the reachable sphere, residual honest.
    let mut c2 = c;
    c2.target = [3.0, 0.0, 0.0];
    let s2 = solve_two_bone(&c2);
    assert!((dist(s2.end, c2.root) - 2.0).abs() < 1e-9);
    assert!((s2.residual - 1.0).abs() < 1e-9);
}

#[test]
fn chain_converges_deterministically() {
    let c = ChainConstraint {
        base: [0.0, 0.0, 0.0],
        positions: vec![
            [0.0, 0.0, 0.0],
            [0.5, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.5, 0.0, 0.0],
        ],
        lengths: vec![0.5, 0.5, 0.5],
        target: [1.0, 1.0, 0.0],
    };
    let a = solve_chain(&c);
    let b = solve_chain(&c);
    assert_eq!(a, b, "fixed-iteration CCD is deterministic");
    assert!(
        dist(a[a.len() - 1], c.target) < 0.05,
        "end {:?} near target",
        a[a.len() - 1]
    );
    for w in a.windows(2) {
        assert!(
            (dist(w[0], w[1]) - 0.5).abs() < 1e-9,
            "segment lengths preserved"
        );
    }
    assert_eq!(a[0], c.base);
}
