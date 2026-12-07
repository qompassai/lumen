//! lane-gate — the generation-route lane-eligibility gate,
//! `lane-eligibility/1` (see `SPEC.md` in this crate).
//!
//! A pure `decide()` over (route, content class, job kind): a
//! route's eligibility comes from the route's own terms — a
//! hosted route whose terms bar adult content is SFW-only — and
//! is enforced here, by the route table, never by prompt
//! wording. `decide()` is pure: no I/O, no state, so every path
//! is unit-testable and the same verdict is reached by every
//! caller.
//!
//! The semantics are cartone's, extracted under the Owner's
//! 2026-12-03 retirement-and-transplant ruling: check order,
//! denial codes, and reason formats are cartone's, and the
//! parity battery in `vectors.json` (cartone's own outputs, via
//! the oracle harness) must pass in every bundled copy.
//!
//! MECHANISM ONLY: this crate holds no route table. Each engine
//! bundles the crate with its own table, on its own side.

use serde::{Deserialize, Serialize};

/// The content class of a job, declared by the caller at submit
/// time. (Cartone's `Lane`.)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ContentClass {
    Sfw,
    Nsfw,
}

impl ContentClass {
    /// Parse the wire form (`"sfw"` / `"nsfw"`). Anything else is
    /// not a class; there is no default.
    pub fn parse(text: &str) -> Option<ContentClass> {
        match text {
            "sfw" => Some(ContentClass::Sfw),
            "nsfw" => Some(ContentClass::Nsfw),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            ContentClass::Sfw => "sfw",
            ContentClass::Nsfw => "nsfw",
        }
    }
}

/// What a job asks a route to make.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobKind {
    Image,
    Video,
    Tts,
}

impl JobKind {
    /// Parse the wire form (`"image"` / `"video"` / `"tts"`).
    pub fn parse(text: &str) -> Option<JobKind> {
        match text {
            "image" => Some(JobKind::Image),
            "video" => Some(JobKind::Video),
            "tts" => Some(JobKind::Tts),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            JobKind::Image => "image",
            JobKind::Video => "video",
            JobKind::Tts => "tts",
        }
    }
}

/// A route's terms class: the ordered set of content classes
/// the route's own terms permit. Order is the declaration
/// order; it is observable only in the `lane_not_eligible`
/// reason's eligible list, which names the classes in this
/// order — as cartone's did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Terms {
    classes: Vec<ContentClass>,
}

impl Terms {
    /// Both classes: a local route with no terms bar.
    pub fn local() -> Terms {
        Terms {
            classes: vec![ContentClass::Sfw, ContentClass::Nsfw],
        }
    }

    /// SFW only: the route's terms bar adult content.
    pub fn sfw_only() -> Terms {
        Terms {
            classes: vec![ContentClass::Sfw],
        }
    }

    /// NSFW only.
    pub fn nsfw_only() -> Terms {
        Terms {
            classes: vec![ContentClass::Nsfw],
        }
    }

    /// An explicit class set, in declaration order. An empty
    /// set is representable here so that table validation can
    /// refuse it by name; `decide()` on such a route denies
    /// every class on lane grounds.
    pub fn from_classes(classes: &[ContentClass]) -> Terms {
        Terms {
            classes: classes.to_vec(),
        }
    }

    /// The permitted classes, in declaration order.
    pub fn classes(&self) -> &[ContentClass] {
        &self.classes
    }

    /// True when the terms permit `class`.
    pub fn permits(&self, class: ContentClass) -> bool {
        self.classes.contains(&class)
    }
}

/// One generation route, as the gate sees it. Execution state
/// (command templates, costs, timeouts) is the owning engine's
/// business, not the gate's, and is not modelled here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteEntry {
    /// The route's identity in its engine's table.
    pub name: String,
    /// The job kind this route serves.
    pub kind: JobKind,
    /// Whether the route accepts jobs at all.
    pub enabled: bool,
    /// The route's terms class.
    pub terms: Terms,
}

/// The gate's verdict. A denial always names its rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Deny { code: &'static str, reason: String },
}

