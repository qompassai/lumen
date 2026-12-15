//! The crate's own battery: no engine present. A synthetic clip
//! stack implements the seam, with its own freeze hash, so the
//! neutral documents are re-bound under it first. Split: 9
//! validation, 11 adversarial.

mod support;

use std::collections::BTreeMap;

use motion_scene_core::clip_seam::{
    ChannelHead, ChannelKind, ClipEngine, ClipFacts, ClipFault, ClipPlayback, INPUT_BYTES_MAX,
};
use motion_scene_core::motion_scene::{
    ScenePlayer, freeze_scene_document, parse_scene, scene_trace_digest,
};
use motion_scene_core::motion_state::{
    StatePlayer, StateSet, check_swap_compatible, freeze_state_document, parse_state_set,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use support::{documents, run, structure, vectors};

// ------------------------------------------------------------------
// The synthetic clip stack.
// ------------------------------------------------------------------

struct TestEngine;

#[derive(Debug)]
struct TestClip {
    span: (i64, i64),
    looped: Option<(i64, i64)>,
    heads: Vec<ChannelHead>,
    keys: Vec<Vec<(i64, Vec<f64>)>>,
}

fn fault(code: &str) -> ClipFault {
    ClipFault::new(code, "synthetic refusal")
}

impl ClipEngine for TestEngine {
    fn freeze_hash(&self, doc: &Value) -> String {
        let mut thawed = doc.clone();
        thawed.as_object_mut().expect("object").remove("freeze");
        let text = format!("test-engine:{thawed}");
        Sha256::digest(text.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    fn inspect_clip(&self, bytes: &[u8]) -> Result<ClipFacts, ClipFault> {
        let doc: Value = serde_json::from_slice(bytes).map_err(|_| fault("TEST-NOT-JSON"))?;
        let text = |v: &Value| {
            v.as_str()
                .map(str::to_string)
                .ok_or_else(|| fault("TEST-FIELD"))
        };
        Ok(ClipFacts {
            name: text(&doc["name"])?,
            rig: text(&doc["rig"])?,
            freeze_sha256: doc["freeze"]["sha256"].as_str().map(str::to_string),
        })
    }

    fn open_clip(&self, bytes: &[u8]) -> Result<Box<dyn ClipPlayback>, ClipFault> {
        let doc: Value = serde_json::from_slice(bytes).map_err(|_| fault("TEST-NOT-JSON"))?;
        if doc["unopenable"] == json!(true) {
            return Err(fault("TEST-UNOPENABLE"));
        }
        let pair = |v: &Value| Some((v["start"].as_i64()?, v["end"].as_i64()?));
        let mut heads = Vec::new();
        let mut keys = Vec::new();
        for channel in doc["channels"].as_array().expect("channels") {
            let table: Vec<(i64, Vec<f64>)> = channel["keys"]
                .as_array()
                .expect("keys")
                .iter()
                .map(|k| (k["frame"].as_i64().expect("frame"), numbers(&k["value"])))
                .collect();
            let target = &channel["target"];
            heads.push(ChannelHead {
                kind: match target["kind"].as_str() {
                    Some("joint") => ChannelKind::Joint,
                    Some("morph") => ChannelKind::Morph,
                    _ => ChannelKind::Parameter,
                },
                name: target["name"].as_str().expect("name").to_string(),
                property: target["property"].as_str().expect("property").to_string(),
                components: table[0].1.len(),
            });
            keys.push(table);
        }
        Ok(Box::new(TestClip {
            span: pair(&doc["range"]).expect("range"),
            looped: pair(&doc["loop"]),
            heads,
            keys,
        }))
    }
}

fn numbers(value: &Value) -> Vec<f64> {
    match value {
        Value::Array(items) => items.iter().map(|v| v.as_f64().expect("number")).collect(),
        single => vec![single.as_f64().expect("number")],
    }
}

impl ClipPlayback for TestClip {
    fn frame_span(&self) -> (i64, i64) {
        self.span
    }
    fn has_loop(&self) -> bool {
        self.looped.is_some()
    }
    fn effective_frame(&self, frame: i64) -> i64 {
        match self.looped {
            Some((start, end)) if frame > end => start + (frame - start) % (end - start),
            _ => frame.clamp(self.span.0, self.span.1),
        }
    }
    fn channels(&self) -> &[ChannelHead] {
        &self.heads
    }
    /// Piecewise linear in every channel: structure never
    /// depends on the interpolation law.
    fn sample(&self, channel: usize, t: f64) -> Vec<f64> {
        let keys = &self.keys[channel];
        let next = keys.iter().position(|(f, _)| *f as f64 > t);
        match next {
            Some(0) => keys[0].1.clone(),
            None => keys[keys.len() - 1].1.clone(),
            Some(i) => {
                let ((f0, a), (f1, b)) = (&keys[i - 1], &keys[i]);
                let u = (t - *f0 as f64) / (f1 - f0) as f64;
                a.iter().zip(b).map(|(x, y)| x + (y - x) * u).collect()
            }
        }
    }
}

// ------------------------------------------------------------------
// Document helpers.
// ------------------------------------------------------------------

fn refreeze(doc: &mut Value) -> Value {
    doc.as_object_mut().expect("object").remove("freeze");
    let hash = TestEngine.freeze_hash(doc);
    doc["freeze"] = json!({"band": "test", "compiler": "test", "sha256": hash});
    json!(hash)
}

/// Re-binds every freeze hash in the documents, clips first,
/// then the sets that name them, then the scenes.
fn rebind(mut v: Value) -> Value {
    let mut hashes = BTreeMap::new();
    for (name, clip) in v["clips"].as_object_mut().expect("clips") {
        if clip.get("freeze").is_some() {
            hashes.insert(name.clone(), refreeze(clip));
        }
    }
    let mut set_hashes = BTreeMap::new();
    for (name, set) in v["state_sets"].as_object_mut().expect("sets") {
        for entry in set["clips"].as_array_mut().expect("registry") {
            if let Some(hash) = hashes.get(entry["name"].as_str().expect("name")) {
                entry["sha256"] = hash.clone();
            }
        }
        set_hashes.insert(name.clone(), refreeze(set));
    }
    for scene in v["scenes"].as_object_mut().expect("scenes").values_mut() {
        for character in scene["characters"].as_array_mut().expect("characters") {
            for reference in character["state_sets"].as_array_mut().expect("refs") {
                reference["sha256"] = set_hashes[reference["name"].as_str().expect("name")].clone();
            }
        }
        refreeze(scene);
    }
    v
}

fn bound() -> Value {
    rebind(vectors())
}

fn set_of(v: &Value, name: &str) -> StateSet {
    let bytes = serde_json::to_vec(&v["state_sets"][name]).expect("serialises");
    parse_state_set(&TestEngine, &bytes).expect("set parses")
}

/// A state player over exactly the clips its registry names.
fn try_player(v: &Value, name: &str) -> Result<StatePlayer, String> {
    let set = set_of(v, name);
    let clips: Vec<Vec<u8>> = set
        .clips
        .iter()
        .map(|c| serde_json::to_vec(&v["clips"][&c.name]).expect("serialises"))
        .collect();
    let refs: Vec<&[u8]> = clips.iter().map(Vec::as_slice).collect();
    StatePlayer::load(&TestEngine, set, &refs).map_err(|e| e.code().to_string())
}

fn player(v: &Value, name: &str) -> StatePlayer {
    try_player(v, name).expect("player loads")
}

/// The refusal code of loading the `pair` scene from `v`.
fn scene_refusal(v: &Value) -> String {
    let bytes = serde_json::to_vec(&v["scenes"]["pair"]).expect("serialises");
    let (sets, clips) = (documents(v, "state_sets"), documents(v, "clips"));
    let set_refs: Vec<&[u8]> = sets.iter().map(Vec::as_slice).collect();
    let clip_refs: Vec<&[u8]> = clips.iter().map(Vec::as_slice).collect();
    let loaded = parse_scene(&TestEngine, &bytes)
        .and_then(|scene| ScenePlayer::load(&TestEngine, scene, &set_refs, &clip_refs));
    match loaded {
        Ok(_) => "ACCEPTED".to_string(),
        Err(error) => error.code().to_string(),
    }
}

fn states_of(player: &mut StatePlayer) -> Vec<(String, f64)> {
    player.step().layers[0].states.clone()
}

// ------------------------------------------------------------------
// Validation.
// ------------------------------------------------------------------

#[test]
fn v1_structure_matches_the_committed_reference() {
    let reference: Value = serde_json::from_str(include_str!("../reference.json")).expect("JSON");
    let frames = run(&TestEngine, &bound(), "pair");
    let expected = reference["structure"].as_array().expect("structure");
    assert_eq!(frames.len(), 160);
    assert_eq!(frames.len(), expected.len());
    for (frame, want) in frames.iter().zip(expected) {
        assert_eq!(&structure(frame), want);
    }
}

#[test]
fn v2_twin_runs_are_identical() {
    let v = bound();
    let (a, b) = (run(&TestEngine, &v, "pair"), run(&TestEngine, &v, "pair"));
    assert_eq!(a, b);
    assert_eq!(scene_trace_digest(&a), scene_trace_digest(&b));
}

#[test]
fn v3_character_order_does_not_change_any_character() {
    let v = bound();
    let forward = run(&TestEngine, &v, "pair");
    let reversed = run(&TestEngine, &v, "pair-reversed");
    assert_eq!(forward[0].characters[0].character, "alpha");
    assert_eq!(reversed[0].characters[0].character, "beta");
    for (a, b) in forward.iter().zip(&reversed) {
        assert_eq!(structure(a), structure(b));
        assert_eq!(support::channels(a), support::channels(b));
    }
}

#[test]
fn v4_cues_fire_once_per_rising_edge_and_read_the_previous_frame() {
    let frames = run(&TestEngine, &bound(), "pair");
    let fired = |cue: &str| -> Vec<u64> {
        let hit = |f: &&_| -> bool {
            let f: &motion_scene_core::motion_scene::SceneFrame = f;
            f.cues_fired.iter().any(|c| c == cue)
        };
        frames.iter().filter(hit).map(|f| f.frame).collect()
    };
    // Alpha enters `raise` on frames 12 and 110; beta answers
    // one frame later, once each.
    assert_eq!(fired("beta-follows"), [13, 111]);
    // look: 0.1 from the start, 0.75 at 20, 0.2 at 100.
    assert_eq!(fired("alpha-plain"), [0, 100]);
    assert_eq!(fired("alpha-alternate"), [20]);
}

#[test]
fn v5_crossfade_weights_are_exact() {
    let mut p = player(&bound(), "plain");
    p.fire_trigger("go").expect("trigger");
    for k in 1..=4u32 {
        let incoming = f64::from(k) / 4.0;
        let states = states_of(&mut p);
        assert_eq!(states[0], ("rest".to_string(), 1.0 - incoming));
        assert_eq!(states[1], ("raise".to_string(), incoming));
    }
    assert_eq!(states_of(&mut p), [("raise".to_string(), 1.0)]);
}

#[test]
fn v6_selected_member_plays_for_its_own_length() {
    // raise-a holds 17 frames, raise-b 21: `finished` moves by 4.
    let reach_hold = |select: bool| -> u64 {
        let mut p = player(&bound(), "plain");
        if select {
            p.select_clip("body", "raise", "raise-b").expect("selects");
        }
        p.fire_trigger("go").expect("trigger");
        while p.layer_state("body") != Some("hold") {
            p.step();
            assert!(p.frame() < 64);
        }
        p.frame()
    };
    assert_eq!(reach_hold(true) - reach_hold(false), 4);
}

#[test]
fn v7_swap_keeps_clock_states_fades_and_parameters() {
    let v = bound();
    let mut swapped = player(&v, "plain");
    let mut control = player(&v, "plain");
    for p in [&mut swapped, &mut control] {
        p.select_clip("body", "raise", "raise-b").expect("selects");
        p.set_float("amount", 0.6).expect("sets");
        p.fire_trigger("go").expect("trigger");
        p.step();
        p.step(); // Two frames into the four-frame crossfade.
    }
    swapped.swap_set(player(&v, "alternate")).expect("swaps");
    assert_eq!(swapped.set().name, "alternate");
    let mut differing = 0;
    for _ in 0..60 {
        let (a, b) = (swapped.step(), control.step());
        assert_eq!((a.frame, &a.layers), (b.frame, &b.layers));
        differing += usize::from(a.channels != b.channels);
    }
    assert!(
        differing > 30,
        "the swap must change the motion, {differing}"
    );
}

#[test]
fn v8_looping_state_uses_the_declared_loop_else_the_whole_span() {
    // `rest` declares loop 0..24 (frame 25 plays frame 1);
    // without it, the 25-frame span repeats (frame 25 plays 0).
    let glow = |v: &Value, frame: usize| -> Vec<f64> {
        let mut p = player(v, "plain");
        p.set_float("amount", 0.0).expect("sets");
        let samples: Vec<_> = (0..=frame).map(|_| p.step()).collect();
        let key = (
            "joint".to_string(),
            "arm".to_string(),
            "rotation".to_string(),
        );
        let found = samples[frame].channels.iter().find(|(k, _)| *k == key);
        found.expect("channel").1.clone()
    };
    let declared = bound();
    let mut whole = vectors();
    whole["clips"]["rest"]["loop"] = Value::Null;
    let whole = rebind(whole);
    assert_eq!(glow(&declared, 25), glow(&declared, 1));
    assert_eq!(glow(&whole, 25), glow(&whole, 0));
    assert_ne!(glow(&declared, 25), glow(&whole, 25));
}

#[test]
fn v9_freezing_goes_through_the_engine_and_reproduces() {
    let v = bound();
    for (group, name) in [("state_sets", "plain"), ("scenes", "pair")] {
        let mut thawed = v[group][name].clone();
        thawed.as_object_mut().expect("object").remove("freeze");
        let frozen = if group == "scenes" {
            freeze_scene_document(&TestEngine, &thawed, "test", "test").expect("freezes")
        } else {
            freeze_state_document(&TestEngine, &thawed, "test", "test").expect("freezes")
        };
        assert_eq!(frozen, v[group][name]);
    }
}

// ------------------------------------------------------------------
// Adversarial.
// ------------------------------------------------------------------

#[test]
fn a1_foreign_freeze_hashes_refuse() {
    // The vectors carry the estate's canonical hashes; the
    // synthetic engine's differ, so nothing may load unbound.
    assert_eq!(scene_refusal(&vectors()), "TG-SCENE-FREEZE-HASH");
}

#[test]
fn a2_unfrozen_clip_refuses() {
    let mut v = vectors();
    v["clips"]["hold"]
        .as_object_mut()
        .expect("object")
        .remove("freeze");
    assert_eq!(scene_refusal(&rebind(v)), "TG-STATE-CLIP-UNFROZEN");
}

#[test]
fn a3_rig_mismatch_refuses() {
    let mut v = vectors();
    v["clips"]["hold"]["rig"] = json!("ab".repeat(32));
    assert_eq!(scene_refusal(&rebind(v)), "TG-STATE-RIG-MISMATCH");
}

#[test]
fn a4_tampered_registry_hash_refuses() {
    let mut v = bound();
    v["clips"]["hold"]["freeze"]["sha256"] = json!("cd".repeat(32));
    assert_eq!(scene_refusal(&v), "TG-STATE-CLIP-HASH");
}

#[test]
fn a5_engine_fault_codes_survive_the_seam() {
    let v = bound();
    let set = set_of(&v, "plain");
    let error = StatePlayer::load(&TestEngine, set.clone(), &[b"{"]).expect_err("refuses");
    assert_eq!(error.code(), "TEST-NOT-JSON");
    assert_eq!(error.message(), "clip refuses: synthetic refusal");
    let mut v = vectors();
    v["clips"]["hold"]["unopenable"] = json!(true);
    assert_eq!(scene_refusal(&rebind(v)), "TG-STATE-CLIP-PARSE");
}

#[test]
fn a6_channel_width_disagreement_refuses() {
    let mut v = vectors();
    for key in v["clips"]["hold"]["channels"][2]["keys"]
        .as_array_mut()
        .expect("keys")
    {
        key["value"] = json!([0.1, 0.2, 0.3]);
    }
    assert_eq!(scene_refusal(&rebind(v)), "TG-STATE-CHANNEL-SHAPE");
}

#[test]
fn a7_incompatible_swap_refuses_and_changes_nothing() {
    let mut v = vectors();
    v["state_sets"]["alternate"]["layers"][0]["transitions"][0]["crossfade_frames"] = json!(5);
    let v = rebind(v);
    let (current, incoming) = (set_of(&v, "plain"), set_of(&v, "alternate"));
    let error = check_swap_compatible(&current, &incoming).expect_err("incompatible");
    assert_eq!(error.code(), "TG-STATE-SWAP-TOPOLOGY");
    let (mut p, mut control) = (player(&v, "plain"), player(&v, "plain"));
    p.step();
    control.step();
    let refused = p.swap_set(player(&v, "alternate")).expect_err("refuses");
    assert_eq!(refused.code(), "TG-STATE-SWAP-TOPOLOGY");
    assert_eq!(p.set(), control.set());
    for _ in 0..40 {
        assert_eq!(p.step(), control.step());
    }
    // And the scene refuses it at load, never mid-run.
    assert_eq!(scene_refusal(&v), "TG-STATE-SWAP-TOPOLOGY");
}

#[test]
fn a8_swap_that_changes_the_output_shape_refuses() {
    let mut v = vectors();
    for clip in ["rest-alt", "raise-a-alt", "raise-b-alt", "hold-alt"] {
        v["clips"][clip]["channels"]
            .as_array_mut()
            .expect("channels")
            .remove(1);
    }
    assert_eq!(scene_refusal(&rebind(v)), "TG-STATE-SWAP-SHAPE");
}

#[test]
fn a9_dangling_references_refuse_at_load() {
    let cases = [
        ("/cues/0/when/in_state/state", "nowhere"),
        ("/cues/0/do/1/trigger/param", "nothing"),
        ("/cues/2/do/0/swap/state_set", "missing"),
        ("/characters/0/bind/0/param", "nothing"),
    ];
    for (pointer, value) in cases {
        let mut v = vectors();
        *v["scenes"]["pair"].pointer_mut(pointer).expect("pointer") = json!(value);
        let code = scene_refusal(&rebind(v));
        assert!(code.starts_with("TG-SCENE-"), "{pointer}: {code}");
    }
}

#[test]
fn a10_crossfade_longer_than_its_target_refuses() {
    let mut v = vectors();
    v["state_sets"]["plain"]["layers"][0]["transitions"][0]["crossfade_frames"] = json!(18);
    assert_eq!(
        try_player(&rebind(v), "plain").err().as_deref(),
        Some("TG-STATE-CROSSFADE-TOO-LONG")
    );
}

#[test]
fn a11_the_document_size_bound_is_exact() {
    assert_eq!(INPUT_BYTES_MAX, 16_777_216);
    let at_limit = vec![b' '; INPUT_BYTES_MAX];
    let over = vec![b' '; INPUT_BYTES_MAX + 1];
    let state = |b: &[u8]| {
        parse_state_set(&TestEngine, b)
            .expect_err("refuses")
            .code()
            .to_string()
    };
    let scene = |b: &[u8]| {
        parse_scene(&TestEngine, b)
            .expect_err("refuses")
            .code()
            .to_string()
    };
    assert_eq!(state(&at_limit), "TG-STATE-NOT-JSON");
    assert_eq!(scene(&at_limit), "TG-SCENE-NOT-JSON");
    assert_eq!(state(&over), "TG-STATE-TOO-LARGE");
    assert_eq!(scene(&over), "TG-SCENE-TOO-LARGE");
}
