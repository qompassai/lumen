//! The G-T2 proof slice for lumen's `game3d/1`: one room,
//! one fight, one save — mirroring the shared design's
//! slice shape (GT2-DESIGN §4) with lumen's own fixtures.
//!
//! A room of box pieces with an interior block; a skinned
//! player (motion-clip documents for idle / run / attack /
//! hit / die, the attack clip carrying the Kotama-median
//! phase segments at 30 fps); a grunt on a behaviour
//! profile whose attack staging lands a hitbox hit on the
//! player; the player kills the grunt with two staged
//! attacks; the player walks to the save point, saves, and
//! the save → load → continue hash chain is asserted equal
//! to the uninterrupted run's, as is a twin run's full
//! chain.

use std::collections::HashMap;
use std::ops::Sub;

use lumen_game3d::Game3dResult;
use lumen_game3d::math::Vec3;
use lumen_game3d::raster;
use lumen_game3d::world::{Assets, Event, Input, Sim};
use serde_json::{Value, json};

// ---------- in-memory assets ----------

struct MapAssets {
    files: HashMap<String, Vec<u8>>,
}

impl Assets for MapAssets {
    fn bytes(&self, path: &str) -> Game3dResult<Vec<u8>> {
        self.files
            .get(path)
            .cloned()
            .ok_or_else(|| lumen_game3d::Game3dError::missing_asset(path))
    }
}

// ---------- minimal GLB builder (fixture only) ----------

struct Builder {
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Builder {
    fn new() -> Builder {
        Builder {
            bin: Vec::new(),
            views: Vec::new(),
            accessors: Vec::new(),
        }
    }

    fn push(&mut self, data: &[u8], comp: u64, ty: &str, count: usize) -> usize {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        let off = self.bin.len();
        self.bin.extend_from_slice(data);
        self.views
            .push(json!({"buffer": 0, "byteOffset": off, "byteLength": data.len()}));
        self.accessors.push(json!({
            "bufferView": self.views.len() - 1,
            "componentType": comp,
            "count": count,
            "type": ty,
        }));
        self.accessors.len() - 1
    }

    fn vec3s(&mut self, v: &[[f32; 3]]) -> usize {
        let mut d = Vec::new();
        for p in v {
            for f in p {
                d.extend_from_slice(&f.to_le_bytes());
            }
        }
        self.push(&d, 5126, "VEC3", v.len())
    }

    fn vec4s(&mut self, v: &[[f32; 4]]) -> usize {
        let mut d = Vec::new();
        for q in v {
            for f in q {
                d.extend_from_slice(&f.to_le_bytes());
            }
        }
        self.push(&d, 5126, "VEC4", v.len())
    }

    fn indices(&mut self, v: &[u32]) -> usize {
        let mut d = Vec::new();
        for i in v {
            d.extend_from_slice(&i.to_le_bytes());
        }
        self.push(&d, 5125, "SCALAR", v.len())
    }

    fn joints(&mut self, v: &[[u16; 4]]) -> usize {
        let mut d = Vec::new();
        for j in v {
            for k in j {
                d.extend_from_slice(&k.to_le_bytes());
            }
        }
        self.push(&d, 5123, "VEC4", v.len())
    }

    fn mat4s(&mut self, v: &[[f32; 16]]) -> usize {
        let mut d = Vec::new();
        for m in v {
            for f in m {
                d.extend_from_slice(&f.to_le_bytes());
            }
        }
        self.push(&d, 5126, "MAT4", v.len())
    }
}

/// 24 verts / 12 tris of an axis-aligned box.
fn box_geom(min: [f32; 3], max: [f32; 3]) -> (Vec<[f32; 3]>, Vec<u32>) {
    let (x0, y0, z0) = (min[0], min[1], min[2]);
    let (x1, y1, z1) = (max[0], max[1], max[2]);
    let faces: [[[f32; 3]; 4]; 6] = [
        [[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]],
        [[x1, y0, z0], [x0, y0, z0], [x0, y1, z0], [x1, y1, z0]],
        [[x1, y0, z1], [x1, y0, z0], [x1, y1, z0], [x1, y1, z1]],
        [[x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0]],
        [[x0, y1, z1], [x1, y1, z1], [x1, y1, z0], [x0, y1, z0]],
        [[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]],
    ];
    let mut pos = Vec::new();
    let mut idx = Vec::new();
    for f in faces {
        let base = pos.len() as u32;
        pos.extend_from_slice(&f);
        idx.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    (pos, idx)
}

/// The skinned character: joints hips (y 0.9) → spine (1.4)
/// → head (1.8), one box primitive per joint.
fn hero_glb() -> Vec<u8> {
    let mut b = Builder::new();
    let mut primitives = Vec::new();
    for (joint, mn, mx) in [
        (0u16, [-0.25, 0.0, -0.15], [0.25, 0.9, 0.15]),
        (1, [-0.30, 0.9, -0.18], [0.30, 1.4, 0.18]),
        (2, [-0.18, 1.4, -0.18], [0.18, 1.8, 0.18]),
    ] {
        let (p, i) = box_geom(mn, mx);
        let n = p.len();
        let pa = b.vec3s(&p);
        let ia = b.indices(&i);
        let ja = b.joints(&vec![[joint, 0, 0, 0]; n]);
        let wa = b.vec4s(&vec![[1.0, 0.0, 0.0, 0.0]; n]);
        primitives.push(json!({
            "attributes": {"POSITION": pa, "JOINTS_0": ja, "WEIGHTS_0": wa},
            "indices": ia,
            "material": 0,
        }));
    }
    let ibm = b.mat4s(&[
        [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, -0.9, 0.0, 1.0,
        ],
        [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, -1.4, 0.0, 1.0,
        ],
        [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, -1.8, 0.0, 1.0,
        ],
    ]);
    let doc = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0, 3]}],
        "nodes": [
            {"name": "hips", "translation": [0.0, 0.9, 0.0], "children": [1]},
            {"name": "spine", "translation": [0.0, 0.5, 0.0], "children": [2]},
            {"name": "head", "translation": [0.0, 0.4, 0.0]},
            {"name": "charMesh", "mesh": 0, "skin": 0},
        ],
        "meshes": [{"name": "hero", "primitives": primitives}],
        "materials": [
            {"pbrMetallicRoughness": {"baseColorFactor": [0.90, 0.50, 0.20, 1.0]}},
        ],
        "skins": [{"joints": [0, 1, 2], "inverseBindMatrices": ibm}],
        "bufferViews": b.views,
        "accessors": b.accessors,
        "buffers": [{"byteLength": b.bin.len()}],
    });
    let mut json_bytes = serde_json::to_vec(&doc).unwrap();
    while !json_bytes.len().is_multiple_of(4) {
        json_bytes.push(b' ');
    }
    let mut out = Vec::new();
    let total = 12 + 8 + json_bytes.len() + 8 + b.bin.len();
    out.extend_from_slice(&0x4654_6C67u32.to_le_bytes());
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(b.bin.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004E_4942u32.to_le_bytes());
    out.extend_from_slice(&b.bin);
    out
}

