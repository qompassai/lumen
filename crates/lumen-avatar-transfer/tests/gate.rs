//! End-to-end gate for the lumen adapter.
//!
//! Fixture pair: two GLB avatars in lumen's factory format (glTF
//! scene graph + skin + morph-target panel), built by hand as JSON
//! documents over a minimal BIN chunk and framed with the factory's
//! own `build_glb`. Source and target differ in armature name and
//! scale, blendshape order, materials, and node set — the DAT gate's
//! assertion classes, adapted to the host format:
//!
//! - transforms copied (root receives scale only),
//! - components copied with target bindings preserved (skin joints,
//!   root bone, and mesh stay the target's own),
//! - blendshape weights copied by name, never by index,
//! - rig-protected subtrees survive extra-node removal,
//! - unprotected extra nodes are deleted, missing nodes created
//!   (with their external geometry transplanted),
//! - animation channels remapped to the target's node paths and
//!   written back as `_ADT` animations,
//! - the VRM humanoid map is autofixed (claimed-bone skip included),
//! - the armature-scale diagnosis fires at ratio 100.
//!
//! A second gate runs the transfer over a REAL pair of factory-built
//! characters (`build_base_mesh` + `write_glb`).

use lumen_avatar_transfer::{Options, autofix_humanoid_glb, transfer_glb};
use lumen_factory::gltf::{build_glb, parse_glb_parts};
use serde_json::{Value, json};

