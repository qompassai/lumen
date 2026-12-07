//! Verdict-pack golden suite — the shared-surface gate for the
//! visual-evaluator bundles.
//!
//! The same fixture bytes and the same golden pack bytes are
//! committed in every tree that bundles the evaluator core
//! (torogao-land's `visual-evaluator-core`, lumen's
//! `lumen-veval`). Each bundle must reproduce the golden
//! `verdict-pack/1` documents byte-for-byte from the fixture
//! `eval-input/1` documents, so drift between the bundles —
//! or between a bundle and the crate of record
//! (`~/workspace/visual-evaluator-20261207/core/`, from which
//! the goldens were minted) — fails a gate instead of shipping.
//!
//! Fixtures: the two banked Pell 3D weight-leak cases from the
//! evaluator programme's corpus (RELIABILITY-CORPUS.md), a
//! full-coverage control that passes all 11 checks, and a
//! planted-bad control that fails all 11 by name.

use lumen_veval::json;
use lumen_veval::{evaluate, verdict_pack};
use std::path::PathBuf;

const FIXTURES: [&str; 4] = [
    "control-good",
    "pell3d-weightleak-cured",
    "pell3d-weightleak-uncured",
    "planted-bad",
];

fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests")
}

fn pack_for(name: &str) -> String {
    let input_path = fixture_dir().join("fixtures").join(format!("{name}.json"));
    let text = std::fs::read_to_string(&input_path)
        .unwrap_or_else(|e| panic!("read {}: {e}", input_path.display()));
    let input = json::parse(&text).expect("fixture parses");
    assert_eq!(
        input.get("format").and_then(json::Json::as_str),
        Some("eval-input/1"),
        "{name}: fixture must be an eval-input/1 document"
    );
    let results = evaluate(&input);
    assert_eq!(results.len(), 11, "{name}: the v1 check set is 11 checks");
    format!("{}\n", json::to_canonical(&verdict_pack(&input, &results)))
}

#[test]
fn verdict_packs_match_the_golden_bytes() {
    for name in FIXTURES {
        let golden_path = fixture_dir()
            .join("golden")
            .join(format!("{name}.pack.json"));
        let golden = std::fs::read_to_string(&golden_path)
            .unwrap_or_else(|e| panic!("read {}: {e}", golden_path.display()));
        assert_eq!(
            pack_for(name),
            golden,
            "{name}: this bundle's verdict pack drifted from the golden bytes"
        );
    }
}

#[test]
fn control_good_passes_and_planted_bad_fails_every_check() {
    // The summaries are part of the golden bytes above; this
    // test states the intent in verdict terms so a failure
    // names the semantics, not only the bytes.
    use lumen_veval::Verdict;
    for (name, want) in [
        ("control-good", Verdict::Pass),
        ("planted-bad", Verdict::Fail),
    ] {
        let input_path = fixture_dir().join("fixtures").join(format!("{name}.json"));
        let text = std::fs::read_to_string(&input_path).expect("read fixture");
        let input = json::parse(&text).expect("fixture parses");
        let results = evaluate(&input);
        assert!(
            results.iter().all(|r| r.verdict == want),
            "{name}: every check must be {want:?}, got {results:?}"
        );
    }
}
