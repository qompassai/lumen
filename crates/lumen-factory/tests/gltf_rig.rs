//! Round-trip + adversarial tests for the G-1 bridge
//! (`gltf_rig`: GLB → `lumen-rig/1`, Owner ruling 2026-12-01).
//!
//! Validation: the synthetic skinned GLB lowers to a rig whose
//! shape satisfies the engine loader's contract as read from
//! `lumen-engine/src/rig.rs` — joints only, parents preceding
//! children, unique ids within the cap, one morph-bound
//! parameter per morph — and the lowering is byte-deterministic.
//! Adversarial: malformed, skinless, and over-ceiling GLBs are
//! refused with typed errors naming the cause.

use std::collections::HashSet;
use std::path::Path;

use serde_json::{Value, json};

use lumen_factory::FactoryError;
use lumen_factory::convert::gltf::{MORPHS_MAX, glb_to_rig, rig_name_for_path};
use lumen_factory::gltf::build_glb;

fn glb(doc: &Value) -> Vec<u8> {
    build_glb(doc, &[]).expect("synthetic document builds a GLB")
}

/// A Cordelia-shaped document: an armature node, three joints
/// listed child-first in the skin, one mesh node (not a joint)
/// carrying a skinned mesh with three named targets, and one
/// scene node.
fn cordelia_shaped() -> Value {
    json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [4]}],
        "nodes": [
            {"name": "head", "translation": [0.0, 0.5, 0.0]},
            {"name": "hips", "translation": [0.0, 1.0, 0.0], "children": [2]},
            {"name": "spine", "translation": [0.0, 0.25, 0.0], "children": [0]},
            {"name": "Cordelia_Body", "mesh": 0, "skin": 0},
            {"name": "Armature", "children": [1, 3]}
        ],
        "skins": [{"joints": [0, 1, 2]}],
        "meshes": [{
            "name": "Cordelia_Body",
            "primitives": [{"targets": [{}, {}, {}]}],
            "extras": {"targetNames": ["Fac_Eye_Close", "Fac_Mth_Aa", "Smile"]}
        }]
    })
}

// ------------------------------------------------------------------
// Validation
// ------------------------------------------------------------------

#[test]
fn joints_only_parents_precede_and_shape_holds() {
    let record = glb_to_rig(&glb(&cordelia_shaped()), "cordelia").expect("lowers");
    assert_eq!(record.format, "lumen-rig/1");
    assert_eq!(record.name, "cordelia");
    // Ruling 1: exactly the three joints — neither the mesh
    // node nor the armature/scene nodes appear.
    let ids: Vec<&str> = record.nodes.iter().map(|n| n.id.as_str()).collect();
    assert_eq!(ids.len(), 3);
    assert!(ids.contains(&"hips") && ids.contains(&"spine") && ids.contains(&"head"));
    assert!(!ids.contains(&"Cordelia_Body") && !ids.contains(&"Armature"));
    // Parents precede children in file order.
    let position = |id: &str| ids.iter().position(|n| *n == id).unwrap();
    for node in &record.nodes {
        if let Some(parent) = &node.parent {
            assert!(
                position(parent) < position(&node.id),
                "parent of {} late",
                node.id
            );
        }
    }
    // The head's rig parent is the spine (nearest joint
    // ancestor), the hips are the root.
    let head = record.nodes.iter().find(|n| n.id == "head").unwrap();
    assert_eq!(head.parent.as_deref(), Some("spine"));
    let hips = record.nodes.iter().find(|n| n.id == "hips").unwrap();
    assert_eq!(hips.parent, None);
    assert_eq!(hips.translation, [0.0, 1.0, 0.0]);
    // Ids unique and within the loader cap.
    let unique: HashSet<&str> = ids.iter().copied().collect();
    assert_eq!(unique.len(), ids.len());
    assert!(ids.iter().all(|id| id.len() <= 64));
}