// ---------- motion-clip documents (lumen's clip format) ----------

fn q(axis: [f64; 3], angle: f64) -> Vec<f64> {
    let s = (angle / 2.0).sin();
    vec![axis[0] * s, axis[1] * s, axis[2] * s, (angle / 2.0).cos()]
}

fn channel(name: &str, property: &str, keys: Vec<(i64, &str, Vec<f64>)>) -> Value {
    json!({
        "target": {"kind": "joint", "name": name, "property": property},
        "keys": keys.iter().map(|(frame, interp, value)| {
            json!({"frame": frame, "interp": interp, "value": value})
        }).collect::<Vec<_>>(),
    })
}

fn clip(name: &str, rate: u64, end: i64, looping: bool, channels: Vec<Value>) -> String {
    let mut doc = json!({
        "format": "torogao-motion-clip/2",
        "name": name,
        "rig": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "rate": {"num": rate, "den": 1},
        "range": {"start": 0, "end": end},
        "channels": channels,
        "op_log": [{"actor": "agent", "op": "author", "seq": 0, "session": "lumen-gt2"}],
    });
    if looping {
        doc["loop"] = json!({"start": 0, "end": end});
    }
    serde_json::to_string(&doc).unwrap()
}

fn clips() -> Vec<(String, String)> {
    let x = [1.0, 0.0, 0.0];
    let y = [0.0, 1.0, 0.0];
    let z = [0.0, 0.0, 1.0];
    vec![
        (
            "clips/idle.json".to_string(),
            clip(
                "idle",
                60,
                60,
                true,
                vec![channel(
                    "spine",
                    "rotation",
                    vec![
                        (0, "linear", q(z, 0.0)),
                        (30, "linear", q(z, 0.06)),
                        (60, "step", q(z, 0.0)),
                    ],
                )],
            ),
        ),
        (
            "clips/run.json".to_string(),
            clip(
                "run",
                60,
                30,
                true,
                vec![
                    channel(
                        "hips",
                        "translation",
                        vec![
                            (0, "linear", vec![0.0, 0.9, 0.0]),
                            (7, "linear", vec![0.0, 0.95, 0.0]),
                            (15, "linear", vec![0.0, 0.9, 0.0]),
                            (22, "linear", vec![0.0, 0.95, 0.0]),
                            (30, "step", vec![0.0, 0.9, 0.0]),
                        ],
                    ),
                    channel(
                        "spine",
                        "rotation",
                        vec![(0, "linear", q(x, 0.15)), (30, "step", q(x, 0.15))],
                    ),
                ],
            ),
        ),
        (
            "clips/attack.json".to_string(),
            clip(
                "attack",
                30,
                43,
                false,
                vec![channel(
                    "spine",
                    "rotation",
                    vec![
                        (0, "linear", q(y, 0.0)),
                        (15, "linear", q(y, -0.5)),
                        (24, "linear", q(y, 0.7)),
                        (43, "step", q(y, 0.0)),
                    ],
                )],
            ),
        ),
        (
            "clips/hit.json".to_string(),
            clip(
                "hit",
                60,
                20,
                false,
                vec![channel(
                    "spine",
                    "rotation",
                    vec![
                        (0, "linear", q(x, 0.0)),
                        (5, "linear", q(x, -0.35)),
                        (20, "step", q(x, 0.0)),
                    ],
                )],
            ),
        ),
        (
            "clips/die.json".to_string(),
            clip(
                "die",
                60,
                30,
                false,
                vec![
                    channel(
                        "hips",
                        "rotation",
                        vec![(0, "linear", q(x, 0.0)), (30, "step", q(x, -1.4))],
                    ),
                    channel(
                        "hips",
                        "translation",
                        vec![
                            (0, "linear", vec![0.0, 0.9, 0.0]),
                            (30, "step", vec![0.0, 0.35, 0.0]),
                        ],
                    ),
                ],
            ),
        ),
    ]
}

