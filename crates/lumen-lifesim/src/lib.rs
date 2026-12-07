//! `lifesim/1` — lumen's life-sim stat/schedule layer.
//!
//! The lumen-side mirror of the M-12 mechanism family (life-sim
//! stat/schedule forms): money, an energy cap that grows with
//! level, stamina, EXP→skill-points, traits with a same-trait
//! affection bonus, sleep restoring against the cap, a calendar +
//! schedule with consumable one-shot scheduled events, missions
//! as a predicate catalogue, and night-gated locations.
//!
//! Mechanism only: this crate carries table shapes, derivation
//! rules, and a deterministic evaluator. It carries no value,
//! name, location, trait, or example from any source title; the
//! fixtures in its tests are synthetic.
//!
//! The two typed forms mirror the ardor shapes of record
//! (`declare_stat_block`, `upsert_schedule`) under lumen's own
//! conventions: validation is total and pre-mutation, and every
//! refusal is a named, typed code — never a panic or a partial
//! success.
//!
//! ```text
//! stat-block JSON ──declare_stat_block──▶ StatBlock (validated)
//! schedule JSON   ──upsert_schedule─────▶ Schedule (validated)
//!                                              │
//!                                              └──▶ Evaluator (deterministic)
//! ```

#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt;

/// The format tag every lifesim/1 document carries.
pub const FORMAT: &str = "lifesim/1";

/// A named, typed refusal. `code` is stable wire vocabulary;
/// `detail` names the offending field or id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub code: &'static str,
    pub detail: String,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.detail)
    }
}

impl std::error::Error for Refusal {}

fn refuse<T>(code: &'static str, detail: impl Into<String>) -> Result<T, Refusal> {
    Err(Refusal {
        code,
        detail: detail.into(),
    })
}

// ---------------------------------------------------------------------------
// Stat block (declare_stat_block)
// ---------------------------------------------------------------------------

/// A validated life-sim stat block.
///
/// Derivation rules (the mechanism, stated once):
/// - effective energy cap = `energy_base_cap + energy_growth_per_level * level`;
///   the declared `energy_cap` must equal it exactly.
/// - unspent skill points = `exp / exp_per_skill_point - skill_points_spent`;
///   the declared `skill_points` must equal it exactly.
/// - sleep restores energy and stamina to their caps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatBlock {
    pub format: String,
    pub money: i64,
    pub level: u32,
    pub energy_current: u32,
    pub energy_base_cap: u32,
    pub energy_growth_per_level: u32,
    /// Declared effective cap; validated against the growth rule.
    pub energy_cap: u32,
    pub stamina_current: u32,
    pub stamina_max: u32,
    pub exp: u64,
    pub exp_per_skill_point: u64,
    pub skill_points_spent: u64,
    /// Declared unspent skill points; validated against the EXP rule.
    pub skill_points: u64,
    /// Trait ids held by this block. Ids are title data; the crate
    /// only requires them to be unique within the block.
    pub traits: Vec<String>,
}

impl StatBlock {
    /// The cap the growth rule derives for this block's level.
    pub fn effective_cap(&self) -> u32 {
        self.energy_base_cap
            .saturating_add(self.energy_growth_per_level.saturating_mul(self.level))
    }

    /// The unspent skill points the EXP rule derives.
    pub fn derived_skill_points(&self) -> u64 {
        if self.exp_per_skill_point == 0 {
            return 0;
        }
        (self.exp / self.exp_per_skill_point).saturating_sub(self.skill_points_spent)
    }

    /// Sleep: energy and stamina restore against their caps.
    /// Money, EXP, level, and traits are untouched.
    pub fn sleep(&self) -> StatBlock {
        let mut next = self.clone();
        next.energy_current = next.effective_cap();
        next.stamina_current = next.stamina_max;
        next
    }

    /// Award EXP; unspent skill points re-derive from the EXP rule.
    pub fn award_exp(&self, amount: u64) -> StatBlock {
        let mut next = self.clone();
        next.exp = next.exp.saturating_add(amount);
        next.skill_points = next.derived_skill_points();
        next
    }
}

