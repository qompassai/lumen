//! Run/wave economy forms (M-41 lumen mirror, 2026-12-07).
//!
//! The lumen mirror of the ardor shapes of record
//! `declare_run_config` / `declare_wave_table` / `declare_card_offer`,
//! translated to lumen's prefixed snake_case domain convention as
//! `run_wave_declare_config` / `run_wave_declare_wave_table` /
//! `run_wave_declare_card_offer` (MCP tools in `src/main.rs`, CLI
//! faces `lumen run-wave declare-config|declare-wave-table|
//! declare-card-offer` through the same face functions here).
//!
//! Mechanism only (Bloch): the family of interacting rules is the
//! mechanism — wave budget growth `x(1 + r/wave)` with an enemy cap,
//! tier intervals with hp/attack bonuses, unsecured loot banked only
//! at retreat points with a fixed defeat retain rate, the n-th
//! placement cost ladder `x(1 + step*(n-1))` with a refund rate,
//! defection of fallen units at a probability with a per-wave cap
//! and a stat multiplier, card offers every k waves (choose n, skip
//! pays), kill-chain / multi-kill time windows, and a hit-stop +
//! slow-mo speed controller. Every constant is config carried by the
//! documents themselves; no value, name, or example from any source
//! title appears in this module, its fixtures, or its tests.
//!
//! All arithmetic is integer-only: rates are basis points
//! (10_000 = 100%), multipliers are milli-units (1_000 = 1.0), and
//! every division floors. A document containing a non-integer JSON
//! number is refused. Canonical serialisation is JSON with sorted
//! keys, compact separators, UTF-8, one trailing newline — the
//! declaration result carries those bytes (as text) plus their
//! SHA-256, so any surface can verify a declaration mechanically.
//!
//! Every refusal is a named code (`E_*`); a declaration either
//! returns the canonical document or refuses by name, never a
//! partial result.

use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

/// Format tag of the run-config document.
pub const RUN_CONFIG_FORMAT: &str = "run-wave-config/1";
/// Format tag of the wave-table document.
pub const WAVE_TABLE_FORMAT: &str = "run-wave-table/1";
/// Format tag of the card-offer document.
pub const CARD_OFFER_FORMAT: &str = "run-wave-offer/1";
/// Format tag of the simulation script document.
pub const SIM_SCRIPT_FORMAT: &str = "run-wave-sim/1";
/// Format tag of the simulation report this module emits.
pub const SIM_REPORT_FORMAT: &str = "run-wave-sim-report/1";

const BP: u128 = 10_000;
const MILLI: u128 = 1_000;

// ---------------------------------------------------------------------------
// Requests (one per typed form; the document travels as raw JSON text,
// the ingest surface's byte-contract pattern)
// ---------------------------------------------------------------------------

/// Request for `run_wave_declare_config`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct RunWaveDeclareConfigReq {
    /// Run-config document (`run-wave-config/1`), as raw JSON text.
    pub document: String,
}

/// Request for `run_wave_declare_wave_table`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct RunWaveDeclareWaveTableReq {
    /// Wave-table document (`run-wave-table/1`), as raw JSON text.
    pub document: String,
}

/// Request for `run_wave_declare_card_offer`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct RunWaveDeclareCardOfferReq {
    /// Card-offer document (`run-wave-offer/1`), as raw JSON text.
    pub document: String,
}

// ---------------------------------------------------------------------------
// Canonical serialisation + document plumbing
// ---------------------------------------------------------------------------

/// Canonical bytes for a parsed document: sorted keys, compact
/// separators, one trailing newline.
pub fn canonical_json(value: &Value) -> String {
    let mut out = String::new();
    write_canonical(value, &mut out);
    out.push('\n');
    out
}

fn write_canonical(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (i, key) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(key).expect("string serialises"));
                out.push(':');
                write_canonical(&map[*key], out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical(item, out);
            }
            out.push(']');
        }
        other => out.push_str(&serde_json::to_string(other).expect("scalar serialises")),
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn refuse(code: &str, detail: impl std::fmt::Display) -> String {
    format!("REFUSED {code}: {detail}")
}

/// Parse a document and refuse any non-integer JSON number anywhere
/// in it (the economy is integer-only by construction).
fn parse_document(text: &str, what: &str) -> Result<Value, String> {
    let doc: Value = serde_json::from_str(text)
        .map_err(|e| refuse("E_DOCUMENT_PARSE", format!("{what}: {e}")))?;
    fn integers_only(v: &Value) -> bool {
        match v {
            Value::Number(n) => n.is_i64() || n.is_u64(),
            Value::Array(items) => items.iter().all(integers_only),
            Value::Object(map) => map.values().all(integers_only),
            _ => true,
        }
    }
    if !integers_only(&doc) {
        return Err(refuse(
            "E_NON_INTEGER",
            format!(
                "{what}: non-integer numbers are refused (rates are basis points, multipliers milli-units)"
            ),
        ));
    }
    Ok(doc)
}

