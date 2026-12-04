//! Adversarial half of the suite: every malformed or dangling input
//! is refused by name, or handled exactly per spec — none is silently
//! accepted.

use std::collections::BTreeSet;

use combat_data::{
    builtin_library, parse_attack, parse_collider_set, parse_combo_graph, parse_lane,
    parse_library, validate_bindings, validate_combo_graph, Registry, StateTemplateLibrary,
};

const ONYX: &str = include_str!("fixtures/onyx_baton.attack.json");
const KOTAMA: &str = include_str!("fixtures/kotama_lunge.attack.json");
const MELEE_SET: &str = include_str!("fixtures/melee.colliders.json");

fn expect_refusal(doc: &str, name: &str) {
    let err = parse_attack(doc).expect_err("document must be refused");
    assert_eq!(err.name(), name, "refused by name: {err}");
}

#[test]
fn unknown_field_refused() {
    let doctored = KOTAMA.replacen("{\"format\"", "{\"bogus_field\":1,\"format\"", 1);
    assert_ne!(doctored, KOTAMA);
    expect_refusal(&doctored, "UnknownField");
}

#[test]
fn negative_hitstop_duration_refused() {
    let doctored = ONYX.replace(
        "\"speed_milli\":100,\"duration_frames\":6",
        "\"speed_milli\":100,\"duration_frames\":-6",
    );
    assert_ne!(doctored, ONYX);
    expect_refusal(&doctored, "NegativeDuration");
}

#[test]
fn negative_phase_duration_refused() {
    let doctored = KOTAMA.replace("\"anticipation_frames\":30", "\"anticipation_frames\":-30");
    assert_ne!(doctored, KOTAMA);
    expect_refusal(&doctored, "NegativeDuration");
}

#[test]
fn window_end_before_start_refused() {
    let doctored = KOTAMA.replace(
        "\"start_frame\":30,\"end_frame\":48",
        "\"start_frame\":30,\"end_frame\":20",
    );
    assert_ne!(doctored, KOTAMA);
    expect_refusal(&doctored, "WindowEndBeforeStart");
}

#[test]
fn knockdown_policy_absent_refused() {
    let doctored = KOTAMA.replace("\"knockdown_policy\":\"never\",", "");
    assert_ne!(doctored, KOTAMA);
    expect_refusal(&doctored, "MissingKnockdownPolicy");
}

#[test]
fn phase_overflow_refused() {
    let doctored = KOTAMA.replace(
        "\"anticipation_frames\":30",
        "\"anticipation_frames\":4294967295",
    );
    assert_ne!(doctored, KOTAMA);
    expect_refusal(&doctored, "PhaseOverflow");
}

#[test]
fn float_in_document_refused() {
    let doctored = KOTAMA.replace("\"hp_damage\":12", "\"hp_damage\":12.5");
    assert_ne!(doctored, KOTAMA);
    expect_refusal(&doctored, "NonIntegerNumber");
}

#[test]
fn duplicate_json_key_refused() {
    let doc = "{\"format\":\"attack/1\",\"format\":\"attack/1\"}";
    expect_refusal(doc, "DuplicateKey");
}

#[test]
fn unknown_enum_value_refused() {
    let doctored = KOTAMA.replace("\"damage_type\":\"slash\"", "\"damage_type\":\"plasma\"");
    assert_ne!(doctored, KOTAMA);
    expect_refusal(&doctored, "UnknownEnumValue");
}

#[test]
fn trailing_content_refused() {
    let doctored = format!("{KOTAMA} garbage");
    expect_refusal(&doctored, "TrailingContent");
}

#[test]
fn dangling_collider_set_ref_refused() {
    let record = parse_attack(KOTAMA).expect("fixture parses");
    let templates = builtin_library().expect("library parses");
    let clips: BTreeSet<String> = ["clip-kotama-lunge".to_string()].into_iter().collect();
    let registry = Registry {
        clip_ids: &clips,
        collider_sets: &[],
        templates: &templates,
    };
    let err = validate_bindings(&record, &registry).expect_err("must be refused");
    assert_eq!(err.name(), "DanglingColliderSetRef");
}

#[test]
fn dangling_clip_ref_refused() {
    let record = parse_attack(KOTAMA).expect("fixture parses");
    let set = parse_collider_set(MELEE_SET).expect("set parses");
    let templates = builtin_library().expect("library parses");
    let clips: BTreeSet<String> = BTreeSet::new();
    let sets = [set];
    let registry = Registry {
        clip_ids: &clips,
        collider_sets: &sets,
        templates: &templates,
    };
    let err = validate_bindings(&record, &registry).expect_err("must be refused");
    assert_eq!(err.name(), "DanglingClipRef");
}

#[test]
fn dangling_hitbox_preset_refused() {
    let doctored = KOTAMA.replace(
        "\"hitbox_preset\":\"preset-lunge\"",
        "\"hitbox_preset\":\"preset-nope\"",
    );
    assert_ne!(doctored, KOTAMA);
    let record = parse_attack(&doctored).expect("shape still parses");
    let set = parse_collider_set(MELEE_SET).expect("set parses");
    let templates = builtin_library().expect("library parses");
    let clips: BTreeSet<String> = ["clip-kotama-lunge".to_string()].into_iter().collect();
    let sets = [set];
    let registry = Registry {
        clip_ids: &clips,
        collider_sets: &sets,
        templates: &templates,
    };
    let err = validate_bindings(&record, &registry).expect_err("must be refused");
    assert_eq!(err.name(), "DanglingHitboxPreset");
}