// ---------- the game3d/1 documents ----------

fn anim_doc(id: &str, attack_staging: Option<&str>) -> String {
    let mut attack_state = json!({"name": "attack", "segments": "attack", "loop": false});
    if let Some(staging) = attack_staging {
        attack_state["staging"] = json!(staging);
    }
    serde_json::to_string(&json!({
        "format": "game3d/1", "kind": "anim", "id": id,
        "clips": {
            "idle": {"source": "clips/idle.json"},
            "run": {"source": "clips/run.json"},
            "attack": {"source": "clips/attack.json"},
            "hit": {"source": "clips/hit.json"},
            "die": {"source": "clips/die.json"},
        },
        "segments": {
            "attack": [
                {"name": "start", "clip": "attack", "from": 0, "to": 15},
                {"name": "middle", "clip": "attack", "from": 15, "to": 24},
                {"name": "end", "clip": "attack", "from": 24, "to": 43},
            ],
        },
        "states": [
            {"name": "idle", "clip": "idle", "loop": true},
            {"name": "run", "clip": "run", "loop": true},
            attack_state,
            {"name": "hit", "clip": "hit", "loop": false},
            {"name": "die", "clip": "die", "loop": false},
        ],
        "transitions": [
            {"from": "idle", "to": "run", "on": "cond:speed_gt:0.1"},
            {"from": "run", "to": "idle", "on": "cond:speed_le:0.1"},
            {"from": "*", "to": "attack", "on": "trigger:attack"},
            {"from": "*", "to": "hit", "on": "trigger:hit"},
            {"from": "attack", "to": "idle", "on": "end"},
            {"from": "hit", "to": "idle", "on": "end"},
        ],
        "initial": "idle",
    }))
    .unwrap()
}

fn profile_doc() -> String {
    serde_json::to_string(&json!({
        "format": "game3d/1", "kind": "profile", "id": "grunt",
        "states": [
            {"name": "idle", "anim": "idle"},
            {"name": "chase", "anim": "run", "move": {"toward": "target", "speed": 2.2}},
            {"name": "attack", "anim": "attack", "staging": "grunt-attack"},
            {"name": "recover", "anim": "idle"},
            {"name": "hit", "anim": "hit"},
            {"name": "dead", "anim": "die"},
        ],
        "transitions": [
            {"from": "idle", "to": "chase", "on": "dist_lt:6.0"},
            {"from": "chase", "to": "attack", "on": "dist_lt:1.4"},
            {"from": "attack", "to": "recover", "on": "anim_end"},
            {"from": "recover", "to": "chase", "on": "timer:30"},
            {"from": "*", "to": "dead", "on": "hp_le:0"},
            {"from": "*", "to": "hit", "on": "hit_taken"},
            {"from": "hit", "to": "chase", "on": "anim_end"},
        ],
        "initial": "idle",
        "hp": 20,
    }))
    .unwrap()
}