fn obj<'a>(v: &'a Value, what: &str) -> Result<&'a Map<String, Value>, String> {
    v.as_object().ok_or_else(|| {
        refuse(
            "E_DOCUMENT_SHAPE",
            format!("{what}: expected a JSON object"),
        )
    })
}

fn field<'a>(o: &'a Map<String, Value>, name: &str, what: &str) -> Result<&'a Value, String> {
    o.get(name)
        .ok_or_else(|| refuse("E_FIELD_MISSING", format!("{what}.{name} is required")))
}

fn check_fields(o: &Map<String, Value>, allowed: &[&str], what: &str) -> Result<(), String> {
    for key in o.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(refuse(
                "E_FIELD_UNKNOWN",
                format!("{what}.{key} is not a field of this form"),
            ));
        }
    }
    Ok(())
}

fn u64_field(o: &Map<String, Value>, name: &str, what: &str) -> Result<u64, String> {
    field(o, name, what)?.as_u64().ok_or_else(|| {
        refuse(
            "E_FIELD_TYPE",
            format!("{what}.{name}: expected an unsigned integer"),
        )
    })
}

fn str_field<'a>(o: &'a Map<String, Value>, name: &str, what: &str) -> Result<&'a str, String> {
    field(o, name, what)?
        .as_str()
        .ok_or_else(|| refuse("E_FIELD_TYPE", format!("{what}.{name}: expected a string")))
}

fn arr_field<'a>(
    o: &'a Map<String, Value>,
    name: &str,
    what: &str,
) -> Result<&'a Vec<Value>, String> {
    field(o, name, what)?
        .as_array()
        .ok_or_else(|| refuse("E_FIELD_TYPE", format!("{what}.{name}: expected an array")))
}

fn check_slug(name: &str, what: &str) -> Result<(), String> {
    if name.is_empty()
        || name.len() > 64
        || !name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
    {
        return Err(refuse(
            "E_NAME_SHAPE",
            format!("{what}: name `{name}` is not a slug (a-z, 0-9, `_`, `-`; 1..=64 chars)"),
        ));
    }
    Ok(())
}

fn rate_bp(value: u64, what: &str) -> Result<u64, String> {
    if value > 10_000 {
        return Err(refuse(
            "E_RATE_OUT_OF_RANGE",
            format!("{what}: rate {value} bp exceeds 10000 bp (100%)"),
        ));
    }
    Ok(value)
}

// ---------------------------------------------------------------------------
// Run config (the constants block every other form is declared against)
// ---------------------------------------------------------------------------

/// A validated run config. All fields are the document's own config;
/// the struct is the typed form the other forms validate against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunConfig {
    pub name: String,
    pub seed: u64,
    pub base_budget: u64,
    pub budget_growth_bp: u64,
    pub enemy_cap: u64,
    pub base_enemy_hp: u64,
    pub base_enemy_attack: u64,
    pub defeat_loot_retain_bp: u64,
    pub placement_base_cost: u64,
    pub placement_step_bp: u64,
    pub placement_refund_bp: u64,
    pub defection_probability_bp: u64,
    pub defection_cap_per_wave: u64,
    pub defection_stat_multiplier_milli: u64,
    pub card_interval_waves: u64,
    pub card_choose_n: u64,
    pub card_skip_pay: u64,
    pub kill_chain_window_ms: u64,
    pub multi_kill_window_ms: u64,
    pub multi_kill_threshold: u64,
    pub hit_stop_ms: u64,
    pub slow_mo_speed_milli: u64,
    pub slow_mo_duration_ms: u64,
}

const CONFIG_FIELDS: &[&str] = &[
    "format",
    "name",
    "seed",
    "base_budget",
    "budget_growth_bp",
    "enemy_cap",
    "base_enemy_hp",
    "base_enemy_attack",
    "defeat_loot_retain_bp",
    "placement_base_cost",
    "placement_step_bp",
    "placement_refund_bp",
    "defection_probability_bp",
    "defection_cap_per_wave",
    "defection_stat_multiplier_milli",
    "card_interval_waves",
    "card_choose_n",
    "card_skip_pay",
    "kill_chain_window_ms",
    "multi_kill_window_ms",
    "multi_kill_threshold",
    "hit_stop_ms",
    "slow_mo_speed_milli",
    "slow_mo_duration_ms",
];