/// Decide whether a job of content class `class` and kind
/// `kind` may run on `route`.
///
/// Check order is part of the contract: a kind mismatch is
/// named first (the route cannot make that at all), then lane
/// eligibility (the route's terms bar this class — the
/// security fact a caller most needs), then enablement (the
/// route is configured off).
pub fn decide(route: &RouteEntry, class: ContentClass, kind: JobKind) -> Decision {
    if route.kind != kind {
        return Decision::Deny {
            code: "kind_mismatch",
            reason: format!(
                "route {:?} serves {:?} jobs, not {:?}",
                route.name,
                route.kind.as_str(),
                kind.as_str()
            ),
        };
    }
    if !route.terms.permits(class) {
        return Decision::Deny {
            code: "lane_not_eligible",
            reason: format!(
                "route {:?} is not eligible for the {} lane (eligible: {})",
                route.name,
                class.as_str(),
                route
                    .terms
                    .classes()
                    .iter()
                    .map(ContentClass::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        };
    }
    if !route.enabled {
        return Decision::Deny {
            code: "route_disabled",
            reason: format!("route {:?} is disabled until it is configured", route.name),
        };
    }
    Decision::Allow
}

/// A validated route table: an engine's own routes, on its own
/// side. Validation is fail-closed — a malformed table refuses
/// to build, naming the offending route.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteTable {
    entries: Vec<RouteEntry>,
}

/// Route-table validation failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableError(pub String);

impl std::fmt::Display for TableError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for TableError {}

impl RouteTable {
    /// Build a table, refusing an empty or duplicate route
    /// name, or a route whose terms declare no permitted class
    /// (such a route could never be decided honestly).
    pub fn new(entries: Vec<RouteEntry>) -> Result<RouteTable, TableError> {
        let mut names: Vec<&str> = Vec::new();
        for entry in &entries {
            if entry.name.is_empty() {
                return Err(TableError("route name must not be empty".to_string()));
            }
            if names.contains(&entry.name.as_str()) {
                return Err(TableError(format!("duplicate route name {:?}", entry.name)));
            }
            names.push(entry.name.as_str());
            if entry.terms.classes().is_empty() {
                return Err(TableError(format!(
                    "route {:?} declares no eligible lanes",
                    entry.name
                )));
            }
        }
        Ok(RouteTable { entries })
    }

    /// Look up one route by name.
    pub fn get(&self, name: &str) -> Option<&RouteEntry> {
        self.entries.iter().find(|e| e.name == name)
    }

    /// All routes, in table order.
    pub fn all(&self) -> &[RouteEntry] {
        &self.entries
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, kind: JobKind, enabled: bool, terms: Terms) -> RouteEntry {
        RouteEntry {
            name: name.to_string(),
            kind,
            enabled,
            terms,
        }
    }

    // ---------- validation (allowed paths) ----------

    #[test]
    fn local_routes_allow_both_classes() {
        let wai = entry("wai", JobKind::Image, true, Terms::local());
        assert_eq!(
            decide(&wai, ContentClass::Sfw, JobKind::Image),
            Decision::Allow
        );
        assert_eq!(
            decide(&wai, ContentClass::Nsfw, JobKind::Image),
            Decision::Allow
        );
    }

    // ---------- adversarial (denied paths) ----------

    #[test]
    fn nsfw_is_denied_on_an_sfw_only_route() {
        // The planted control: terms bar adult content, so the
        // table says SFW-only and the gate enforces it — even
        // though the route is also disabled, the lane fact is
        // the one named.
        let runway = entry("runway", JobKind::Video, false, Terms::sfw_only());
        match decide(&runway, ContentClass::Nsfw, JobKind::Video) {
            Decision::Deny { code, reason } => {
                assert_eq!(code, "lane_not_eligible");
                assert!(reason.contains("nsfw"), "{reason}");
            }
            Decision::Allow => panic!("nsfw on an sfw-only route must be denied"),
        }
    }

    #[test]
    fn disabled_route_denies_even_an_eligible_class() {
        let fal = entry("fal", JobKind::Image, false, Terms::sfw_only());
        match decide(&fal, ContentClass::Sfw, JobKind::Image) {
            Decision::Deny { code, .. } => assert_eq!(code, "route_disabled"),
            Decision::Allow => panic!("a disabled route must deny"),
        }
    }

    #[test]
    fn kind_mismatch_denies_on_any_route() {
        let wai = entry("wai", JobKind::Image, true, Terms::local());
        match decide(&wai, ContentClass::Sfw, JobKind::Video) {
            Decision::Deny { code, .. } => assert_eq!(code, "kind_mismatch"),
            Decision::Allow => panic!("an image route must not take video jobs"),
        }
        // Kind is checked before lane and enablement.
        let runway = entry("runway", JobKind::Video, false, Terms::sfw_only());
        match decide(&runway, ContentClass::Nsfw, JobKind::Tts) {
            Decision::Deny { code, .. } => assert_eq!(code, "kind_mismatch"),
            Decision::Allow => panic!("kind mismatch must win"),
        }
    }

    #[test]
    fn unparseable_classes_and_kinds_do_not_exist() {
        assert_eq!(ContentClass::parse("SFW"), None);
        assert_eq!(ContentClass::parse("adult"), None);
        assert_eq!(ContentClass::parse(""), None);
        assert_eq!(JobKind::parse("hologram"), None);
        assert_eq!(JobKind::parse(""), None);
    }

    #[test]
    fn malformed_tables_are_refused() {
        let dup = vec![
            entry("wai", JobKind::Image, true, Terms::local()),
            entry("wai", JobKind::Image, true, Terms::local()),
        ];
        assert!(RouteTable::new(dup).is_err());
        let no_terms = vec![entry("x", JobKind::Image, true, Terms::from_classes(&[]))];
        assert!(RouteTable::new(no_terms).is_err());
        let empty_name = vec![entry("", JobKind::Image, true, Terms::local())];
        assert!(RouteTable::new(empty_name).is_err());
    }
}
