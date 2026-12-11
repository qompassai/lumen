//! Acceptance battery for lumen-parallax.
//!
//! The test scene reproduces the censused structure of "Asian
//! Fantasy Parallax Backgrounds Vol 1" (Pixel Dreamer Studio,
//! CC BY 4.0 — see `../ATTRIBUTION.md`) at the mechanism level
//! only: the seven plane names in draw order, their scroll
//! factors from the artefact's `parallax.json`
//! (x: 0, 0.08, 0.2, 0.45, 0.7, 1.0, 1.25; y identical except the
//! fx plane at 1.0), every plane repeating at its image width,
//! the day / dusk / night phases, and the pixel (320x180) and hd
//! (1920x1080) canvas sizes. Artwork references are the source's
//! file names as data; no artwork is read.

use lumen_parallax::{EvalInput, ParallaxScene, PlaneSpec, PlaneTransform, freeze_hash};
use std::collections::BTreeMap;

const PHASES: [&str; 3] = ["day", "dusk", "night"];
/// (name, scroll_factor_x, scroll_factor_y) from parallax.json.
const SOURCE_PLANES: [(&str, f32, f32); 7] = [
    ("sky", 0.0, 0.0),
    ("clouds", 0.08, 0.08),
    ("far", 0.2, 0.2),
    ("mid", 0.45, 0.45),
    ("near", 0.7, 0.7),
    ("front", 1.0, 1.0),
    ("fx", 1.25, 1.0),
];

fn source_scene(canvas_width_px: f32, canvas_height_px: f32, repeat: bool) -> ParallaxScene {
    let planes = SOURCE_PLANES
        .iter()
        .enumerate()
        .map(|(index, (name, factor_x, factor_y))| PlaneSpec {
            name: (*name).to_string(),
            scroll_factor_x: *factor_x,
            scroll_factor_y: *factor_y,
            repeat_width_px: if repeat { canvas_width_px } else { 0.0 },
            base_offset_x_px: 0.0,
            base_offset_y_px: 0.0,
            drift_x_px_per_s: 0.0,
            drift_y_px_per_s: 0.0,
            assets: PHASES
                .iter()
                .map(|phase| ((*phase).to_string(), format!("{phase}/{index}_{name}.png")))
                .collect::<BTreeMap<_, _>>(),
        })
        .collect();
    ParallaxScene {
        format: lumen_parallax::FORMAT_ID.to_string(),
        canvas_width_px,
        canvas_height_px,
        phases: PHASES.iter().map(|phase| (*phase).to_string()).collect(),
        planes,
    }
}

fn input(camera_x_px: f32, camera_y_px: f32, phase: &str, viewport_width_px: f32) -> EvalInput {
    EvalInput {
        camera_x_px,
        camera_y_px,
        time_s: 0.0,
        phase: phase.to_string(),
        viewport_width_px,
        viewport_height_px: 180.0,
    }
}

fn by_name<'a>(transforms: &'a [PlaneTransform], name: &str) -> &'a PlaneTransform {
    transforms
        .iter()
        .find(|transform| transform.name == name)
        .expect("plane present")
}

#[test]
fn source_layout_validates_in_both_canvas_sizes() {
    for (width, height) in [(320.0, 180.0), (1920.0, 1080.0)] {
        let scene = source_scene(width, height, true);
        scene.validate().expect("source layout validates");
        assert_eq!(scene.planes.len(), 7);
        let names: Vec<&str> = scene
            .planes
            .iter()
            .map(|plane| plane.name.as_str())
            .collect();
        assert_eq!(
            names,
            ["sky", "clouds", "far", "mid", "near", "front", "fx"]
        );
    }
}

#[test]
fn scene_document_round_trips_through_json() {
    let scene = source_scene(320.0, 180.0, true);
    let bytes = serde_json::to_vec(&scene).expect("scene serializes");
    let parsed = ParallaxScene::from_json(&bytes).expect("scene parses");
    assert_eq!(parsed, scene);
}