/// Parse and validate a run-config document.
pub fn parse_run_config(doc: &Value) -> Result<RunConfig, String> {
    let what = "run_config";
    let o = obj(doc, what)?;
    check_fields(o, CONFIG_FIELDS, what)?;
    if str_field(o, "format", what)? != RUN_CONFIG_FORMAT {
        return Err(refuse(
            "E_FORMAT",
            format!("{what}.format must be `{RUN_CONFIG_FORMAT}`"),
        ));
    }
    let name = str_field(o, "name", what)?.to_string();
    check_slug(&name, what)?;
    let cfg = RunConfig {
        name,
        seed: u64_field(o, "seed", what)?,
        base_budget: u64_field(o, "base_budget", what)?,
        budget_growth_bp: u64_field(o, "budget_growth_bp", what)?,
        enemy_cap: u64_field(o, "enemy_cap", what)?,
        base_enemy_hp: u64_field(o, "base_enemy_hp", what)?,
        base_enemy_attack: u64_field(o, "base_enemy_attack", what)?,
        defeat_loot_retain_bp: rate_bp(
            u64_field(o, "defeat_loot_retain_bp", what)?,
            "run_config.defeat_loot_retain_bp",
        )?,
        placement_base_cost: u64_field(o, "placement_base_cost", what)?,
        placement_step_bp: u64_field(o, "placement_step_bp", what)?,
        placement_refund_bp: rate_bp(
            u64_field(o, "placement_refund_bp", what)?,
            "run_config.placement_refund_bp",
        )?,
        defection_probability_bp: rate_bp(
            u64_field(o, "defection_probability_bp", what)?,
            "run_config.defection_probability_bp",
        )?,
        defection_cap_per_wave: u64_field(o, "defection_cap_per_wave", what)?,
        defection_stat_multiplier_milli: u64_field(o, "defection_stat_multiplier_milli", what)?,
        card_interval_waves: u64_field(o, "card_interval_waves", what)?,
        card_choose_n: u64_field(o, "card_choose_n", what)?,
        card_skip_pay: u64_field(o, "card_skip_pay", what)?,
        kill_chain_window_ms: u64_field(o, "kill_chain_window_ms", what)?,
        multi_kill_window_ms: u64_field(o, "multi_kill_window_ms", what)?,
        multi_kill_threshold: u64_field(o, "multi_kill_threshold", what)?,
        hit_stop_ms: u64_field(o, "hit_stop_ms", what)?,
        slow_mo_speed_milli: u64_field(o, "slow_mo_speed_milli", what)?,
        slow_mo_duration_ms: u64_field(o, "slow_mo_duration_ms", what)?,
    };
    for (value, field_name) in [
        (cfg.base_budget, "base_budget"),
        (cfg.enemy_cap, "enemy_cap"),
        (cfg.base_enemy_hp, "base_enemy_hp"),
        (cfg.base_enemy_attack, "base_enemy_attack"),
        (cfg.placement_base_cost, "placement_base_cost"),
        (
            cfg.defection_stat_multiplier_milli,
            "defection_stat_multiplier_milli",
        ),
        (cfg.card_interval_waves, "card_interval_waves"),
        (cfg.card_choose_n, "card_choose_n"),
        (cfg.kill_chain_window_ms, "kill_chain_window_ms"),
        (cfg.multi_kill_window_ms, "multi_kill_window_ms"),
        (cfg.slow_mo_duration_ms, "slow_mo_duration_ms"),
    ] {
        if value == 0 {
            return Err(refuse(
                "E_CONSTANT_ZERO",
                format!("run_config.{field_name} must be at least 1"),
            ));
        }
    }
    if cfg.multi_kill_threshold < 2 {
        return Err(refuse(
            "E_CONSTANT_RANGE",
            "run_config.multi_kill_threshold must be at least 2 (a multi-kill is more than one kill)",
        ));
    }
    if cfg.slow_mo_speed_milli >= 1_000 {
        return Err(refuse(
            "E_SLOW_MO_NOT_SLOW",
            format!(
                "run_config.slow_mo_speed_milli is {} milli (1.0 = 1000); a slow-mo speed must be below 1000",
                cfg.slow_mo_speed_milli
            ),
        ));
    }
    Ok(cfg)
}

impl RunConfig {
    /// The wave budget: `floor(base_budget * (1 + growth/wave))`,
    /// growth in basis points, wave 1-based. This derived budget is
    /// the cap a wave table's declared budgets are checked against.
    pub fn budget_for_wave(&self, wave: u64) -> u64 {
        debug_assert!(wave >= 1);
        let w = u128::from(wave);
        let budget =
            u128::from(self.base_budget) * (BP * w + u128::from(self.budget_growth_bp)) / (BP * w);
        u64::try_from(budget).unwrap_or(u64::MAX)
    }

    /// Cost of the n-th placement (1-based, counted across the run):
    /// `floor(base_cost * (1 + step*(n-1)))`, step in basis points.
    pub fn placement_cost(&self, n: u64) -> u64 {
        debug_assert!(n >= 1);
        let cost = u128::from(self.placement_base_cost)
            * (BP + u128::from(self.placement_step_bp) * u128::from(n - 1))
            / BP;
        u64::try_from(cost).unwrap_or(u64::MAX)
    }