/// The same-trait affection bonus rule shape: the bonus is
/// `per_shared` times the number of trait ids two blocks share.
/// The trait ids themselves are title data and never interpreted.
pub fn affection_bonus(a: &StatBlock, b: &StatBlock, per_shared: u32) -> u32 {
    let b_traits: BTreeSet<&str> = b.traits.iter().map(String::as_str).collect();
    let shared = a
        .traits
        .iter()
        .filter(|t| b_traits.contains(t.as_str()))
        .count() as u32;
    per_shared.saturating_mul(shared)
}

/// Validate a stat-block document (the `declare_stat_block` form).
/// Total and pre-mutation: a refusal names the violated rule.
pub fn declare_stat_block(doc: &serde_json::Value) -> Result<StatBlock, Refusal> {
    let block: StatBlock = match serde_json::from_value(doc.clone()) {
        Ok(b) => b,
        Err(e) => return refuse("LMN-LIFESIM-SCHEMA", e.to_string()),
    };
    if block.format != FORMAT {
        return refuse(
            "LMN-LIFESIM-FORMAT",
            format!("format must be {FORMAT}, got {}", block.format),
        );
    }
    if block.money < 0 {
        return refuse("LMN-LIFESIM-NEGATIVE-MONEY", "money must be >= 0");
    }
    let cap = block.effective_cap();
    if block.energy_cap != cap {
        return refuse(
            "LMN-LIFESIM-CAP-GROWTH",
            format!(
                "energy_cap {} does not equal base {} + growth {} * level {} = {}",
                block.energy_cap,
                block.energy_base_cap,
                block.energy_growth_per_level,
                block.level,
                cap
            ),
        );
    }
    if block.energy_current > cap {
        return refuse(
            "LMN-LIFESIM-OVER-CAP",
            format!(
                "energy_current {} exceeds effective cap {}",
                block.energy_current, cap
            ),
        );
    }
    if block.stamina_current > block.stamina_max {
        return refuse(
            "LMN-LIFESIM-OVER-STAMINA",
            format!(
                "stamina_current {} exceeds stamina_max {}",
                block.stamina_current, block.stamina_max
            ),
        );
    }
    if block.exp_per_skill_point == 0 {
        return refuse(
            "LMN-LIFESIM-SKILL-POINTS",
            "exp_per_skill_point must be > 0",
        );
    }
    let derived = block.derived_skill_points();
    if block.skill_points != derived {
        return refuse(
            "LMN-LIFESIM-SKILL-POINTS",
            format!(
                "skill_points {} does not equal exp {} / {} - spent {} = {}",
                block.skill_points,
                block.exp,
                block.exp_per_skill_point,
                block.skill_points_spent,
                derived
            ),
        );
    }
    let mut seen = BTreeSet::new();
    for t in &block.traits {
        if !seen.insert(t.as_str()) {
            return refuse(
                "LMN-LIFESIM-DUPLICATE-TRAIT",
                format!("trait {t} declared twice"),
            );
        }
    }
    Ok(block)
}

// ---------------------------------------------------------------------------
// Schedule (upsert_schedule)
// ---------------------------------------------------------------------------

/// A location in a schedule. A location may be night-gated: locked
/// at night until its unlock flag is present in the flag set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Location {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub night_unlock_flag: Option<String>,
}

/// One scheduled event. A `one_shot` event is consumable: once it
/// fires it is removed from future resolutions. An event may name
/// a predicate from the schedule's catalogue; an undeclared
/// predicate is refused at upsert time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledEvent {
    pub id: String,
    pub day: u32,
    pub slot: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predicate: Option<String>,
    #[serde(default)]
    pub one_shot: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
}

/// A mission: an id bound to one predicate from the catalogue.
/// The catalogue is the mechanism; what each predicate tests is
/// title-side state, never interpreted here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mission {
    pub id: String,
    pub predicate: String,
}

/// A validated calendar + schedule document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Schedule {
    pub format: String,
    /// Calendar length in days; event days are `0..days`.
    pub days: u32,
    /// Named time slots of a day, in order.
    pub slots: Vec<String>,
    /// The predicate catalogue: every predicate an event or a
    /// mission names must be declared here.
    pub predicates: Vec<String>,
    pub locations: Vec<Location>,
    pub events: Vec<ScheduledEvent>,
    pub missions: Vec<Mission>,
}