fn staging_docs() -> Vec<String> {
    vec![
        serde_json::to_string(&json!({
            "format": "game3d/1", "kind": "staging", "id": "grunt-attack",
            "duration_ticks": 43,
            "steps": [
                {"at": 0, "do": "play", "target": "self", "state": "attack"},
                {"at": 8, "do": "camera", "keys": [
                    {"tick": 8, "pos": [2.0, 1.6, 3.0], "look_at": "self"},
                    {"tick": 24, "pos": [1.2, 1.4, 1.8], "look_at": "self"},
                ]},
                {"at": 15, "do": "hitbox_on", "target": "self", "collider": "grunt-strike", "damage": 10},
                {"at": 20, "do": "event", "name": "strike_landed_window"},
                {"at": 24, "do": "hitbox_off", "target": "self", "collider": "grunt-strike"},
            ],
        }))
        .unwrap(),
        serde_json::to_string(&json!({
            "format": "game3d/1", "kind": "staging", "id": "hero-attack",
            "duration_ticks": 30,
            "steps": [
                {"at": 0, "do": "play", "target": "self", "state": "attack"},
                {"at": 10, "do": "hitbox_on", "target": "self", "collider": "hero-strike", "damage": 10},
                {"at": 18, "do": "hitbox_off", "target": "self", "collider": "hero-strike"},
            ],
        }))
        .unwrap(),
    ]
}

fn scene_doc() -> String {
    let mat = |albedo: [f64; 3]| json!({"albedo": albedo, "roughness": 0.9, "emission": [0.0, 0.0, 0.0], "emission_strength": 0.0});
    let piece = |name: &str, size: [f64; 3], t: [f64; 3], albedo: [f64; 3]| {
        json!({
            "name": name,
            "geometry": {"box": size},
            "transform": {"t": t},
            "material": mat(albedo),
            "collider": "box",
        })
    };
    let actor_colliders = json!([
        {"type": "collider", "shape": {"aabb": {"min": [-0.3, 0.0, -0.3], "max": [0.3, 1.8, 0.3]}}, "mode": "dynamic"},
        {"type": "collider", "shape": {"aabb": {"min": [-0.35, 0.0, -0.35], "max": [0.35, 1.8, 0.35]}}, "mode": "hurtbox"},
    ]);
    let strike = |id: &str, parent: &str| {
        json!({
            "id": id, "parent": parent,
            "transform": {"t": [0.0, 0.9, -0.85]},
            "components": [
                {"type": "collider", "shape": {"aabb": {"min": [-0.45, -0.45, -0.45], "max": [0.45, 0.45, 0.45]}}, "mode": "hitbox"},
            ],
        })
    };
    let mut player_components = vec![
        json!({"type": "skinned_actor", "model": "models/hero.glb", "anim": "hero-anim"}),
        json!({"type": "player"}),
    ];
    player_components.extend(actor_colliders.as_array().unwrap().iter().cloned());
    let mut grunt_components = vec![
        json!({"type": "skinned_actor", "model": "models/hero.glb", "anim": "actor-anim"}),
        json!({"type": "behaviour", "profile": "grunt"}),
    ];
    grunt_components.extend(actor_colliders.as_array().unwrap().iter().cloned());
    serde_json::to_string(&json!({
        "format": "game3d/1", "kind": "scene", "id": "room-01",
        "world": {
            "background": [0.16, 0.15, 0.19],
            "sun": {"dir": [0.4, 0.8, 0.45], "energy": 3.0},
            "fill": {"dir": [-0.5, 0.3, -0.6], "energy": 1.1},
            "gravity": -18.0,
        },
        "pieces": [
            piece("floor", [12.0, 0.5, 12.0], [0.0, -0.25, 0.0], [0.30, 0.35, 0.30]),
            piece("wall-n", [12.0, 3.0, 0.5], [0.0, 1.5, -6.0], [0.45, 0.42, 0.48]),
            piece("wall-s", [12.0, 3.0, 0.5], [0.0, 1.5, 6.0], [0.45, 0.42, 0.48]),
            piece("wall-w", [0.5, 3.0, 12.0], [-6.0, 1.5, 0.0], [0.45, 0.42, 0.48]),
            piece("wall-e", [0.5, 3.0, 12.0], [6.0, 1.5, 0.0], [0.45, 0.42, 0.48]),
            piece("block", [2.0, 1.5, 1.0], [0.0, 0.75, -2.0], [0.40, 0.45, 0.65]),
        ],
        "entities": [
            {"id": "player", "transform": {"t": [0.0, 0.0, 3.5]}, "components": player_components},
            strike("hero-strike", "player"),
            {"id": "grunt", "transform": {"t": [5.0, 0.0, -5.0]}, "components": grunt_components},
            strike("grunt-strike", "grunt"),
            {
                "id": "save-point",
                "transform": {"t": [-4.5, 0.0, 4.5]},
                "components": [
                    {"type": "save_point"},
                    {"type": "collider", "shape": {"aabb": {"min": [-0.7, 0.0, -0.7], "max": [0.7, 2.0, 0.7]}}, "mode": "trigger"},
                    {"type": "mesh", "geometry": {"box": [0.5, 1.2, 0.5]}, "material": mat([0.85, 0.70, 0.25])},
                ],
            },
        ],
        "spawns": [{"id": "door", "transform": {"t": [0.0, 0.0, 5.5]}}],
        "camera": {
            "mode": "follow", "target": "player",
            "offset": [0.0, 2.2, 5.0], "look_offset": [0.0, 1.2, 0.0],
            "lerp": 0.25, "fov_y_deg": 55.0,
        },
    }))
    .unwrap()
}