#[test]
fn dangling_state_template_ref_refused() {
    let record = parse_attack(KOTAMA).expect("fixture parses");
    let set = parse_collider_set(MELEE_SET).expect("set parses");
    let empty = StateTemplateLibrary {
        templates: Vec::new(),
    };
    let clips: BTreeSet<String> = ["clip-kotama-lunge".to_string()].into_iter().collect();
    let sets = [set];
    let registry = Registry {
        clip_ids: &clips,
        collider_sets: &sets,
        templates: &empty,
    };
    let err = validate_bindings(&record, &registry).expect_err("must be refused");
    assert_eq!(err.name(), "DanglingStateTemplateRef");
}

#[test]
fn dangling_combo_ref_refused() {
    let graph = parse_combo_graph(
        "{\"format\":\"combo-graph/1\",\"edges\":[{\"from\":\"atk-a\",\"to\":\"atk-ghost\",\"forgiveness_frames\":5}]}",
    )
    .expect("graph parses");
    let ids: BTreeSet<String> = ["atk-a".to_string()].into_iter().collect();
    let err = validate_combo_graph(&graph, &ids).expect_err("must be refused");
    assert_eq!(err.name(), "DanglingComboRef");
}

#[test]
fn combo_cycle_without_exit_refused() {
    let graph = parse_combo_graph(
        "{\"format\":\"combo-graph/1\",\"edges\":[{\"from\":\"atk-a\",\"to\":\"atk-b\",\"forgiveness_frames\":5},{\"from\":\"atk-b\",\"to\":\"atk-a\",\"forgiveness_frames\":5}]}",
    )
    .expect("graph parses");
    let ids: BTreeSet<String> = ["atk-a".to_string(), "atk-b".to_string()]
        .into_iter()
        .collect();
    let err = validate_combo_graph(&graph, &ids).expect_err("must be refused");
    assert_eq!(err.name(), "ComboCycleNoExit");
    // The same cycle WITH an exit is handled per spec: accepted.
    let with_exit = parse_combo_graph(
        "{\"format\":\"combo-graph/1\",\"edges\":[{\"from\":\"atk-a\",\"to\":\"atk-b\",\"forgiveness_frames\":5},{\"from\":\"atk-b\",\"to\":\"atk-a\",\"forgiveness_frames\":5},{\"from\":\"atk-b\",\"to\":\"atk-c\",\"forgiveness_frames\":5}]}",
    )
    .expect("graph parses");
    let ids3: BTreeSet<String> = [
        "atk-a".to_string(),
        "atk-b".to_string(),
        "atk-c".to_string(),
    ]
    .into_iter()
    .collect();
    validate_combo_graph(&with_exit, &ids3).expect("cycle with exit is legal");
}

#[test]
fn lane_close_without_open_refused() {
    let lane = "{\"format\":\"clip-events/1\",\"clip_ref\":\"clip-x\",\"fps\":30,\"events\":[{\"frame\":10,\"kind\":\"hit_detect_off\"}]}";
    let parsed = parse_lane(lane).expect("lane parses");
    let err = combat_data::compile_lane(&parsed).expect_err("must be refused");
    assert_eq!(err.name(), "LaneWindowWithoutOpen");
}

#[test]
fn lane_events_out_of_order_refused() {
    let lane = "{\"format\":\"clip-events/1\",\"clip_ref\":\"clip-x\",\"fps\":30,\"events\":[{\"frame\":30,\"kind\":\"hit_detect_on\",\"preset\":\"preset-jab\"},{\"frame\":20,\"kind\":\"hit_detect_off\"}]}";
    let parsed = parse_lane(lane).expect("lane parses");
    let err = combat_data::compile_lane(&parsed).expect_err("must be refused");
    assert_eq!(err.name(), "LaneEventOutOfOrder");
}

#[test]
fn lane_unclosed_window_refused() {
    let lane = "{\"format\":\"clip-events/1\",\"clip_ref\":\"clip-x\",\"fps\":30,\"events\":[{\"frame\":30,\"kind\":\"hit_detect_on\",\"preset\":\"preset-jab\"}]}";
    let parsed = parse_lane(lane).expect("lane parses");
    let err = combat_data::compile_lane(&parsed).expect_err("must be refused");
    assert_eq!(err.name(), "LaneUnclosedWindow");
}

#[test]
fn preset_with_no_shapes_refused() {
    let doc = "{\"format\":\"collider-set/1\",\"id\":\"cset-x\",\"presets\":[{\"id\":\"preset-x\",\"shapes\":[]}]}";
    let err = parse_collider_set(doc).expect_err("must be refused");
    assert_eq!(err.name(), "PresetHasNoShapes");
}

#[test]
fn non_positive_extent_refused() {
    let doc = "{\"format\":\"collider-set/1\",\"id\":\"cset-x\",\"presets\":[{\"id\":\"preset-x\",\"shapes\":[{\"kind\":\"sphere\",\"center_milli\":[0,0,0],\"radius_milli\":0}]}]}";
    let err = parse_collider_set(doc).expect_err("must be refused");
    assert_eq!(err.name(), "NonPositiveExtent");
}

#[test]
fn unknown_template_param_refused() {
    let doc = "{\"format\":\"state-templates/1\",\"templates\":[{\"id\":\"tpl-x\",\"kind\":\"short_stun\",\"params\":[{\"name\":\"bogus_param\",\"value\":1}]}]}";
    let err = parse_library(doc).expect_err("must be refused");
    assert_eq!(err.name(), "UnknownTemplateParam");
}

#[test]
fn template_param_out_of_range_refused() {
    let doc = "{\"format\":\"state-templates/1\",\"templates\":[{\"id\":\"tpl-x\",\"kind\":\"short_stun\",\"params\":[{\"name\":\"duration_frames\",\"value\":99999}]}]}";
    let err = parse_library(doc).expect_err("must be refused");
    assert_eq!(err.name(), "TemplateParamOutOfRange");
}
