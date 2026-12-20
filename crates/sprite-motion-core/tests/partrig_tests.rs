//! Lane S1 battery for the PartRig surface (`sprite-part/1`):
//! the Q1 ease table, freeze refusals by name (including the
//! interpolable-cell refusal and the Q3 `[Range]` detectors),
//! clock behaviour per Q2, additive composition per Q5, the
//! flipY derivation, still-sequence parsing per Q7, and D-1397
//! twin-run byte identity.

use sprite_motion_core::partrig::{
    CellMode, Clock, ClockKind, EventClock, EventKey, EventTrack, PartClip, PartDef, PartKey,
    PartSheet, PartTrack, PoseDocument, ReactionTable, StillTail, TrackChannel, TrackKind,
    compile_clip, compose_frame, evaluate_ease, freeze_part_clip, freeze_pose, freeze_sheet,
    freeze_still, mirror_y, parse_frozen_pose, parse_frozen_still, parse_reaction_table,
    parse_still_sequence, pose_document, reaction_table_document, still_document,
};

fn key(phase: f64, pos_x: f64) -> PartKey {
    PartKey {
        phase,
        ease: 1.0,
        ease_back: 0.0,
        pos: [pos_x, 0.0, 0.0],
        euler_deg: [0.0; 3],
        scale: [1.0, 1.0, 1.0],
        uv_cell: Some((0, 0)),
    }
}

fn trs_track(part_id: i32, kind: TrackKind, keys: Vec<PartKey>) -> PartTrack {
    PartTrack {
        part_id,
        label: format!("part{part_id}"),
        channel: TrackChannel::Trs,
        kind,
        cell_mode: CellMode::Stepped,
        keys,
    }
}

fn sheet() -> PartSheet {
    PartSheet {
        name: "sheet".to_string(),
        texture: "atlas".to_string(),
        texture_size: [2048, 2048],
        cell_size: [64, 64],
        ppu_milli: 100_000,
        parts: vec![
            PartDef {
                part_id: 1,
                name: "Body".to_string(),
                home_cell: Some((0, 0)),
                pivot_milli: [0, 0],
                draw_order: 0,
                flip_of: None,
            },
            PartDef {
                part_id: 2,
                name: "FBody".to_string(),
                home_cell: Some((1, 0)),
                pivot_milli: [0, 0],
                draw_order: 1,
                flip_of: Some("Body".to_string()),
            },
        ],
    }
}

fn pose() -> PoseDocument {
    PoseDocument {
        name: "pose".to_string(),
        flip_y: false,
        sheet: sheet(),
        clips: vec![PartClip {
            name: "base".to_string(),
            clock: Clock::new(ClockKind::FemaleLoop, 1000),
            tracks: vec![trs_track(
                1,
                TrackKind::Absolute,
                vec![key(0.0, 0.0), key(0.5, 10.0), key(1.0, 0.0)],
            )],
            events: vec![EventKey {
                phase: 0.5,
                kind: 4,
                param: "p".to_string(),
                volume: 1.0,
            }],
        }],
        event_tracks: vec![EventTrack {
            label: "track".to_string(),
            clock: EventClock::Female,
            keys: vec![EventKey {
                phase: 0.25,
                kind: 1,
                param: String::new(),
                volume: 0.5,
            }],
        }],
    }
}

// ---------------------------------------------------------------- ease (Q1)

#[test]
fn ease_linear_smooth_blend() {
    // Row 2: ease 0 -> linear.
    assert!((evaluate_ease(0.25, 0.0, 0.0) - 0.25).abs() < 1e-12);
    // Row 3: ease 1 -> smoothstep; 0.25 -> 0.15625, 0.5 -> 0.5.
    assert!((evaluate_ease(0.25, 1.0, 0.0) - 0.15625).abs() < 1e-12);
    assert!((evaluate_ease(0.5, 1.0, 0.0) - 0.5).abs() < 1e-12);
    // Row 4: ease 0.5 -> halfway between linear and smooth.
    assert!((evaluate_ease(0.25, 0.5, 0.0) - 0.203125).abs() < 1e-12);
}