    /// Refund for removing a placement that cost `cost`:
    /// `floor(cost * refund_bp / 10000)`.
    pub fn placement_refund(&self, cost: u64) -> u64 {
        u64::try_from(u128::from(cost) * u128::from(self.placement_refund_bp) / BP)
            .unwrap_or(u64::MAX)
    }

    /// A tier bonus applied over a base stat:
    /// `floor(base * (10000 + bonus_bp) / 10000)`.
    pub fn tier_stat(base: u64, bonus_bp: u64) -> u64 {
        u64::try_from(u128::from(base) * (BP + u128::from(bonus_bp)) / BP).unwrap_or(u64::MAX)
    }

    /// Loot retained from the unsecured pool on defeat:
    /// `floor(unsecured * defeat_loot_retain_bp / 10000)`.
    pub fn defeat_retained(&self, unsecured: u64) -> u64 {
        u64::try_from(u128::from(unsecured) * u128::from(self.defeat_loot_retain_bp) / BP)
            .unwrap_or(u64::MAX)
    }

    /// A defected unit's stat under the defection multiplier:
    /// `floor(stat * multiplier_milli / 1000)`.
    pub fn defected_stat(&self, stat: u64) -> u64 {
        u64::try_from(u128::from(stat) * u128::from(self.defection_stat_multiplier_milli) / MILLI)
            .unwrap_or(u64::MAX)
    }
}

// ---------------------------------------------------------------------------
// Wave table (tier intervals + per-wave rows, declared against a config)
// ---------------------------------------------------------------------------

/// One tier interval with its hp/attack bonuses (basis points).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TierInterval {
    pub tier: String,
    pub first_wave: u64,
    pub last_wave: u64,
    pub hp_bonus_bp: u64,
    pub attack_bonus_bp: u64,
}

/// One per-wave row of a wave table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaveRow {
    pub wave: u64,
    pub budget: u64,
    pub enemies: u64,
    pub tier: String,
}

/// A validated wave table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaveTable {
    pub name: String,
    pub tiers: Vec<TierInterval>,
    pub waves: Vec<WaveRow>,
}

impl WaveTable {
    /// The tier interval covering `wave`, if the table declares one.
    pub fn tier_for_wave(&self, wave: u64) -> Option<&TierInterval> {
        self.tiers
            .iter()
            .find(|t| t.first_wave <= wave && wave <= t.last_wave)
    }
}

