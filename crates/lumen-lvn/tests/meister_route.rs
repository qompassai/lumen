//! G-L3 route proof: a real meister emission plays in lumen.
//!
//! The fixture `fixtures/meister_slice.lvn` is byte-for-byte
//! the output of meister's `lumen-lvn/1` emitter
//! (`meister_emit`) on its own branching-dialogue test
//! project — project "First Light", dialogue `gate-words`
//! (meister src/store/tests.rs `branching_dialogue`): a
//! warden line with an effect and a two-way menu, a
//! flag-guarded line, and a closing line. Fixture sha256:
//! 15e75f64bea878089c6860cca3459917eb37989353ce0dc4bcb10a75b89ec7b4.
//!
//! This test freezes that emission with lumen-lvn's own
//! compiler and plays it with the evaluator — the
//! spec-defined host consumption form (LVN SPEC §5.4). The
//! G-L1 host / G-L2 player had not landed when this proof was
//! cut; the route's lumen end is proven at the frozen
//! document + evaluator, and the account records that
//! dependency.

use lumen_lvn::{Evaluator, Event, Input, Value, compile_sources};

const FIXTURE: &str = include_str!("fixtures/meister_slice.lvn");

fn play(inputs: &[Input]) -> (Evaluator, Vec<Event>) {
    let frozen = compile_sources(&[("meister_slice.lvn", FIXTURE)]).unwrap();
    let mut ev = Evaluator::new(&frozen).unwrap();
    let mut events = Vec::new();
    for input in inputs {
        events.push(ev.next_event(*input).unwrap());
    }
    (ev, events)
}

fn text(event: &Event) -> (&str, &str) {
    match event {
        Event::Text { speaker, text, .. } => (speaker.as_deref().unwrap_or(""), text.as_str()),
        other => panic!("expected Text, got {other:?}"),
    }
}

#[test]
fn meister_slice_plays_the_gate_path() {
    let (ev, events) = play(&[
        Input::Advance, // Anchor(gate-words)
        Input::Advance, // warden: State your errand.
        Input::Advance, // Choices
        Input::Choose(0),
        Input::Advance, // warden: Then go.
        Input::Advance, // Ended
    ]);
    assert!(matches!(&events[0], Event::Anchor { label } if label == "gate_words_open"));
    assert_eq!(text(&events[1]), ("warden", "State your errand."));
    match &events[2] {
        Event::Choices { options, .. } => {
            assert_eq!(options, &["Ask about the gate", "Leave"]);
        }
        other => panic!("expected Choices, got {other:?}"),
    }
    // Choose(0) jumps into the guarded block; the effect on
    // the opening line set the flag, so the guard passes.
    assert_eq!(text(&events[3]), ("warden", "It opens for the proven."));
    assert_eq!(text(&events[4]), ("warden", "Then go."));
    assert!(matches!(events[5], Event::Ended));
    assert_eq!(ev.var("f.met_warden"), Some(&Value::Bool(true)));
}

#[test]
fn meister_slice_plays_the_leave_path() {
    let (_ev, events) = play(&[
        Input::Advance, // Anchor(gate-words)
        Input::Advance, // warden: State your errand.
        Input::Advance, // Choices
        Input::Choose(1),
        Input::Advance, // Ended
    ]);
    assert_eq!(text(&events[3]), ("warden", "Then go."));
    assert!(matches!(events[4], Event::Ended));
}

#[test]
fn meister_slice_saves_and_restores_at_the_anchor() {
    let frozen = compile_sources(&[("meister_slice.lvn", FIXTURE)]).unwrap();
    let mut ev = Evaluator::new(&frozen).unwrap();
    assert_eq!(ev.at_anchor().as_deref(), Some("gate_words_open"));
    let save = ev.save().unwrap();

    let script = [
        Input::Advance,
        Input::Advance,
        Input::Advance,
        Input::Choose(0),
        Input::Advance,
        Input::Advance,
    ];
    let mut tail_a = Vec::new();
    for input in script {
        tail_a.push(format!("{:?}", ev.next_event(input).unwrap()));
    }

    let mut restored = Evaluator::new(&frozen).unwrap();
    restored.restore(&save).unwrap();
    // The restored evaluator rests on the anchor and reports
    // it once before continuing.
    let re_anchor = restored.next_event(Input::Advance).unwrap();
    assert!(matches!(re_anchor, Event::Anchor { .. }));
    let mut tail_b = vec![format!("{re_anchor:?}")];
    for input in script.iter().skip(1) {
        tail_b.push(format!("{:?}", restored.next_event(*input).unwrap()));
    }
    assert_eq!(tail_a, tail_b);
}

#[test]
fn meister_slice_twin_runs_are_identical() {
    let script = [
        Input::Advance,
        Input::Advance,
        Input::Advance,
        Input::Choose(0),
        Input::Advance,
        Input::Advance,
    ];
    let transcript = |inputs: &[Input]| -> u64 {
        let (_ev, events) = play(inputs);
        let mut hash: u64 = 0xcbf29ce484222325;
        for event in &events {
            for byte in format!("{event:?}").bytes() {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(0x100000001b3);
            }
        }
        hash
    };
    assert_eq!(transcript(&script), transcript(&script));
}
