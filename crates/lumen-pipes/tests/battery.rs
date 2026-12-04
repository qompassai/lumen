//! Gate battery for the graduated pipe tools.
//!
//! Validation half: the ledger of record answers every profile
//! item and cross-checks clean against the tree; the census
//! reproduces the script of record byte-for-byte over both
//! shipped fixture sets; the registry registers, lists, and
//! validates chains.
//!
//! Adversarial half: a planted wrong-provenance ledger entry is
//! CAUGHT by name; an unconfirmed default is refused by
//! decide(); history rewrites are refused; a lane-refused record
//! aborts the census; a stale census is detected after a record
//! changes; an incomplete chain and a hash-mismatched asset are
//! refused; a duplicate registration is refused.

use lumen_pipes::canonical::sha256_hex;
use lumen_pipes::census::{check_stale, run_census};
use lumen_pipes::chains::{validate_chain, Registry};
use lumen_pipes::ledger::{DefaultState, HistoryEntry, Ledger, PROFILE_KEYS};
use lumen_pipes::refusal::PipeRefusal;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn tree_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("tree root resolves")
}

fn ledger_of_record() -> Ledger {
    Ledger::load(&tree_root().join("scripts/pipes/genesis-ledger.json"))
        .expect("the ledger of record loads")
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("lumen-pipes-battery-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

// ---------- ledger: validation ----------

#[test]
fn ledger_answers_every_profile_default() {
    let ledger = ledger_of_record();
    for key in PROFILE_KEYS {
        let answer = ledger.get(key).unwrap_or_else(|e| panic!("{key}: {e}"));
        assert!(!answer.value.is_empty(), "{key} has a value");
        assert_eq!(answer.origin.source, "docs/pipes/PIPES.md", "{key} origin");
        let last = answer.last_change.expect("every entry has history");
        assert!(last.seq >= 1, "{key} last change is recorded");
        // All seven were confirmed as a block in D-832, so the
        // decide()-class reader serves every one.
        ledger
            .decide(key)
            .unwrap_or_else(|e| panic!("decide {key}: {e}"));
    }
}

#[test]
fn ledger_cross_check_passes_on_the_tree() {
    let ledger = ledger_of_record();
    let findings = ledger.cross_check(&tree_root());
    assert!(
        findings.is_empty(),
        "cross-check findings: {:?}",
        findings.iter().map(|f| f.to_string()).collect::<Vec<_>>()
    );
}

#[test]
fn ledger_bytes_are_stable() {
    let path = tree_root().join("scripts/pipes/genesis-ledger.json");
    let on_disk = std::fs::read(&path).expect("ledger file");
    let ledger = ledger_of_record();
    assert_eq!(
        ledger.to_canonical_bytes(),
        on_disk,
        "a load/write cycle reproduces the ledger of record byte-identically"
    );
    assert_eq!(
        ledger.to_canonical_bytes(),
        ledger.to_canonical_bytes(),
        "twin-run determinism"
    );
}

// ---------- ledger: adversarial ----------

#[test]
fn ledger_planted_wrong_provenance_is_caught() {
    let path = tree_root().join("scripts/pipes/genesis-ledger.json");
    let mut value: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    // Plant: the language entry now claims an anchor phrase
    // that occurs nowhere in its named source.
    value["entries"][3]["origin"]["anchor"] =
        Value::String("a phrase that occurs nowhere in the tree".into());
    let planted = Ledger::parse(&value.to_string()).expect("planted ledger parses");
    let findings = planted.cross_check(&tree_root());
    assert!(
        findings.iter().any(|f| matches!(
            f,
            PipeRefusal::ProvenanceUnverified { key, .. } if key == "language"
        )),
        "the planted anchor must be caught by name; findings: {:?}",
        findings.iter().map(|f| f.to_string()).collect::<Vec<_>>()
    );
    // Plant two: a ruling reference that is not a D-number.
    let mut value2: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    value2["entries"][0]["origin"]["ruling_ref"] =
        Value::String("a ruling someone mentioned once".into());
    let planted2 = Ledger::parse(&value2.to_string()).unwrap();
    let findings2 = planted2.cross_check(&tree_root());
    assert!(
        findings2.iter().any(|f| matches!(
            f,
            PipeRefusal::ProvenanceUnverified { key, .. } if key == "platforms"
        )),
        "the planted ruling ref must be caught by name"
    );
}

#[test]
fn ledger_decide_refuses_unconfirmed_default() {
    let text = json!({
        "record": "genesis-ledger/1",
        "lane": "qompass", "origin_lane": "qompass", "content_label": "sfw",
        "profile": "qompass-defaults",
        "entries": [{
            "key": "platforms", "value": "intended channel targets",
            "state": "inherited",
            "origin": {"source": "docs/pipes/PIPES.md",
                       "anchor": "intended channel targets",
                       "ruling_ref": "D-832"},
            "history": [{"seq": 1, "action": "genesis",
                         "new_value": "intended channel targets",
                         "ruling_ref": "D-839"}]
        }]
    })
    .to_string();
    let ledger = Ledger::parse(&text).expect("synthetic ledger parses");
    // The record-keeping face answers; the decide() face refuses.
    assert!(ledger.get("platforms").is_ok());
    assert_eq!(
        ledger.decide("platforms"),
        Err(PipeRefusal::DefaultsUnconfirmed {
            key: "platforms".to_string()
        })
    );
    assert_eq!(
        ledger.decide("no_such_key"),
        Err(PipeRefusal::UnknownDefault {
            key: "no_such_key".to_string()
        })
    );
}

#[test]
fn ledger_history_is_append_only() {
    let mut ledger = ledger_of_record();
    let before = ledger.get("language").unwrap();
    let next_seq = before.last_change.unwrap().seq + 1;
    // A rewrite attempt: wrong seq.
    let err = ledger
        .append(
            "language",
            HistoryEntry {
                seq: next_seq + 5,
                action: "re_rule".into(),
                date: None,
                old_value: None,
                new_value: "French".into(),
                ruling_ref: "D-999".into(),
            },
            DefaultState::ReRuled,
        )
        .unwrap_err();
    assert!(matches!(err, PipeRefusal::HistoryRewrite { .. }), "{err}");
    // A rewrite attempt: right seq, false old_value.
    let err = ledger
        .append(
            "language",
            HistoryEntry {
                seq: next_seq,
                action: "re_rule".into(),
                date: None,
                old_value: Some("Klingon".into()),
                new_value: "French".into(),
                ruling_ref: "D-999".into(),
            },
            DefaultState::ReRuled,
        )
        .unwrap_err();
    assert!(matches!(err, PipeRefusal::HistoryRewrite { .. }), "{err}");
    // A lawful append lands, and the answer moves with it.
    ledger
        .append(
            "language",
            HistoryEntry {
                seq: next_seq,
                action: "re_rule".into(),
                date: None,
                old_value: Some(before.value.clone()),
                new_value: "English, the production rule".into(),
                ruling_ref: "D-999".into(),
            },
            DefaultState::ReRuled,
        )
        .expect("lawful append");
    let after = ledger.get("language").unwrap();
    assert_eq!(after.state, DefaultState::ReRuled);
    assert_eq!(after.last_change.unwrap().seq, next_seq);
}

// ---------- census: validation (parity with the script) ----------

fn census_fixture(dir: &str) -> PathBuf {
    tree_root()
        .join("scripts/pipes/fixtures")
        .join(dir)
        .join("manifest.json")
}

#[test]
fn census_parity_clean_fixture() {
    let outcome = run_census(&census_fixture("canon")).expect("census runs");
    let oracle = std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/census-clean.oracle.json"),
    )
    .unwrap();
    assert_eq!(
        outcome.artifact_bytes(),
        oracle,
        "byte parity with canon_census.py over the clean fixture set"
    );
    assert!(outcome.verified());
    assert_eq!(
        outcome.state_hash(),
        "d09dcebe8c26656c59948848e2eef8d6b05b03ccc71d892ad4addd75665881f8"
    );
    // Twin-run: same state, same bytes.
    let again = run_census(&census_fixture("canon")).unwrap();
    assert_eq!(outcome.artifact_bytes(), again.artifact_bytes());
}

#[test]
fn census_parity_findings_fixture() {
    let outcome = run_census(&census_fixture("canon-findings")).expect("census runs");
    let oracle = std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/census-findings.oracle.json"),
    )
    .unwrap();
    assert_eq!(
        outcome.artifact_bytes(),
        oracle,
        "byte parity with canon_census.py over the findings fixture set"
    );
    assert!(!outcome.verified());
    assert_eq!(
        outcome.refusal_codes,
        vec!["canon_orphan", "sanitization_hit"]
    );
}

