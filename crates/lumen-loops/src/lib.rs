//! lumen-loops — the scarcity-funded session loop, SFW arm.
//!
//! The mechanism (Adult Games Week pick, Bunny Garden 2;
//! origin_lane `agw-review-20261201`, content_label `sfw`):
//! an earn-phase economy whose ONLY sink is a time-boxed venue
//! open on declared days. Earn-phase income comes from jobs and
//! from liquidating your own possessions (each possession sells
//! exactly once). Inside the venue, a named state accumulates
//! from ordered items, and at a data-driven threshold the
//! variant table swaps in alternate performance/dialogue
//! variants for the base ids.
//!
//! # Semantics parity with the torogao arm
//!
//! This crate is the lumen arm of the mechanism landed in
//! torogao as `torogao-loops::session_loop` (family F1). That
//! family's record carries the SFW arm by design: the mechanism
//! is framing-independent — the accumulating state is *any named
//! state* (fatigue, stage-fright, sugar rush, mana charge…), and
//! only the table labels change. The state machine here is
//! identical: same phases, same transition guards, same
//! fail-closed refusals, same reset on session end (expiry or
//! voluntary leave), same one-time liquidation, same variant
//! rule (at/above threshold the alternate serves when declared,
//! else the base still serves).
//!
//! Divergences, each deliberate and named, following the
//! lumen-loadout landing's conventions:
//!
//! - refusals are typed [`SessionError`]s with stable codes
//!   (the lumen convention, cf. lumen-loadout's `LoadoutError`)
//!   instead of the torogao arm's bare `bool`; a refused call
//!   changes nothing, exactly as the torogao arm's `false` does;
//! - the accumulating state is named, not framed: the torogao
//!   arm's `intoxication` field is `state_level` here, the gain
//!   column of `venue_items` is a state gain, and the table
//!   carries the state's name in `state_name` — the label is
//!   data a hosting authors, never a mechanism constant;
//! - the default table's labels are the SFW hosting's (a café
//!   venue: `soda` gains nothing, `espresso` gains the named
//!   state `charged`); every number in the default table —
//!   pays, prices, gains, threshold, budget, venue weekdays —
//!   is the torogao arm's, unchanged.
//!
//! # Independence
//!
//! This crate depends on no engine crate and on no third-party
//! crate. Lumen and torogao each bundle and consume the
//! mechanism on their own; neither engine is a runtime
//! dependency of the other.
//!
//! # Determinism contract
//!
//! Every operation is a pure function of the table and the
//! loop state. Iteration is over `Vec`s in insertion order and
//! `BTreeMap`s only; integer arithmetic wherever a value is
//! counted; nothing reads a clock, a random source, or the
//! environment. The same operation sequence always produces
//! the same state.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fmt;

/// A typed refusal: a stable code plus a human message, in the
/// lumen-loadout style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionError {
    code: &'static str,
    message: String,
}

impl SessionError {
    /// Builds a refusal with a stable code.
    pub fn new(code: &'static str, message: impl Into<String>) -> SessionError {
        SessionError {
            code,
            message: message.into(),
        }
    }

    /// The stable machine-readable code.
    pub fn code(&self) -> &'static str {
        self.code
    }
}

impl fmt::Display for SessionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for SessionError {}

/// The loop's two phases. Identical to the torogao arm's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Earn,
    Venue,
}

impl Default for Phase {
    fn default() -> Self {
        Phase::Earn
    }
}