#[test]
fn morph_ownership_face_flags_and_parameters() {
    let record = glb_to_rig(&glb(&cordelia_shaped()), "cordelia").expect("lowers");
    assert_eq!(record.morphs.len(), 3);
    // The mesh node is not a joint; ownership falls to the
    // referenced skin's root joint.
    assert!(record.morphs.iter().all(|m| m.node == "hips"));
    // Ruling 3: only `Fac_`-prefixed names are face channels.
    let face = |id: &str| record.morphs.iter().find(|m| m.id == id).unwrap().face;
    assert!(face("Fac_Eye_Close"));
    assert!(face("Fac_Mth_Aa"));
    assert!(!face("Smile"));
    // Ruling 4: one parameter per morph, id = morph id,
    // default [0, 0], bound to the morph.
    assert_eq!(record.parameters.len(), record.morphs.len());
    for (parameter, morph) in record.parameters.iter().zip(record.morphs.iter()) {
        assert_eq!(parameter.id, morph.id);
        assert_eq!(parameter.default, [0.0, 0.0]);
        assert_eq!(parameter.bind.field, "morph");
        assert_eq!(parameter.bind.morph, morph.id);
    }
}

#[test]
fn intermediate_transforms_compose_into_the_joint() {
    // A non-joint carrier node with a translation sits between
    // the root joint and a child joint: the child's rest
    // translation relative to its rig parent must include the
    // carrier's offset (world pose preserved).
    let doc = json!({
        "asset": {"version": "2.0"},
        "nodes": [
            {"name": "root", "children": [1]},
            {"name": "carrier", "translation": [5.0, 0.0, 0.0], "children": [2]},
            {"name": "tip", "translation": [0.0, 2.0, 0.0]}
        ],
        "skins": [{"joints": [0, 2]}],
        "meshes": []
    });
    let record = glb_to_rig(&glb(&doc), "carrier").expect("lowers");
    let tip = record.nodes.iter().find(|n| n.id == "tip").unwrap();
    assert_eq!(tip.parent.as_deref(), Some("root"));
    assert_eq!(tip.translation, [5.0, 2.0, 0.0]);
}

#[test]
fn lowering_is_byte_deterministic() {
    let bytes = glb(&cordelia_shaped());
    let first = glb_to_rig(&bytes, "cordelia").expect("lowers").to_json();
    let second = glb_to_rig(&bytes, "cordelia").expect("lowers").to_json();
    assert_eq!(first, second);
    // And the emitted document parses back as JSON with the
    // loader's required keys present.
    let parsed: Value = serde_json::from_str(&first).expect("emitted JSON parses");
    assert_eq!(parsed["format"], "lumen-rig/1");
    assert_eq!(parsed["nodes"].as_array().unwrap().len(), 3);
    assert_eq!(parsed["morphs"].as_array().unwrap().len(), 3);
    assert_eq!(parsed["parameters"].as_array().unwrap().len(), 3);
}

#[test]
fn rig_name_comes_from_the_file_stem() {
    assert_eq!(
        rig_name_for_path(Path::new("/some/dir/cordelia.glb")).unwrap(),
        "cordelia"
    );
    let long_stem = format!("{}.glb", "x".repeat(200));
    assert!(rig_name_for_path(Path::new(&long_stem)).is_err());
}

// ------------------------------------------------------------------
// Ruling 2 — morph identity
// ------------------------------------------------------------------

#[test]
fn morph_name_collisions_are_qualified_per_mesh() {
    let doc = json!({
        "asset": {"version": "2.0"},
        "nodes": [
            {"name": "hips", "children": [1, 2]},
            {"name": "mesh_a", "mesh": 0, "skin": 0},
            {"name": "mesh_b", "mesh": 1, "skin": 0},
            {"name": "long_mesh", "mesh": 2, "skin": 0}
        ],
        "skins": [{"joints": [0]}],
        "meshes": [
            {"name": "BodyA", "primitives": [{"targets": [{}]}],
             "extras": {"targetNames": ["Smile"]}},
            {"name": "BodyB", "primitives": [{"targets": [{}]}],
             "extras": {"targetNames": ["Smile"]}},
            {"name": "BodyC", "primitives": [{"targets": [{}, {}]}],
             "extras": {"targetNames": ["", "LONG"]}}
        ]
    });
    // Replace the placeholder with a genuinely over-cap name.
    let mut doc = doc;
    let long_name = "L".repeat(100);
    doc["meshes"][2]["extras"]["targetNames"][1] = Value::String(long_name);
    let record = glb_to_rig(&glb(&doc), "collide").expect("lowers");
    let ids: Vec<&str> = record.morphs.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids.len(), 4);
    // First mesh keeps the bare name; the second mesh's copy is
    // qualified with its mesh label.
    assert_eq!(ids[0], "Smile");
    assert!(ids[1].starts_with("BodyB#"), "qualified id: {}", ids[1]);
    assert!(ids[1].ends_with("Smile"));
    // The empty name is synthesised from mesh + position.
    assert_eq!(ids[2], "morph_2_0");
    // The over-cap name is qualified and truncated to the cap.
    assert!(ids[3].len() <= 64, "over-cap id: {} bytes", ids[3].len());
    let unique: HashSet<&&str> = ids.iter().collect();
    assert_eq!(unique.len(), ids.len());
}

