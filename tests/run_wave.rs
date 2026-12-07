//! M-41 lumen mirror gates: the run/wave economy forms
//! (`run_wave_declare_config` / `run_wave_declare_wave_table` /
//! `run_wave_declare_card_offer`) and the deterministic economy
//! simulation over them.
//!
//! Every fixture value and name in this file is synthetic, invented
//! for these gates; no value, name, or example from any source
//! title appears here (mechanism only, Bloch).
//!
//! Gate shape (verifier clause): each typed form ships one planted
//! refusal the validator must catch by name; the simulation ships
//! a twin-run determinism gate (same inputs, byte-identical report)
//! plus hand-derived totals for every rule in the family.

use lumen::run_wave::{declare_card_offer, declare_run_config, declare_wave_table, simulate_run};
use serde_json::{Value, json};

fn config_json() -> Value {
    json!({
        "format": "run-wave-config/1",
        "name": "alpha_run",
        "seed": 7,
        "base_budget": 900,
        "budget_growth_bp": 2500,
        "enemy_cap": 12,
        "base_enemy_hp": 100,
        "base_enemy_attack": 20,
        "defeat_loot_retain_bp": 2500,
        "placement_base_cost": 100,
        "placement_step_bp": 5000,
        "placement_refund_bp": 5000,
        "defection_probability_bp": 10000,
        "defection_cap_per_wave": 1,
        "defection_stat_multiplier_milli": 1500,
        "card_interval_waves": 2,
        "card_choose_n": 2,
        "card_skip_pay": 40,
        "kill_chain_window_ms": 800,
        "multi_kill_window_ms": 1000,
        "multi_kill_threshold": 3,
        "hit_stop_ms": 90,
        "slow_mo_speed_milli": 250,
        "slow_mo_duration_ms": 1200
    })
}

fn table_json() -> Value {
    json!({
        "format": "run-wave-table/1",
        "name": "alpha_table",
        "config": config_json(),
        "tiers": [
            {"tier": "tier_a", "first_wave": 1, "last_wave": 2, "hp_bonus_bp": 0, "attack_bonus_bp": 0},
            {"tier": "tier_b", "first_wave": 3, "last_wave": 4, "hp_bonus_bp": 5000, "attack_bonus_bp": 2500}
        ],
        "waves": [
            {"wave": 1, "budget": 1125, "enemies": 5, "tier": "tier_a"},
            {"wave": 2, "budget": 1000, "enemies": 9, "tier": "tier_a"},
            {"wave": 3, "budget": 975, "enemies": 12, "tier": "tier_b"},
            {"wave": 4, "budget": 900, "enemies": 12, "tier": "tier_b"}
        ]
    })
}

fn offer_json() -> Value {
    json!({
        "format": "run-wave-offer/1",
        "name": "alpha_offer",
        "config": config_json(),
        "wave": 4,
        "offered": ["card_a", "card_b", "card_c"],
        "choose_n": 2,
        "skip_pay": 40
    })
}

fn script_json() -> Value {
    json!({
        "format": "run-wave-sim/1",
        "waves": [
            {"kills_ms": [0, 400, 700, 5000], "loot_gained": 100, "placements": 2, "removals": 0,
             "fallen_attack": [200, 300], "card_action": null, "outcome": "clear"},
            {"kills_ms": [], "loot_gained": 50, "placements": 1, "removals": 1,
             "fallen_attack": [], "card_action": "skip", "outcome": "retreat"},
            {"kills_ms": [0, 100, 200, 300], "loot_gained": 80, "placements": 0, "removals": 0,
             "fallen_attack": [400], "card_action": null, "outcome": "clear"},
            {"kills_ms": [], "loot_gained": 20, "placements": 0, "removals": 0,
             "fallen_attack": [], "card_action": "choose", "outcome": "defeat"}
        ]
    })
}

// ---------------------------------------------------------------------------
// declare_run_config
// ---------------------------------------------------------------------------