fn make_sim() -> Sim {
    make_sim_hero_staging(&staging_docs()[1])
}

fn make_sim_hero_staging(hero_staging: &str) -> Sim {
    let mut files: HashMap<String, Vec<u8>> = HashMap::new();
    files.insert("models/hero.glb".to_string(), hero_glb());
    for (path, text) in clips() {
        files.insert(path, text.into_bytes());
    }
    let assets = MapAssets { files };
    let scene = scene_doc();
    let hero_anim = anim_doc("hero-anim", Some("hero-attack"));
    let actor_anim = anim_doc("actor-anim", None);
    let stagings = staging_docs();
    let profile = profile_doc();
    Sim::load(
        &scene,
        &[&hero_anim, &actor_anim],
        &[&stagings[0], hero_staging],
        &[&profile],
        &assets,
    )
    .expect("slice documents load")
}

// ---------- the scripted run ----------

fn toward(sim: &Sim, target: Vec3) -> Input {
    let p = sim.entity_pos("player").expect("player exists");
    let d = Vec3::new(target.x - p.x, 0.0, target.z - p.z);
    let len = d.length();
    if len < 1e-9 {
        return Input::default();
    }
    Input {
        mv: [d.x / len, d.z / len],
        ..Input::default()
    }
}

fn dist(sim: &Sim, a: &str, b: &str) -> f64 {
    let pa = sim.entity_pos(a).expect("entity exists");
    let pb = sim.entity_pos(b).expect("entity exists");
    pa.sub(pb).length()
}

struct RunData {
    chain: Vec<String>,
    final_save: String,
    blocked_z: f64,
    frame_hashes: Vec<String>,
}