#[test]
fn pmx_import_morphs_merge_across_meshes() {
    // A pmx-import/1-shaped document: the skin carries
    // `pmx_provenance` extras, and two meshes repeat the same
    // model-global morph set (the converter's output shape).
    let doc = json!({
        "asset": {"version": "2.0", "generator": "lumen-factory pmx-import/1"},
        "nodes": [
            {"name": "hips", "children": [1, 2]},
            {"name": "mesh_a", "mesh": 0, "skin": 0},
            {"name": "mesh_b", "mesh": 1, "skin": 0}
        ],
        "skins": [{"joints": [0],
                   "extras": {"pmx_provenance": {"converter": "pmx-import/1"}}}],
        "meshes": [
            {"name": "BodyA", "primitives": [{"targets": [{}, {}]}],
             "extras": {"targetNames": ["Fac_Eye_Close", "Smile"]}},
            {"name": "BodyB", "primitives": [{"targets": [{}, {}]}],
             "extras": {"targetNames": ["Fac_Eye_Close", "Smile"]}}
        ]
    });
    let record = glb_to_rig(&glb(&doc), "pmxmerge").expect("lowers");
    let ids: Vec<&str> = record.morphs.iter().map(|m| m.id.as_str()).collect();
    // The repeated model-global set merges to one channel per
    // name — not one per (mesh, name) pair.
    assert_eq!(ids, ["Fac_Eye_Close", "Smile"]);
    assert_eq!(record.parameters.len(), 2);
    assert!(record.morphs[0].face);
    assert!(!record.morphs[1].face);
}

#[test]
fn pmx_ceiling_counts_merged_channels_not_stamps() {
    // The ceiling sees the merged model-global count, not the
    // per-mesh stamp count: two meshes repeating one shared set
    // of MORPHS_MAX + 1 names stamp 2 * (MORPHS_MAX + 1) targets
    // but hold MORPHS_MAX + 1 channels, and the refusal names
    // the merged count.
    let names: Vec<Value> = (0..=MORPHS_MAX)
        .map(|i| Value::String(format!("Morph{i}")))
        .collect();
    let targets: Vec<Value> = (0..=MORPHS_MAX).map(|_| json!({})).collect();
    let mesh = |name: &str| {
        json!({"name": name, "primitives": [{"targets": targets}],
               "extras": {"targetNames": names}})
    };
    let doc = json!({
        "asset": {"version": "2.0", "generator": "lumen-factory pmx-import/1"},
        "nodes": [
            {"name": "hips", "children": [1, 2]},
            {"name": "mesh_a", "mesh": 0, "skin": 0},
            {"name": "mesh_b", "mesh": 1, "skin": 0}
        ],
        "skins": [{"joints": [0],
                   "extras": {"pmx_provenance": {"converter": "pmx-import/1"}}}],
        "meshes": [mesh("BodyA"), mesh("BodyB")]
    });
    let err = glb_to_rig(&glb(&doc), "pmxover").unwrap_err();
    match err {
        FactoryError::MorphCeiling { count, cap } => {
            assert_eq!(count, MORPHS_MAX + 1);
            assert_eq!(cap, MORPHS_MAX);
        }
        other => panic!("expected MorphCeiling, got {other}"),
    }
    // A shared set of exactly MORPHS_MAX names lowers with
    // MORPHS_MAX channels (not twice that).
    let names: Vec<Value> = (0..MORPHS_MAX)
        .map(|i| Value::String(format!("Morph{i}")))
        .collect();
    let targets: Vec<Value> = (0..MORPHS_MAX).map(|_| json!({})).collect();
    let mesh = |name: &str| {
        json!({"name": name, "primitives": [{"targets": targets}],
               "extras": {"targetNames": names}})
    };
    let doc = json!({
        "asset": {"version": "2.0", "generator": "lumen-factory pmx-import/1"},
        "nodes": [
            {"name": "hips", "children": [1, 2]},
            {"name": "mesh_a", "mesh": 0, "skin": 0},
            {"name": "mesh_b", "mesh": 1, "skin": 0}
        ],
        "skins": [{"joints": [0],
                   "extras": {"pmx_provenance": {"converter": "pmx-import/1"}}}],
        "meshes": [mesh("BodyA"), mesh("BodyB")]
    });
    let record = glb_to_rig(&glb(&doc), "pmxatcap").expect("at-cap lowers");
    assert_eq!(record.morphs.len(), MORPHS_MAX);
    assert_eq!(record.parameters.len(), MORPHS_MAX);
}

