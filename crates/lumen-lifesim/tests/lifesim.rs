//! Gate tests for lifesim/1. All fixtures are synthetic: invented
//! ids, invented values, no source-title content anywhere.
//!
//! Verifier discipline: every refusal gate ships its positive
//! control in the same file — a valid document that the same
//! validator accepts (the `valid_*` tests), so a validator that
//! refused everything would fail here too.

use lumen_lifesim::{
    ScheduleState, affection_bonus, canonical_json, declare_stat_block, location_accessible,
    resolve_events, upsert_schedule,
};
use serde_json::json;
use std::collections::BTreeSet;

fn valid_stat_block() -> serde_json::Value {
    json!({
        "format": "lifesim/1",
        "money": 40,
        "level": 3,
        "energy_current": 12,
        "energy_base_cap": 10,
        "energy_growth_per_level": 2,
        "energy_cap": 16,
        "stamina_current": 5,
        "stamina_max": 8,
        "exp": 250,
        "exp_per_skill_point": 100,
        "skill_points_spent": 1,
        "skill_points": 1,
        "traits": ["trait_alpha", "trait_beta"]
    })
}

fn valid_schedule() -> serde_json::Value {
    json!({
        "format": "lifesim/1",
        "days": 7,
        "slots": ["morning", "evening", "night"],
        "predicates": ["pred_ready", "pred_done"],
        "locations": [
            {"id": "loc_open"},
            {"id": "loc_gated", "night_unlock_flag": "flag_key"}
        ],
        "events": [
            {"id": "ev_once", "day": 1, "slot": "morning", "predicate": "pred_ready", "one_shot": true, "location": "loc_open"},
            {"id": "ev_daily", "day": 1, "slot": "morning"}
        ],
        "missions": [
            {"id": "ms_alpha", "predicate": "pred_done"}
        ]
    })
}

#[test]
fn valid_stat_block_accepted_and_round_trips() {
    let block = declare_stat_block(&valid_stat_block()).expect("valid block must be accepted");
    let bytes = canonical_json(&block);
    let reparsed: serde_json::Value = serde_json::from_str(&bytes).unwrap();
    let again = declare_stat_block(&reparsed).expect("round-tripped block must be accepted");
    assert_eq!(canonical_json(&again), bytes);
}

#[test]
fn planted_cap_growth_violation_refused_by_name() {
    // Positive control is valid_stat_block_accepted_and_round_trips.
    let mut doc = valid_stat_block();
    doc["energy_cap"] = json!(15); // rule derives 10 + 2*3 = 16
    let err = declare_stat_block(&doc).unwrap_err();
    assert_eq!(err.code, "LMN-LIFESIM-CAP-GROWTH");
}

#[test]
fn planted_skill_point_violation_refused_by_name() {
    let mut doc = valid_stat_block();
    doc["skill_points"] = json!(2); // rule derives 250/100 - 1 = 1
    let err = declare_stat_block(&doc).unwrap_err();
    assert_eq!(err.code, "LMN-LIFESIM-SKILL-POINTS");
}

#[test]
fn sleep_restores_against_cap() {
    let block = declare_stat_block(&valid_stat_block()).unwrap();
    let slept = block.sleep();
    assert_eq!(slept.energy_current, 16); // the grown cap, not the base cap
    assert_eq!(slept.stamina_current, 8);
    assert_eq!(slept.money, block.money);
    assert_eq!(slept.exp, block.exp);
}

#[test]
fn award_exp_rederives_skill_points() {
    let block = declare_stat_block(&valid_stat_block()).unwrap();
    let grown = block.award_exp(150); // exp 400 -> 400/100 - 1 = 3
    assert_eq!(grown.exp, 400);
    assert_eq!(grown.skill_points, 3);
    // The re-derived block still passes the form's own validator.
    declare_stat_block(&serde_json::to_value(&grown).unwrap()).unwrap();
}