#[test]
fn ease_back_overshoots_and_ignores_ease() {
    // Row 1 with easeBack = 1: s = 1.70158 * 1.525 = 2.5949095.
    // u = 0.25 -> v = 0.5 -> w = 0.25 * ((s+1)*0.5 - s) / 2 < 0.
    let w = evaluate_ease(0.25, 0.0, 1.0);
    assert!((w - -0.099_681_843_75).abs() < 1e-9, "w = {w}");
    assert!(w < 0.0, "Back must overshoot below the from key");
    // ease is ignored on the Back branch.
    assert_eq!(evaluate_ease(0.25, 1.0, 1.0), w);
    // Endpoints still pin.
    assert!((evaluate_ease(0.0, 0.0, 2.0)).abs() < 1e-12);
    assert!((evaluate_ease(1.0, 0.0, 2.0) - 1.0).abs() < 1e-12);
    // The second half overshoots above 1 symmetrically.
    assert!(evaluate_ease(0.75, 0.0, 1.0) > 1.0);
}

#[test]
fn ease_back_threshold_is_strict() {
    // easeBack = 0.001 exactly takes the smooth/blend path.
    assert_eq!(
        evaluate_ease(0.25, 1.0, 0.001),
        evaluate_ease(0.25, 1.0, 0.0)
    );
    // Just above takes Back (and ignores ease = 1).
    assert_ne!(
        evaluate_ease(0.25, 1.0, 0.002),
        evaluate_ease(0.25, 1.0, 0.0)
    );
}

#[test]
fn ease_params_come_from_the_from_key() {
    // From key ease 0 (linear), to key ease 1: at u = 0.25 the
    // weight must be the linear 0.25, not smoothstep's 0.15625.
    let mut from = key(0.0, 0.0);
    from.ease = 0.0;
    let mut to = key(0.5, 10.0);
    to.ease = 1.0;
    let clip = PartClip {
        name: "c".to_string(),
        clock: Clock::new(ClockKind::OneShot, 4),
        tracks: vec![trs_track(1, TrackKind::Absolute, vec![from, to])],
        events: vec![],
    };
    let frozen = freeze_part_clip(&clip).expect("freeze");
    let frames = compile_clip(&frozen);
    // Frame 1 of 4: u-phase 0.25 -> segment u = 0.5?? No: phase
    // 0.25 sits halfway through the [0, 0.5] segment, u = 0.5.
    // Use frame at phase 0.125 instead: not on the 4-frame grid.
    // The 4-frame grid hits phases 0, 0.25, 0.5, 0.75; phase 0.25
    // gives u = 0.5 where linear and smooth agree, so instead
    // assert via a 8-frame one-shot: frame 1 -> phase 0.125,
    // segment u = 0.25 -> linear w = 0.25 -> pos 2.5 units.
    let clip8 = PartClip {
        clock: Clock::new(ClockKind::OneShot, 8),
        ..clip
    };
    let frozen8 = freeze_part_clip(&clip8).expect("freeze8");
    let frames8 = compile_clip(&frozen8);
    assert_eq!(frames8[1].entries[0].pos_milli[0], 2500);
    let _ = frames;
}

#[test]
fn back_ease_extrapolates_trs_past_the_end_key() {
    let mut from = key(0.0, 0.0);
    from.ease_back = 1.0;
    let to = key(0.5, 10.0);
    let clip = PartClip {
        name: "c".to_string(),
        clock: Clock::new(ClockKind::OneShot, 8),
        tracks: vec![trs_track(1, TrackKind::Absolute, vec![from, to])],
        events: vec![],
    };
    let frozen = freeze_part_clip(&clip).expect("freeze");
    let frames = compile_clip(&frozen);
    // Frame 1: phase 0.125, segment u = 0.25, w ~ -0.09968 ->
    // pos ~ -0.997 units: extrapolated past the from key.
    assert_eq!(frames[1].entries[0].pos_milli[0], -997);
}

// ------------------------------------------------------------- refusals

fn refusal_of(clip: &PartClip) -> String {
    freeze_part_clip(clip).expect_err("must refuse").to_string()
}

#[test]
fn freeze_refuses_interpolable_cell_channel_by_name() {
    let mut track = trs_track(7, TrackKind::Absolute, vec![key(0.0, 0.0)]);
    track.cell_mode = CellMode::Interpolable;
    let clip = PartClip {
        name: "c".to_string(),
        clock: Clock::new(ClockKind::OneShot, 200),
        tracks: vec![track],
        events: vec![],
    };
    let message = refusal_of(&clip);
    assert!(message.contains("part 7"), "{message}");
    assert!(message.contains("interpolable"), "{message}");
}