/// Parse and validate a wave-table document. The document embeds
/// the run config it is declared against, so every cross-rule check
/// (budget cap, enemy cap, tier coverage) runs statelessly.
pub fn parse_wave_table(doc: &Value) -> Result<(RunConfig, WaveTable), String> {
    let what = "wave_table";
    let o = obj(doc, what)?;
    check_fields(o, &["format", "name", "config", "tiers", "waves"], what)?;
    if str_field(o, "format", what)? != WAVE_TABLE_FORMAT {
        return Err(refuse(
            "E_FORMAT",
            format!("{what}.format must be `{WAVE_TABLE_FORMAT}`"),
        ));
    }
    let name = str_field(o, "name", what)?.to_string();
    check_slug(&name, what)?;
    let cfg = parse_run_config(field(o, "config", what)?)?;

    let mut tiers = Vec::new();
    for (i, t) in arr_field(o, "tiers", what)?.iter().enumerate() {
        let tw = format!("wave_table.tiers[{i}]");
        let to = obj(t, &tw)?;
        check_fields(
            to,
            &[
                "tier",
                "first_wave",
                "last_wave",
                "hp_bonus_bp",
                "attack_bonus_bp",
            ],
            &tw,
        )?;
        let tier = TierInterval {
            tier: str_field(to, "tier", &tw)?.to_string(),
            first_wave: u64_field(to, "first_wave", &tw)?,
            last_wave: u64_field(to, "last_wave", &tw)?,
            hp_bonus_bp: u64_field(to, "hp_bonus_bp", &tw)?,
            attack_bonus_bp: u64_field(to, "attack_bonus_bp", &tw)?,
        };
        check_slug(&tier.tier, &tw)?;
        if tier.first_wave == 0 || tier.last_wave < tier.first_wave {
            return Err(refuse(
                "E_TIER_INTERVAL_RANGE",
                format!(
                    "{tw}: interval {}..={} is empty or starts before wave 1",
                    tier.first_wave, tier.last_wave
                ),
            ));
        }
        tiers.push(tier);
    }
    if tiers.is_empty() {
        return Err(refuse(
            "E_TIER_INTERVAL_GAP",
            "wave_table.tiers is empty; wave 1 is uncovered",
        ));
    }
    // Intervals must tile the wave range from wave 1 with no gap and
    // no overlap, in declaration order.
    let mut expect_first = 1u64;
    for tier in &tiers {
        if tier.first_wave < expect_first {
            return Err(refuse(
                "E_TIER_INTERVAL_OVERLAP",
                format!(
                    "wave_table: tier `{}` starts at wave {} but wave {} is already covered",
                    tier.tier,
                    tier.first_wave,
                    expect_first - 1
                ),
            ));
        }
        if tier.first_wave > expect_first {
            return Err(refuse(
                "E_TIER_INTERVAL_GAP",
                format!(
                    "wave_table: no tier covers wave {expect_first} (tier `{}` starts at {})",
                    tier.tier, tier.first_wave
                ),
            ));
        }
        expect_first = tier.last_wave + 1;
    }

    let mut waves = Vec::new();
    for (i, w) in arr_field(o, "waves", what)?.iter().enumerate() {
        let ww = format!("wave_table.waves[{i}]");
        let wo = obj(w, &ww)?;
        check_fields(wo, &["wave", "budget", "enemies", "tier"], &ww)?;
        waves.push(WaveRow {
            wave: u64_field(wo, "wave", &ww)?,
            budget: u64_field(wo, "budget", &ww)?,
            enemies: u64_field(wo, "enemies", &ww)?,
            tier: str_field(wo, "tier", &ww)?.to_string(),
        });
    }
    if waves.is_empty() {
        return Err(refuse("E_WAVE_SEQUENCE", "wave_table.waves is empty"));
    }
    let table = WaveTable { name, tiers, waves };
    for (i, row) in table.waves.iter().enumerate() {
        let expect = i as u64 + 1;
        if row.wave != expect {
            return Err(refuse(
                "E_WAVE_SEQUENCE",
                format!(
                    "wave_table.waves[{i}]: wave is {}, expected {expect} (waves are sequential from 1)",
                    row.wave
                ),
            ));
        }
        let cap = cfg.budget_for_wave(row.wave);
        if row.budget > cap {
            return Err(refuse(
                "E_WAVE_BUDGET_EXCEEDS_DERIVED_CAP",
                format!(
                    "wave_table wave {}: declared budget {} exceeds the budget derived from the run config for that wave ({cap})",
                    row.wave, row.budget
                ),
            ));
        }
        if row.enemies > cfg.enemy_cap {
            return Err(refuse(
                "E_WAVE_ENEMY_CAP_EXCEEDED",
                format!(
                    "wave_table wave {}: enemies {} exceed the run config enemy cap {}",
                    row.wave, row.enemies, cfg.enemy_cap
                ),
            ));
        }
        match table.tier_for_wave(row.wave) {
            Some(tier) if tier.tier == row.tier => {}
            Some(tier) => {
                return Err(refuse(
                    "E_WAVE_TIER_MISMATCH",
                    format!(
                        "wave_table wave {}: tier `{}` named, but the interval covering that wave is `{}`",
                        row.wave, row.tier, tier.tier
                    ),
                ));
            }
            None => {
                return Err(refuse(
                    "E_TIER_INTERVAL_GAP",
                    format!(
                        "wave_table wave {}: no tier interval covers this wave",
                        row.wave
                    ),
                ));
            }
        }
    }
    Ok((cfg, table))
}

// ---------------------------------------------------------------------------
// Card offer (an offer at an interval wave, declared against a config)
// ---------------------------------------------------------------------------

/// A validated card offer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardOffer {
    pub name: String,
    pub wave: u64,
    pub offered: Vec<String>,
    pub choose_n: u64,
    pub skip_pay: u64,
}