fn run() -> RunData {
    let mut sim = make_sim();
    let mut chain: Vec<String> = Vec::new();
    let mut frame_hashes: Vec<String> = Vec::new();
    let mut events_all: Vec<Event> = Vec::new();
    let step = |sim: &mut Sim, input: Input, chain: &mut Vec<String>| -> Vec<Event> {
        let events = sim.step(&input).expect("step runs");
        chain.push(sim.state_hash());
        events
    };

    // Phase A: walk -Z into the interior block; the walk
    // clamps at the block's face (z = -1.5 + 0.3 half-extent).
    let mut blocked_z = 0.0;
    for i in 0..90 {
        let events = step(
            &mut sim,
            Input {
                mv: [0.0, -1.0],
                ..Input::default()
            },
            &mut chain,
        );
        events_all.extend(events);
        if i == 44 {
            assert_eq!(
                sim.anim_state("player"),
                Some("run"),
                "player runs while walking"
            );
            let (items, view, proj) = sim.render_frame(320, 240);
            let frame = raster::render(&items, view, proj, 320, 240);
            assert!(
                frame.lit_pixels() > 500,
                "run frame lit {}",
                frame.lit_pixels()
            );
            frame_hashes.push(frame.sha256_hex());
        }
        if i == 89 {
            blocked_z = sim.entity_pos("player").expect("player").z;
        }
    }
    assert!(
        (blocked_z - -1.2).abs() < 1e-6,
        "walk blocked at z = {blocked_z}, expected -1.2"
    );
    assert_eq!(sim.profile_state("grunt"), Some("idle"), "grunt still idle");

    // Phase B: strafe +X; the grunt notices and chases.
    for _ in 0..60 {
        let events = step(
            &mut sim,
            Input {
                mv: [1.0, 0.0],
                ..Input::default()
            },
            &mut chain,
        );
        events_all.extend(events);
    }
    assert_eq!(sim.profile_state("grunt"), Some("chase"), "grunt chases");

    // Phase C: stand still; the grunt closes, attacks, and
    // its staging hit lands on the player.
    let mut saw_hit = false;
    let mut saw_player_hit_anim = false;
    let mut saw_staging_camera = false;
    let mut saw_named_event = false;
    for _ in 0..400 {
        let events = step(&mut sim, Input::default(), &mut chain);
        for event in &events {
            match event {
                Event::Hit {
                    source,
                    target,
                    damage,
                    ..
                } if source == "grunt" && target == "player" && *damage == 10 => {
                    saw_hit = true;
                }
                Event::Named(name) if name == "strike_landed_window" => saw_named_event = true,
                _ => {}
            }
        }
        events_all.extend(events);
        if sim.anim_state("player") == Some("hit") {
            saw_player_hit_anim = true;
        }
        if sim.camera().2 == lumen_game3d::camera::CameraMode::Staging {
            saw_staging_camera = true;
        }
        if saw_hit && saw_player_hit_anim && saw_staging_camera && saw_named_event {
            break;
        }
    }
    assert!(saw_hit, "the grunt's staged hit lands on the player");
    assert!(saw_player_hit_anim, "the player plays its hit reaction");
    assert!(
        saw_staging_camera,
        "the staging camera took over during the attack"
    );
    assert!(saw_named_event, "the staging event step fired");

    // Phase D: hunt the grunt down and kill it with two
    // staged attacks (hp 20, damage 10).
    let mut player_hits = 0usize;
    let mut mode = 0u8; // 0 approach, 1 strike next tick, 2 wait out the swing
    let mut wait = 0u32;
    for _ in 0..600 {
        if sim.alive("grunt") == Some(false) {
            break;
        }
        let input = match mode {
            0 => {
                if dist(&sim, "player", "grunt") <= 1.05 {
                    mode = 1;
                    Input::default()
                } else {
                    let grunt_pos = sim.entity_pos("grunt").expect("grunt");
                    toward(&sim, grunt_pos)
                }
            }
            1 => {
                mode = 2;
                wait = 110;
                Input {
                    attack: true,
                    ..Input::default()
                }
            }
            _ => {
                wait = wait.saturating_sub(1);
                if wait == 0 {
                    mode = 0;
                }
                Input::default()
            }
        };
        let events = step(&mut sim, input, &mut chain);
        for event in &events {
            if let Event::Hit { source, target, .. } = event
                && source == "player"
                && target == "grunt"
            {
                player_hits += 1;
                let (items, view, proj) = sim.render_frame(320, 240);
                let frame = raster::render(&items, view, proj, 320, 240);
                assert!(
                    frame.lit_pixels() > 500,
                    "fight frame lit {}",
                    frame.lit_pixels()
                );
                frame_hashes.push(frame.sha256_hex());
            }
        }
        events_all.extend(events);
    }
    assert_eq!(player_hits, 2, "two staged hits land");
    assert_eq!(sim.hp("grunt"), Some(0), "grunt hp spent");
    assert_eq!(sim.alive("grunt"), Some(false), "grunt is dead");
    assert_eq!(
        sim.profile_state("grunt"),
        Some("dead"),
        "grunt profile is dead"
    );
    assert_eq!(sim.anim_state("grunt"), Some("die"), "grunt plays die");

    // Phase E: walk to the save point, save, continue 60
    // ticks, load, and re-run the same 60 — the hash chain
    // from the load tick must equal the uninterrupted one.
    let mut saw_trigger = false;
    for _ in 0..400 {
        if sim.save_armed {
            break;
        }
        let target = Vec3::new(-4.5, 0.0, 4.5);
        let input = toward(&sim, target);
        let events = step(&mut sim, input, &mut chain);
        for event in &events {
            if let Event::TriggerEnter { trigger, entity } = event
                && trigger == "save-point"
                && entity == "player"
            {
                saw_trigger = true;
            }
        }
        events_all.extend(events);
    }
    assert!(saw_trigger, "the save point trigger fired");
    assert!(sim.save_armed, "saving is armed at the save point");
    // Settle to a full stop before saving (the at-rest
    // invariant the save-point design implies).
    for _ in 0..40 {
        if sim.anim_state("player") == Some("idle") {
            break;
        }
        step(&mut sim, Input::default(), &mut chain);
    }
    assert_eq!(
        sim.anim_state("player"),
        Some("idle"),
        "player settled at the save point"
    );
    let save_text = sim.save().expect("save serialises");
    let save_tick = sim.tick();
    let hash_at_save = sim.state_hash();
    let pattern: Vec<Input> = (0..60)
        .map(|i| {
            if i < 30 {
                Input {
                    mv: [0.6, -0.6],
                    ..Input::default()
                }
            } else {
                Input {
                    mv: [-0.6, 0.6],
                    ..Input::default()
                }
            }
        })
        .collect();
    let mut chain_continued: Vec<String> = Vec::new();
    for input in &pattern {
        sim.step(input).expect("continuation steps");
        chain_continued.push(sim.state_hash());
    }
    let final_save = sim.save().expect("final save serialises");
    sim.load_save(&save_text).expect("save loads");
    assert_eq!(sim.tick(), save_tick, "load restores the tick");
    assert_eq!(
        sim.state_hash(),
        hash_at_save,
        "load restores the state hash"
    );
    assert_eq!(
        sim.save().expect("re-save"),
        save_text,
        "save is byte-stable over a load"
    );
    let mut chain_replayed: Vec<String> = Vec::new();
    for input in &pattern {
        sim.step(input).expect("replay steps");
        chain_replayed.push(sim.state_hash());
    }
    assert_eq!(
        chain_continued, chain_replayed,
        "save -> load -> continue reproduces the hash chain"
    );

    RunData {
        chain,
        final_save,
        blocked_z,
        frame_hashes,
    }
}

