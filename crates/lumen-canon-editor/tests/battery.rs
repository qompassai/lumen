//! The canon editor gate battery (command-stack standard
//! section 5 + dual-usability parity):
//!
//! - a record built entirely by hand through commands saves,
//!   and its bytes are byte-identical to the same record
//!   authored as data (parity, proven mechanically);
//! - execute/undo/redo round-trips over every command class,
//!   composite undo as a single step, stack-viewer read-back;
//! - the negative control: a planted invalid band is refused
//!   by the editor's own save path, naming the validator's
//!   issue — while the same record without the plant saves
//!   (the positive control rides in the same test);
//! - the proportion + register gate passes in-band
//!   measurements and refuses drift by name;
//! - the keeper chain's append-only discipline holds through
//!   the editor's command path;
//! - the executed stack serializes and reads back as data.

use std::collections::BTreeMap;

use canon_record::gate::Measurements;
use canon_record::model::{
    Anchor, AuthorityRef, CanonRecord, ChainEntry, ChainParams, CheckMethod, ContentLabel,
    Invariant, Lane, PaletteColour, ProportionBand,
};
use canon_record::{GateVerdict, Refusal};
use lumen_canon_editor::{Command, Document, Stack};
use lumen_editor_core::Command as _;

fn sha() -> String {
    "a".repeat(64)
}

fn anchor() -> Anchor {
    Anchor {
        role: "primary".to_string(),
        handle: "artifact://example/anchor.png".to_string(),
        sha256: sha(),
        adopted_by: "Owner".to_string(),
        adopted_at: "2026-12-01T00:00:00-08:00".to_string(),
        decision_ref: "D-test".to_string(),
    }
}

fn band(metric: &str, target: f64, tolerance: f64) -> ProportionBand {
    ProportionBand {
        metric: metric.to_string(),
        target,
        tolerance,
        method: "test measurement".to_string(),
        cap: None,
        floor_only: false,
    }
}

/// Builds a complete, valid record by hand commands alone,
/// starting from the blank document. Returns the document
/// and its stack.
fn build_record_by_hand() -> (Document, Stack, Vec<Command>) {
    let mut doc = Document::empty();
    let mut stack = Stack::new();
    let mut executed: Vec<Command> = Vec::new();
    let mut run = |doc: &mut Document, command: Command| {
        executed.push(command.clone());
        stack.execute(doc, command).expect("command applies");
    };
    run(
        &mut doc,
        Command::SetId {
            before: "qompass/unnamed".to_string(),
            after: "qompass/testling".to_string(),
        },
    );
    run(
        &mut doc,
        Command::SetContentLabel {
            before: None,
            after: Some(ContentLabel::Sfw),
        },
    );
    run(
        &mut doc,
        Command::AddInvariant {
            invariant: Invariant {
                name: "dot-nose".to_string(),
                fact: "Nose is a dot only.".to_string(),
                check: CheckMethod::EyeOnly,
            },
        },
    );
    run(&mut doc, Command::AddAnchor { anchor: anchor() });
    run(
        &mut doc,
        Command::AddProportionBand {
            band: band("face_ratio", 0.86, 0.12),
        },
    );
    run(
        &mut doc,
        Command::AddRegisterBand {
            band: band("ink_colour_distance", 0.05, 0.02),
        },
    );
    run(
        &mut doc,
        Command::AddPaletteColour {
            colour: PaletteColour {
                role: "ink".to_string(),
                hex: "#160804".to_string(),
                tolerance: 0.05,
            },
        },
    );
    run(
        &mut doc,
        Command::AddRenderingMarker {
            marker: "flat cel".to_string(),
            index: 0,
        },
    );
    run(
        &mut doc,
        Command::AddAuthorityRef {
            refr: AuthorityRef {
                handle: "artifact://example/authority.png".to_string(),
                sha256: sha(),
                note: None,
            },
        },
    );
    run(
        &mut doc,
        Command::AppendChainEntry {
            entry: ChainEntry {
                artifact: "artifact://example/anchor.png".to_string(),
                sha256: sha(),
                backend: "test backend".to_string(),
                params: ChainParams::default(),
                snapshot_id: None,
                record_version: 1,
                gate_verdict_ref: None,
                adopted: true,
            },
        },
    );
    (doc, stack, executed)
}