/// Data tables for one hosting of the loop. Id-keyed throughout
/// (the lumen-loadout catalog convention): a hosting authors
/// its jobs, possessions, venue items, and variant swaps as
/// data; the mechanism never hard-codes a label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoopTable {
    /// job id -> pay
    pub jobs: BTreeMap<String, i64>,
    /// possession id -> one-time resale value. The table is
    /// the ownership gate: only a possession the table declares
    /// (i.e. one the player owns) can be liquidated, and only
    /// once — the lumen-loadout explicit-ownership convention.
    pub possessions: BTreeMap<String, i64>,
    /// venue item id -> (price, state gain)
    pub venue_items: BTreeMap<String, (i64, u64)>,
    /// base variant id -> alternate variant id
    pub variant_swaps: BTreeMap<String, String>,
    /// the accumulating state's name (data, e.g. "fatigue",
    /// "stage-fright", "charged") — the SFW arm's label surface
    pub state_name: String,
    /// state level at/above which variants swap
    pub swap_threshold: u64,
    /// minutes a single venue session may last
    pub session_budget_minutes: u64,
    /// weekday indices (0..7) on which the venue is open
    pub venue_weekdays: Vec<u64>,
}

impl Default for LoopTable {
    /// The SFW hosting's default table: every number is the
    /// torogao arm's default, unchanged; only labels differ.
    fn default() -> Self {
        let mut jobs = BTreeMap::new();
        jobs.insert("shift".to_string(), 40);
        jobs.insert("gig".to_string(), 25);
        let mut possessions = BTreeMap::new();
        possessions.insert("chair".to_string(), 15);
        possessions.insert("console".to_string(), 60);
        let mut venue_items = BTreeMap::new();
        venue_items.insert("soda".to_string(), (10, 0));
        venue_items.insert("espresso".to_string(), (20, 1));
        let mut variant_swaps = BTreeMap::new();
        variant_swaps.insert("song_a".to_string(), "song_a_charged".to_string());
        variant_swaps.insert("chat_a".to_string(), "chat_a_charged".to_string());
        Self {
            jobs,
            possessions,
            venue_items,
            variant_swaps,
            state_name: "charged".to_string(),
            swap_threshold: 2,
            session_budget_minutes: 120,
            venue_weekdays: vec![5, 6],
        }
    }
}

/// One run of the loop: cash, what has been liquidated, the
/// phase, the weekday, the named state's level, the session
/// clock, and per-host rapport earned at the venue.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Loop {
    pub cash: i64,
    pub liquidated: Vec<String>,
    pub phase: Phase,
    pub weekday: u64,
    pub state_level: u64,
    pub session_minutes: u64,
    pub rapport: BTreeMap<String, i64>,
}

impl Loop {
    pub fn new() -> Self {
        Self::default()
    }

    /// Earn phase only: work a known job. An unknown job is a
    /// typed refusal and changes nothing (fail-closed).
    pub fn work(&mut self, t: &LoopTable, job: &str) -> Result<(), SessionError> {
        if self.phase != Phase::Earn {
            return Err(SessionError::new(
                "wrong_phase",
                "work is an earn-phase act; the venue is the sink, not a source",
            ));
        }
        match t.jobs.get(job) {
            Some(pay) => {
                self.cash += pay;
                Ok(())
            }
            None => Err(SessionError::new(
                "unknown_job",
                format!("no job with id {job}"),
            )),
        }
    }

    /// Earn phase only: liquidate one of your own possessions.
    /// Each possession sells exactly once; an unknown or
    /// already-sold possession is a typed refusal.
    pub fn liquidate(&mut self, t: &LoopTable, possession: &str) -> Result<(), SessionError> {
        if self.phase != Phase::Earn {
            return Err(SessionError::new(
                "wrong_phase",
                "liquidation is an earn-phase act",
            ));
        }
        if self.liquidated.iter().any(|p| p == possession) {
            return Err(SessionError::new(
                "already_liquidated",
                format!("possession {possession} was already sold; each sells exactly once"),
            ));
        }
        match t.possessions.get(possession) {
            Some(value) => {
                self.cash += value;
                self.liquidated.push(possession.to_string());
                Ok(())
            }
            None => Err(SessionError::new(
                "unknown_possession",
                format!("no owned possession with id {possession}"),
            )),
        }
    }