// ---------- census: adversarial ----------

#[test]
fn census_lane_refusal_aborts() {
    let dir = temp_dir("lane");
    // A manifest over the shipped adversarial records: the nsfw
    // record must abort the census before any artifact exists.
    for (file, want) in [
        ("nsfw-labelled.record.json", "lane_mismatch"),
        ("unclassified.record.json", "lane_unclassified"),
    ] {
        let src = tree_root()
            .join("scripts/pipes/fixtures/canon/adversarial")
            .join(file);
        std::fs::copy(&src, dir.join(file)).unwrap();
        let manifest = json!({
            "project": "qompass/adversarial",
            "records": [{"id": "qompass/x", "file": file}],
            "declared_pairs": [], "denylist": [], "shippable_fields": []
        });
        std::fs::write(
            dir.join("manifest.json"),
            serde_json::to_string(&manifest).unwrap(),
        )
        .unwrap();
        let err = run_census(&dir.join("manifest.json")).unwrap_err();
        assert_eq!(err.code(), want, "{file}: {err}");
    }
}

#[test]
fn census_staleness_is_detected() {
    let dir = temp_dir("stale");
    let src_dir = tree_root().join("scripts/pipes/fixtures/canon");
    for f in [
        "keeper-of-lamps.record.json",
        "oathwarden.record.json",
        "manifest.json",
    ] {
        std::fs::copy(src_dir.join(f), dir.join(f)).unwrap();
    }
    let outcome = run_census(&dir.join("manifest.json")).unwrap();
    let census_path = dir.join("census.json");
    std::fs::write(&census_path, outcome.artifact_bytes()).unwrap();
    let (state, _, _) = check_stale(&census_path, &dir.join("manifest.json")).unwrap();
    assert_eq!(state, "CURRENT");
    // A canon write after the census makes it stale: append a
    // trailing newline (the record still parses; its bytes —
    // and therefore the state hash — changed).
    let rec = dir.join("keeper-of-lamps.record.json");
    let mut bytes = std::fs::read(&rec).unwrap();
    bytes.push(b'\n');
    std::fs::write(&rec, bytes).unwrap();
    let (state, recorded, current) = check_stale(&census_path, &dir.join("manifest.json")).unwrap();
    assert_eq!(state, "STALE");
    assert_ne!(recorded, current);
}

