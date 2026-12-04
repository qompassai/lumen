//! Validation half of the suite: golden round-trips and evaluator
//! behaviour over the fixture corpus authored from the packs'
//! measured shapes.

use std::collections::BTreeSet;

use combat_data::{
    builtin_library, compile_lane, parse_attack, parse_collider_set, parse_combo_graph, parse_lane,
    parse_library, serialize_attack, serialize_collider_set, serialize_combo_graph,
    serialize_library, validate_bindings, validate_combo_graph, Phase, RecordKind, Registry,
    StateKind, Telegraph,
};

const ONYX: &str = include_str!("fixtures/onyx_baton.attack.json");
const KOTAMA: &str = include_str!("fixtures/kotama_lunge.attack.json");
const MINIMAL: &str = include_str!("fixtures/minimal_jab.attack.json");
const PHANTOM: &str = include_str!("fixtures/phantom_shot.attack.json");
const MELEE_SET: &str = include_str!("fixtures/melee.colliders.json");
const RANGED_SET: &str = include_str!("fixtures/ranged.colliders.json");
const COMBO: &str = include_str!("fixtures/combo.json");
const KOTAMA_LANE: &str = include_str!("fixtures/kotama_lane.clip-events.json");
const ONYX_SWAP_LANE: &str = include_str!("fixtures/onyx_swap_lane.clip-events.json");

fn roundtrip_attack(doc: &str) {
    let record = parse_attack(doc).expect("fixture parses");
    assert_eq!(serialize_attack(&record), doc, "byte-identical round-trip");
}

#[test]
fn golden_roundtrip_onyx_full_record() {
    roundtrip_attack(ONYX);
}

#[test]
fn golden_roundtrip_kotama_phase_chain_record() {
    roundtrip_attack(KOTAMA);
}

#[test]
fn golden_roundtrip_minimal_record() {
    roundtrip_attack(MINIMAL);
}

#[test]
fn golden_roundtrip_projectile_record() {
    let record = parse_attack(PHANTOM).expect("fixture parses");
    assert_eq!(record.kind, RecordKind::Projectile);
    let spec = record.projectile.expect("projectile block present");
    assert_eq!(spec.max_hits, 1);
    assert_eq!(serialize_attack(&record), PHANTOM);
}

#[test]
fn golden_roundtrip_collider_sets() {
    for doc in [MELEE_SET, RANGED_SET] {
        let set = parse_collider_set(doc).expect("fixture parses");
        assert_eq!(serialize_collider_set(&set), doc);
    }
}

#[test]
fn golden_roundtrip_combo_graph() {
    let graph = parse_combo_graph(COMBO).expect("fixture parses");
    assert_eq!(serialize_combo_graph(&graph), COMBO);
}

#[test]
fn golden_roundtrip_builtin_template_library() {
    let library = builtin_library().expect("builtin library parses");
    assert_eq!(library.templates.len(), StateKind::ALL.len());
    let text = combat_data::templates::BUILTIN_LIBRARY_JSON;
    assert_eq!(serialize_library(&library), text);
    // And a re-parse of a caller-supplied library round-trips too.
    let reparsed = parse_library(text).expect("reparse");
    assert_eq!(reparsed, library);
}

#[test]
fn golden_roundtrip_lanes() {
    for doc in [KOTAMA_LANE, ONYX_SWAP_LANE] {
        let lane = parse_lane(doc).expect("fixture parses");
        assert_eq!(combat_data::serialize_lane(&lane), doc);
    }
}

#[test]
fn minimal_record_uses_kotama_median_defaults() {
    let record = parse_attack(MINIMAL).expect("fixture parses");
    assert_eq!(record.telegraph, None);
    assert_eq!(record.effective_telegraph(), Telegraph::kotama_defaults());
    let t = record.effective_telegraph();
    assert_eq!(t.anticipation_frames, 30);
    assert_eq!(t.active_frames, 18);
    assert_eq!(t.recovery_frames, 38);
    assert_eq!(t.hit_reaction_frames, 54);
    assert_eq!(record.fps, 30);
}

#[test]
fn phase_at_boundaries_kotama_chain() {
    let record = parse_attack(KOTAMA).expect("fixture parses");
    assert_eq!(record.phase_at(0), Phase::Anticipation);
    assert_eq!(record.phase_at(29), Phase::Anticipation);
    assert_eq!(record.phase_at(30), Phase::Active);
    assert_eq!(record.phase_at(47), Phase::Active);
    assert_eq!(record.phase_at(48), Phase::Recovery);
    assert_eq!(record.phase_at(85), Phase::Recovery);
    assert_eq!(record.phase_at(86), Phase::Finished);
    assert_eq!(record.phase_at(10_000), Phase::Finished);
}