#[test]
fn freeze_refuses_out_of_range_phase_ease_easeback() {
    let mut bad_phase = key(0.0, 0.0);
    bad_phase.phase = 1.5;
    let clip = PartClip {
        name: "c".to_string(),
        clock: Clock::new(ClockKind::OneShot, 200),
        tracks: vec![trs_track(1, TrackKind::Absolute, vec![bad_phase])],
        events: vec![],
    };
    assert!(refusal_of(&clip).contains("phase"), "phase detector");

    let mut huge_phase = key(0.0, 0.0);
    huge_phase.phase = 1.38e27;
    let clip2 = PartClip {
        tracks: vec![trs_track(1, TrackKind::Absolute, vec![huge_phase])],
        ..clip.clone()
    };
    assert!(refusal_of(&clip2).contains("phase"), "drift phase detector");

    let mut bad_ease = key(0.0, 0.0);
    bad_ease.ease = -0.25;
    let clip3 = PartClip {
        tracks: vec![trs_track(1, TrackKind::Absolute, vec![bad_ease])],
        ..clip.clone()
    };
    assert!(refusal_of(&clip3).contains("ease"), "ease detector");

    let mut bad_back = key(0.0, 0.0);
    bad_back.ease_back = 2.5;
    let clip4 = PartClip {
        tracks: vec![trs_track(1, TrackKind::Absolute, vec![bad_back])],
        ..clip
    };
    assert!(refusal_of(&clip4).contains("easeBack"), "easeBack detector");
}

#[test]
fn freeze_refuses_nan_and_negative_cell_and_unordered_keys() {
    let mut nan = key(0.0, 0.0);
    nan.pos[0] = f64::NAN;
    let clip = PartClip {
        name: "c".to_string(),
        clock: Clock::new(ClockKind::OneShot, 200),
        tracks: vec![trs_track(1, TrackKind::Absolute, vec![nan])],
        events: vec![],
    };
    assert!(refusal_of(&clip).contains("localPosition"), "NaN detector");

    let mut neg = key(0.0, 0.0);
    neg.uv_cell = Some((-1, 0));
    let clip2 = PartClip {
        tracks: vec![trs_track(1, TrackKind::Absolute, vec![neg])],
        ..clip.clone()
    };
    assert!(
        refusal_of(&clip2).contains("negative uv cell"),
        "cell detector"
    );

    let clip3 = PartClip {
        tracks: vec![trs_track(
            1,
            TrackKind::Absolute,
            vec![key(0.5, 0.0), key(0.25, 0.0)],
        )],
        ..clip
    };
    assert!(refusal_of(&clip3).contains("phase"), "order detector");
}

#[test]
fn freeze_pose_refuses_cell_outside_sheet_grid() {
    let mut p = pose();
    let mut k = key(0.0, 0.0);
    k.uv_cell = Some((32, 0)); // grid is 32x32: x = 32 is outside
    p.clips[0].tracks[0].keys[0] = k;
    let message = freeze_pose(&p).expect_err("must refuse").to_string();
    assert!(
        message.contains("outside the 32x32 sheet grid"),
        "{message}"
    );
}

#[test]
fn freeze_sheet_refuses_unknown_flip_target() {
    let mut s = sheet();
    s.parts[1].flip_of = Some("Nope".to_string());
    let message = freeze_sheet(&s).expect_err("must refuse").to_string();
    assert!(message.contains("flips unknown part"), "{message}");
}

#[test]
fn freeze_refuses_nondivisible_loop_clock() {
    let clip = PartClip {
        name: "c".to_string(),
        clock: Clock {
            kind: ClockKind::FemaleLoop,
            tick_length: 999,
            counter_step: 2,
            phase_offset_milli: 0,
        },
        tracks: vec![trs_track(1, TrackKind::Absolute, vec![key(0.0, 0.0)])],
        events: vec![],
    };
    assert!(refusal_of(&clip).contains("whole number of"));
}

// ------------------------------------------------------------- clocks (Q2)

#[test]
fn clock_frame_counts_and_boy_offset() {
    let frozen = freeze_pose(&pose()).expect("freeze pose");
    let frames = compile_clip(&frozen.clips[0]);
    // Female loop: 1000 counter units / 2 per tick = 500 frames.
    assert_eq!(frames.len(), 500);

    let boy = PartClip {
        name: "boy".to_string(),
        clock: Clock::new(ClockKind::BoyLoop, 1000),
        tracks: vec![trs_track(
            1001,
            TrackKind::Absolute,
            vec![key(0.0, 0.0), key(0.5, 10.0), key(1.0, 0.0)],
        )],
        events: vec![],
    };
    let frozen_boy = freeze_part_clip(&boy).expect("freeze boy");
    let boy_frames = compile_clip(&frozen_boy);
    // Boy loop: 1000 / 10 = 100 frames; frame 0 sits at phase
    // repeat(0 - 0.25) = 0.75, the segment from key 0.5 (10) to
    // key 1.0 (0) at u = 0.5, smooth w = 0.5 -> 5 units.
    assert_eq!(boy_frames.len(), 100);
    assert_eq!(boy_frames[0].entries[0].pos_milli[0], 5000);
}

