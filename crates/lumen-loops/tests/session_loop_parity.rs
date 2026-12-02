//! Semantic-parity vectors for the lumen session-loop arm.
//!
//! These vectors replay the torogao arm's recorded behaviour
//! (`torogao-loops` F1 tests, read from NTRanch/torogao at
//! a355aec6) step for step: same operation sequence, same
//! numeric expectations at every checkpoint — cash, state
//! level, rapport, phase, variant served. The only differences
//! are the SFW arm's labels (the gaining venue item is
//! `espresso`, the swapped variants are `*_charged`, rapport
//! names the torogao arm's affection map) and the refusal
//! surface (typed `SessionError` codes where the torogao arm
//! returns `false`; each refusal's code is asserted, so the
//! parity is over transitions AND refusal identity).
//!
//! Positive controls ride along, as in the source tests: an
//! unknown job pays nothing, a sold possession does not sell
//! twice, an unknown venue item spends nothing, and an
//! unaffordable order converts nothing.

use lumen_loops::{Loop, LoopTable, Phase};

#[test]
fn parity_earn_liquidate_spend_and_variant_swap() {
    let t = LoopTable::default();
    let mut l = Loop::new();
    // Earn phase: weekday 0 is not a venue day.
    assert_eq!(l.enter_venue(&t).unwrap_err().code(), "venue_closed");
    assert!(l.work(&t, "shift").is_ok());
    assert_eq!(l.cash, 40);
    // Positive control: an unknown job pays nothing.
    assert_eq!(l.work(&t, "lottery").unwrap_err().code(), "unknown_job");
    assert_eq!(l.cash, 40);
    // Liquidation: each possession sells exactly once.
    assert!(l.liquidate(&t, "console").is_ok());
    assert_eq!(l.cash, 100);
    assert_eq!(
        l.liquidate(&t, "console").unwrap_err().code(),
        "already_liquidated",
        "a sold possession must not sell twice"
    );
    assert_eq!(
        l.liquidate(&t, "yacht").unwrap_err().code(),
        "unknown_possession",
        "an unowned possession must not sell"
    );
    assert_eq!(l.cash, 100);
    // Advance to a venue day (weekday 5).
    for _ in 0..5 {
        assert!(l.next_day().is_ok());
    }
    assert!(l.enter_venue(&t).is_ok());
    // Positive control: the earn phase is closed inside the venue.
    assert_eq!(
        l.work(&t, "shift").unwrap_err().code(),
        "wrong_phase",
        "no earning inside the venue sink"
    );
    // Below threshold the base variant serves.
    assert_eq!(l.variant_for(&t, "song_a"), "song_a");
    assert!(l.order(&t, "espresso", "host_a").is_ok());
    assert!(l.order(&t, "espresso", "host_a").is_ok());
    assert_eq!(l.cash, 60);
    assert_eq!(l.state_level, 2);
    assert_eq!(l.rapport.get("host_a"), Some(&2));
    // At threshold the alternate variant swaps in.
    assert_eq!(l.variant_for(&t, "song_a"), "song_a_charged");
    assert_eq!(l.variant_for(&t, "chat_a"), "chat_a_charged");
    // Positive control: an unknown venue item spends nothing.
    assert_eq!(l.order(&t, "gold_watch", "host_a").unwrap_err().code(), "unknown_item");
    assert_eq!(l.cash, 60);
    // Time-box: the session expires at budget and state resets.
    assert!(l.advance_minutes(&t, 120).is_ok());
    assert_eq!(l.phase, Phase::Earn);
    assert_eq!(l.state_level, 0);
    assert_eq!(l.variant_for(&t, "song_a"), "song_a");
}

#[test]
fn parity_unaffordable_order_converts_nothing() {
    let t = LoopTable::default();
    let mut l = Loop::new();
    for _ in 0..5 {
        assert!(l.next_day().is_ok());
    }
    assert!(l.enter_venue(&t).is_ok());
    // Cash is 0: the only sink refuses, and nothing is gained.
    assert_eq!(
        l.order(&t, "soda", "host_a").unwrap_err().code(),
        "insufficient_cash",
        "unaffordable order must not convert"
    );
    assert_eq!(l.cash, 0);
    assert_eq!(l.state_level, 0);
    assert!(l.rapport.get("host_a").is_none());
}

#[test]
fn named_state_is_data_not_framing() {
    // The SFW arm's designed modification: the accumulating
    // state is any named state. A hosting that names it
    // "fatigue" and swaps rehearsal variants runs the identical
    // machine — same numbers, different labels.
    let mut t = LoopTable::default();
    t.state_name = "fatigue".to_string();
    t.variant_swaps.insert(
        "song_a".to_string(),
        "song_a_weary".to_string(),
    );
    assert_eq!(t.state_name, "fatigue");
    let mut l = Loop::new();
    assert!(l.work(&t, "shift").is_ok());
    assert!(l.liquidate(&t, "console").is_ok());
    for _ in 0..5 {
        assert!(l.next_day().is_ok());
    }
    assert!(l.enter_venue(&t).is_ok());
    assert!(l.order(&t, "espresso", "host_a").is_ok());
    assert_eq!(l.variant_for(&t, "song_a"), "song_a");
    assert!(l.order(&t, "espresso", "host_a").is_ok());
    assert_eq!(l.state_level, 2);
    assert_eq!(l.variant_for(&t, "song_a"), "song_a_weary");
    // Voluntary leave performs the same reset as expiry.
    assert!(l.leave_venue().is_ok());
    assert_eq!(l.phase, Phase::Earn);
    assert_eq!(l.state_level, 0);
    // Positive control: leaving twice is a refusal, not a no-op.
    assert_eq!(l.leave_venue().unwrap_err().code(), "wrong_phase");
}

#[test]
fn variant_without_declared_swap_still_serves_base_at_threshold() {
    // The torogao arm's rule: at/above threshold, a base id with
    // no declared alternate still serves the base.
    let t = LoopTable::default();
    let mut l = Loop::new();
    assert!(l.work(&t, "shift").is_ok());
    assert!(l.liquidate(&t, "console").is_ok());
    for _ in 0..5 {
        assert!(l.next_day().is_ok());
    }
    assert!(l.enter_venue(&t).is_ok());
    assert!(l.order(&t, "espresso", "host_a").is_ok());
    assert!(l.order(&t, "espresso", "host_a").is_ok());
    assert_eq!(l.state_level, 2);
    assert_eq!(l.variant_for(&t, "unlisted_id"), "unlisted_id");
}
