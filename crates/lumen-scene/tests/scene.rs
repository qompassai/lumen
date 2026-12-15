//! Lumen's leg of the `motion-scene-core` shared vectors, and
//! the adapter's own refusals. Split: 5 validation, 5
//! adversarial.

#[path = "../../motion-scene-core/tests/support/mod.rs"]
mod support;

use lumen_engine::clip::{freeze_document, parse_clip};
use lumen_scene::motion_scene::ScenePlayer;
use lumen_scene::{LumenClipEngine, load_scene, sample_channel};
use serde_json::{Value, json};

/// Half an ulp of relative rounding: what storing a key as f32
/// can change.
const F32_ROUNDING: f64 = 1.0 / 16_777_216.0;
/// Absolute f64 arithmetic margin for unit-scale fixtures.
const ARITHMETIC: f64 = 1e-12;

fn reference() -> Value {
    let text = include_str!("../../motion-scene-core/reference.json");
    serde_json::from_str(text).expect("reference is JSON")
}

fn numbers(value: &Value) -> Vec<f64> {
    match value {
        Value::Array(items) => items.iter().map(|v| v.as_f64().expect("number")).collect(),
        Value::Null => Vec::new(),
        single => vec![single.as_f64().expect("number")],
    }
}

/// The largest change f32 key storage can make to one sample,
/// from the document's f64 keys: each basis weight times the
/// rounding of the coefficient it multiplies.
fn quantization_bound(channel: &Value, frame: i64) -> f64 {
    let keys = channel["keys"].as_array().expect("keys");
    let at = |k: &Value| k["frame"].as_i64().expect("frame");
    let next = keys
        .iter()
        .position(|k| at(k) > frame)
        .unwrap_or(keys.len());
    let rounding = |values: &[f64], basis: f64| -> Vec<f64> {
        values
            .iter()
            .map(|v| (v * basis).abs() * F32_ROUNDING)
            .collect()
    };
    let worst = |terms: Vec<Vec<f64>>| -> f64 {
        let width = terms.iter().map(Vec::len).max().unwrap_or(0);
        let total = |i: usize| terms.iter().filter_map(|t| t.get(i)).sum::<f64>();
        (0..width).map(total).fold(0.0, f64::max)
    };
    let a = &keys[next.saturating_sub(1)];
    let held = next == 0 || next == keys.len() || at(a) == frame;
    let bound = if held || a["interp"] == "step" {
        worst(vec![rounding(&numbers(&a["value"]), 1.0)])
    } else {
        let b = &keys[next];
        let span = (at(b) - at(a)) as f64;
        let u = (frame - at(a)) as f64 / span;
        let (u2, u3) = (u * u, u * u * u);
        let rotation = channel["target"]["property"] == "rotation";
        if a["interp"] == "cubic" {
            let sum = worst(vec![
                rounding(&numbers(&a["value"]), 2.0 * u3 - 3.0 * u2 + 1.0),
                rounding(&numbers(&a["out_tangent"]), (u3 - 2.0 * u2 + u) * span),
                rounding(&numbers(&b["value"]), 3.0 * u2 - 2.0 * u3),
                rounding(&numbers(&b["in_tangent"]), (u3 - u2) * span),
            ]);
            // Renormalizing x scales an error by at most 2/|x|,
            // and four components add at most a factor of 2 in
            // norm; these fixtures keep |x| above 0.8.
            if rotation { sum * 5.0 } else { sum }
        } else if rotation {
            // Two unit endpoints, each off by at most one
            // rounding in norm, normalized (x2), over an arc no
            // wider than a quarter turn (slope at most pi/2).
            8.0 * F32_ROUNDING
        } else {
            worst(vec![
                rounding(&numbers(&a["value"]), 1.0 - u),
                rounding(&numbers(&b["value"]), u),
            ])
        }
    };
    bound + ARITHMETIC
}

fn worst_difference(a: &Value, b: &Value) -> f64 {
    let (a, b) = (numbers(a), numbers(b));
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(&b)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f64::max)
}

// ------------------------------------------------------------------
// Validation.
// ------------------------------------------------------------------

#[test]
fn v1_structure_matches_the_other_engine_exactly() {
    let (vectors, reference) = (support::vectors(), reference());
    let expected = reference["structure"].as_array().expect("structure");
    assert_eq!(expected.len(), 160);
    for scene in ["pair", "pair-reversed"] {
        let frames = support::run(&LumenClipEngine, &vectors, scene);
        assert_eq!(frames.len(), expected.len());
        for (frame, want) in frames.iter().zip(expected) {
            assert_eq!(&support::structure(frame), want, "{scene}");
        }
    }
}