#[test]
fn one_shot_clamps_to_key_range_and_never_wraps() {
    let clip = PartClip {
        name: "c".to_string(),
        clock: Clock::new(ClockKind::OneShot, 200),
        tracks: vec![trs_track(
            1,
            TrackKind::Additive,
            vec![key(0.25, 4.0), key(0.75, 8.0)],
        )],
        events: vec![],
    };
    let frozen = freeze_part_clip(&clip).expect("freeze");
    let frames = compile_clip(&frozen);
    assert_eq!(frames.len(), 200);
    // Before the first key: clamped to it (no wrap to the last).
    assert_eq!(frames[0].entries[0].pos_milli[0], 4000);
    // At/after the last key: clamped to it.
    assert_eq!(frames[199].entries[0].pos_milli[0], 8000);
    // Midpoint phase 0.5 -> u 0.5 -> smooth 0.5 -> 6 units.
    assert_eq!(frames[100].entries[0].pos_milli[0], 6000);
}

#[test]
fn loop_wraps_across_the_seam() {
    let clip = PartClip {
        name: "c".to_string(),
        clock: Clock::new(ClockKind::FemaleLoop, 1000),
        tracks: vec![trs_track(
            1,
            TrackKind::Absolute,
            vec![key(0.25, 10.0), key(0.75, 20.0)],
        )],
        events: vec![],
    };
    let frozen = freeze_part_clip(&clip).expect("freeze");
    let frames = compile_clip(&frozen);
    // Frame 0 is phase 0: segment from key 0.75 (phase -0.25) to
    // key 0.25, u = 0.5, smooth w = 0.5 -> 15 units.
    assert_eq!(frames[0].entries[0].pos_milli[0], 15_000);
}

// ------------------------------------------------------- additive (Q5)

#[test]
fn additive_composition_adds_scale_and_overrides_cells_in_order() {
    let mut base_key = key(0.0, 1.0);
    base_key.scale = [1.0, 1.0, 1.0];
    base_key.uv_cell = Some((1, 1));
    let base = PartClip {
        name: "base".to_string(),
        clock: Clock::new(ClockKind::OneShot, 4),
        tracks: vec![trs_track(1, TrackKind::Absolute, vec![base_key])],
        events: vec![],
    };
    // Layer one: +0.5 scale offset (authored around 0), cell (2, 2).
    let mut layer_key = key(0.0, 2.0);
    layer_key.scale = [0.5, 0.0, 0.0];
    layer_key.uv_cell = Some((2, 2));
    let layer1 = PartClip {
        name: "l1".to_string(),
        clock: Clock::new(ClockKind::OneShot, 4),
        tracks: vec![trs_track(1, TrackKind::Additive, vec![layer_key])],
        events: vec![],
    };
    // Layer two: another +0.25 scale offset, no cell.
    let mut layer2_key = key(0.0, 3.0);
    layer2_key.scale = [0.25, 0.0, 0.0];
    layer2_key.uv_cell = None;
    let layer2 = PartClip {
        name: "l2".to_string(),
        clock: Clock::new(ClockKind::OneShot, 4),
        tracks: vec![trs_track(1, TrackKind::Additive, vec![layer2_key])],
        events: vec![],
    };
    let base_frames = compile_clip(&freeze_part_clip(&base).expect("base"));
    let l1_frames = compile_clip(&freeze_part_clip(&layer1).expect("l1"));
    let l2_frames = compile_clip(&freeze_part_clip(&layer2).expect("l2"));
    let composed = compose_frame(&base_frames[0], &[&l1_frames[0], &l2_frames[0]]);
    let part = &composed[&1];
    // Position adds: 1 + 2 + 3 = 6 units.
    assert_eq!(part.pos_milli[0], 6000);
    // Scale ADDS (never multiplies): 1.0 + 0.5 + 0.25 = 1.75.
    // A multiply would give 1.0 * 0.5 * 0.25 = 0.125.
    assert_eq!(part.scale_milli_pct[0], 175_000);
    // UV: layer one's stepped override wins; layer two carries
    // none and does not clear it.
    assert_eq!(part.uv_cell, Some((2, 2)));
}