/// Parse and validate a card-offer document against its embedded
/// run config: the wave must be an offer wave (every k waves), the
/// choose count must not exceed the offer, and the skip pay must be
/// the config's.
pub fn parse_card_offer(doc: &Value) -> Result<(RunConfig, CardOffer), String> {
    let what = "card_offer";
    let o = obj(doc, what)?;
    check_fields(
        o,
        &[
            "format", "name", "config", "wave", "offered", "choose_n", "skip_pay",
        ],
        what,
    )?;
    if str_field(o, "format", what)? != CARD_OFFER_FORMAT {
        return Err(refuse(
            "E_FORMAT",
            format!("{what}.format must be `{CARD_OFFER_FORMAT}`"),
        ));
    }
    let name = str_field(o, "name", what)?.to_string();
    check_slug(&name, what)?;
    let cfg = parse_run_config(field(o, "config", what)?)?;
    let wave = u64_field(o, "wave", what)?;
    let mut offered = Vec::new();
    for (i, c) in arr_field(o, "offered", what)?.iter().enumerate() {
        let card = c.as_str().ok_or_else(|| {
            refuse(
                "E_FIELD_TYPE",
                format!("card_offer.offered[{i}]: expected a string"),
            )
        })?;
        check_slug(card, "card_offer.offered")?;
        if offered.iter().any(|seen: &String| seen == card) {
            return Err(refuse(
                "E_CARD_OFFER_DUPLICATE",
                format!("card_offer: card `{card}` is offered twice"),
            ));
        }
        offered.push(card.to_string());
    }
    if offered.is_empty() {
        return Err(refuse("E_CARD_OFFER_EMPTY", "card_offer.offered is empty"));
    }
    let choose_n = u64_field(o, "choose_n", what)?;
    let skip_pay = u64_field(o, "skip_pay", what)?;
    if wave == 0 || wave % cfg.card_interval_waves != 0 {
        return Err(refuse(
            "E_CARD_OFFER_OFF_INTERVAL",
            format!(
                "card_offer: wave {wave} is not an offer wave (offers fall every {} waves)",
                cfg.card_interval_waves
            ),
        ));
    }
    if choose_n > offered.len() as u64 {
        return Err(refuse(
            "E_CARD_CHOOSE_EXCEEDS_OFFER",
            format!(
                "card_offer: choose_n {choose_n} exceeds the offer size {}",
                offered.len()
            ),
        ));
    }
    if choose_n != cfg.card_choose_n {
        return Err(refuse(
            "E_CARD_CHOOSE_MISMATCH",
            format!(
                "card_offer: choose_n {choose_n} does not match the run config's card_choose_n {}",
                cfg.card_choose_n
            ),
        ));
    }
    if skip_pay != cfg.card_skip_pay {
        return Err(refuse(
            "E_CARD_SKIP_PAY_MISMATCH",
            format!(
                "card_offer: skip_pay {skip_pay} does not match the run config's card_skip_pay {}",
                cfg.card_skip_pay
            ),
        ));
    }
    Ok((
        cfg,
        CardOffer {
            name,
            wave,
            offered,
            choose_n,
            skip_pay,
        },
    ))
}

// ---------------------------------------------------------------------------
// Declaration faces (shared by the MCP tools and the CLI faces)
// ---------------------------------------------------------------------------

fn declared(doc: &Value, summary: Value) -> Value {
    let canonical = canonical_json(doc);
    json!({
        "canonical": canonical,
        "sha256": sha256_hex(canonical.as_bytes()),
        "summary": summary,
    })
}

/// Declare a run config: validate the document and return its
/// canonical bytes + SHA-256 + a derived summary (the first waves'
/// budgets and placement costs, derived — never declared).
pub fn declare_run_config(document: &str) -> Result<Value, String> {
    let doc = parse_document(document, "run_config document")?;
    let cfg = parse_run_config(&doc)?;
    let summary = json!({
        "format": RUN_CONFIG_FORMAT,
        "name": cfg.name,
        "derived_budgets_first_waves": (1..=3).map(|w| cfg.budget_for_wave(w)).collect::<Vec<_>>(),
        "derived_placement_costs_first": (1..=3).map(|n| cfg.placement_cost(n)).collect::<Vec<_>>(),
        "enemy_cap": cfg.enemy_cap,
    });
    Ok(declared(&doc, summary))
}

/// Declare a wave table against its embedded run config.
pub fn declare_wave_table(document: &str) -> Result<Value, String> {
    let doc = parse_document(document, "wave_table document")?;
    let (cfg, table) = parse_wave_table(&doc)?;
    let last = table.waves.last().expect("waves non-empty (validated)");
    let summary = json!({
        "format": WAVE_TABLE_FORMAT,
        "name": table.name,
        "config_name": cfg.name,
        "waves": table.waves.len(),
        "tiers": table.tiers.len(),
        "total_enemies": table.waves.iter().map(|w| w.enemies).sum::<u64>(),
        "final_wave_budget_cap": cfg.budget_for_wave(last.wave),
    });
    Ok(declared(&doc, summary))
}

/// Declare a card offer against its embedded run config.
pub fn declare_card_offer(document: &str) -> Result<Value, String> {
    let doc = parse_document(document, "card_offer document")?;
    let (cfg, offer) = parse_card_offer(&doc)?;
    let summary = json!({
        "format": CARD_OFFER_FORMAT,
        "name": offer.name,
        "config_name": cfg.name,
        "wave": offer.wave,
        "offered": offer.offered.len(),
        "choose_n": offer.choose_n,
        "skip_pay": offer.skip_pay,
    });
    Ok(declared(&doc, summary))
}

// ---------------------------------------------------------------------------
// Deterministic economy simulation
// ---------------------------------------------------------------------------

/// SplitMix64: the simulation's only randomness source, seeded by
/// the run config — the same script over the same config always
/// produces the same report, byte for byte.
struct SplitMix64(u64);

impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

struct WaveScript {
    kills_ms: Vec<u64>,
    loot_gained: u64,
    placements: u64,
    removals: u64,
    fallen_attack: Vec<u64>,
    card_action: Option<String>,
    outcome: String,
}