#[test]
fn sky_is_static_under_camera_sweep() {
    let scene = source_scene(320.0, 180.0, true);
    for camera_x in [0.0, 137.0, 10_000.0] {
        let transforms = scene
            .evaluate(&input(camera_x, 55.0, "day", 320.0))
            .expect("evaluates");
        let sky = by_name(&transforms, "sky");
        assert_eq!(sky.offset_x_px, 0.0);
        assert_eq!(sky.offset_y_px, 0.0);
    }
}

#[test]
fn camera_response_matches_the_factor_formula() {
    // No-repeat clone: raw offsets are directly comparable.
    let scene = source_scene(320.0, 180.0, false);
    let at_rest = scene
        .evaluate(&input(0.0, 0.0, "day", 320.0))
        .expect("evaluates");
    let moved = scene
        .evaluate(&input(100.0, 40.0, "day", 320.0))
        .expect("evaluates");
    for (index, (_, factor_x, factor_y)) in SOURCE_PLANES.iter().enumerate() {
        assert_eq!(
            moved[index].offset_x_px,
            -100.0 * factor_x,
            "plane {index} x"
        );
        assert_eq!(
            moved[index].offset_y_px,
            -40.0 * factor_y,
            "plane {index} y"
        );
        assert_eq!(at_rest[index].offset_x_px, 0.0);
    }
    // Depth ordering: for a positive camera move, offsets strictly
    // decrease as the factor grows (back planes move least).
    for pair in moved.windows(2) {
        assert!(pair[0].offset_x_px > pair[1].offset_x_px);
    }
}

#[test]
fn front_plane_moves_with_the_camera_and_fx_overshoots_on_x_only() {
    let scene = source_scene(320.0, 180.0, false);
    let transforms = scene
        .evaluate(&input(100.0, 100.0, "day", 320.0))
        .expect("evaluates");
    // f = 1: the plane is glued to the world the camera moves through.
    assert_eq!(by_name(&transforms, "front").offset_x_px, -100.0);
    assert_eq!(by_name(&transforms, "front").offset_y_px, -100.0);
    // fx: 1.25 on x (foreground overshoot), 1.0 on y — the source's
    // one asymmetric plane, preserved exactly (1.25 is exact in f32).
    assert_eq!(by_name(&transforms, "fx").offset_x_px, -125.0);
    assert_eq!(by_name(&transforms, "fx").offset_y_px, -100.0);
}

#[test]
fn repeat_wraps_and_tiles_cover_the_viewport() {
    let scene = source_scene(320.0, 180.0, true);
    // The demo's window is 1280 wide over a 320-px repeat.
    let transforms = scene
        .evaluate(&input(137.0, 0.0, "dusk", 1280.0))
        .expect("evaluates");
    for transform in &transforms {
        assert!(
            (0.0..320.0).contains(&transform.offset_x_px),
            "wrapped offset in [0, 320): {}",
            transform.offset_x_px
        );
        let origins = &transform.tile_origins_x_px;
        assert!(origins.len() >= 2, "tiles emitted");
        assert!(origins[0] <= 0.0, "first tile covers the left edge");
        for pair in origins.windows(2) {
            // Spacing is the repeat width up to f32 accumulation
            // (origins are summed in a fixed order; consecutive
            // differences land within an ulp of 320). The binding
            // invariants are: ascending, no gap wider than a tile,
            // no overlap narrower than a tile minus that ulp.
            let spacing = pair[1] - pair[0];
            assert!(
                (319.999..=320.001).contains(&spacing),
                "tiles spaced by the repeat width: {spacing}"
            );
        }
        let last = origins[origins.len() - 1];
        assert!(last + 320.0 >= 1280.0, "last tile covers the right edge");
    }
}

