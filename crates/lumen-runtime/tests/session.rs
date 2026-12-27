//! Host contract tests against a stub game: half validation
//! (determinism, envelope round-trip, replay), half
//! adversarial (named refusals, bounds).

use lumen_runtime::{Frame, Game, HostError, Input, MAX_OPS, Session, Waiting};

/// A minimal deterministic game: a counter. Advance adds 1,
/// Choose(n) adds n+1. It rests at a save point whenever the
/// count is even.
struct Counter {
    count: u64,
}

impl Counter {
    fn new() -> Counter {
        Counter { count: 0 }
    }
}

impl Game for Counter {
    fn build_hash(&self) -> &str {
        "stub-build-0000"
    }

    fn step(&mut self, input: Input) -> Result<Frame, HostError> {
        match input {
            Input::Advance => self.count += 1,
            Input::Choose(n) => self.count += u64::from(n) + 1,
        }
        Ok(Frame {
            lines: vec![format!("count: {}", self.count)],
            waiting: Waiting::Advance,
            save_point: self.count.is_multiple_of(2).then(|| "even".to_string()),
        })
    }

    fn save(&self) -> Result<String, HostError> {
        if !self.count.is_multiple_of(2) {
            return Err(HostError::Game("SaveNotAtAnchor: odd count".into()));
        }
        Ok(self.count.to_string())
    }

    fn restore(&mut self, payload: &str) -> Result<(), HostError> {
        self.count = payload
            .parse()
            .map_err(|_| HostError::Game("MalformedDocument: bad counter payload".into()))?;
        Ok(())
    }
}

/// A game whose frames exceed the line bound.
struct Loud;

impl Game for Loud {
    fn build_hash(&self) -> &str {
        "loud-build"
    }

    fn step(&mut self, _input: Input) -> Result<Frame, HostError> {
        Ok(Frame {
            lines: vec!["x".to_string(); lumen_runtime::MAX_FRAME_LINES + 1],
            waiting: Waiting::Advance,
            save_point: None,
        })
    }

    fn save(&self) -> Result<String, HostError> {
        Ok("0".into())
    }

    fn restore(&mut self, _payload: &str) -> Result<(), HostError> {
        Ok(())
    }
}

const SCRIPT: &[Input] = &[
    Input::Advance,
    Input::Choose(2),
    Input::Advance,
    Input::Advance,
    Input::Choose(0),
];

#[test]
fn twin_sessions_chain_identically() {
    let mut a = Session::new(Counter::new());
    let mut b = Session::new(Counter::new());
    for &input in SCRIPT {
        assert_eq!(a.step(input).unwrap(), b.step(input).unwrap());
    }
    assert_eq!(a.head(), b.head());
}

#[test]
fn replay_reproduces_the_live_head() {
    let mut live = Session::new(Counter::new());
    for &input in SCRIPT {
        live.step(input).unwrap();
    }
    let replayed = Session::replay(Counter::new(), SCRIPT).unwrap();
    assert_eq!(live.head(), replayed.head());
    assert_eq!(live.op_count(), replayed.op_count());
}

#[test]
fn envelope_round_trip_continues_the_chain() {
    let mut live = Session::new(Counter::new());
    live.step(Input::Advance).unwrap();
    live.step(Input::Advance).unwrap(); // count 2: a save point
    let envelope = live.save_envelope().unwrap();

    let mut restored = Session::new(Counter::new());
    restored.restore_envelope(&envelope).unwrap();
    assert_eq!(restored.head(), live.head());
    assert_eq!(restored.op_count(), live.op_count());

    // Both sessions continue identically from the envelope.
    for &input in SCRIPT {
        assert_eq!(live.step(input).unwrap(), restored.step(input).unwrap());
    }
    assert_eq!(live.head(), restored.head());
}

#[test]
fn envelope_refuses_a_foreign_build() {
    let mut session = Session::new(Counter::new());
    session.step(Input::Advance).unwrap();
    session.step(Input::Advance).unwrap();
    let envelope = session.save_envelope().unwrap();
    let foreign = envelope.replace("stub-build-0000", "someone-elses-build");
    let err = session.restore_envelope(&foreign).unwrap_err();
    assert_eq!(err.name(), "BuildMismatch");
}

#[test]
fn envelope_refuses_an_unknown_format() {
    let mut session = Session::new(Counter::new());
    let err = session
        .restore_envelope("{\"format\":\"lumen-save/2\",\"build\":\"stub-build-0000\"}")
        .unwrap_err();
    assert_eq!(err.name(), "UnsupportedFormat");
}

#[test]
fn envelope_refuses_malformed_documents() {
    let mut session = Session::new(Counter::new());
    assert_eq!(
        session.restore_envelope("not json").unwrap_err().name(),
        "MalformedEnvelope"
    );
    assert_eq!(
        session
            .restore_envelope("{\"format\":\"lumen-save/1\",\"build\":\"stub-build-0000\"}")
            .unwrap_err()
            .name(),
        "MalformedEnvelope"
    );
}

#[test]
fn save_off_a_save_point_refuses_through_the_game() {
    let mut session = Session::new(Counter::new());
    session.step(Input::Advance).unwrap(); // count 1: no save point
    let err = session.save_envelope().unwrap_err();
    assert!(matches!(err, HostError::Game(ref t) if t.starts_with("SaveNotAtAnchor")));
}

#[test]
fn op_log_bound_refuses_via_a_restored_count() {
    // An envelope carrying the maximum op count restores
    // fine; the next step refuses OpLogFull without a million
    // steps of setup.
    let mut session = Session::new(Counter::new());
    session.step(Input::Advance).unwrap();
    session.step(Input::Advance).unwrap();
    let envelope = session.save_envelope().unwrap();
    let maxed = envelope.replace("\"ops\":2", &format!("\"ops\":{MAX_OPS}"));
    assert_ne!(envelope, maxed);
    let mut restored = Session::new(Counter::new());
    restored.restore_envelope(&maxed).unwrap();
    assert_eq!(
        restored.step(Input::Advance).unwrap_err(),
        HostError::OpLogFull
    );
}

#[test]
fn oversize_frames_are_refused_and_unrecorded() {
    let mut session = Session::new(Loud);
    assert_eq!(
        session.step(Input::Advance).unwrap_err(),
        HostError::FrameTooLarge
    );
    assert_eq!(session.op_count(), 0);
}