// ---------- chains: validation + adversarial ----------

fn valid_chain() -> Value {
    let asset = b"fake png bytes for the battery";
    json!({
        "asset_id": "versemend/lamp-icon",
        "game": "versemend",
        "kind": "icon",
        "record_id": "qompass/versemend-keeper-of-lamps",
        "canon_refs": [{"id": "qompass/versemend-keeper-of-lamps",
                        "sha256": "a505cf0d1918ee011fea576c8602de04c950703b67afcc663d0df98a030884ce"}],
        "prompt_pos": "a brass lamp, lit",
        "prompt_neg": "",
        "model": {"filename": "model.safetensors",
                  "sha256": "a505cf0d1918ee011fea576c8602de04c950703b67afcc663d0df98a030884ce",
                  "sampler": "euler", "steps": 20, "cfg": 5.0, "size": "512x512"},
        "conditioning": [],
        "seed": 42,
        "finish_ops": [{"op": "palette_snap"}],
        "sha256": sha256_hex(asset),
        "verdict": {"status": "keeper", "ruling": "Owner item 1, 2026-12-04"}
    })
}

#[test]
fn chain_registers_lists_and_validates() {
    let asset = b"fake png bytes for the battery";
    let mut registry = Registry::empty();
    registry
        .register(valid_chain(), Some(asset))
        .expect("a complete chain with matching bytes registers");
    assert_eq!(
        registry.list(),
        vec![("versemend/lamp-icon".to_string(), "keeper".to_string())]
    );
    assert!(registry.get("versemend/lamp-icon").is_some());
    // The registry document round-trips byte-identically.
    let bytes = registry.to_canonical_bytes();
    let parsed = Registry::parse(std::str::from_utf8(&bytes).unwrap()).unwrap();
    assert_eq!(parsed.to_canonical_bytes(), bytes, "twin-run determinism");
}

#[test]
fn chain_refusals_are_typed_and_pre_mutation() {
    let asset = b"fake png bytes for the battery";
    // Incomplete: drop prompt_pos.
    let mut incomplete = valid_chain();
    incomplete.as_object_mut().unwrap().remove("prompt_pos");
    let err = validate_chain(&incomplete, None).unwrap_err();
    assert!(matches!(err, PipeRefusal::ChainIncomplete { .. }), "{err}");
    assert!(err.to_string().contains("prompt_pos"), "{err}");
    // Hash mismatch: the asset bytes are not the recorded bytes.
    let err = validate_chain(&valid_chain(), Some(b"different bytes")).unwrap_err();
    assert!(
        matches!(err, PipeRefusal::ChainHashMismatch { .. }),
        "{err}"
    );
    // Keeper without a ruling source.
    let mut unruled = valid_chain();
    unruled["verdict"] = json!({"status": "keeper"});
    let err = validate_chain(&unruled, Some(asset)).unwrap_err();
    assert!(matches!(err, PipeRefusal::ChainIncomplete { .. }), "{err}");
    // Duplicate registration is refused and changes nothing.
    let mut registry = Registry::empty();
    registry.register(valid_chain(), Some(asset)).unwrap();
    let before = registry.to_canonical_bytes();
    let err = registry.register(valid_chain(), Some(asset)).unwrap_err();
    assert!(
        matches!(err, PipeRefusal::ChainAlreadyRegistered { .. }),
        "{err}"
    );
    assert_eq!(registry.to_canonical_bytes(), before, "pre-mutation");
}

#[test]
fn registry_bytes_do_not_depend_on_registration_order() {
    let mut a = Registry::empty();
    let mut b = Registry::empty();
    let mut second = valid_chain();
    second["asset_id"] = Value::String("niflheim/warden-icon".into());
    a.register(valid_chain(), None).unwrap();
    a.register(second.clone(), None).unwrap();
    b.register(second, None).unwrap();
    b.register(valid_chain(), None).unwrap();
    assert_eq!(a.to_canonical_bytes(), b.to_canonical_bytes());
}