// ------------------------------------------------------------- flipY

#[test]
fn mirror_y_is_an_exact_involution() {
    let frozen = freeze_pose(&pose()).expect("freeze");
    let mirrored = mirror_y(&frozen, "pose-flip");
    assert!(mirrored.flip_y);
    let key0 = &mirrored.clips[0].tracks[0].keys[1];
    let orig = &frozen.clips[0].tracks[0].keys[1];
    assert_eq!(key0.pos_milli[1], -orig.pos_milli[1]);
    assert_eq!(key0.pos_milli[0], orig.pos_milli[0]);
    let twice = mirror_y(&mirrored, "pose");
    assert_eq!(twice, frozen);
}

// ------------------------------------------------------------- stills (Q7)

#[test]
fn still_sequence_parsing() {
    let once = parse_still_sequence("s", "3|20|5|20|7|40|ONCE").expect("once");
    assert_eq!(once.frames.len(), 3);
    assert_eq!(once.tail, StillTail::Once);
    assert!(once.playing);
    assert_eq!(once.frames[2].duration_ticks, 40);

    let looping = parse_still_sequence("s", "3|20|5|20|LOOP:#1").expect("loop");
    assert_eq!(looping.tail, StillTail::LoopFrom(1));

    let default_loop = parse_still_sequence("s", "3|20|5|20").expect("default");
    assert_eq!(default_loop.tail, StillTail::LoopFrom(0));

    // Effect letters on a duration token are not time.
    let effects = parse_still_sequence("s", "3|20a|5|20").expect("effects");
    assert_eq!(effects.frames[0].duration_ticks, 20);

    // Zero-duration frames drop.
    let dropped = parse_still_sequence("s", "3|0|5|20").expect("dropped");
    assert_eq!(dropped.frames.len(), 1);
    assert_eq!(dropped.frames[0].image_id, "5");

    // Bare id / hidden marker: static single frame, not playing.
    let bare = parse_still_sequence("s", "3").expect("bare");
    assert!(!bare.playing);
    assert_eq!(bare.frames.len(), 1);
    let hidden = parse_still_sequence("s", "非表示").expect("hidden");
    assert!(!hidden.playing);
}

#[test]
fn still_freeze_and_document_round_trip() {
    let track = parse_still_sequence("EroSurv_1", "3|20|5|20|ONCE").expect("parse");
    let frozen = freeze_still(&track).expect("freeze");
    let doc = still_document(&frozen);
    let parsed = parse_frozen_still(&doc).expect("parse frozen");
    assert_eq!(parsed, frozen);
    assert_eq!(still_document(&parsed), doc);
}

// ------------------------------------------------------- twin-run identity

#[test]
fn pose_document_twin_run_byte_identity_and_round_trip() {
    let frozen = freeze_pose(&pose()).expect("freeze");
    let doc_a = pose_document(&frozen);
    let doc_b = pose_document(&freeze_pose(&pose()).expect("freeze again"));
    assert_eq!(doc_a, doc_b, "twin freeze runs must be byte-identical");
    let parsed = parse_frozen_pose(&doc_a).expect("parse");
    assert_eq!(parsed, frozen);
    assert_eq!(
        pose_document(&parsed),
        doc_a,
        "round trip must be byte-identical"
    );
    // Compilation is deterministic too.
    assert_eq!(
        compile_clip(&parsed.clips[0]),
        compile_clip(&frozen.clips[0])
    );
}

#[test]
fn tampered_document_fails_the_freeze_hash() {
    let frozen = freeze_pose(&pose()).expect("freeze");
    let doc = pose_document(&frozen);
    let tampered = doc.replace("\"param\":\"p\"", "\"param\":\"x\"");
    assert_ne!(tampered, doc);
    let message = parse_frozen_pose(&tampered)
        .expect_err("must refuse")
        .to_string();
    assert!(message.contains("freeze hash mismatch"), "{message}");
}

#[test]
fn reaction_table_is_canonical_and_round_trips() {
    let table = ReactionTable {
        pose: "pose".to_string(),
        bindings: vec![("快感ビクン".to_string(), "ビクンバック".to_string())],
    };
    let doc_a = reaction_table_document(&table);
    let doc_b = reaction_table_document(&table);
    assert_eq!(doc_a, doc_b);
    let parsed = parse_reaction_table(&doc_a).expect("parse");
    assert_eq!(parsed, table);
}
