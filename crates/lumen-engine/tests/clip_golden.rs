//! Golden gates for lumen's `torogao-motion-clip/2`
//! implementation (M1). The goldens are authored fresh on the
//! SFW side (a neutral mannequin; no torogao fixture crosses
//! the Bloch wall). Each golden pins three ways: freeze the
//! source and reproduce the committed frozen document byte
//! for byte; canonicalise the frozen document and reproduce
//! the committed canonical form; re-hash the canonical form
//! independently and compare against the freeze block.
//!
//! The malformed set (adversarial half) refuses with the
//! format's typed codes.
//!
//! Cross-check harness: when the environment variable
//! `TOROGAO_CLIP_CHECK` names a built torogao
//! `motion-clip-check` binary, `crosscheck_against_torogao`
//! feeds every golden and malformed document to BOTH
//! validators and asserts agreement on accept/refuse, refusal
//! code, canonical bytes, and freeze hash. Without the
//! variable the test skips with a printed notice (the
//! recorded manual gate covers the run; see the U1 record).

use std::path::PathBuf;
use std::process::Command;

use lumen_engine::canonical::{sha256_hex, to_canonical_json};
use lumen_engine::clip::{canonical_bytes, freeze_document, freeze_hash, validate_clip};
use serde_json::Value;

/// The compiler stamp the lumen goldens were frozen with.
const GOLDEN_COMPILER: &str = "lumen-engine clip u1 (2026-11-29)";
/// The band class the lumen goldens were frozen under.
const GOLDEN_BAND: &str = "tier2-1e-6";

fn golden_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

fn read_text(path: &PathBuf) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// Golden files end with exactly one trailing newline; the
/// canonical text itself carries none.
fn trimmed(text: &str) -> &str {
    text.strip_suffix('\n').unwrap_or(text)
}

const GOLDENS: [&str; 3] = ["minimal", "pose", "loop-hold"];

/// Regenerates the committed frozen/canonical files from the
/// sources. Runs only with LUMEN_WRITE_GOLDEN=1; the normal
/// gate compares against the committed files.
#[test]
fn write_goldens_when_asked() {
    if std::env::var("LUMEN_WRITE_GOLDEN").ok().as_deref() != Some("1") {
        return;
    }
    for stem in GOLDENS {
        let source_text = read_text(&golden_dir().join(format!("{stem}.source.json")));
        let source: Value = serde_json::from_str(trimmed(&source_text)).expect("source parses");
        let frozen = freeze_document(&source, GOLDEN_COMPILER, GOLDEN_BAND)
            .unwrap_or_else(|e| panic!("golden {stem} freezes: {e}"));
        std::fs::write(
            golden_dir().join(format!("{stem}.clip.json")),
            format!("{}\n", to_canonical_json(&frozen)),
        )
        .expect("write frozen");
        std::fs::write(
            golden_dir().join(format!("{stem}.canonical.json")),
            format!("{}\n", canonical_bytes(&frozen)),
        )
        .expect("write canonical");
    }
}

#[test]
fn goldens_freeze_byte_for_byte() {
    for stem in GOLDENS {
        let source_text = read_text(&golden_dir().join(format!("{stem}.source.json")));
        let source: Value = serde_json::from_str(trimmed(&source_text)).expect("source parses");
        let frozen = freeze_document(&source, GOLDEN_COMPILER, GOLDEN_BAND)
            .unwrap_or_else(|e| panic!("golden {stem} freezes: {e}"));
        let committed = read_text(&golden_dir().join(format!("{stem}.clip.json")));
        assert_eq!(
            to_canonical_json(&frozen),
            trimmed(&committed),
            "golden {stem}: freezing the source reproduces the committed document"
        );
    }
}

#[test]
fn goldens_canonical_forms_and_hashes() {
    for stem in GOLDENS {
        let clip_text = read_text(&golden_dir().join(format!("{stem}.clip.json")));
        let doc: Value = serde_json::from_str(trimmed(&clip_text)).expect("golden parses");
        let canonical_text = read_text(&golden_dir().join(format!("{stem}.canonical.json")));
        assert_eq!(
            canonical_bytes(&doc),
            trimmed(&canonical_text),
            "golden {stem}: canonical form matches the committed file"
        );
        let recorded = doc["freeze"]["sha256"].as_str().expect("freeze hash");
        assert_eq!(
            sha256_hex(trimmed(&canonical_text).as_bytes()),
            recorded,
            "golden {stem}: SHA-256 of the canonical file is the freeze hash"
        );
        assert_eq!(freeze_hash(&doc), recorded, "golden {stem}: freeze hash");
        let report = validate_clip(trimmed(&clip_text).as_bytes())
            .unwrap_or_else(|e| panic!("golden {stem} validates: {e}"));
        assert_eq!(report.freeze_sha256.as_deref(), Some(recorded));
        // Canonical input reproduces byte-for-byte.
        let reparsed: Value =
            serde_json::from_str(&canonical_bytes(&doc)).expect("canonical parses");
        assert_eq!(canonical_bytes(&reparsed), canonical_bytes(&doc));
    }
}