#[test]
fn v2_every_clip_sample_is_within_its_quantization_bound() {
    let (vectors, reference) = (support::vectors(), reference());
    let (mut compared, mut max_error, mut max_ratio) = (0, 0.0f64, 0.0f64);
    for (name, doc) in vectors["clips"].as_object().expect("clips") {
        let clip = parse_clip(&serde_json::to_vec(doc).expect("bytes")).expect("parses");
        for (index, channel) in clip.channels.iter().enumerate() {
            let expected = reference["clips"][name][index].as_array().expect("samples");
            assert_eq!(expected.len() as i64, clip.range_end - clip.range_start + 1);
            for (frame, want) in (clip.range_start..).zip(expected) {
                let got = json!(sample_channel(channel, frame as f64));
                let error = worst_difference(&got, want);
                let bound = quantization_bound(&doc["channels"][index], frame);
                assert!(
                    error <= bound,
                    "{name}[{index}] f{frame}: {error:e} > {bound:e}"
                );
                max_error = max_error.max(error);
                max_ratio = max_ratio.max(error / bound);
                compared += 1;
            }
        }
    }
    println!("CLIP-SAMPLES compared={compared} max_error={max_error:e} max_ratio={max_ratio:.4}");
    assert!(compared > 500);
    assert!(
        max_error > 0.0,
        "f32 storage must be visible in these fixtures"
    );
}

#[test]
fn v3_composed_scene_channels_are_within_the_propagated_bound() {
    let (vectors, reference) = (support::vectors(), reference());
    // Per channel, the widest clip bound. Crossfades are convex,
    // so a layer adds at most its weight times that.
    let mut widest = std::collections::BTreeMap::<String, f64>::new();
    for doc in vectors["clips"].as_object().expect("clips").values() {
        for channel in doc["channels"].as_array().expect("channels") {
            let target = |field: &str| channel["target"][field].as_str().expect("text");
            let key = format!(
                "{}:{}:{}",
                target("kind"),
                target("name"),
                target("property")
            );
            let end = doc["range"]["end"].as_i64().expect("end");
            let bound = (0..=end)
                .map(|f| quantization_bound(channel, f))
                .fold(0.0, f64::max);
            let entry = widest.entry(key).or_insert(0.0);
            *entry = entry.max(bound);
        }
    }
    let (mut compared, mut max_error) = (0, 0.0f64);
    let frames = support::run(&LumenClipEngine, &vectors, "pair");
    let expected = reference["channels"].as_array().expect("channels");
    assert_eq!(frames.len(), expected.len());
    for (frame, want) in frames.iter().zip(expected) {
        let got = support::channels(frame);
        for character in &frame.characters {
            let weight: f64 = character.sample.layers.iter().map(|l| l.weight).sum();
            let want = want[&character.character].as_object().expect("channels");
            let got = got[&character.character].as_object().expect("channels");
            assert_eq!(want.len(), got.len());
            for (key, value) in want {
                let error = worst_difference(&got[key], value);
                assert!(
                    error <= weight * widest[key],
                    "{key} f{}: {error:e}",
                    frame.frame
                );
                max_error = max_error.max(error);
                compared += 1;
            }
        }
    }
    println!("SCENE-CHANNELS compared={compared} max_error={max_error:e}");
    assert_eq!(compared, 160 * 2 * 4);
}

#[test]
fn v4_twin_runs_are_identical_to_the_bit() {
    let vectors = support::vectors();
    let first = support::run(&LumenClipEngine, &vectors, "pair");
    let second = support::run(&LumenClipEngine, &vectors, "pair");
    let text = |frames: &[lumen_scene::motion_scene::SceneFrame]| -> Vec<String> {
        frames
            .iter()
            .map(|f| support::channels(f).to_string())
            .collect()
    };
    assert_eq!(text(&first), text(&second));
}

