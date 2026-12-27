//! The G-L2 proof: one complete specimen VN, played end to
//! end on the host through the player — three endings by
//! three scripted plays, a save/load play that changes its
//! ending at the load, twin-run byte-identity, and replay of
//! every run's op-log reproducing its chain head. Half the
//! cases are adversarial: named refusals for out-of-turn
//! commands, off-anchor saves, and foreign envelopes.

use lumen_lvn_player::LvnGame;
use lumen_lvn_player::play::{PlayError, run_script};
use lumen_runtime::Session;

const SPECIMEN: &str = include_str!("fixtures/lantern_ferry.lvn");
const PLAY_A: &str = include_str!("fixtures/play_ending_a.txt");
const PLAY_B: &str = include_str!("fixtures/play_ending_b.txt");
const PLAY_C: &str = include_str!("fixtures/play_ending_c.txt");
const PLAY_SAVE_LOAD: &str = include_str!("fixtures/play_save_load.txt");

fn game() -> LvnGame {
    LvnGame::compile(&[("lantern_ferry.lvn", SPECIMEN)]).expect("specimen compiles")
}

fn run(script: &str) -> (String, Session<LvnGame>) {
    let mut session = Session::new(game());
    let commands: Vec<&str> = script.lines().collect();
    let transcript = run_script(&mut session, &commands).expect("play succeeds");
    (transcript, session)
}

fn run_with_savefile(script: &str, savefile: &std::path::Path) -> String {
    let text = script.replace("SAVEFILE", &savefile.to_string_lossy());
    let mut session = Session::new(game());
    let commands: Vec<&str> = text.lines().collect();
    run_script(&mut session, &commands).expect("save/load play succeeds")
}

#[test]
fn ending_a_reached_and_ends() {
    let (transcript, _) = run(PLAY_A);
    assert!(transcript.contains("ENDING A"), "{transcript}");
    assert!(transcript.contains(">> wait: ended"), "{transcript}");
    // The bell anchor is inside the nosave region: no save
    // point is offered there.
    assert!(!transcript.contains(">> save-point: bell"), "{transcript}");
    assert!(
        transcript.contains(">> save-point: harbour"),
        "{transcript}"
    );
}

#[test]
fn ending_b_reached_and_ends() {
    let (transcript, _) = run(PLAY_B);
    assert!(transcript.contains("ENDING B"), "{transcript}");
    assert!(transcript.contains(">> wait: ended"), "{transcript}");
    // The fog branch leaves the lantern unlit.
    assert!(
        transcript.contains("No lantern. Keep close to the rail"),
        "{transcript}"
    );
}

#[test]
fn ending_c_reached_and_ends() {
    let (transcript, _) = run(PLAY_C);
    assert!(transcript.contains("ENDING C"), "{transcript}");
    assert!(transcript.contains(">> wait: ended"), "{transcript}");
}

#[test]
fn the_three_endings_are_three_different_runs() {
    let (a, _) = run(PLAY_A);
    let (b, _) = run(PLAY_B);
    let (c, _) = run(PLAY_C);
    assert_ne!(a, b);
    assert_ne!(a, c);
    assert_ne!(b, c);
}

#[test]
fn twin_runs_are_byte_identical() {
    for script in [PLAY_A, PLAY_B, PLAY_C] {
        let (one, _) = run(script);
        let (two, _) = run(script);
        assert_eq!(one, two);
    }
}

#[test]
fn replay_reproduces_every_runs_chain_head() {
    for script in [PLAY_A, PLAY_B, PLAY_C] {
        let (_, session) = run(script);
        let replayed = Session::replay(game(), session.ops()).expect("replay runs");
        assert_eq!(session.head(), replayed.head());
    }
}

#[test]
fn save_then_load_changes_the_ending() {
    let dir = std::env::temp_dir().join(format!("lvn-player-save-load-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let savefile = dir.join("harbour.lumen-save");
    let transcript = run_with_savefile(PLAY_SAVE_LOAD, &savefile);
    assert!(transcript.contains(">> saved"), "{transcript}");
    assert!(transcript.contains(">> loaded"), "{transcript}");
    // Pre-load the lantern was bought; post-load the fog
    // branch runs instead and the run ends at ending B.
    assert!(transcript.contains("A lantern, then."), "{transcript}");
    assert!(transcript.contains("ENDING B"), "{transcript}");
    assert!(!transcript.contains("ENDING A"), "{transcript}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn backlog_records_the_read_history() {
    let mut session = Session::new(game());
    let transcript = run_script(&mut session, &["advance", "advance", "backlog", "quit"]).unwrap();
    assert!(transcript.contains("-- backlog --"), "{transcript}");
    assert!(
        transcript.contains("The harbour was the colour of wet slate."),
        "{transcript}"
    );
}

#[test]
fn advance_into_a_menu_is_refused_by_name() {
    let mut session = Session::new(game());
    let err = run_script(
        &mut session,
        &["advance", "advance", "advance", "advance", "advance"],
    )
    .unwrap_err();
    assert!(
        err.refusal().starts_with("InputMismatch"),
        "{}",
        err.refusal()
    );
}

#[test]
fn save_away_from_an_anchor_is_refused_by_name() {
    let dir = std::env::temp_dir().join(format!("lvn-player-mid-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let savefile = dir.join("mid.lumen-save");
    let mut session = Session::new(game());
    let script = format!("advance\nsave {}", savefile.to_string_lossy());
    let commands: Vec<&str> = script.lines().collect();
    let err = run_script(&mut session, &commands).unwrap_err();
    assert!(
        err.refusal().starts_with("SaveNotAtAnchor"),
        "{}",
        err.refusal()
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_tampered_envelope_is_refused_by_name() {
    let dir = std::env::temp_dir().join(format!("lvn-player-tamper-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let savefile = dir.join("harbour.lumen-save");
    let text = run_with_savefile(PLAY_SAVE_LOAD, &savefile);
    assert!(text.contains(">> saved"));
    // Rewrite the envelope's build binding; the load must
    // refuse BuildMismatch, not land anywhere.
    let saved = std::fs::read_to_string(&savefile).unwrap();
    let tampered = saved.replacen("\"build\":\"", "\"build\":\"x", 1);
    assert_ne!(saved, tampered);
    std::fs::write(&savefile, &tampered).unwrap();
    let mut session = Session::new(game());
    let script = format!("load {}", savefile.to_string_lossy());
    let commands: Vec<&str> = script.lines().collect();
    let err = run_script(&mut session, &commands).unwrap_err();
    assert!(
        matches!(err, PlayError::Host(ref e) if e.name() == "BuildMismatch"),
        "{}",
        err.refusal()
    );
    std::fs::remove_dir_all(&dir).ok();
}