/// Minimal BIN builder: one f32 accessor and one u32 accessor per
/// mesh primitive, plus animation sampler accessors on demand.
struct BinBuilder {
    bin: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl BinBuilder {
    fn new() -> Self {
        Self {
            bin: Vec::new(),
            views: Vec::new(),
            accessors: Vec::new(),
        }
    }

    fn add(&mut self, bytes: &[u8], component_type: u32, count: usize, ty: &str) -> usize {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        let offset = self.bin.len();
        self.bin.extend_from_slice(bytes);
        self.views.push(json!({
            "buffer": 0, "byteLength": bytes.len(), "byteOffset": offset,
        }));
        self.accessors.push(json!({
            "bufferView": self.views.len() - 1,
            "componentType": component_type,
            "count": count,
            "type": ty,
        }));
        self.accessors.len() - 1
    }

    fn add_f32(&mut self, values: &[f32], ty: &str) -> usize {
        let mut bytes = Vec::with_capacity(values.len() * 4);
        for v in values {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        let per = match ty {
            "SCALAR" => 1,
            "VEC3" => 3,
            _ => panic!("test builder type"),
        };
        self.add(&bytes, 5126, values.len() / per, ty)
    }

    fn add_indices(&mut self) -> usize {
        let mut bytes = Vec::new();
        for i in [0u32, 0, 0] {
            bytes.extend_from_slice(&i.to_le_bytes());
        }
        self.add(&bytes, 5125, 3, "SCALAR")
    }

    fn add_position(&mut self) -> usize {
        self.add_f32(&[0.0, 0.0, 0.0], "VEC3")
    }
}

fn material(name: &str, color: [f32; 4]) -> Value {
    json!({
        "name": name,
        "doubleSided": true,
        "pbrMetallicRoughness": {
            "baseColorFactor": color,
            "metallicFactor": 0.0,
            "roughnessFactor": 0.85,
        },
    })
}

fn glb(doc: Value, bin: &[u8]) -> Vec<u8> {
    build_glb(&doc, bin).expect("fixture glb builds")
}

fn fixture_pair() -> (Vec<u8>, Vec<u8>) {
    // ---- Source (base A) ----
    let mut bb = BinBuilder::new();
    let face_pos = bb.add_position();
    let face_idx = bb.add_indices();
    let hat_pos = bb.add_position();
    let hat_idx = bb.add_indices();
    let body_pos = bb.add_position();
    let body_idx = bb.add_indices();
    let anim_in = bb.add_f32(&[0.0, 1.0], "SCALAR");
    let anim_out = bb.add_f32(&[0.0, 0.0, 0.0, 0.0, 0.25, 0.0], "VEC3");
    let source_doc = json!({
        "asset": { "generator": "lumen-adapter-gate", "version": "2.0" },
        "accessors": bb.accessors,
        "bufferViews": bb.views,
        "buffers": [{ "byteLength": bb.bin.len() }],
        "materials": [
            material("skin-src", [0.9, 0.7, 0.6, 1.0]),
            material("face-src", [0.9, 0.8, 0.7, 1.0]),
            material("hat-src", [0.2, 0.2, 0.8, 1.0]),
        ],
        "meshes": [
            {
                "name": "FaceMesh",
                "extras": { "targetNames": ["Smile", "Blink"] },
                "weights": [0.8, 0.2],
                "primitives": [{ "attributes": { "POSITION": face_pos }, "indices": face_idx, "material": 1 }],
            },
            {
                "name": "HatMesh",
                "primitives": [{ "attributes": { "POSITION": hat_pos }, "indices": hat_idx, "material": 2 }],
            },
            {
                "name": "BodyMesh",
                "primitives": [{ "attributes": { "POSITION": body_pos }, "indices": body_idx, "material": 0 }],
            },
        ],
        "nodes": [
            { "name": "Root", "children": [1, 5, 6], "translation": [9.0, 9.0, 9.0], "scale": [2.0, 2.0, 2.0] },
            { "name": "Armature", "children": [2, 4] },
            { "name": "Hips", "children": [3, 7], "translation": [0.0, 1.0, 0.0] },
            { "name": "Head", "mesh": 0, "skin": 0, "translation": [0.0, 0.12, 0.0] },
            { "name": "Tail", "translation": [0.0, 0.5, -0.3] },
            { "name": "Hat", "mesh": 1, "translation": [0.0, 2.2, 0.0] },
            { "name": "Body", "mesh": 2, "skin": 0 },
            { "name": "Cape", "mesh": 1, "translation": [0.0, 0.3, -0.2] },
        ],
        "scenes": [{ "name": "Scene", "nodes": [0] }],
        "skins": [{ "name": "Skin", "joints": [2, 3], "skeleton": 2 }],
        "animations": [{
            "name": "wave",
            "channels": [{ "sampler": 0, "target": { "node": 3, "path": "translation" } }],
            "samplers": [{ "input": anim_in, "interpolation": "LINEAR", "output": anim_out }],
        }],
        "extensions": {
            "VRMC_vrm": {
                "specVersion": "1.0",
                "humanoid": { "humanBones": {
                    "hips": { "node": 2 },
                    "head": { "node": 3 },
                    "spine": { "node": 2 },
                }},
            },
        },
        "extensionsUsed": ["VRMC_vrm"],
    });
    let source = glb(source_doc, &bb.bin);

    // ---- Target (base B) ----
    let mut tb = BinBuilder::new();
    let face_pos = tb.add_position();
    let face_idx = tb.add_indices();
    let body_pos = tb.add_position();
    let body_idx = tb.add_indices();
    let target_doc = json!({
        "asset": { "generator": "lumen-adapter-gate", "version": "2.0" },
        "accessors": tb.accessors,
        "bufferViews": tb.views,
        "buffers": [{ "byteLength": tb.bin.len() }],
        "materials": [
            material("face-tgt", [0.5, 0.5, 0.5, 1.0]),
            material("body-tgt", [0.4, 0.4, 0.4, 1.0]),
        ],
        "meshes": [
            {
                "name": "FaceMeshB",
                "extras": { "targetNames": ["Blink", "Smile"] },
                "weights": [0.1, 0.3],
                "primitives": [{ "attributes": { "POSITION": face_pos }, "indices": face_idx, "material": 0 }],
            },
            {
                "name": "BodyMeshB",
                "primitives": [{ "attributes": { "POSITION": body_pos }, "indices": body_idx, "material": 1 }],
            },
        ],
        "nodes": [
            { "name": "Root", "children": [1, 5, 6], "translation": [5.0, 5.0, 5.0] },
            { "name": "Rig", "children": [2], "scale": [100.0, 1.0, 1.0] },
            { "name": "Hips", "children": [3, 4], "translation": [0.0, 0.9, 0.0] },
            { "name": "Head", "mesh": 0, "skin": 0, "translation": [0.0, 0.1, 0.0] },
            { "name": "JunkLeaf" },
            { "name": "Body", "mesh": 1, "skin": 0 },
            { "name": "JunkProp", "children": [7] },
            { "name": "ProtectedBone" },
        ],
        "scenes": [{ "name": "Scene", "nodes": [0] }],
        "skins": [{ "name": "Skin", "joints": [2, 3, 7], "skeleton": 2 }],
        "extensions": {
            "VRMC_vrm": {
                "specVersion": "1.0",
                "humanoid": { "humanBones": {
                    "hips": { "node": 2 },
                    "head": { "node": 3 },
                }},
            },
        },
        "extensionsUsed": ["VRMC_vrm"],
    });
    let target = glb(target_doc, &tb.bin);
    (source, target)
}

fn node_by_name<'a>(doc: &'a Value, name: &str) -> Option<&'a Value> {
    doc["nodes"]
        .as_array()
        .and_then(|nodes| nodes.iter().find(|n| n["name"].as_str() == Some(name)))
}