/// Validate a schedule document (the `upsert_schedule` form).
/// Total and pre-mutation: a refusal names the violated rule and
/// the offending id.
pub fn upsert_schedule(doc: &serde_json::Value) -> Result<Schedule, Refusal> {
    let sched: Schedule = match serde_json::from_value(doc.clone()) {
        Ok(s) => s,
        Err(e) => return refuse("LMN-LIFESIM-SCHEMA", e.to_string()),
    };
    if sched.format != FORMAT {
        return refuse(
            "LMN-LIFESIM-FORMAT",
            format!("format must be {FORMAT}, got {}", sched.format),
        );
    }
    let catalogue: BTreeSet<&str> = sched.predicates.iter().map(String::as_str).collect();
    let slots: BTreeSet<&str> = sched.slots.iter().map(String::as_str).collect();
    let locations: BTreeSet<&str> = sched.locations.iter().map(|l| l.id.as_str()).collect();
    let mut event_ids = BTreeSet::new();
    for ev in &sched.events {
        if !event_ids.insert(ev.id.as_str()) {
            return refuse(
                "LMN-LIFESIM-DUPLICATE-EVENT",
                format!("event {} declared twice", ev.id),
            );
        }
        if ev.day >= sched.days {
            return refuse(
                "LMN-LIFESIM-DAY-RANGE",
                format!(
                    "event {} day {} outside calendar of {} days",
                    ev.id, ev.day, sched.days
                ),
            );
        }
        if !slots.contains(ev.slot.as_str()) {
            return refuse(
                "LMN-LIFESIM-UNKNOWN-SLOT",
                format!("event {} names undeclared slot {}", ev.id, ev.slot),
            );
        }
        if let Some(p) = &ev.predicate {
            if !catalogue.contains(p.as_str()) {
                return refuse(
                    "LMN-LIFESIM-UNDECLARED-PREDICATE",
                    format!("event {} names undeclared predicate {p}", ev.id),
                );
            }
        }
        if let Some(loc) = &ev.location {
            if !locations.contains(loc.as_str()) {
                return refuse(
                    "LMN-LIFESIM-UNKNOWN-LOCATION",
                    format!("event {} names undeclared location {loc}", ev.id),
                );
            }
        }
    }
    for m in &sched.missions {
        if !catalogue.contains(m.predicate.as_str()) {
            return refuse(
                "LMN-LIFESIM-UNDECLARED-PREDICATE",
                format!(
                    "mission {} names undeclared predicate {}",
                    m.id, m.predicate
                ),
            );
        }
    }
    Ok(sched)
}

// ---------------------------------------------------------------------------
// Deterministic evaluator
// ---------------------------------------------------------------------------

/// Evaluator state: the set of one-shot event ids already consumed.
/// Part of the caller's save state, never hidden inside the crate.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduleState {
    pub consumed: BTreeSet<String>,
}

/// The events due at `(day, slot)`, in declaration order. One-shot
/// events that fire are recorded in `state.consumed` and never
/// fire again; recurring events fire every time their slot comes
/// round. Pure function of (schedule, state, day, slot).
pub fn resolve_events(
    sched: &Schedule,
    state: &mut ScheduleState,
    day: u32,
    slot: &str,
) -> Vec<String> {
    let mut due = Vec::new();
    for ev in &sched.events {
        if ev.day != day || ev.slot != slot {
            continue;
        }
        if ev.one_shot {
            if state.consumed.contains(&ev.id) {
                continue;
            }
            state.consumed.insert(ev.id.clone());
        }
        due.push(ev.id.clone());
    }
    due
}

/// Night-gate rule: a location with a `night_unlock_flag` is
/// inaccessible at night until that flag is present. Day access
/// is never gated by this rule; an ungated location is always
/// accessible. An undeclared location id is inaccessible.
pub fn location_accessible(
    sched: &Schedule,
    location_id: &str,
    is_night: bool,
    flags: &BTreeSet<String>,
) -> bool {
    let Some(loc) = sched.locations.iter().find(|l| l.id == location_id) else {
        return false;
    };
    if !is_night {
        return true;
    }
    match &loc.night_unlock_flag {
        None => true,
        Some(flag) => flags.contains(flag),
    }
}

/// Canonical serialisation: compact JSON over the value's own
/// field order (all lifesim structs declare fields in a fixed
/// order and all sets are `BTreeSet`s), so equal values serialise
/// byte-identically. This is the twin-run determinism surface.
pub fn canonical_json<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).expect("lifesim values always serialise")
}
