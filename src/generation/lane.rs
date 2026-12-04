//! The generation lane's lane-eligibility gate —
//! `lane-eligibility/1`, cartone's `decide()` transplanted
//! (Owner ruling 2026-12-03: cartone retires; the eligibility
//! control lives in the engines, each with its own table).
//!
//! The mechanism is the bundled `lane-gate` crate; this module
//! is lumen's table and the service-facing entry point. A
//! generation request that declares a content class — the
//! request's `lane` field: `"sfw"` | `"nsfw"`, the *content
//! class*, not the models roster's lane filter — is checked
//! before any model is selected or the engine is touched. A
//! denial is the service's own `argument_invalid` refusal
//! carrying the gate's code and reason verbatim, so the stable
//! error-code set in [`super::error`] is unchanged. An
//! undeclared request runs under the service's own custody,
//! exactly as before the transplant (the caller-contract
//! divergence recorded in the spec: cartone required a
//! declared lane of every caller; the engines gate every
//! declared lane unconditionally).
//!
//! The table, from the lane's surface of record:
//!
//! - `lumen_txt2img` / `lumen_img2img` — the lane's two live
//!   routes: local image generation under SFW terms. Lumen is
//!   the estate's SFW engine; an NSFW-class declaration
//!   against either route is refused by name.
//! - `vera` — the roster's video name, carried unimplemented
//!   since the atelier fold: tabled **disabled**, so a declared
//!   job against it is refused by the gate (route_disabled)
//!   rather than passing silently.
//!
//! `aria` (music) is outside the mechanism's kind vocabulary
//! — cartone's `decide()` had no music kind — and is not
//! tabled (spec §Vocabulary limits).

use lane_gate::{ContentClass, Decision, JobKind, RouteEntry, RouteTable, Terms};

use super::error::{AtelierError, ErrorCode, Result};

/// Lumen's gate table: its own routes, its own terms.
pub fn route_table() -> RouteTable {
    RouteTable::new(vec![
        RouteEntry {
            name: "lumen_txt2img".to_string(),
            kind: JobKind::Image,
            enabled: true,
            terms: Terms::sfw_only(),
        },
        RouteEntry {
            name: "lumen_img2img".to_string(),
            kind: JobKind::Image,
            enabled: true,
            terms: Terms::sfw_only(),
        },
        RouteEntry {
            name: "vera".to_string(),
            kind: JobKind::Video,
            enabled: false,
            terms: Terms::sfw_only(),
        },
    ])
    .expect("lumen's gate table is valid by construction")
}

/// Gate one generation request: `route_name` is the tool's own
/// name; `declared_lane` is the request's raw `lane` field.
/// No declaration, no gate (the service's custody posture);
/// an unparseable declaration is refused by name; a denial
/// carries the gate's code and reason.
pub fn gate_request(route_name: &str, declared_lane: Option<&str>) -> Result<()> {
    let Some(raw) = declared_lane else {
        return Ok(());
    };
    let Some(class) = ContentClass::parse(raw) else {
        return Err(AtelierError::new(
            ErrorCode::ArgumentInvalid,
            format!("unknown lane {raw:?}: expected \"sfw\" or \"nsfw\""),
        ));
    };
    let table = route_table();
    let entry = table
        .get(route_name)
        .expect("the gate is only called with routes of record");
    match lane_gate::decide(entry, class, entry.kind) {
        Decision::Allow => Ok(()),
        Decision::Deny { code, reason } => Err(AtelierError::new(
            ErrorCode::ArgumentInvalid,
            format!("lane gate ({code}): {reason}"),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_builds_with_lumens_routes_of_record() {
        let table = route_table();
        for name in ["lumen_txt2img", "lumen_img2img", "vera"] {
            assert!(table.get(name).is_some(), "missing {name}");
        }
    }

    /// The planted control: an NSFW-class declaration against
    /// lumen's SFW-only txt2img route is refused, with the
    /// gate's code and reason in the refusal.
    #[test]
    fn an_nsfw_declaration_is_refused_by_the_gate() {
        for route in ["lumen_txt2img", "lumen_img2img"] {
            let refusal = gate_request(route, Some("nsfw")).expect_err("nsfw refused");
            assert_eq!(refusal.code, ErrorCode::ArgumentInvalid);
            assert!(refusal.message.contains("lane_not_eligible"), "{refusal}");
            assert!(refusal.message.contains(route), "{refusal}");
            assert!(refusal.message.contains("nsfw lane"), "{refusal}");
        }
    }

    #[test]
    fn an_sfw_declaration_is_admitted() {
        assert!(gate_request("lumen_txt2img", Some("sfw")).is_ok());
        assert!(gate_request("lumen_img2img", Some("sfw")).is_ok());
    }

    #[test]
    fn an_undeclared_request_is_not_gated() {
        assert!(gate_request("lumen_txt2img", None).is_ok());
    }

    #[test]
    fn an_unknown_lane_is_refused_by_name() {
        let refusal = gate_request("lumen_txt2img", Some("adult")).expect_err("refused");
        assert_eq!(refusal.code, ErrorCode::ArgumentInvalid);
        assert!(refusal.message.contains("unknown lane"), "{refusal}");
    }

    #[test]
    fn the_unimplemented_video_route_is_disabled() {
        let refusal = gate_request("vera", Some("sfw")).expect_err("vera refused");
        assert!(refusal.message.contains("route_disabled"), "{refusal}");
    }
}