#[test]
fn phase_swap_changes_artwork_only() {
    let scene = source_scene(320.0, 180.0, true);
    let day = scene
        .evaluate(&input(64.0, 12.0, "day", 320.0))
        .expect("evaluates");
    let night = scene
        .evaluate(&input(64.0, 12.0, "night", 320.0))
        .expect("evaluates");
    for (day_plane, night_plane) in day.iter().zip(&night) {
        assert_eq!(day_plane.offset_x_px, night_plane.offset_x_px);
        assert_eq!(day_plane.offset_y_px, night_plane.offset_y_px);
        assert_eq!(day_plane.tile_origins_x_px, night_plane.tile_origins_x_px);
        assert_ne!(day_plane.asset, night_plane.asset);
        assert!(night_plane.asset.starts_with("night/"));
    }
}

#[test]
fn twin_run_is_byte_identical_and_hash_pinned() {
    let scene = source_scene(1920.0, 1080.0, true);
    let eval_input = EvalInput {
        camera_x_px: 512.25,
        camera_y_px: 400.0,
        time_s: 3.5,
        phase: "dusk".to_string(),
        viewport_width_px: 1920.0,
        viewport_height_px: 1080.0,
    };
    let first = scene.evaluate(&eval_input).expect("evaluates");
    let second = scene.evaluate(&eval_input).expect("evaluates");
    assert_eq!(first, second);
    assert_eq!(freeze_hash(&first), freeze_hash(&second));
    // Golden pin: any change to the evaluation arithmetic or the
    // canonical hash layout must update this value deliberately.
    assert_eq!(freeze_hash(&first), GOLDEN_FREEZE_HASH);
}

#[test]
fn vertical_excursion_keeps_the_sky_put() {
    // The source's tested excursion: camera 400 px up or down (hd).
    let scene = source_scene(1920.0, 1080.0, false);
    for camera_y in [-400.0, 400.0] {
        let transforms = scene
            .evaluate(&input(0.0, camera_y, "day", 1920.0))
            .expect("evaluates");
        assert_eq!(by_name(&transforms, "sky").offset_y_px, 0.0);
        assert_eq!(by_name(&transforms, "front").offset_y_px, -camera_y);
        assert_eq!(by_name(&transforms, "far").offset_y_px, -camera_y * 0.2);
    }
}

#[test]
fn ambient_drift_advances_the_offset_before_camera_coupling() {
    let mut scene = source_scene(320.0, 180.0, false);
    // Ambient-life parallax drift: a far plane creeping at 2 px/s.
    scene.planes[2].drift_x_px_per_s = 2.0; // far
    let mut eval_input = input(0.0, 0.0, "day", 320.0);
    eval_input.time_s = 10.0;
    let transforms = scene.evaluate(&eval_input).expect("evaluates");
    assert_eq!(by_name(&transforms, "far").offset_x_px, 20.0);
    assert_eq!(by_name(&transforms, "mid").offset_x_px, 0.0);
}

#[test]
fn refusals_carry_stable_codes() {
    let scene = source_scene(320.0, 180.0, true);
    let err = scene
        .evaluate(&input(0.0, 0.0, "midnight", 320.0))
        .expect_err("unknown phase refuses");
    assert_eq!(err.code(), "unknown-phase");

    let mut shuffled = source_scene(320.0, 180.0, true);
    shuffled.planes.swap(1, 2); // far (0.2) now precedes clouds (0.08)
    let err = shuffled.validate().expect_err("factor order refuses");
    assert_eq!(err.code(), "factor-order");

    let mut missing = source_scene(320.0, 180.0, true);
    missing.planes[0].assets.remove("night");
    let err = missing.validate().expect_err("missing asset refuses");
    assert_eq!(err.code(), "missing-asset");

    let mut wrong_format = source_scene(320.0, 180.0, true);
    wrong_format.format = "lumen-parallax/0".to_string();
    let err = wrong_format.validate().expect_err("format refuses");
    assert_eq!(err.code(), "bad-format");
}

/// The golden freeze hash for `twin_run_is_byte_identical_and_hash_pinned`,
/// pinned from the first green run (see the build record).
const GOLDEN_FREEZE_HASH: &str = "0f3884e5f7952a1ba3f44e1d96279a5f6b9aa9afd361aa1f2e329a6759b650d1";
