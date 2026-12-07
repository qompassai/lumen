//! Gate tests for `lumen_text_table` (`text-table/1`).
//!
//! `ok_*` tests are validation; `adv_*` tests are adversarial;
//! `control_*` tests are the planted controls of record for this
//! lane. Every string in this file is a synthetic fixture invented
//! for this crate (M-09 ruling terms: lumen-side strings are
//! authored lumen-side).

use lumen_text_table::{TextError, TextTable};

/// The fixture table: three languages (en default, fr, sv), three
/// main rows, one named sub-table. `menu.quit` deliberately has an
/// empty fr cell and no sv cell — the fallback control's ground.
const FIXTURE: &str = "{\"default_language\":\"en\",\"format\":\"text-table/1\",\"languages\":[\"en\",\"fr\",\"sv\"],\"rows\":[{\"cells\":{\"en\":\"Start\",\"fr\":\"Commencer\",\"sv\":\"Starta\"},\"key\":\"menu.start\"},{\"cells\":{\"en\":\"Quit\",\"fr\":\"\"},\"key\":\"menu.quit\"},{\"cells\":{\"en\":\"The lantern is lit.\",\"fr\":\"La lanterne est allumée.\"},\"key\":\"hint.lantern\"}],\"sub_tables\":[{\"rows\":[{\"cells\":{\"en\":\"Harbour\",\"fr\":\"Port\"},\"key\":\"sign.harbour\"}],\"sub_table_id\":\"signs\"}],\"table_id\":\"lantern_demo_text\"}\n";

fn parse_fixture() -> TextTable {
    TextTable::parse(FIXTURE).expect("fixture parses")
}

fn refused(input: &str) -> TextError {
    TextTable::parse(input).expect_err("input must be refused")
}

#[test]
fn ok_parse_roundtrip_byte_identical() {
    let table = parse_fixture();
    let canonical = table.to_canonical().expect("serialise");
    assert_eq!(canonical, FIXTURE);
}

#[test]
fn ok_lookup_direct_cell() {
    let table = parse_fixture();
    let lookup = table.lookup("menu.start", "fr").expect("lookup");
    assert_eq!(lookup.text, "Commencer");
    assert_eq!(lookup.language_used, "fr");
    assert!(!lookup.fell_back);
}

#[test]
fn ok_lookup_default_language() {
    let table = parse_fixture();
    let lookup = table.lookup("hint.lantern", "en").expect("lookup");
    assert_eq!(lookup.text, "The lantern is lit.");
    assert_eq!(lookup.language_used, "en");
    assert!(!lookup.fell_back);
}

#[test]
fn ok_lookup_in_sub_table() {
    let table = parse_fixture();
    let lookup = table.lookup_in("signs", "sign.harbour", "fr").expect("lookup");
    assert_eq!(lookup.text, "Port");
    assert_eq!(lookup.language_used, "fr");
    assert!(!lookup.fell_back);
}

/// PLANTED CONTROL (fallback): a lookup over an absent language
/// cell returns exactly the contract's pinned result — the
/// default-language text, `language_used` naming the default, and
/// `fell_back` set, proving the fallback path ran. The empty-cell
/// case must behave identically to the absent-cell case.
#[test]
fn control_fallback_over_absent_and_empty_cells() {
    let table = parse_fixture();
    // Absent cell: menu.quit has no sv cell at all.
    let absent = table.lookup("menu.quit", "sv").expect("lookup");
    assert_eq!(absent.text, "Quit");
    assert_eq!(absent.language_used, "en");
    assert!(absent.fell_back);
    // Empty cell: menu.quit has an fr cell whose text is "".
    let empty = table.lookup("menu.quit", "fr").expect("lookup");
    assert_eq!(empty.text, "Quit");
    assert_eq!(empty.language_used, "en");
    assert!(empty.fell_back);
    // Sub-table fallback follows the same pinned rule.
    let sub = table.lookup_in("signs", "sign.harbour", "sv").expect("lookup");
    assert_eq!(sub.text, "Harbour");
    assert_eq!(sub.language_used, "en");
    assert!(sub.fell_back);
}

#[test]
fn ok_coverage_reports_missing_keys_by_name() {
    let table = parse_fixture();
    let coverage = table.coverage();
    assert_eq!(coverage.len(), 2);
    assert_eq!(coverage[0].language, "fr");
    assert_eq!(coverage[0].missing_keys, vec!["menu.quit".to_string()]);
    assert_eq!(coverage[1].language, "sv");
    assert_eq!(
        coverage[1].missing_keys,
        vec!["hint.lantern".to_string(), "menu.quit".to_string()]
    );
    let sub = table.coverage_in("signs").expect("coverage");
    assert_eq!(sub[1].language, "sv");
    assert_eq!(sub[1].missing_keys, vec!["sign.harbour".to_string()]);
}