// ------------------------------------------------------------------
// Adversarial
// ------------------------------------------------------------------

#[test]
fn malformed_and_skinless_glbs_are_refused_typed() {
    // Not a GLB at all.
    let err = glb_to_rig(b"not a glb", "x").unwrap_err();
    assert!(matches!(err, FactoryError::InvalidGlb(_)), "{err}");
    // A truncated GLB (header promises more than the bytes hold).
    let full = glb(&cordelia_shaped());
    let err = glb_to_rig(&full[..full.len() / 2], "x").unwrap_err();
    assert!(matches!(err, FactoryError::InvalidGlb(_)), "{err}");
    // A well-formed GLB with no skins has no joints to lower.
    let doc = json!({
        "asset": {"version": "2.0"},
        "nodes": [{"name": "lonely", "mesh": 0}],
        "meshes": [{"primitives": [{"targets": [{}]}],
                    "extras": {"targetNames": ["Smile"]}}]
    });
    let err = glb_to_rig(&glb(&doc), "x").unwrap_err();
    assert!(matches!(err, FactoryError::InvalidGlb(_)), "{err}");
    assert!(err.to_string().contains("skin"), "{err}");
}

#[test]
fn over_ceiling_glb_is_refused_naming_the_cap() {
    // One mesh with MORPHS_MAX + 1 targets (ruling 5).
    let targets: Vec<Value> = (0..=MORPHS_MAX).map(|_| json!({})).collect();
    let names: Vec<Value> = (0..=MORPHS_MAX)
        .map(|i| Value::String(format!("Morph{i}")))
        .collect();
    let doc = json!({
        "asset": {"version": "2.0"},
        "nodes": [
            {"name": "hips", "children": [1]},
            {"name": "body", "mesh": 0, "skin": 0}
        ],
        "skins": [{"joints": [0]}],
        "meshes": [{"name": "Body", "primitives": [{"targets": targets}],
                    "extras": {"targetNames": names}}]
    });
    let err = glb_to_rig(&glb(&doc), "toobig").unwrap_err();
    match err {
        FactoryError::MorphCeiling { count, cap } => {
            assert_eq!(count, MORPHS_MAX + 1);
            assert_eq!(cap, MORPHS_MAX);
        }
        other => panic!("expected MorphCeiling, got {other}"),
    }
    // Exactly at the cap lowers fine.
    let targets: Vec<Value> = (0..MORPHS_MAX).map(|_| json!({})).collect();
    let names: Vec<Value> = (0..MORPHS_MAX)
        .map(|i| Value::String(format!("Morph{i}")))
        .collect();
    let doc = json!({
        "asset": {"version": "2.0"},
        "nodes": [
            {"name": "hips", "children": [1]},
            {"name": "body", "mesh": 0, "skin": 0}
        ],
        "skins": [{"joints": [0]}],
        "meshes": [{"name": "Body", "primitives": [{"targets": targets}],
                    "extras": {"targetNames": names}}]
    });
    let record = glb_to_rig(&glb(&doc), "atcap").expect("at-cap lowers");
    assert_eq!(record.morphs.len(), MORPHS_MAX);
}