fn parse_sim_script(doc: &Value, wave_count: usize) -> Result<Vec<WaveScript>, String> {
    let what = "sim_script";
    let o = obj(doc, what)?;
    check_fields(o, &["format", "waves"], what)?;
    if str_field(o, "format", what)? != SIM_SCRIPT_FORMAT {
        return Err(refuse(
            "E_FORMAT",
            format!("{what}.format must be `{SIM_SCRIPT_FORMAT}`"),
        ));
    }
    let rows = arr_field(o, "waves", what)?;
    if rows.len() != wave_count {
        return Err(refuse(
            "E_SIM_WAVE_COUNT",
            format!(
                "sim_script: {} wave scripts for a {}-wave table",
                rows.len(),
                wave_count
            ),
        ));
    }
    let mut out = Vec::new();
    for (i, r) in rows.iter().enumerate() {
        let ww = format!("sim_script.waves[{i}]");
        let ro = obj(r, &ww)?;
        check_fields(
            ro,
            &[
                "kills_ms",
                "loot_gained",
                "placements",
                "removals",
                "fallen_attack",
                "card_action",
                "outcome",
            ],
            &ww,
        )?;
        let mut kills_ms = Vec::new();
        for k in arr_field(ro, "kills_ms", &ww)? {
            kills_ms.push(k.as_u64().ok_or_else(|| {
                refuse(
                    "E_FIELD_TYPE",
                    format!("{ww}.kills_ms: expected unsigned integers"),
                )
            })?);
        }
        if kills_ms.windows(2).any(|pair| pair[1] < pair[0]) {
            return Err(refuse(
                "E_SIM_KILL_ORDER",
                format!("{ww}.kills_ms must be non-decreasing (kill timestamps within the wave)"),
            ));
        }
        let mut fallen_attack = Vec::new();
        for f in arr_field(ro, "fallen_attack", &ww)? {
            fallen_attack.push(f.as_u64().ok_or_else(|| {
                refuse(
                    "E_FIELD_TYPE",
                    format!("{ww}.fallen_attack: expected unsigned integers"),
                )
            })?);
        }
        let card_action = match ro.get("card_action") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                v.as_str()
                    .ok_or_else(|| {
                        refuse(
                            "E_FIELD_TYPE",
                            format!("{ww}.card_action: expected a string or null"),
                        )
                    })?
                    .to_string(),
            ),
        };
        if let Some(action) = &card_action
            && action != "choose"
            && action != "skip"
        {
            return Err(refuse(
                "E_SIM_CARD_ACTION",
                format!("{ww}.card_action `{action}` is not `choose` or `skip`"),
            ));
        }
        let outcome = str_field(ro, "outcome", &ww)?.to_string();
        if outcome != "clear" && outcome != "retreat" && outcome != "defeat" {
            return Err(refuse(
                "E_SIM_OUTCOME",
                format!("{ww}.outcome `{outcome}` is not `clear`, `retreat`, or `defeat`"),
            ));
        }
        out.push(WaveScript {
            kills_ms,
            loot_gained: u64_field(ro, "loot_gained", &ww)?,
            placements: u64_field(ro, "placements", &ww)?,
            removals: u64_field(ro, "removals", &ww)?,
            fallen_attack,
            card_action,
            outcome,
        });
    }
    Ok(out)
}

