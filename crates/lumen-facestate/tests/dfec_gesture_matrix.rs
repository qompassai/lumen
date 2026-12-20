//! Gesture-matrix gates for lumen's DFEC equivalent
//! (SPEC.md Part A). Half validation, half adversarial, per
//! estate test discipline. These are the equivalents of the
//! torogao-side lane's 13-test battery, run against lumen's
//! own implementation of the same spec; the freeze-hash
//! assertion in `generation_is_deterministic` is the
//! cross-engine equivalence proof (same spec, same grid →
//! same canonical text → same FNV-1a freeze hash).

use lumen_facestate::error::FacestateError;
use lumen_facestate::gesture_matrix::*;

fn grid_with(cells: &[(usize, usize, &str)]) -> GestureGrid<String> {
    let mut grid = GestureGrid::new();
    for &(l, r, clip) in cells {
        grid.set(l, r, Some(clip.to_string()));
    }
    grid
}

fn fnv1a(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[test]
fn cell_index_is_row_major() {
    assert_eq!(cell_index(0, 0), 0);
    assert_eq!(cell_index(0, 7), 7);
    assert_eq!(cell_index(1, 0), 8);
    assert_eq!(cell_index(7, 7), 63);
}

#[test]
fn filled_means_held_and_not_default() {
    let grid = grid_with(&[(0, 0, "neutral"), (1, 0, "fist"), (2, 0, "neutral")]);
    assert!(grid.is_filled(1, 0));
    // A cell holding the default clip itself is not "filled".
    assert!(!grid.is_filled(2, 0));
    assert!(!grid.is_filled(0, 0));
    assert!(!grid.is_filled(5, 5));
}

#[test]
fn filled_with_empty_default_cell() {
    let grid = grid_with(&[(3, 3, "peace")]);
    assert!(grid.is_filled(3, 3));
}

#[test]
fn autofix_axis_and_diagonal_orders() {
    // (0,3): prefers (3,0) over (3,3).
    let grid = grid_with(&[(0, 0, "n"), (3, 0, "a"), (3, 3, "b")]);
    assert_eq!(grid.autofix_source(0, 3), Some((3, 0)));
    let grid = grid_with(&[(0, 0, "n"), (3, 3, "b")]);
    assert_eq!(grid.autofix_source(0, 3), Some((3, 3)));
    // (4,0): prefers (0,4) over (4,4).
    let grid = grid_with(&[(0, 0, "n"), (4, 4, "b")]);
    assert_eq!(grid.autofix_source(4, 0), Some((4, 4)));
    let grid = grid_with(&[(0, 0, "n"), (0, 4, "a"), (4, 4, "b")]);
    assert_eq!(grid.autofix_source(4, 0), Some((0, 4)));
    // (5,5): prefers (5,0) over (0,5).
    let grid = grid_with(&[(0, 0, "n"), (0, 5, "a")]);
    assert_eq!(grid.autofix_source(5, 5), Some((0, 5)));
    let grid = grid_with(&[(0, 0, "n"), (5, 0, "a"), (0, 5, "b")]);
    assert_eq!(grid.autofix_source(5, 5), Some((5, 0)));
}

#[test]
fn autofix_has_no_candidate_off_axis() {
    let grid = grid_with(&[(0, 0, "n"), (2, 0, "a"), (0, 3, "b"), (2, 3, "c")]);
    // Both > 0 and unequal: no candidate even with neighbours set.
    assert_eq!(grid.autofix_source(2, 3), None);
    // The default cell itself never gets an autofix.
    assert_eq!(grid.autofix_source(0, 0), None);
    // Candidate holding the default clip does not count.
    let grid = grid_with(&[(0, 0, "n"), (3, 0, "n")]);
    assert_eq!(grid.autofix_source(0, 3), None);
}

#[test]
fn canonical_index_reduction_rules() {
    // Single-hand pairs reduce to that hand.
    assert_eq!(canonical_index(false, 0, true, 4), Some(4));
    assert_eq!(canonical_index(true, 2, false, 0), Some(2));
    // A zero hand defers to the other.
    assert_eq!(canonical_index(true, 0, true, 6), Some(6));
    assert_eq!(canonical_index(true, 3, true, 0), Some(3));
    // Equal hands reduce to that gesture.
    assert_eq!(canonical_index(true, 3, true, 3), Some(3));
    // Genuine two-hand pairs do not reduce.
    assert_eq!(canonical_index(true, 2, true, 5), None);
    // Neither hand present is invalid.
    assert_eq!(canonical_index(false, 0, false, 0), None);
    // Out-of-range indices are invalid, present or not used.
    assert_eq!(canonical_index(true, 8, false, 0), None);
    assert_eq!(canonical_index(false, 0, true, 99), None);
}

#[test]
fn layer_names_uniquify() {
    assert_eq!(unique_layer_name(&[]), "Facial Gesture Matrix");
    let existing = vec!["Facial Gesture Matrix".to_string()];
    assert_eq!(unique_layer_name(&existing), "Facial Gesture Matrix 2");
    let existing = vec![
        "Facial Gesture Matrix".to_string(),
        "Facial Gesture Matrix 2".to_string(),
        "Facial Gesture Matrix 4".to_string(),
    ];
    assert_eq!(unique_layer_name(&existing), "Facial Gesture Matrix 3");
    // An unrelated suffix gap does not matter when the base is free.
    let existing = vec!["Facial Gesture Matrix 2".to_string()];
    assert_eq!(unique_layer_name(&existing), "Facial Gesture Matrix");
}

#[test]
fn generation_shape_and_content() {
    let grid = grid_with(&[(0, 0, "neutral"), (1, 0, "fist-l"), (0, 1, "fist-r")]);
    let layer = generate_layer(&grid, 0.1, &[], &[]).expect("generation succeeds");
    assert_eq!(layer.name, "Facial Gesture Matrix");
    assert_eq!(layer.weight, 1.0);
    assert_eq!(layer.default_state, 0);
    assert_eq!(
        layer.parameters_to_add,
        vec!["GestureLeft".to_string(), "GestureRight".to_string()]
    );
    assert_eq!(layer.states.len(), 64);
    assert_eq!(layer.transitions.len(), 64);

    let s00 = &layer.states[0];
    assert_eq!(s00.name, "L0 R0 - Default x Default");
    assert_eq!(s00.motion.as_deref(), Some("neutral"));
    assert!(!s00.write_default_values);

    let s10 = &layer.states[cell_index(1, 0)];
    assert_eq!(s10.name, "L1 R0 - Fist x Default");
    assert_eq!(s10.position, (0.0, 85.0));
    assert_eq!(s10.motion.as_deref(), Some("fist-l"));

    // Empty cells fall back to the default clip.
    let s77 = &layer.states[cell_index(7, 7)];
    assert_eq!(s77.name, "L7 R7 - Thumbs Up x Thumbs Up");
    assert_eq!(s77.position, (1750.0, 595.0));
    assert_eq!(s77.motion.as_deref(), Some("neutral"));

    let t35 = &layer.transitions[cell_index(3, 5)];
    assert_eq!(t35.target_cell, cell_index(3, 5));
    assert!(!t35.has_exit_time);
    assert!(t35.has_fixed_duration);
    assert!(!t35.can_transition_to_self);
    assert_eq!(t35.duration, 0.1);
    assert_eq!(t35.conditions[0].parameter, "GestureLeft");
    assert_eq!(t35.conditions[0].equals, 3);
    assert_eq!(t35.conditions[1].parameter, "GestureRight");
    assert_eq!(t35.conditions[1].equals, 5);
}

#[test]
fn generation_respects_existing_int_parameters() {
    let grid = grid_with(&[(0, 0, "neutral")]);
    let params = vec![
        ExistingParam {
            name: "GestureLeft".to_string(),
            kind: ParamKind::Int,
        },
        ExistingParam {
            name: "GestureRight".to_string(),
            kind: ParamKind::Int,
        },
        ExistingParam {
            name: "SomethingElse".to_string(),
            kind: ParamKind::Float,
        },
    ];
    let layer = generate_layer(&grid, 0.25, &[], &params).expect("generation succeeds");
    assert!(layer.parameters_to_add.is_empty());
}

#[test]
fn generation_refuses_wrong_parameter_kind() {
    let grid = grid_with(&[(0, 0, "neutral")]);
    let params = vec![ExistingParam {
        name: "GestureRight".to_string(),
        kind: ParamKind::Bool,
    }];
    let err = generate_layer(&grid, 0.1, &[], &params).unwrap_err();
    assert_eq!(
        err,
        FacestateError::new(
            "TG-FACESTATE-REFUSED",
            "parameter GestureRight exists with a non-integer kind"
        )
    );
}

#[test]
fn generation_refuses_missing_default_and_bad_duration() {
    let empty: GestureGrid<String> = GestureGrid::new();
    assert_eq!(
        generate_layer(&empty, 0.1, &[], &[]).unwrap_err(),
        FacestateError::new(
            "TG-FACESTATE-REFUSED",
            "gesture matrix has no default clip in cell (0, 0)"
        )
    );
    let grid = grid_with(&[(0, 0, "neutral")]);
    assert_eq!(
        generate_layer(&grid, -0.1, &[], &[]).unwrap_err(),
        FacestateError::new(
            "TG-FACESTATE-REFUSED",
            "transition duration must be finite and non-negative"
        )
    );
    assert_eq!(
        generate_layer(&grid, f32::NAN, &[], &[]).unwrap_err(),
        FacestateError::new(
            "TG-FACESTATE-REFUSED",
            "transition duration must be finite and non-negative"
        )
    );
}

#[test]
fn generation_is_deterministic() {
    let grid = grid_with(&[(0, 0, "neutral"), (2, 6, "rock-gun"), (6, 2, "gun-rock")]);
    let a = generate_layer(&grid, 0.15, &[], &[]).unwrap();
    let b = generate_layer(&grid, 0.15, &[], &[]).unwrap();
    assert_eq!(a.canonical_text(), b.canonical_text());
    assert!(
        a.canonical_text()
            .contains("state 2 6 pos 1500 170 motion rock-gun")
    );

    // Cross-engine freeze proof: the DFEC lane's sample grid
    // (the demo grid of record) must produce the canonical
    // text whose FNV-1a is the freeze hash of record,
    // 34c3fe68fdde1529 — identical to the torogao-side
    // build's twin-run hash over the same grid.
    let demo = grid_with(&[
        (0, 0, "neutral"),
        (1, 0, "fist-left"),
        (0, 1, "fist-right"),
        (3, 3, "point-both"),
        (7, 0, "thumbs-left"),
        (5, 5, "rock-both"),
    ]);
    let layer_a = generate_layer(&demo, 0.1, &[], &[]).unwrap();
    let layer_b = generate_layer(&demo, 0.1, &[], &[]).unwrap();
    assert_eq!(layer_a.canonical_text(), layer_b.canonical_text());
    assert_eq!(fnv1a(&layer_a.canonical_text()), 0x34c3_fe68_fdde_1529);
}

#[test]
fn config_record_captures_the_grid() {
    let grid = grid_with(&[(0, 0, "neutral"), (4, 4, "victory-both")]);
    let config = MatrixConfig::from_grid(&grid, "Facial Gesture Matrix".into(), 0.2, true);
    assert_eq!(config.build_mode, "Add");
    assert!(config.preserved_other_layers);
    assert_eq!(config.clips[0].as_deref(), Some("neutral"));
    assert_eq!(
        config.clips[cell_index(4, 4)].as_deref(),
        Some("victory-both")
    );
    assert_eq!(config.clips[cell_index(1, 1)], None);
}