/// PLANTED CONTROL (duplicate key): a second row re-using a key in
/// the same scope is refused by name.
#[test]
fn adv_duplicate_key_refused() {
    let bad = FIXTURE.replace(
        "{\"cells\":{\"en\":\"Quit\"",
        "{\"cells\":{\"en\":\"Start again\"},\"key\":\"menu.start\"},{\"cells\":{\"en\":\"Quit\"",
    );
    let err = refused(&bad);
    assert_eq!(err.code(), "LT-DUPLICATE-KEY");
    assert!(err.to_string().contains("menu.start"), "{err}");
}

/// PLANTED CONTROL (column structure): a cell for a language that
/// is not a declared column violates the table's column structure
/// and is refused by name.
#[test]
fn adv_unknown_language_cell_refused() {
    let bad = FIXTURE.replace(
        "\"en\":\"Start\",\"fr\":\"Commencer\"",
        "\"de\":\"Beginnen\",\"en\":\"Start\",\"fr\":\"Commencer\"",
    );
    let err = refused(&bad);
    assert_eq!(err.code(), "LT-UNKNOWN-LANGUAGE-CELL");
    assert!(err.to_string().contains("menu.start"), "{err}");
    assert!(err.to_string().contains("\"de\""), "{err}");
}

#[test]
fn adv_default_cell_empty_refused() {
    let bad = FIXTURE.replace("\"en\":\"Start\"", "\"en\":\"\"");
    let err = refused(&bad);
    assert_eq!(err.code(), "LT-DEFAULT-CELL-EMPTY");
    assert!(err.to_string().contains("menu.start"), "{err}");
}

#[test]
fn adv_duplicate_language_refused() {
    let bad = FIXTURE.replace("[\"en\",\"fr\",\"sv\"]", "[\"en\",\"en\",\"fr\",\"sv\"]");
    let err = refused(&bad);
    assert_eq!(err.code(), "LT-DUPLICATE-LANGUAGE");
}

#[test]
fn adv_default_not_declared_refused() {
    let bad = FIXTURE.replace("\"default_language\":\"en\"", "\"default_language\":\"de\"");
    let err = refused(&bad);
    assert_eq!(err.code(), "LT-DEFAULT-NOT-DECLARED");
}

#[test]
fn adv_noncanonical_refused() {
    let value: serde_json::Value = serde_json::from_str(FIXTURE).expect("json");
    let pretty = serde_json::to_string_pretty(&value).expect("pretty");
    let err = refused(&pretty);
    assert_eq!(err.code(), "LT-NON-CANONICAL");
}

#[test]
fn adv_unknown_key_refused() {
    let table = parse_fixture();
    let err = table.lookup("menu.nonexistent", "en").expect_err("refused");
    assert_eq!(err.code(), "LT-UNKNOWN-KEY");
}

#[test]
fn adv_unknown_language_lookup_refused() {
    let table = parse_fixture();
    let err = table.lookup("menu.start", "de").expect_err("refused");
    assert_eq!(err.code(), "LT-UNKNOWN-LANGUAGE");
}

#[test]
fn adv_unknown_sub_table_refused() {
    let table = parse_fixture();
    let err = table.lookup_in("nope", "sign.harbour", "en").expect_err("refused");
    assert_eq!(err.code(), "LT-UNKNOWN-SUBTABLE");
}

/// Twin-run determinism: two parses of the same bytes produce
/// byte-identical canonical serialisations, identical lookups, and
/// identical coverage reports.
#[test]
fn ok_twin_run_determinism() {
    let a = parse_fixture();
    let b = parse_fixture();
    assert_eq!(a.to_canonical().unwrap(), b.to_canonical().unwrap());
    for (key, language) in [
        ("menu.start", "en"),
        ("menu.start", "fr"),
        ("menu.quit", "sv"),
        ("hint.lantern", "fr"),
    ] {
        assert_eq!(a.lookup(key, language).unwrap(), b.lookup(key, language).unwrap());
    }
    assert_eq!(a.coverage(), b.coverage());
    assert_eq!(
        serde_json::to_string(&a.coverage()).unwrap(),
        serde_json::to_string(&b.coverage()).unwrap()
    );
}