#[test]
fn v5_a_direct_swap_changes_one_character_and_keeps_the_clock() {
    let vectors = support::vectors();
    let mut swapped = support::load(&LumenClipEngine, &vectors, "pair");
    let mut control = support::load(&LumenClipEngine, &vectors, "pair");
    for player in [&mut swapped, &mut control] {
        // Between the two swap cues' thresholds, so only the
        // direct call moves a set.
        player.set_float("look", 0.5).expect("sets");
        for _ in 0..7 {
            player.step().expect("steps");
        }
    }
    swapped.swap("alpha", "alternate").expect("swaps");
    let mut alpha_changed = 0;
    for _ in 0..12 {
        let (a, b) = (
            swapped.step().expect("steps"),
            control.step().expect("steps"),
        );
        assert_eq!(a.characters[0].state_set, "alternate");
        assert_eq!(a.characters[0].sample.frame, b.characters[0].sample.frame);
        assert_eq!(a.characters[0].sample.layers, b.characters[0].sample.layers);
        assert_eq!(a.characters[1], b.characters[1]);
        alpha_changed += usize::from(a.characters[0] != b.characters[0]);
    }
    assert_eq!(alpha_changed, 12);
}

// ------------------------------------------------------------------
// Adversarial.
// ------------------------------------------------------------------

fn load(vectors: &Value) -> Result<ScenePlayer, String> {
    let scene = serde_json::to_vec(&vectors["scenes"]["pair"]).expect("bytes");
    let sets = support::documents(vectors, "state_sets");
    let clips = support::documents(vectors, "clips");
    let set_refs: Vec<&[u8]> = sets.iter().map(Vec::as_slice).collect();
    let clip_refs: Vec<&[u8]> = clips.iter().map(Vec::as_slice).collect();
    load_scene(&scene, &set_refs, &clip_refs).map_err(|e| e.code().to_string())
}

fn refusal(vectors: &Value) -> String {
    load(vectors)
        .err()
        .unwrap_or_else(|| "ACCEPTED".to_string())
}

#[test]
fn a1_an_edited_clip_key_refuses_by_lumens_own_code() {
    let mut vectors = support::vectors();
    assert_eq!(refusal(&vectors), "ACCEPTED");
    vectors["clips"]["hold"]["channels"][2]["keys"][1]["value"] = json!(0.56);
    assert!(
        refusal(&vectors).starts_with("TG-CLIP-FREEZE"),
        "{}",
        refusal(&vectors)
    );
}

#[test]
fn a2_a_refrozen_edit_still_refuses_at_the_registry() {
    let mut vectors = support::vectors();
    let mut clip = vectors["clips"]["hold"].clone();
    clip.as_object_mut().expect("object").remove("freeze");
    clip["channels"][2]["keys"][1]["value"] = json!(0.56);
    vectors["clips"]["hold"] = freeze_document(&clip, "test", "test").expect("freezes");
    assert_eq!(refusal(&vectors), "TG-STATE-CLIP-HASH");
}

#[test]
fn a3_an_edited_scene_refuses() {
    let mut vectors = support::vectors();
    vectors["scenes"]["pair"]["cues"][2]["when"]["value"] = json!(0.6);
    assert_eq!(refusal(&vectors), "TG-SCENE-FREEZE-HASH");
}

#[test]
fn a4_a_refused_swap_leaves_the_run_unchanged() {
    let vectors = support::vectors();
    let mut tried = support::load(&LumenClipEngine, &vectors, "pair");
    let mut control = support::load(&LumenClipEngine, &vectors, "pair");
    for _ in 0..20 {
        assert!(tried.swap("beta", "alternate").is_err());
        assert!(tried.swap("nobody", "plain").is_err());
        assert_eq!(tried.step().expect("steps"), control.step().expect("steps"));
    }
}

#[test]
fn a5_linear_rotations_slerp_rather_than_lerp() {
    // A quarter of the way along a wide arc the two laws differ
    // by far more than any quantization, so this fails if the
    // sampler ever falls back to lerp-and-normalize.
    let vectors = support::vectors();
    let doc = serde_json::to_vec(&vectors["clips"]["raise-a-alt"]).expect("bytes");
    let clip = parse_clip(&doc).expect("parses");
    let arm = &clip.channels[1];
    let got = sample_channel(arm, 2.0);
    let half_angle = 85.0f64.to_radians() / 2.0;
    assert!((got[2] - (half_angle * 0.25).sin()).abs() < 1e-7);
    let (z, w) = (0.25 * half_angle.sin(), 0.75 + 0.25 * half_angle.cos());
    assert!((got[2] - z / z.hypot(w)).abs() > 1e-3);
}