#[test]
fn windows_at_boundaries() {
    let record = parse_attack(KOTAMA).expect("fixture parses");
    assert_eq!(record.windows_at(29).count(), 0);
    let at_open: Vec<&str> = record
        .windows_at(30)
        .map(|w| w.hitbox_preset.as_str())
        .collect();
    assert_eq!(at_open, ["preset-lunge"]);
    assert_eq!(record.windows_at(47).count(), 1);
    assert_eq!(record.windows_at(48).count(), 0);
}

#[test]
fn combo_followups_carry_forgiveness() {
    let graph = parse_combo_graph(COMBO).expect("fixture parses");
    let followups: Vec<(&str, u32)> = graph
        .followups("atk-onyx-baton-swing")
        .map(|e| (e.to.as_str(), e.forgiveness_frames))
        .collect();
    assert_eq!(
        followups,
        [("atk-kotama-lunge", 8), ("atk-phantom-shot", 6)]
    );
    assert_eq!(graph.followups("atk-phantom-shot").count(), 0);
}

#[test]
fn combo_graph_with_exit_cycle_validates() {
    // The golden graph contains a 3-cycle (kotama -> minimal -> onyx
    // -> kotama) WITH an exit (onyx -> phantom): legal.
    let graph = parse_combo_graph(COMBO).expect("fixture parses");
    let ids: BTreeSet<String> = [
        "atk-onyx-baton-swing",
        "atk-kotama-lunge",
        "atk-minimal-jab",
        "atk-phantom-shot",
    ]
    .iter()
    .map(std::string::ToString::to_string)
    .collect();
    validate_combo_graph(&graph, &ids).expect("cycle with exit is legal");
}

#[test]
fn bindings_validate_against_registries() {
    let melee = parse_collider_set(MELEE_SET).expect("set parses");
    let ranged = parse_collider_set(RANGED_SET).expect("set parses");
    let templates = builtin_library().expect("library parses");
    let clips: BTreeSet<String> = [
        "clip-onyx-baton-swing",
        "clip-kotama-lunge",
        "clip-minimal-jab",
        "clip-phantom-shot",
    ]
    .iter()
    .map(std::string::ToString::to_string)
    .collect();
    let sets = [melee, ranged];
    let registry = Registry {
        clip_ids: &clips,
        collider_sets: &sets,
        templates: &templates,
    };
    for doc in [ONYX, KOTAMA, MINIMAL, PHANTOM] {
        let record = parse_attack(doc).expect("fixture parses");
        validate_bindings(&record, &registry).expect("bindings resolve");
    }
}

#[test]
fn lane_hitbox_swap_compiles_to_two_windows() {
    let lane = parse_lane(ONYX_SWAP_LANE).expect("fixture parses");
    let compiled = compile_lane(&lane).expect("lane compiles");
    assert_eq!(compiled.windows.len(), 2);
    assert_eq!(compiled.windows[0].start_frame, 30);
    assert_eq!(compiled.windows[0].end_frame, 38);
    assert_eq!(compiled.windows[0].hitbox_preset, "preset-heavy-arc");
    assert_eq!(compiled.windows[1].start_frame, 38);
    assert_eq!(compiled.windows[1].end_frame, 44);
    assert_eq!(compiled.windows[1].hitbox_preset, "preset-jab");
}

#[test]
fn builtin_library_covers_mec6_vocabulary() {
    let library = builtin_library().expect("library parses");
    for kind in StateKind::ALL {
        assert!(
            library.templates.iter().any(|t| t.kind == kind),
            "missing template kind {}",
            kind.as_str()
        );
    }
    let attack = library.get("tpl-attack").expect("tpl-attack exists");
    assert_eq!(attack.param("windup_scale_milli"), Some(1000));
    let leash = library
        .get("tpl-leash-idle")
        .expect("tpl-leash-idle exists");
    assert_eq!(leash.kind, StateKind::LeashIdle);
    assert_eq!(leash.param("leash_radius_milli"), Some(4000));
}

#[test]
fn evaluator_twin_run_in_process() {
    // The evaluator half of the determinism gate: two full trace
    // builds over the golden corpus must be byte-identical. (The
    // cross-process twin-run runs through the eval_dump bin.)
    let trace = |docs: &[&str]| -> String {
        let mut lines: Vec<String> = Vec::new();
        for doc in docs {
            let record = parse_attack(doc).expect("fixture parses");
            for frame in 0..=record.total_frames() {
                let presets: Vec<&str> = record
                    .windows_at(frame)
                    .map(|w| w.hitbox_preset.as_str())
                    .collect();
                lines.push(format!(
                    "{} {} {} [{}]",
                    record.id,
                    frame,
                    record.phase_at(frame).as_str(),
                    presets.join(",")
                ));
            }
        }
        lines.join("\n")
    };
    let docs = [ONYX, KOTAMA, MINIMAL, PHANTOM];
    assert_eq!(trace(&docs), trace(&docs));
}