#[test]
fn loop_golden_carries_its_loop_range() {
    let text = read_text(&golden_dir().join("loop-hold.clip.json"));
    let report = validate_clip(trimmed(&text).as_bytes()).expect("loop golden validates");
    assert_eq!(report.loop_range, Some((0, 48)));
}

/// The deliberately malformed set: (stem, expected code).
const MALFORMED: [(&str, &str); 10] = [
    ("float-frame", "TG-CLIP-FLOAT-FRAME"),
    ("frame-order", "TG-CLIP-FRAME-ORDER"),
    ("stray-tangent", "TG-CLIP-TANGENT-STRAY"),
    ("missing-tangent", "TG-CLIP-TANGENT-MISSING"),
    ("zero-quaternion", "TG-CLIP-ZERO-QUATERNION"),
    ("rate-float", "TG-CLIP-RATE"),
    ("undeclared-uniform", "TG-CLIP-UNDECLARED-UNIFORM"),
    ("wallclock-uniform", "TG-CLIP-WALLCLOCK-UNIFORM"),
    ("unresolved-tangent", "TG-CLIP-UNRESOLVED-TANGENT"),
    ("freeze-mismatch", "TG-CLIP-FREEZE-MISMATCH"),
];

#[test]
fn malformed_documents_refuse_with_their_typed_codes() {
    for (stem, code) in MALFORMED {
        let text = read_text(&golden_dir().join(format!("malformed/{stem}.json")));
        match validate_clip(trimmed(&text).as_bytes()) {
            Ok(report) => panic!("malformed {stem} validated as {report:?}, expected {code}"),
            Err(error) => assert_eq!(
                error.code(),
                code,
                "malformed {stem}: expected {code}, got {} ({error})",
                error.code()
            ),
        }
    }
}

#[test]
fn oversize_and_non_json_documents_refuse() {
    let big = vec![b' '; lumen_engine::clip::DOCUMENT_BYTES_MAX + 1];
    assert_eq!(
        validate_clip(&big).expect_err("oversize refuses").code(),
        "TG-CLIP-TOO-LARGE"
    );
    assert_eq!(
        validate_clip(b"this is not json")
            .expect_err("non-json refuses")
            .code(),
        "TG-CLIP-NOT-JSON"
    );
}

// ---------------------------------------------------------------------
// Cross-check harness vs torogao's validator
// ---------------------------------------------------------------------

fn torogao_check(args: &[&str]) -> (bool, String) {
    let binary = std::env::var("TOROGAO_CLIP_CHECK").expect("checked by caller");
    let output = Command::new(binary)
        .args(args)
        .output()
        .expect("run torogao motion-clip-check");
    let mut text = String::from_utf8_lossy(&output.stdout).to_string();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    (output.status.success(), text)
}

#[test]
fn crosscheck_against_torogao() {
    if std::env::var("TOROGAO_CLIP_CHECK").is_err() {
        eprintln!(
            "crosscheck_against_torogao: SKIPPED (TOROGAO_CLIP_CHECK unset); \
             the recorded manual gate covers this run"
        );
        return;
    }
    let mut compared = 0usize;
    for stem in GOLDENS {
        let path = golden_dir().join(format!("{stem}.clip.json"));
        let path_str = path.to_string_lossy().to_string();
        let bytes = std::fs::read(&path).expect("read golden");
        let mine = validate_clip(trimmed(std::str::from_utf8(&bytes).expect("utf8")).as_bytes())
            .unwrap_or_else(|e| panic!("lumen validates {stem}: {e}"));
        let (ok, out) = torogao_check(&[&path_str]);
        assert!(ok, "torogao accepts golden {stem}: {out}");
        let torogao_hash = out
            .split("freeze=")
            .nth(1)
            .map(|s| s.trim().to_string())
            .expect("torogao prints a freeze hash");
        assert_eq!(
            torogao_hash,
            mine.freeze_sha256.expect("frozen"),
            "golden {stem}: freeze hash agreement"
        );
        assert_eq!(torogao_hash, mine.computed_sha256);
        let (ok, canonical_out) = torogao_check(&["--canonical", &path_str]);
        assert!(ok, "torogao canonicalises {stem}: {canonical_out}");
        let doc: Value = serde_json::from_slice(&bytes).expect("parses");
        assert_eq!(
            canonical_out.trim_end_matches('\n'),
            canonical_bytes(&doc),
            "golden {stem}: canonical byte agreement"
        );
        compared += 1;
    }
    for (stem, code) in MALFORMED {
        let path = golden_dir().join(format!("malformed/{stem}.json"));
        let path_str = path.to_string_lossy().to_string();
        let (ok, out) = torogao_check(&[&path_str]);
        assert!(!ok, "torogao refuses malformed {stem}: {out}");
        assert!(
            out.contains(code),
            "malformed {stem}: torogao code {code} in its output: {out}"
        );
        compared += 1;
    }
    eprintln!("crosscheck_against_torogao: {compared} documents compared, all agree");
}