#[test]
fn run_config_declares_with_derived_summary() {
    let out = declare_run_config(&config_json().to_string()).expect("valid config declares");
    // Derived, hand-checked: budgets floor(900*(1+0.25/w)) for w=1,2,3
    // = 1125, 1012, 975; placement ladder 100, 150, 200 (step 50%).
    assert_eq!(
        out["summary"]["derived_budgets_first_waves"],
        json!([1125, 1012, 975])
    );
    assert_eq!(
        out["summary"]["derived_placement_costs_first"],
        json!([100, 150, 200])
    );
    assert_eq!(out["summary"]["enemy_cap"], json!(12));
}

#[test]
fn run_config_canonical_round_trip_is_byte_identical() {
    let first = declare_run_config(&config_json().to_string()).expect("first declare");
    let canonical = first["canonical"].as_str().expect("canonical text");
    let second = declare_run_config(canonical).expect("canonical re-declares");
    assert_eq!(first["sha256"], second["sha256"]);
    assert_eq!(first["canonical"], second["canonical"]);
}

#[test]
fn run_config_planted_rate_over_100_percent_is_refused_by_name() {
    // Planted control: a defeat retain rate above 100%.
    let mut bad = config_json();
    bad["defeat_loot_retain_bp"] = json!(10001);
    let err = declare_run_config(&bad.to_string()).expect_err("planted config must refuse");
    assert!(
        err.contains("E_RATE_OUT_OF_RANGE"),
        "refusal names the code: {err}"
    );
}

#[test]
fn run_config_planted_slow_mo_at_full_speed_is_refused_by_name() {
    let mut bad = config_json();
    bad["slow_mo_speed_milli"] = json!(1000);
    let err = declare_run_config(&bad.to_string()).expect_err("planted config must refuse");
    assert!(
        err.contains("E_SLOW_MO_NOT_SLOW"),
        "refusal names the code: {err}"
    );
}

// ---------------------------------------------------------------------------
// declare_wave_table
// ---------------------------------------------------------------------------

#[test]
fn wave_table_declares_against_its_config() {
    let out = declare_wave_table(&table_json().to_string()).expect("valid table declares");
    assert_eq!(out["summary"]["waves"], json!(4));
    assert_eq!(out["summary"]["tiers"], json!(2));
    assert_eq!(out["summary"]["total_enemies"], json!(38));
    assert_eq!(out["summary"]["final_wave_budget_cap"], json!(956));
}

#[test]
fn wave_table_planted_budget_over_derived_cap_is_refused_by_name() {
    // Planted control of record: wave 2's derived budget cap is
    // floor(900*(1+0.25/2)) = 1012; declaring 1013 violates the cap.
    let mut bad = table_json();
    bad["waves"][1]["budget"] = json!(1013);
    let err = declare_wave_table(&bad.to_string()).expect_err("planted table must refuse");
    assert!(
        err.contains("E_WAVE_BUDGET_EXCEEDS_DERIVED_CAP"),
        "refusal names the code: {err}"
    );
}

#[test]
fn wave_table_enemy_cap_is_refused_by_name() {
    let mut bad = table_json();
    bad["waves"][0]["enemies"] = json!(13);
    let err = declare_wave_table(&bad.to_string()).expect_err("over-cap table must refuse");
    assert!(
        err.contains("E_WAVE_ENEMY_CAP_EXCEEDED"),
        "refusal names the code: {err}"
    );
}

// ---------------------------------------------------------------------------
// declare_card_offer
// ---------------------------------------------------------------------------

#[test]
fn card_offer_declares_at_an_interval_wave() {
    let out = declare_card_offer(&offer_json().to_string()).expect("valid offer declares");
    assert_eq!(out["summary"]["wave"], json!(4));
    assert_eq!(out["summary"]["offered"], json!(3));
    assert_eq!(out["summary"]["choose_n"], json!(2));
    assert_eq!(out["summary"]["skip_pay"], json!(40));
}