#[test]
fn same_trait_affection_bonus_counts_shared_only() {
    let a = declare_stat_block(&valid_stat_block()).unwrap();
    let mut b_doc = valid_stat_block();
    b_doc["traits"] = json!(["trait_beta", "trait_gamma"]);
    let b = declare_stat_block(&b_doc).unwrap();
    assert_eq!(affection_bonus(&a, &b, 5), 5); // one shared trait
    assert_eq!(affection_bonus(&a, &a, 5), 10); // both shared
}

#[test]
fn valid_schedule_accepted_and_round_trips() {
    let sched = upsert_schedule(&valid_schedule()).expect("valid schedule must be accepted");
    let bytes = canonical_json(&sched);
    let reparsed: serde_json::Value = serde_json::from_str(&bytes).unwrap();
    let again = upsert_schedule(&reparsed).expect("round-tripped schedule must be accepted");
    assert_eq!(canonical_json(&again), bytes);
}

#[test]
fn planted_event_undeclared_predicate_refused_by_name() {
    // Positive control is valid_schedule_accepted_and_round_trips.
    let mut doc = valid_schedule();
    doc["events"][0]["predicate"] = json!("pred_missing");
    let err = upsert_schedule(&doc).unwrap_err();
    assert_eq!(err.code, "LMN-LIFESIM-UNDECLARED-PREDICATE");
    assert!(
        err.detail.contains("ev_once"),
        "refusal names the event: {}",
        err.detail
    );
}

#[test]
fn planted_mission_undeclared_predicate_refused_by_name() {
    let mut doc = valid_schedule();
    doc["missions"][0]["predicate"] = json!("pred_missing");
    let err = upsert_schedule(&doc).unwrap_err();
    assert_eq!(err.code, "LMN-LIFESIM-UNDECLARED-PREDICATE");
    assert!(
        err.detail.contains("ms_alpha"),
        "refusal names the mission: {}",
        err.detail
    );
}

#[test]
fn one_shot_events_are_consumed_recurring_are_not() {
    let sched = upsert_schedule(&valid_schedule()).unwrap();
    let mut state = ScheduleState::default();
    let first = resolve_events(&sched, &mut state, 1, "morning");
    assert_eq!(first, vec!["ev_once".to_string(), "ev_daily".to_string()]);
    let second = resolve_events(&sched, &mut state, 1, "morning");
    assert_eq!(second, vec!["ev_daily".to_string()]);
    // A different slot resolves nothing.
    assert!(resolve_events(&sched, &mut state, 1, "evening").is_empty());
}

#[test]
fn night_gated_location_locked_until_unlock_flag() {
    let sched = upsert_schedule(&valid_schedule()).unwrap();
    let no_flags = BTreeSet::new();
    assert!(!location_accessible(&sched, "loc_gated", true, &no_flags));
    assert!(location_accessible(&sched, "loc_gated", false, &no_flags)); // day: ungated
    let mut flags = BTreeSet::new();
    flags.insert("flag_key".to_string());
    assert!(location_accessible(&sched, "loc_gated", true, &flags));
    assert!(location_accessible(&sched, "loc_open", true, &no_flags)); // no gate declared
    assert!(!location_accessible(
        &sched,
        "loc_missing",
        false,
        &no_flags
    ));
}

#[test]
fn twin_run_determinism_byte_identical() {
    // Two independently parsed copies of the same documents must
    // evaluate to byte-identical canonical output.
    let run = || {
        let block = declare_stat_block(&valid_stat_block()).unwrap();
        let sched = upsert_schedule(&valid_schedule()).unwrap();
        let mut state = ScheduleState::default();
        let mut out = String::new();
        out.push_str(&canonical_json(&block.sleep()));
        out.push_str(&canonical_json(&resolve_events(
            &sched, &mut state, 1, "morning",
        )));
        out.push_str(&canonical_json(&state));
        out.push_str(&canonical_json(&resolve_events(
            &sched, &mut state, 1, "morning",
        )));
        out
    };
    assert_eq!(run(), run());
}