fn node_index(doc: &Value, name: &str) -> Option<usize> {
    doc["nodes"]
        .as_array()
        .and_then(|nodes| nodes.iter().position(|n| n["name"].as_str() == Some(name)))
}

fn f32x3(v: &Value) -> [f32; 3] {
    let a = v.as_array().expect("vec3 array");
    [
        a[0].as_f64().expect("x") as f32,
        a[1].as_f64().expect("y") as f32,
        a[2].as_f64().expect("z") as f32,
    ]
}

#[test]
fn fixture_pair_transfers_end_to_end() {
    let (source, target) = fixture_pair();
    let (out, report) = transfer_glb(&source, &target, &Options::default()).expect("transfer runs");
    let parts = parse_glb_parts(&out).expect("output parses with the factory reader");
    let doc = &parts.json;

    // Transforms: root takes scale only; matched nodes take full local.
    let root = node_by_name(doc, "Root").expect("root survives");
    assert_eq!(f32x3(&root["scale"]), [2.0, 2.0, 2.0]);
    assert_eq!(
        f32x3(&root["translation"]),
        [5.0, 5.0, 5.0],
        "root position is the target's own"
    );
    let hips = node_by_name(doc, "Hips").expect("hips matched by unique-name fallback");
    assert_eq!(f32x3(&hips["translation"]), [0.0, 1.0, 0.0]);
    assert!(report.core.transforms_copied >= 5);

    // Armature-scale diagnosis: source armature scale 1 vs target Rig 100.
    let diagnosis = report.core.scale_diagnosis.expect("diagnosis fires");
    assert_eq!(diagnosis.ratio, 100.0);

    // Bindings preserved: Head keeps the TARGET's mesh, skin joints and
    // root bone even though its component values were copied.
    let head = node_by_name(doc, "Head").expect("head survives");
    assert_eq!(head["mesh"].as_u64(), Some(0), "target mesh preserved");
    let skin_idx = head["skin"].as_u64().expect("head skin") as usize;
    let skin = &doc["skins"][skin_idx];
    let joint_names: Vec<&str> = skin["joints"]
        .as_array()
        .expect("joints")
        .iter()
        .map(|j| {
            doc["nodes"][j.as_u64().expect("joint idx") as usize]["name"]
                .as_str()
                .expect("joint name")
        })
        .collect();
    assert_eq!(
        joint_names,
        ["Hips", "Head", "ProtectedBone"],
        "target bone list preserved"
    );
    let skeleton_name =
        doc["nodes"][skin["skeleton"].as_u64().expect("skeleton idx") as usize]["name"]
            .as_str()
            .expect("skeleton name");
    assert_eq!(skeleton_name, "Hips", "target root bone preserved");

    // Blendshape weights by name: target order is [Blink, Smile],
    // source weights are Smile 0.8 / Blink 0.2.
    let weights: Vec<f32> = doc["meshes"][0]["weights"]
        .as_array()
        .expect("weights")
        .iter()
        .map(|w| w.as_f64().expect("weight") as f32)
        .collect();
    assert_eq!(
        weights,
        [0.2, 0.8],
        "weights landed by name in target order"
    );
    assert_eq!(report.core.blendshape_weights_copied, 2);

    // Materials: Head's first renderer takes the source's material,
    // appended into the output file (per-file asset space).
    let head_mat = doc["meshes"][0]["primitives"][0]["material"]
        .as_u64()
        .expect("head material") as usize;
    assert_eq!(
        doc["materials"][head_mat]["name"].as_str(),
        Some("face-src")
    );

    // Structural reconciliation: protected subtree intact, junk gone,
    // missing nodes created, unreachable-parent node not created.
    assert!(
        node_by_name(doc, "JunkProp").is_some(),
        "protected subtree root intact"
    );
    assert!(
        node_by_name(doc, "ProtectedBone").is_some(),
        "protected bone intact"
    );
    assert!(
        node_by_name(doc, "JunkLeaf").is_none(),
        "unprotected extra deleted"
    );
    assert_eq!(report.core.deleted_nodes, ["Rig/Hips/JunkLeaf"]);
    assert!(node_by_name(doc, "Hat").is_some(), "missing node created");
    assert!(
        node_by_name(doc, "Cape").is_some(),
        "missing child of matched Hips created"
    );
    // SPEC section 3 walks in increasing depth and registers created
    // nodes as matched, so Armature (parent: the matched root) is
    // created first and Tail then has a matched parent too.
    assert!(
        node_by_name(doc, "Armature").is_some(),
        "intermediate node created"
    );
    assert!(
        node_by_name(doc, "Tail").is_some(),
        "child of a created node is created"
    );
    assert!(report.core.created_nodes.contains(&"Armature".to_string()));
    assert!(
        report
            .core
            .created_nodes
            .contains(&"Armature/Tail".to_string())
    );
    assert!(report.core.created_nodes.contains(&"Hat".to_string()));
    assert!(
        report
            .core
            .created_nodes
            .contains(&"Rig/Hips/Cape".to_string())
    );
    assert!(report.core.components_copied >= 3);

    // Created geometry: Hat carries the transplanted source mesh and
    // the source's hat material.
    let hat = node_by_name(doc, "Hat").expect("hat");
    let hat_mesh = hat["mesh"].as_u64().expect("hat mesh") as usize;
    assert_eq!(doc["meshes"][hat_mesh]["name"].as_str(), Some("HatMesh"));
    let hat_mat = doc["meshes"][hat_mesh]["primitives"][0]["material"]
        .as_u64()
        .expect("hat material") as usize;
    assert_eq!(doc["materials"][hat_mat]["name"].as_str(), Some("hat-src"));

    // Controller adaptation: wave_ADT written back, channel retargeted
    // to the output Head node; the plain source animation is not copied.
    let animations = doc["animations"].as_array().expect("animations present");
    assert_eq!(animations.len(), 1);
    assert_eq!(animations[0]["name"].as_str(), Some("wave_ADT"));
    let channel_node = animations[0]["channels"][0]["target"]["node"]
        .as_u64()
        .expect("channel node") as usize;
    assert_eq!(channel_node, node_index(doc, "Head").expect("head index"));
    assert!(
        report
            .core
            .produced_assets
            .iter()
            .any(|p| p.contains("wave_ADT")),
        "produced assets name the adapted controller: {:?}",
        report.core.produced_assets
    );

    // Humanoid autofix: hips/head kept against the target skeleton;
    // spine's bone (Hips) was already claimed and no automatic entry
    // rescues it, so it is skipped with a warning.
    let humanoid = report.humanoid.expect("humanoid autofix ran");
    assert_eq!(humanoid.skipped, ["spine"]);
    let pairs: Vec<(&str, &str)> = humanoid
        .mapping
        .iter()
        .map(|e| (e.human_name.as_str(), e.bone_name.as_str()))
        .collect();
    assert!(pairs.contains(&("hips", "Hips")));
    assert!(pairs.contains(&("head", "Head")));
    let human_bones = &doc["extensions"]["VRMC_vrm"]["humanoid"]["humanBones"];
    let hips_node = human_bones["hips"]["node"].as_u64().expect("hips node") as usize;
    assert_eq!(doc["nodes"][hips_node]["name"].as_str(), Some("Hips"));
    assert!(
        human_bones.get("spine").is_none(),
        "skipped entry not written"
    );

    // The output is a valid lumen panel: the facestate census reads
    // the target's channels, in target order.
    let census = lumen_facestate::census_from_glb(&out).expect("panel census reads output");
    let channels: Vec<&str> = census.channels.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(channels, ["Blink", "Smile"]);
}