#[test]
fn card_offer_planted_choose_n_exceeding_offer_is_refused_by_name() {
    // Planted control of record: choose 3 from an offer of 2.
    let mut bad = offer_json();
    bad["offered"] = json!(["card_a", "card_b"]);
    bad["choose_n"] = json!(3);
    let err = declare_card_offer(&bad.to_string()).expect_err("planted offer must refuse");
    assert!(
        err.contains("E_CARD_CHOOSE_EXCEEDS_OFFER"),
        "refusal names the code: {err}"
    );
}

#[test]
fn card_offer_off_interval_wave_is_refused_by_name() {
    let mut bad = offer_json();
    bad["wave"] = json!(3);
    let err = declare_card_offer(&bad.to_string()).expect_err("off-interval offer must refuse");
    assert!(
        err.contains("E_CARD_OFFER_OFF_INTERVAL"),
        "refusal names the code: {err}"
    );
}

// ---------------------------------------------------------------------------
// Simulation: twin-run determinism + hand-derived totals
// ---------------------------------------------------------------------------

#[test]
fn simulation_twin_run_is_byte_identical() {
    let first = simulate_run(&table_json(), &script_json()).expect("first run");
    let second = simulate_run(&table_json(), &script_json()).expect("second run");
    assert_eq!(
        first, second,
        "twin runs over the same fixtures must be byte-identical"
    );
}

#[test]
fn simulation_totals_match_hand_derivation() {
    let report_text = simulate_run(&table_json(), &script_json()).expect("run");
    let report: Value = serde_json::from_str(&report_text).expect("report parses");
    // Hand derivation (fixture comments carry the rules):
    // banked = retreat banks 150 (w2) + skip pay 40 (w2)
    //          + defeat retains floor(100 * 25%) = 25 (w4) = 215.
    assert_eq!(report["banked_loot"], json!(215));
    assert_eq!(report["unsecured_loot"], json!(0));
    // Placements: 100 + 150 (w1) + 200 (w2) = 450; one removal
    // refunds floor(200 * 50%) = 100; 3 placed - 1 removed = 2 live.
    assert_eq!(report["placement_spend_total"], json!(450));
    assert_eq!(report["refund_total"], json!(100));
    assert_eq!(report["live_placements"], json!(2));
    // Defection probability 100%, cap 1/wave: w1 and w3 defect one
    // each; defected attack floor(200*1.5)=300, floor(400*1.5)=600.
    assert_eq!(report["defections_total"], json!(2));
    assert_eq!(report["waves"][0]["defected_attack_total"], json!(300));
    assert_eq!(report["waves"][2]["defected_attack_total"], json!(600));
    // Offers due at waves 2 and 4: skip at w2, choose at w4.
    assert_eq!(report["offers_skipped"], json!(1));
    assert_eq!(report["offers_taken"], json!(1));
    // Multi-kills: one in w1, one in w3 -> hit-stop 2*90, slow-mo 2*1200.
    assert_eq!(report["hit_stop_ms_total"], json!(180));
    assert_eq!(report["slow_mo_ms_total"], json!(2400));
    assert_eq!(report["waves"][0]["max_kill_chain"], json!(3));
    assert_eq!(report["waves"][2]["max_kill_chain"], json!(4));
    // Tier bonuses: tier_b hp floor(100*1.5)=150, attack floor(20*1.25)=25.
    assert_eq!(report["waves"][2]["enemy_hp"], json!(150));
    assert_eq!(report["waves"][2]["enemy_attack"], json!(25));
    assert_eq!(report["ended"], json!("defeat"));
}

#[test]
fn simulation_wave_after_defeat_is_refused_by_name() {
    // Positive control for the run-end rule: defeat at wave 3 with a
    // scripted wave 4 must refuse, not silently continue.
    let mut bad = script_json();
    bad["waves"][2]["outcome"] = json!("defeat");
    let err = simulate_run(&table_json(), &bad).expect_err("post-defeat wave must refuse");
    assert!(
        err.contains("E_SIM_WAVE_AFTER_END"),
        "refusal names the code: {err}"
    );
}
