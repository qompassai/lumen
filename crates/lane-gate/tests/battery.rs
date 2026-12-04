//! The abstract parity battery (`vectors.json`, lane-eligibility/1).
//!
//! Every case's expected verdict, denial code, and denial
//! reason are cartone `decide()`'s own outputs (cartone main
//! ce8e70d), verified by the oracle harness at transplant time.
//! Every bundled copy of this crate must pass every case:
//! identical abstract inputs must give identical verdicts in
//! every bundle.

use lane_gate::{decide, ContentClass, Decision, JobKind, RouteEntry, Terms};
use serde::Deserialize;

#[derive(Deserialize)]
struct Battery {
    spec: String,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    route: RouteCase,
    job: JobCase,
    expect: Expect,
}

#[derive(Deserialize)]
struct RouteCase {
    name: String,
    kind: String,
    enabled: bool,
    terms: Vec<String>,
}

#[derive(Deserialize)]
struct JobCase {
    content_class: String,
    kind: String,
}

#[derive(Deserialize)]
struct Expect {
    verdict: String,
    code: Option<String>,
    reason: Option<String>,
}

fn class(text: &str) -> ContentClass {
    ContentClass::parse(text).unwrap_or_else(|| panic!("battery class {text:?} must parse"))
}

fn kind(text: &str) -> JobKind {
    JobKind::parse(text).unwrap_or_else(|| panic!("battery kind {text:?} must parse"))
}

#[test]
fn parity_battery() {
    let battery: Battery =
        serde_json::from_str(include_str!("../vectors.json")).expect("battery parses");
    assert_eq!(battery.spec, "lane-eligibility/1");
    assert!(!battery.cases.is_empty(), "battery must not be empty");
    for case in &battery.cases {
        let route = RouteEntry {
            name: case.route.name.clone(),
            kind: kind(&case.route.kind),
            enabled: case.route.enabled,
            terms: Terms::from_classes(
                &case
                    .route
                    .terms
                    .iter()
                    .map(|t| class(t))
                    .collect::<Vec<_>>(),
            ),
        };
        let got = decide(&route, class(&case.job.content_class), kind(&case.job.kind));
        match (case.expect.verdict.as_str(), &got) {
            ("allow", Decision::Allow) => {}
            ("deny", Decision::Deny { code, reason }) => {
                assert_eq!(
                    Some(*code),
                    case.expect.code.as_deref(),
                    "case {:?}: denial code",
                    case.name
                );
                assert_eq!(
                    Some(reason.as_str()),
                    case.expect.reason.as_deref(),
                    "case {:?}: denial reason",
                    case.name
                );
            }
            (want, got) => {
                panic!("case {:?}: expected {want}, got {got:?}", case.name);
            }
        }
    }
}