#[test]
fn spec_slice_gates() {
    let a = run();
    let b = run();
    assert_eq!(a.chain, b.chain, "twin runs produce identical hash chains");
    assert_eq!(a.blocked_z, b.blocked_z, "twin runs block at the same z");
    assert_eq!(a.final_save, b.final_save, "twin runs end byte-identical");
    assert_eq!(
        a.frame_hashes, b.frame_hashes,
        "twin runs render identical frames"
    );
    assert_eq!(
        a.frame_hashes.len(),
        3,
        "frames sampled at run / two fight moments"
    );
    assert_ne!(
        a.frame_hashes[0], a.frame_hashes[1],
        "frames differ across the run"
    );
}

#[test]
fn refusals_are_named() {
    use lumen_game3d::glb::load_glb;
    // Truncated GLB.
    let e = load_glb(&hero_glb()[..10]).unwrap_err();
    assert_eq!(e.code(), "LG3-001");
    // A node matrix refuses by name.
    let doc = json!({
        "asset": {"version": "2.0"},
        "nodes": [{"matrix": [1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1]}],
    });
    let jb = serde_json::to_vec(&doc).unwrap();
    let mut glb = Vec::new();
    glb.extend_from_slice(&0x4654_6C67u32.to_le_bytes());
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&((20 + jb.len()) as u32).to_le_bytes());
    glb.extend_from_slice(&(jb.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    glb.extend_from_slice(&jb);
    let e = load_glb(&glb).unwrap_err();
    assert_eq!(e.code(), "LG3-007");

    // An unknown field in the scene document.
    let mut files: HashMap<String, Vec<u8>> = HashMap::new();
    files.insert("models/hero.glb".to_string(), hero_glb());
    for (path, text) in clips() {
        files.insert(path, text.into_bytes());
    }
    let assets = MapAssets { files };
    let mut scene_json: Value = serde_json::from_str(&scene_doc()).unwrap();
    scene_json["bogus"] = json!(1);
    let Err(e) = Sim::load(
        &serde_json::to_string(&scene_json).unwrap(),
        &[
            &anim_doc("hero-anim", Some("hero-attack")),
            &anim_doc("actor-anim", None),
        ],
        &[&staging_docs()[0], &staging_docs()[1]],
        &[&profile_doc()],
        &assets,
    ) else {
        panic!("unknown field must refuse");
    };
    assert_eq!(e.code(), "LG3-302", "unknown field refuses: {e}");

    // An unknown staging verb.
    let mut staging_json: Value = serde_json::from_str(&staging_docs()[0]).unwrap();
    staging_json["steps"][0]["do"] = json!("explode");
    let Err(e) = Sim::load(
        &scene_doc(),
        &[
            &anim_doc("hero-anim", Some("hero-attack")),
            &anim_doc("actor-anim", None),
        ],
        &[
            &serde_json::to_string(&staging_json).unwrap(),
            &staging_docs()[1],
        ],
        &[&profile_doc()],
        &assets,
    ) else {
        panic!("unknown verb must refuse");
    };
    assert_eq!(e.code(), "LG3-306", "unknown verb refuses: {e}");

    // A clip carrying an events track violates the
    // zero-events law.
    let mut files2: HashMap<String, Vec<u8>> = HashMap::new();
    files2.insert("models/hero.glb".to_string(), hero_glb());
    for (path, text) in clips() {
        if path == "clips/idle.json" {
            let mut v: Value = serde_json::from_str(&text).unwrap();
            v["events"] = json!([]);
            files2.insert(path, serde_json::to_vec(&v).unwrap());
        } else {
            files2.insert(path, text.into_bytes());
        }
    }
    let assets2 = MapAssets { files: files2 };
    let Err(e) = Sim::load(
        &scene_doc(),
        &[
            &anim_doc("hero-anim", Some("hero-attack")),
            &anim_doc("actor-anim", None),
        ],
        &[&staging_docs()[0], &staging_docs()[1]],
        &[&profile_doc()],
        &assets2,
    ) else {
        panic!("clip events must refuse");
    };
    assert_eq!(e.code(), "LG3-402", "clip events refuse: {e}");

    // A tampered savestate refuses on its hash pin.
    let mut sim = make_sim();
    sim.step(&Input::default()).unwrap();
    let text = sim.save().unwrap();
    let at = text.find("\"tick\":").unwrap() + "\"tick\":".len();
    let mut tampered = text.clone();
    let orig = tampered.as_bytes()[at] as char;
    tampered.replace_range(at..at + 1, if orig == '0' { "1" } else { "0" });
    let e = sim.load_save(&tampered).unwrap_err();
    assert_eq!(e.code(), "LG3-202", "tampered save refuses: {e}");
}

#[test]
fn hitstop_gates() {
    // Spec §10: the `hitstop` staging verb freezes staging +
    // animation advance for N ticks after the tick it fires
    // on; the savestate carries the remainder after each
    // frozen tick, and save -> load inside a window
    // reproduces the hash chain.
    let staging_with = |hitstop: bool| {
        let mut steps = vec![json!({"at": 0, "do": "play", "target": "self", "state": "attack"})];
        if hitstop {
            steps.push(json!({"at": 2, "do": "hitstop", "ticks": 3}));
        }
        steps.push(json!({"at": 4, "do": "event", "name": "late-window"}));
        serde_json::to_string(&json!({
            "format": "game3d/1", "kind": "staging", "id": "hero-attack",
            "duration_ticks": 30,
            "steps": steps,
        }))
        .unwrap()
    };
    // Tick 1 raises the attack trigger; the hero's attack
    // staging starts on tick 2 and runs from there.
    let late_tick = |sim: &mut Sim| -> u64 {
        sim.step(&Input {
            attack: true,
            ..Input::default()
        })
        .unwrap();
        for _ in 0..40 {
            let events = sim.step(&Input::default()).unwrap();
            if events
                .iter()
                .any(|e| matches!(e, Event::Named(n) if n == "late-window"))
            {
                return sim.tick();
            }
        }
        panic!("late-window event never fired");
    };
    let mut control = make_sim_hero_staging(&staging_with(false));
    let control_tick = late_tick(&mut control);
    let mut frozen_sim = make_sim_hero_staging(&staging_with(true));
    let frozen_tick = late_tick(&mut frozen_sim);
    assert_eq!(
        frozen_tick,
        control_tick + 3,
        "the step due inside the window fires exactly N ticks late"
    );

    // Save inside the window: the hitstop fires on tick 4,
    // ticks 5 and 6 are frozen, spending the remainder 3 -> 1.
    let mut b = make_sim_hero_staging(&staging_with(true));
    b.step(&Input {
        attack: true,
        ..Input::default()
    })
    .unwrap();
    for _ in 0..5 {
        b.step(&Input::default()).unwrap();
    }
    assert_eq!(b.tick(), 6);
    let save_text = b.save().expect("save inside the window");
    let save_json: Value = serde_json::from_str(&save_text).unwrap();
    assert_eq!(
        save_json["hitstop_ticks"],
        json!(1),
        "savestate carries the remainder after the save tick"
    );
    let mut chain_b: Vec<String> = Vec::new();
    for _ in 0..20 {
        b.step(&Input::default()).unwrap();
        chain_b.push(b.state_hash());
    }
    let mut c = make_sim_hero_staging(&staging_with(true));
    c.load_save(&save_text).expect("window save loads");
    assert_eq!(c.tick(), 6, "load restores the tick");
    let mut chain_c: Vec<String> = Vec::new();
    for _ in 0..20 {
        c.step(&Input::default()).unwrap();
        chain_c.push(c.state_hash());
    }
    assert_eq!(
        chain_b, chain_c,
        "save inside the window -> load -> continue reproduces the chain"
    );

    // Refusals: `hitstop` takes exactly one field, `ticks`.
    let mut files: HashMap<String, Vec<u8>> = HashMap::new();
    files.insert("models/hero.glb".to_string(), hero_glb());
    for (path, text) in clips() {
        files.insert(path, text.into_bytes());
    }
    let assets = MapAssets { files };
    for (steps, why) in [
        (json!([{"at": 0, "do": "hitstop"}]), "missing ticks"),
        (
            json!([{"at": 0, "do": "hitstop", "ticks": 3, "target": "self"}]),
            "an extra field",
        ),
    ] {
        let doc = serde_json::to_string(&json!({
            "format": "game3d/1", "kind": "staging", "id": "hero-attack",
            "duration_ticks": 30, "steps": steps,
        }))
        .unwrap();
        let Err(e) = Sim::load(
            &scene_doc(),
            &[
                &anim_doc("hero-anim", Some("hero-attack")),
                &anim_doc("actor-anim", None),
            ],
            &[&staging_docs()[0], &doc],
            &[&profile_doc()],
            &assets,
        ) else {
            panic!("hitstop with {why} must refuse");
        };
        assert_eq!(e.code(), "LG3-302", "hitstop with {why} refuses: {e}");
    }
}