    /// Whether the venue is open today.
    pub fn venue_open(&self, t: &LoopTable) -> bool {
        t.venue_weekdays.contains(&self.weekday)
    }

    /// The venue is the only sink, and only on venue days.
    /// Entering starts a fresh time-boxed session: the clock
    /// and the named state reset.
    pub fn enter_venue(&mut self, t: &LoopTable) -> Result<(), SessionError> {
        if self.phase != Phase::Earn {
            return Err(SessionError::new(
                "wrong_phase",
                "already inside a venue session",
            ));
        }
        if !self.venue_open(t) {
            return Err(SessionError::new(
                "venue_closed",
                format!("the venue is closed on weekday {}", self.weekday),
            ));
        }
        self.phase = Phase::Venue;
        self.session_minutes = 0;
        self.state_level = 0;
        Ok(())
    }

    /// Venue phase only: order an item. This is the sole way
    /// cash leaves the economy. Fails closed — a typed refusal,
    /// nothing spent, no state or rapport gained — when the
    /// item is unknown, the session has expired, or cash is
    /// short.
    pub fn order(
        &mut self,
        t: &LoopTable,
        item: &str,
        host: &str,
    ) -> Result<(), SessionError> {
        if self.phase != Phase::Venue {
            return Err(SessionError::new(
                "wrong_phase",
                "ordering exists only inside the venue",
            ));
        }
        if self.session_minutes >= t.session_budget_minutes {
            return Err(SessionError::new(
                "session_expired",
                "the session budget is spent; the venue session is over",
            ));
        }
        let (price, gain) = match t.venue_items.get(item) {
            Some(v) => *v,
            None => {
                return Err(SessionError::new(
                    "unknown_item",
                    format!("no venue item with id {item}"),
                ));
            }
        };
        if self.cash < price {
            return Err(SessionError::new(
                "insufficient_cash",
                format!("item {item} costs {price}, cash is {}", self.cash),
            ));
        }
        self.cash -= price;
        self.state_level += gain;
        *self.rapport.entry(host.to_string()).or_insert(0) += 1;
        Ok(())
    }

    /// Advance the session clock. At the budget the session is
    /// over: the loop returns to the earn phase and the
    /// variant-swapping state resets.
    pub fn advance_minutes(
        &mut self,
        t: &LoopTable,
        minutes: u64,
    ) -> Result<(), SessionError> {
        if self.phase != Phase::Venue {
            return Err(SessionError::new(
                "wrong_phase",
                "the session clock exists only inside the venue",
            ));
        }
        self.session_minutes += minutes;
        if self.session_minutes >= t.session_budget_minutes {
            self.phase = Phase::Earn;
            self.state_level = 0;
            self.session_minutes = 0;
        }
        Ok(())
    }

    /// Leave the venue voluntarily; same reset as expiry.
    pub fn leave_venue(&mut self) -> Result<(), SessionError> {
        if self.phase != Phase::Venue {
            return Err(SessionError::new(
                "wrong_phase",
                "not inside a venue session",
            ));
        }
        self.phase = Phase::Earn;
        self.state_level = 0;
        self.session_minutes = 0;
        Ok(())
    }

    /// Advance to the next weekday (earn phase only).
    pub fn next_day(&mut self) -> Result<(), SessionError> {
        if self.phase != Phase::Earn {
            return Err(SessionError::new(
                "wrong_phase",
                "days advance in the earn phase",
            ));
        }
        self.weekday = (self.weekday + 1) % 7;
        Ok(())
    }

    /// The variant swap: below the threshold the base variant
    /// serves; at/above it the alternate serves when the table
    /// declares one, else the base still serves.
    pub fn variant_for(&self, t: &LoopTable, base: &str) -> String {
        if self.state_level >= t.swap_threshold {
            if let Some(alt) = t.variant_swaps.get(base) {
                return alt.clone();
            }
        }
        base.to_string()
    }
}