/// The same record authored as data, independently of the
/// editor — a literal record value written out field by
/// field, never touching the command path. The parity twin.
fn build_record_as_data() -> CanonRecord {
    CanonRecord {
        format: "canon-record/1".to_string(),
        id: "qompass/testling".to_string(),
        version: 1,
        origin_lane: Lane::Qompass,
        content_label: Some(ContentLabel::Sfw),
        identity_invariants: vec![Invariant {
            name: "dot-nose".to_string(),
            fact: "Nose is a dot only.".to_string(),
            check: CheckMethod::EyeOnly,
        }],
        anchors: vec![anchor()],
        style_fingerprint: canon_record::model::StyleFingerprint {
            proportion_bands: vec![band("face_ratio", 0.86, 0.12)],
            register_bands: vec![band("ink_colour_distance", 0.05, 0.02)],
            rendering_markers: vec!["flat cel".to_string()],
            palette: vec![PaletteColour {
                role: "ink".to_string(),
                hex: "#160804".to_string(),
                tolerance: 0.05,
            }],
        },
        authority_refs: vec![AuthorityRef {
            handle: "artifact://example/authority.png".to_string(),
            sha256: sha(),
            note: None,
        }],
        keeper_chain: vec![ChainEntry {
            artifact: "artifact://example/anchor.png".to_string(),
            sha256: sha(),
            backend: "test backend".to_string(),
            params: ChainParams::default(),
            snapshot_id: None,
            record_version: 1,
            gate_verdict_ref: None,
            adopted: true,
        }],
    }
}

#[test]
fn hand_built_record_saves_and_matches_data_authored_bytes() {
    let (doc, _stack, _executed) = build_record_by_hand();
    assert!(doc.validate().is_empty(), "issues: {:?}", doc.validate());
    let saved = doc.save_json().expect("valid record saves");

    // Parse-back semantic equality.
    let reparsed = Document::from_json(&saved).expect("saved record parses back");
    assert_eq!(reparsed.record(), doc.record());

    // Byte parity with the data-authored twin: the hand
    // build and the literal data build are the same record
    // value, and serializing that value through serde
    // directly produces the editor's save bytes exactly.
    let twin = build_record_as_data();
    assert_eq!(doc.record(), &twin);
    let mut twin_text = serde_json::to_string_pretty(&twin).expect("twin serializes");
    twin_text.push('\n');
    assert_eq!(saved, twin_text);

    // The handle pin is stable across a save/parse cycle.
    let pin = doc.save_sha256().expect("pin computes");
    assert_eq!(pin, canon_record::sha256_hex(saved.as_bytes()));
    assert_eq!(pin.len(), 64);
}

#[test]
fn undo_redo_round_trip_restores_every_state() {
    let (mut doc, mut stack, _executed) = build_record_by_hand();
    let final_record = doc.record().clone();
    let steps = stack.len();
    assert!(steps >= 10, "the scripted build used {steps} commands");

    // Undo everything: the document returns to the blank
    // record it started from.
    for _ in 0..steps {
        assert!(stack.undo(&mut doc).expect("undo applies"));
    }
    assert_eq!(doc.record(), Document::empty().record());
    assert!(!stack.undo(&mut doc).expect("empty undo is a no-op"));

    // Redo everything: the final state reproduces exactly.
    for _ in 0..steps {
        assert!(stack.redo(&mut doc).expect("redo applies"));
    }
    assert_eq!(doc.record(), &final_record);
    assert!(!stack.redo(&mut doc).expect("empty redo is a no-op"));

    // Stack viewer read-back: names in order, cursor at end.
    let entries = stack.view();
    let cursor = entries.iter().filter(|entry| entry.applied).count();
    let names: Vec<String> = entries.iter().map(|entry| entry.name.clone()).collect();
    assert_eq!(cursor, steps);
    assert_eq!(names.len(), steps);
    assert_eq!(names[0], "set-id");
    assert_eq!(names[steps - 1], "append-chain-entry");
}

#[test]
fn composite_undoes_as_one_step() {
    let mut doc = Document::empty();
    let mut stack = Stack::new();
    let before = doc.record().clone();
    stack
        .execute(
            &mut doc,
            Command::Composite {
                label: "seed identity".to_string(),
                commands: vec![
                    Command::SetId {
                        before: "qompass/unnamed".to_string(),
                        after: "qompass/composite".to_string(),
                    },
                    Command::AddAnchor { anchor: anchor() },
                ],
            },
        )
        .expect("composite applies");
    assert_eq!(stack.len(), 1);
    assert_ne!(doc.record(), &before);
    assert!(stack.undo(&mut doc).expect("composite undoes"));
    assert_eq!(doc.record(), &before);
}

#[test]
fn planted_invalid_band_is_refused_by_the_save_path() {
    let (mut doc, mut stack, _executed) = build_record_by_hand();
    // Positive control: the un-planted record saves.
    assert!(doc.save_json().is_ok());

    // Plant a band whose tolerance is out of band for the
    // format itself (tolerance must be finite and > 0).
    let plant = Command::replace_proportion_band(
        &doc,
        "face_ratio",
        ProportionBand {
            tolerance: -0.5,
            ..band("face_ratio", 0.86, 0.12)
        },
    )
    .expect("builder captures the band");
    stack.execute(&mut doc, plant).expect("WIP may be invalid");
    let err = doc.save_json().expect_err("save must refuse the plant");
    assert_eq!(err.code(), "canon_invalid");
    assert!(
        err.to_string().contains("tolerance"),
        "refusal names the defect: {err}"
    );

    // Undo the plant: the record saves again.
    assert!(stack.undo(&mut doc).expect("plant undoes"));
    assert!(doc.save_json().is_ok());
}

