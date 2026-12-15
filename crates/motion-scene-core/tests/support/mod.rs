//! Shared by the crate battery and each engine's adapter tests:
//! the neutral vectors, and an exact JSON form of a run.
#![allow(dead_code)]

use motion_scene_core::clip_seam::ClipEngine;
use motion_scene_core::motion_scene::{
    SceneFrame, ScenePlayer, parse_scene, parse_scene_script, run_scene_script,
};
use serde_json::{Value, json};

const VECTORS: &str = include_str!("../../vectors.json");

/// The neutral documents, plus the scripted run.
pub fn vectors() -> Value {
    serde_json::from_str(VECTORS).expect("vectors.json is JSON")
}

/// Document bytes of every member of one vectors group.
pub fn documents(vectors: &Value, group: &str) -> Vec<Vec<u8>> {
    let members = vectors[group].as_object().expect("group is an object");
    members
        .values()
        .map(|doc| serde_json::to_vec(doc).expect("serialises"))
        .collect()
}

/// Loads a scene from `vectors` over `engine`.
pub fn load(engine: &dyn ClipEngine, vectors: &Value, scene: &str) -> ScenePlayer {
    let bytes = serde_json::to_vec(&vectors["scenes"][scene]).expect("serialises");
    let sets = documents(vectors, "state_sets");
    let clips = documents(vectors, "clips");
    let set_refs: Vec<&[u8]> = sets.iter().map(Vec::as_slice).collect();
    let clip_refs: Vec<&[u8]> = clips.iter().map(Vec::as_slice).collect();
    let scene = parse_scene(engine, &bytes).expect("scene parses");
    ScenePlayer::load(engine, scene, &set_refs, &clip_refs).expect("scene loads")
}

/// Runs the vectors' script over one of its scenes.
pub fn run(engine: &dyn ClipEngine, vectors: &Value, scene: &str) -> Vec<SceneFrame> {
    let mut player = load(engine, vectors, scene);
    let text = vectors["script"].as_str().expect("script is text");
    let script = parse_scene_script(text, player.scene()).expect("script parses");
    run_scene_script(&mut player, &script).expect("script runs")
}

/// The structure of one frame, exactly: clock, cues, active
/// set, states, and every weight (f64 survives the JSON round
/// trip). Characters are keyed by name, so a run is comparable
/// across character orders.
pub fn structure(frame: &SceneFrame) -> Value {
    let mut characters = serde_json::Map::new();
    for character in &frame.characters {
        let layers: Vec<Value> = character
            .sample
            .layers
            .iter()
            .map(|layer| json!({"layer": layer.layer, "states": layer.states, "weight": layer.weight}))
            .collect();
        characters.insert(
            character.character.clone(),
            json!({"frame": character.sample.frame, "set": character.state_set, "layers": layers}),
        );
    }
    json!({"frame": frame.frame, "cues": frame.cues_fired, "characters": characters})
}

/// Every composed channel value of one frame, exactly.
pub fn channels(frame: &SceneFrame) -> Value {
    let mut out = serde_json::Map::new();
    for character in &frame.characters {
        let values: serde_json::Map<String, Value> = character
            .sample
            .channels
            .iter()
            .map(|((kind, name, property), v)| (format!("{kind}:{name}:{property}"), json!(v)))
            .collect();
        out.insert(character.character.clone(), Value::Object(values));
    }
    Value::Object(out)
}