/// Run the deterministic economy simulation over a validated config
/// + wave table + script and return the canonical report bytes.
/// Pure: no clock, no ambient state — the defection rolls come from
/// the config-seeded SplitMix64 stream, in wave/fallen order.
pub fn simulate_run(table_doc: &Value, script_doc: &Value) -> Result<String, String> {
    let (cfg, table) = parse_wave_table(table_doc)?;
    let script = parse_sim_script(script_doc, table.waves.len())?;

    let mut rng = SplitMix64(cfg.seed);
    let mut banked: u64 = 0;
    let mut unsecured: u64 = 0;
    let mut placement_stack: Vec<u64> = Vec::new();
    let mut placement_spend: u64 = 0;
    let mut refund_total: u64 = 0;
    let mut defections_total: u64 = 0;
    let mut offers_taken: u64 = 0;
    let mut offers_skipped: u64 = 0;
    let mut hit_stop_total: u64 = 0;
    let mut slow_mo_total: u64 = 0;
    let mut ended: Option<String> = None;
    let mut wave_reports = Vec::new();

    for (row, script_row) in table.waves.iter().zip(script.iter()) {
        if ended.is_some() {
            return Err(refuse(
                "E_SIM_WAVE_AFTER_END",
                format!(
                    "sim: wave {} is scripted after the run already ended",
                    row.wave
                ),
            ));
        }
        let tier = table
            .tier_for_wave(row.wave)
            .expect("validated wave table covers every wave");
        let enemy_hp = RunConfig::tier_stat(cfg.base_enemy_hp, tier.hp_bonus_bp);
        let enemy_attack = RunConfig::tier_stat(cfg.base_enemy_attack, tier.attack_bonus_bp);

        // Placements: the global n-th placement ladder; removals
        // refund the most recent placement's cost at the refund rate.
        let mut wave_spend = 0u64;
        for _ in 0..script_row.placements {
            let n = placement_stack.len() as u64 + 1;
            let cost = cfg.placement_cost(n);
            placement_stack.push(cost);
            wave_spend += cost;
        }
        placement_spend += wave_spend;
        for _ in 0..script_row.removals {
            let Some(cost) = placement_stack.pop() else {
                return Err(refuse(
                    "E_SIM_REMOVAL_UNDERFLOW",
                    format!(
                        "sim wave {}: removal with no live placement to refund",
                        row.wave
                    ),
                ));
            };
            refund_total += cfg.placement_refund(cost);
        }

        // Loot: gains land unsecured; only a retreat banks them in
        // full. Defeat banks the fixed retain rate and ends the run.
        unsecured += script_row.loot_gained;
        let mut wave_banked = 0u64;
        match script_row.outcome.as_str() {
            "retreat" => {
                wave_banked = unsecured;
                banked += unsecured;
                unsecured = 0;
            }
            "defeat" => {
                wave_banked = cfg.defeat_retained(unsecured);
                banked += wave_banked;
                unsecured = 0;
                ended = Some("defeat".to_string());
            }
            _ => {}
        }

        // Defection: one roll per fallen unit, in order; a roll
        // below the probability defects, capped per wave.
        let mut wave_defections = 0u64;
        let mut defected_attack_total = 0u64;
        for attack in &script_row.fallen_attack {
            let roll_bp = rng.next_u64() % 10_000;
            if roll_bp < cfg.defection_probability_bp
                && wave_defections < cfg.defection_cap_per_wave
            {
                wave_defections += 1;
                defected_attack_total += cfg.defected_stat(*attack);
            }
        }
        defections_total += wave_defections;

        // Card offer: due every k waves. Skip pays the config's
        // skip pay straight into the bank; choose takes the offer.
        let offer_due = row.wave % cfg.card_interval_waves == 0;
        let mut card = "none";
        if offer_due {
            match script_row.card_action.as_deref() {
                Some("skip") => {
                    offers_skipped += 1;
                    banked += cfg.card_skip_pay;
                    card = "skip";
                }
                _ => {
                    offers_taken += 1;
                    card = "choose";
                }
            }
        }

        // Kill chain + multi-kill windows; each multi-kill fires the
        // speed controller once (hit-stop, then slow-mo).
        let mut max_chain = 0u64;
        let mut chain = 0u64;
        let mut prev: Option<u64> = None;
        for t in &script_row.kills_ms {
            match prev {
                Some(p) if t - p <= cfg.kill_chain_window_ms => chain += 1,
                _ => chain = 1,
            }
            max_chain = max_chain.max(chain);
            prev = Some(*t);
        }
        let mut multi_kills = 0u64;
        let mut window_start: Option<u64> = None;
        let mut in_window = 0u64;
        for t in &script_row.kills_ms {
            match window_start {
                Some(s) if t - s <= cfg.multi_kill_window_ms => in_window += 1,
                _ => {
                    window_start = Some(*t);
                    in_window = 1;
                }
            }
            if in_window >= cfg.multi_kill_threshold {
                multi_kills += 1;
                window_start = None;
                in_window = 0;
            }
        }
        hit_stop_total += multi_kills * cfg.hit_stop_ms;
        slow_mo_total += multi_kills * cfg.slow_mo_duration_ms;

        wave_reports.push(json!({
            "wave": row.wave,
            "budget": cfg.budget_for_wave(row.wave),
            "spawned": row.enemies.min(cfg.enemy_cap),
            "enemy_hp": enemy_hp,
            "enemy_attack": enemy_attack,
            "placement_spend": wave_spend,
            "loot_banked": wave_banked,
            "defections": wave_defections,
            "defected_attack_total": defected_attack_total,
            "card": card,
            "max_kill_chain": max_chain,
            "multi_kills": multi_kills,
        }));
    }

    let report = json!({
        "format": SIM_REPORT_FORMAT,
        "config_name": cfg.name,
        "table_name": table.name,
        "waves": wave_reports,
        "banked_loot": banked,
        "unsecured_loot": unsecured,
        "placement_spend_total": placement_spend,
        "refund_total": refund_total,
        "live_placements": placement_stack.len(),
        "defections_total": defections_total,
        "offers_taken": offers_taken,
        "offers_skipped": offers_skipped,
        "hit_stop_ms_total": hit_stop_total,
        "slow_mo_ms_total": slow_mo_total,
        "ended": ended,
    });
    Ok(canonical_json(&report))
}