#[test]
fn gate_passes_in_band_and_refuses_drift_by_name() {
    let (doc, _stack, _executed) = build_record_by_hand();
    let mut measured = BTreeMap::new();
    measured.insert("face_ratio".to_string(), 0.90);
    measured.insert("ink_colour_distance".to_string(), 0.05);
    let verdict = doc.gate(&Measurements {
        measurements: measured,
        source: None,
    });
    assert_eq!(verdict, GateVerdict::Pass);

    let mut drifted = BTreeMap::new();
    drifted.insert("face_ratio".to_string(), 1.40);
    drifted.insert("ink_colour_distance".to_string(), 0.05);
    let verdict = doc.gate(&Measurements {
        measurements: drifted,
        source: None,
    });
    let GateVerdict::Refused(Refusal::DriftDetected { failures }) = verdict else {
        panic!("expected a drift refusal, got {verdict:?}");
    };
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].metric, "face_ratio");
}

#[test]
fn chain_append_discipline_holds_through_commands() {
    let mut doc = Document::empty();
    let mut stack = Stack::new();
    let entry = |record_version: u64, sha256: String| ChainEntry {
        artifact: "artifact://example/keeper.png".to_string(),
        sha256,
        backend: "test backend".to_string(),
        params: ChainParams::default(),
        snapshot_id: None,
        record_version,
        gate_verdict_ref: None,
        adopted: false,
    };
    // Version skew refuses at execute time.
    let err = stack
        .execute(
            &mut doc,
            Command::AppendChainEntry {
                entry: entry(7, sha()),
            },
        )
        .expect_err("skewed entry refuses");
    assert_eq!(err.code(), "chain_version_skew");
    // A malformed hash refuses at execute time.
    let err = stack
        .execute(
            &mut doc,
            Command::AppendChainEntry {
                entry: entry(1, "not-a-hash".to_string()),
            },
        )
        .expect_err("bad-hash entry refuses");
    assert_eq!(err.code(), "chain_bad_hash");
    assert!(doc.record().keeper_chain.is_empty());
    // A well-formed entry appends, and undo removes exactly it.
    stack
        .execute(
            &mut doc,
            Command::AppendChainEntry {
                entry: entry(1, sha()),
            },
        )
        .expect("well-formed entry appends");
    assert_eq!(doc.record().keeper_chain.len(), 1);
    assert!(stack.undo(&mut doc).expect("append undoes"));
    assert!(doc.record().keeper_chain.is_empty());
}

#[test]
fn refused_commands_change_nothing() {
    let (mut doc, mut stack, _executed) = build_record_by_hand();
    let before = doc.record().clone();
    let dup = stack.execute(
        &mut doc,
        Command::AddInvariant {
            invariant: Invariant {
                name: "dot-nose".to_string(),
                fact: "Duplicate.".to_string(),
                check: CheckMethod::EyeOnly,
            },
        },
    );
    assert_eq!(dup.expect_err("duplicate refuses").code(), "duplicate_name");
    let missing = Command::remove_invariant(&doc, "no-such-invariant");
    assert_eq!(
        missing.expect_err("missing refuses").code(),
        "missing_invariant"
    );
    assert_eq!(doc.record(), &before);
    assert_eq!(stack.len(), 10);
}

#[test]
fn executed_stack_serializes_and_reads_back() {
    let (_doc, stack, executed) = build_record_by_hand();
    let text = serde_json::to_string(&executed).expect("commands serialize");
    let back: Vec<Command> = serde_json::from_str(&text).expect("commands read back");
    assert_eq!(back.len(), stack.len());
    assert_eq!(back, executed);
    let names: Vec<String> = back.iter().map(|command| command.name()).collect();
    let view_names: Vec<String> = stack
        .view()
        .iter()
        .map(|entry| entry.name.clone())
        .collect();
    assert_eq!(names, view_names);
}

#[test]
fn opal_fixture_loads_validates_and_saves() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../lumen-canon/fixtures/opal-record.json"
    );
    let text = std::fs::read_to_string(path).expect("fixture reads");
    let doc = Document::from_json(&text).expect("fixture parses");
    assert!(
        doc.validate().is_empty(),
        "fixture validates: {:?}",
        doc.validate()
    );
    let saved = doc.save_json().expect("fixture saves through the editor");
    let reparsed = Document::from_json(&saved).expect("saved fixture parses back");
    assert_eq!(reparsed.record(), doc.record());
    // The fixture's own lane discipline: an ntranch record
    // stays ntranch through the editor untouched.
    assert_eq!(doc.record().origin_lane, Lane::Ntranch);
    assert_eq!(doc.record().effective_label(), ContentLabel::Nsfw);
}