#[test]
fn standalone_humanoid_autofix() {
    let (source, target) = fixture_pair();
    let (out, result) = autofix_humanoid_glb(&source, &target).expect("autofix runs");
    assert_eq!(result.skipped, ["spine"]);
    assert_eq!(result.mapping.len(), 2);
    let parts = parse_glb_parts(&out).expect("output parses");
    let human_bones = &parts.json["extensions"]["VRMC_vrm"]["humanoid"]["humanBones"];
    assert!(human_bones.get("hips").is_some());
    assert!(human_bones.get("head").is_some());
}

#[test]
fn real_factory_pair_transfers() {
    use lumen_factory::base::build_base_mesh;
    use lumen_factory::gltf::{MorphTarget, write_glb};

    let base = build_base_mesh().expect("factory base mesh");
    let head_len = base
        .parts
        .iter()
        .find(|p| p.name == "head")
        .expect("head part")
        .vertices
        .len();
    let targets = vec![
        MorphTarget {
            name: "Fac_Smile".to_string(),
            deltas: vec![[0.0; 3]; head_len],
        },
        MorphTarget {
            name: "Fac_Blink".to_string(),
            deltas: vec![[0.0; 3]; head_len],
        },
    ];
    let mut source = write_glb(&base, &targets).expect("source glb");
    let mut target = write_glb(&base, &targets).expect("target glb");
    for (bytes, weights) in [(&mut source, [0.7, 0.1]), (&mut target, [0.0, 0.0])] {
        let parts = parse_glb_parts(bytes).expect("parse");
        let mut doc = parts.json.clone();
        doc["meshes"][0]["weights"] = json!(weights);
        *bytes = build_glb(&doc, &parts.bin).expect("rebuild");
    }
    let target_nodes = parse_glb_parts(&target).expect("parse").json["nodes"]
        .as_array()
        .expect("nodes")
        .len();

    let (out, report) = transfer_glb(&source, &target, &Options::default()).expect("transfer runs");
    let parts = parse_glb_parts(&out).expect("output parses");
    let weights: Vec<f32> = parts.json["meshes"][0]["weights"]
        .as_array()
        .expect("weights")
        .iter()
        .map(|w| w.as_f64().expect("weight") as f32)
        .collect();
    assert_eq!(weights, [0.7, 0.1]);
    assert_eq!(
        parts.json["nodes"].as_array().expect("nodes").len(),
        target_nodes,
        "identical structure: no nodes created or deleted"
    );
    assert_eq!(report.core.transforms_copied, target_nodes);
    assert_eq!(report.core.blendshape_weights_copied, 2);
    assert!(report.core.scale_diagnosis.is_none());
    assert!(
        report.humanoid.is_none(),
        "no VRM map on plain factory GLBs"
    );
    let census = lumen_facestate::census_from_glb(&out).expect("panel census");
    let channels: Vec<&str> = census.channels.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(channels, ["Fac_Smile", "Fac_Blink"]);
}
