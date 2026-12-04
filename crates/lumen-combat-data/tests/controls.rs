//! The planted controls (verifier clause): each gate ships the
//! control that proves the gate can fail / the equivalence can hold.

use combat_data::{compile_attack, parse_attack, parse_lane, serialize_attack};

const KOTAMA: &str = include_str!("fixtures/kotama_lunge.attack.json");
const KOTAMA_LANE: &str = include_str!("fixtures/kotama_lane.clip-events.json");

/// PLANTED CONTROL A (must FAIL, by name): a hit window that opens
/// inside the anticipation phase — hit-detect live during the
/// telegraph — is refused as `WindowStartsInAnticipation`.
#[test]
fn planted_control_a_window_inside_anticipation_fails() {
    let doctored = KOTAMA.replace(
        "\"start_frame\":30,\"end_frame\":48",
        "\"start_frame\":12,\"end_frame\":48",
    );
    assert_ne!(doctored, KOTAMA, "doctoring applied");
    let err = parse_attack(&doctored).expect_err("control A must be refused");
    assert_eq!(err.name(), "WindowStartsInAnticipation");
}

/// Companion refusal: a window running past the end of the active
/// phase is refused as `WindowEndsAfterActive`.
#[test]
fn window_past_active_phase_fails() {
    let doctored = KOTAMA.replace(
        "\"start_frame\":30,\"end_frame\":48",
        "\"start_frame\":30,\"end_frame\":60",
    );
    assert_ne!(doctored, KOTAMA, "doctoring applied");
    let err = parse_attack(&doctored).expect_err("must be refused");
    assert_eq!(err.name(), "WindowEndsAfterActive");
}

/// PLANTED CONTROL B (must PASS, byte-equal): the MEC-3 equivalence.
/// The same attack authored two ways —
/// (1) the Kotama shape: a zero-event clip discipline where the hit
///     window is carried directly on the record, and
/// (2) the Pure Onyx shape: the window authored as clip events
///     (`ToggleHitDetect` on/off on the clip timeline) and compiled —
/// must produce the SAME canonical record, byte for byte.
#[test]
fn planted_control_b_clip_event_and_direct_authoring_agree() {
    // (1) Direct record authoring (the fixture IS the direct shape).
    let direct = parse_attack(KOTAMA).expect("direct record parses");

    // (2) Clip-event authoring: same record with windows stripped,
    // windows supplied only by the event lane.
    let mut base = direct.clone();
    base.hit_windows = Vec::new();
    let lane = parse_lane(KOTAMA_LANE).expect("lane parses");
    let compiled = compile_attack(&base, &lane).expect("lane compiles into the record");

    assert_eq!(compiled, direct, "same record value");
    assert_eq!(
        serialize_attack(&compiled),
        serialize_attack(&direct),
        "byte-equal canonical form"
    );
    assert_eq!(
        serialize_attack(&compiled),
        KOTAMA,
        "byte-equal to the golden fixture"
    );
}
