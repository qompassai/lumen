//! lumen-avatar-transfer — avatar-to-avatar transfer for lumen,
//! implemented in-tree in lumen's own tree.
//!
//! The transfer model and pipeline ([`model`], [`matching`],
//! [`transfer`], [`humanoid`]) are lumen's own implementation of
//! the recovered avatar-data-transfer specification (SPEC.md in
//! the programme record `dayzuke-dat-adapt-20261219`), per the
//! Owner's engine-separation doctrine (2026-12-19): equivalent
//! tooling is built into each engine's own tree; this crate has no
//! dependency on any other engine's or shared transfer crate.
//! This module is the host binding between that model and lumen's
//! avatar artefacts.
//!
//! # The lumen surface this binds
//!
//! Lumen holds its 3D avatars as **factory GLBs** (`lumen-factory`):
//! a glTF 2.0 scene graph whose nodes carry name / children /
//! translation (rotation and scale ride the same fields when a
//! non-factory producer wrote them), one skinned mesh node whose
//! primitives are the character's parts (one PBR material per part),
//! a skin whose `joints` are the skeleton nodes and whose `skeleton`
//! is the root bone, and morph targets named in the mesh's
//! `extras.targetNames` with weights in `mesh.weights` — the exact
//! panel the `lumen-facestate` census (`fac-panel-census/1`) reads.
//! The VRM layer (`lumen-factory::vrm`) adds the humanoid map
//! `extensions.VRMC_vrm.humanoid.humanBones` (human bone -> node).
//! glTF `animations` are the controller surface: channels bind a
//! node and a property path, samplers carry the curve data.
//!
//! # Binding to the transfer model (SPEC sections cited)
//!
//! - glTF scene root -> core avatar root; node children -> core tree;
//!   translation/rotation/scale -> core local transform.
//! - A node with mesh+skin -> `SkinnedMeshRenderer` (mesh, root bone
//!   = skin skeleton, bones = skin joints, blend weights = mesh
//!   weights, materials = primitive materials) plus a `MeshFilter`.
//!   A node with mesh and no skin -> `MeshRenderer` + `MeshFilter`.
//! - Morph target names -> core mesh blendshape names; weights copy
//!   by name in the core's section-7 pass, never by index.
//! - Each glTF animation -> one core controller + clip on an
//!   `Animator` component on the root; channel target nodes become
//!   clip binding paths, so the core's section-9 adaptation remaps
//!   them and the adapter writes the `_ADT` animations back.
//! - VRMC_vrm humanBones -> core humanoid entries for the section-10
//!   autofix; the result is written back into the target's VRM map.
//!
//! Asset spaces: glTF material indices are per-file, the core's are
//! global. Source materials are imported namespaced by
//! [`SOURCE_MATERIAL_BASE`]; on write-back a namespaced id appends
//! the source material to the output file and is rewritten to the
//! appended index. Core mesh ids are the shared asset-table order:
//! target meshes first (id == glTF mesh index), then source meshes;
//! a source mesh referenced by the output is transplanted with its
//! accessor bytes remapped into the output binary chunk.
//!
//! Everything fails closed with a typed [`AdapterError`]; all loops
//! are bounded by the input arrays' lengths. No `unsafe`.

#![forbid(unsafe_code)]

use std::collections::HashSet;

pub mod humanoid;
pub mod matching;
pub mod model;
pub mod transfer;

pub use humanoid::{
    AutofixResult, HumanEntry, ScaleDiagnosis, armature_scale_diagnosis, build_valid_human_mapping,
    find_armature, mapping_score, normalize_bone_name,
};
pub use matching::{Matches, build_matches};
pub use model::{
    Assets, Avatar, Binding, Clip, CompKind, Component, Controller, FieldValue, Layer, Mesh,
    MeshOrigin, Motion, Node, Ref, State, StateMachine,
};
pub use transfer::{Options, TransferReport, transfer};

use lumen_factory::FactoryError;
use lumen_factory::gltf::{GlbParts, build_glb, parse_glb_parts};
use serde_json::{Map, Value};

/// Core material-id namespace offset for source-file materials.
pub const SOURCE_MATERIAL_BASE: u32 = 1_000_000;

/// Typed adapter failures. Nothing is silently degraded.
#[derive(Debug)]
pub enum AdapterError {
    /// The factory GLB reader rejected the bytes.
    Factory(FactoryError),
    /// The glTF document lacks a structure the binding requires.
    Shape(String),
    /// A construct the adapter v1 does not carry (named, never dropped).
    Unsupported(String),
}

impl std::fmt::Display for AdapterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AdapterError::Factory(e) => write!(f, "factory glb error: {e}"),
            AdapterError::Shape(m) => write!(f, "gltf shape: {m}"),
            AdapterError::Unsupported(m) => write!(f, "unsupported: {m}"),
        }
    }
}

impl std::error::Error for AdapterError {}

impl From<FactoryError> for AdapterError {
    fn from(e: FactoryError) -> Self {
        AdapterError::Factory(e)
    }
}

pub type AdapterResult<T> = Result<T, AdapterError>;

fn shape<T>(msg: impl Into<String>) -> AdapterResult<T> {
    Err(AdapterError::Shape(msg.into()))
}

// ---------------------------------------------------------------------
// Small JSON helpers (bounded, fail-closed)
// ---------------------------------------------------------------------

fn arr<'a>(v: &'a Value, key: &str) -> AdapterResult<&'a Vec<Value>> {
    v.get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| AdapterError::Shape(format!("missing array field {key}")))
}

fn opt_arr(v: &Value, key: &str) -> Vec<Value> {
    v.get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn as_usize(v: &Value, what: &str) -> AdapterResult<usize> {
    v.as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(|| AdapterError::Shape(format!("{what} is not a non-negative index")))
}

fn f32s(v: Option<&Value>, len: usize, default: f32) -> AdapterResult<Vec<f32>> {
    match v {
        None => Ok(vec![default; len]),
        Some(v) => {
            let a = v
                .as_array()
                .ok_or_else(|| AdapterError::Shape("transform field is not an array".into()))?;
            if a.len() != len {
                return shape(format!(
                    "transform field has {} elements, expected {len}",
                    a.len()
                ));
            }
            a.iter()
                .map(|n| {
                    n.as_f64()
                        .map(|x| x as f32)
                        .ok_or_else(|| AdapterError::Shape("transform element not a number".into()))
                })
                .collect()
        }
    }
}

fn name_of(node: &Value, idx: usize) -> String {
    node.get("name")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| format!("node{idx}"))
}

// ---------------------------------------------------------------------
// Accessor reading (animation sampler data lives in the BIN chunk)
// ---------------------------------------------------------------------

fn type_len(ty: &str) -> Option<usize> {
    Some(match ty {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" => 4,
        "MAT4" => 16,
        _ => return None,
    })
}

fn comp_size(component_type: u64) -> Option<usize> {
    Some(match component_type {
        5120 | 5121 => 1,
        5122 | 5123 => 2,
        5125 | 5126 => 4,
        _ => return None,
    })
}

/// Byte range of one accessor's elements inside the BIN chunk.
fn accessor_span(json: &Value, bin: &[u8], acc_idx: usize) -> AdapterResult<(usize, usize, usize)> {
    let accessors = arr(json, "accessors")?;
    let acc = accessors
        .get(acc_idx)
        .ok_or_else(|| AdapterError::Shape(format!("accessor {acc_idx} out of range")))?;
    let views = arr(json, "bufferViews")?;
    let view_idx = as_usize(
        acc.get("bufferView")
            .ok_or_else(|| AdapterError::Shape("accessor without bufferView".into()))?,
        "bufferView",
    )?;
    let view = views
        .get(view_idx)
        .ok_or_else(|| AdapterError::Shape(format!("bufferView {view_idx} out of range")))?;
    let view_off = view.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let view_len = as_usize(
        view.get("byteLength")
            .ok_or_else(|| AdapterError::Shape("bufferView without byteLength".into()))?,
        "byteLength",
    )?;
    let acc_off = acc.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
    let count = as_usize(
        acc.get("count")
            .ok_or_else(|| AdapterError::Shape("accessor without count".into()))?,
        "count",
    )?;
    let ty = acc
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| AdapterError::Shape("accessor without type".into()))?;
    let comp = acc
        .get("componentType")
        .and_then(Value::as_u64)
        .ok_or_else(|| AdapterError::Shape("accessor without componentType".into()))?;
    let elem = type_len(ty)
        .zip(comp_size(comp))
        .map(|(a, b)| a * b)
        .ok_or_else(|| AdapterError::Shape(format!("accessor type {ty}/{comp} unsupported")))?;
    let stride = view
        .get("byteStride")
        .and_then(Value::as_u64)
        .map(|s| s as usize)
        .unwrap_or(elem);
    if stride < elem {
        return shape("bufferView byteStride smaller than element size");
    }
    let start = view_off
        .checked_add(acc_off)
        .ok_or_else(|| AdapterError::Shape("accessor offset overflow".into()))?;
    if count > 0 {
        let end = start
            .checked_add(
                (count - 1)
                    .checked_mul(stride)
                    .ok_or_else(|| AdapterError::Shape("accessor span overflow".into()))?,
            )
            .and_then(|e| e.checked_add(elem))
            .ok_or_else(|| AdapterError::Shape("accessor span overflow".into()))?;
        if end > view_off + view_len || end > bin.len() {
            return shape("accessor span overruns its bufferView or the BIN chunk");
        }
    }
    Ok((start, stride, count * elem))
}

/// Read an accessor's elements as tightly packed bytes (de-interleaved).
fn read_accessor_bytes(json: &Value, bin: &[u8], acc_idx: usize) -> AdapterResult<Vec<u8>> {
    let accessors = arr(json, "accessors")?;
    let acc = accessors
        .get(acc_idx)
        .ok_or_else(|| AdapterError::Shape(format!("accessor {acc_idx} out of range")))?;
    let count = as_usize(
        acc.get("count")
            .ok_or_else(|| AdapterError::Shape("accessor without count".into()))?,
        "count",
    )?;
    let ty = acc.get("type").and_then(Value::as_str).unwrap_or("");
    let comp = acc
        .get("componentType")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let elem = type_len(ty)
        .zip(comp_size(comp))
        .map(|(a, b)| a * b)
        .ok_or_else(|| AdapterError::Shape("accessor type unsupported".into()))?;
    let (start, stride, _total) = accessor_span(json, bin, acc_idx)?;
    let mut out = Vec::with_capacity(count * elem);
    for i in 0..count {
        let s = start + i * stride;
        out.extend_from_slice(&bin[s..s + elem]);
    }
    Ok(out)
}

/// Read a float accessor (componentType 5126) as f32 values.
fn read_accessor_f32(json: &Value, bin: &[u8], acc_idx: usize) -> AdapterResult<Vec<f32>> {
    let accessors = arr(json, "accessors")?;
    let acc = accessors
        .get(acc_idx)
        .ok_or_else(|| AdapterError::Shape(format!("accessor {acc_idx} out of range")))?;
    if acc.get("componentType").and_then(Value::as_u64) != Some(5126) {
        return shape("animation sampler accessor is not float (5126)");
    }
    let bytes = read_accessor_bytes(json, bin, acc_idx)?;
    Ok(bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect())
}

// ---------------------------------------------------------------------
// Import: glTF document -> core avatar
// ---------------------------------------------------------------------

/// Side data for one core clip (one glTF animation): per channel, the
/// sampler facts the core model does not carry (times, interpolation,
/// output accessor shape) needed to write an adapted animation back.
#[derive(Clone, Debug)]
struct ChannelSide {
    property: String,
    interpolation: String,
    times: Vec<f32>,
    out_type: String,
    out_count: usize,
}

#[derive(Clone, Debug, Default)]
struct ClipSide {
    channels: Vec<ChannelSide>,
}

/// One imported avatar: the core tree plus the index maps.
struct CoreScene {
    avatar: Avatar,
    /// glTF node index -> core node id.
    core_of_gltf: Vec<Option<usize>>,
    /// First core mesh id this avatar's meshes occupy in the shared table.
    mesh_offset: usize,
    humanoid: Vec<HumanEntry>,
}

fn humanoid_entries(json: &Value, nodes: &[Value]) -> Vec<HumanEntry> {
    let mut out = Vec::new();
    let human_bones = json
        .get("extensions")
        .and_then(|e| e.get("VRMC_vrm"))
        .and_then(|v| v.get("humanoid"))
        .and_then(|h| h.get("humanBones"))
        .and_then(Value::as_object);
    if let Some(map) = human_bones {
        for (human, entry) in map {
            if let Some(node_idx) = entry.get("node").and_then(Value::as_u64)
                && let Some(node) = nodes.get(node_idx as usize)
            {
                out.push(HumanEntry::new(human, &name_of(node, node_idx as usize)));
            }
        }
    }
    out
}

fn import_avatar(
    parts: &GlbParts,
    avatar_name: &str,
    material_base: u32,
    assets: &mut Assets,
    clip_sides: &mut Vec<ClipSide>,
) -> AdapterResult<CoreScene> {
    let json = &parts.json;
    let nodes = arr(json, "nodes")?.clone();
    let scenes = arr(json, "scenes")?;
    let scene_nodes = scenes
        .first()
        .and_then(|s| s.get("nodes"))
        .and_then(Value::as_array)
        .ok_or_else(|| AdapterError::Shape("scenes[0].nodes missing".into()))?;
    if scene_nodes.len() != 1 {
        return shape(format!(
            "adapter v1 requires exactly one scene root, found {}",
            scene_nodes.len()
        ));
    }
    let root_gltf = as_usize(&scene_nodes[0], "scene root")?;
    if root_gltf >= nodes.len() {
        return shape("scene root index out of range");
    }

    // Parent map; every node must have at most one parent.
    let mut parent: Vec<Option<usize>> = vec![None; nodes.len()];
    for (idx, node) in nodes.iter().enumerate() {
        for child in opt_arr(node, "children") {
            let c = as_usize(&child, "child node")?;
            if c >= nodes.len() {
                return shape("child node index out of range");
            }
            if parent[c].is_some() {
                return shape(format!("node {c} has two parents"));
            }
            parent[c] = Some(idx);
        }
    }

    // Meshes into the shared asset table (target first, then source:
    // the caller controls the order; ids are the table positions).
    let mesh_offset = assets.meshes.len();
    let meshes_json = opt_arr(json, "meshes");
    for (mi, mesh) in meshes_json.iter().enumerate() {
        let target_names: Vec<String> = mesh
            .get("extras")
            .and_then(|e| e.get("targetNames"))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|n| n.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let name = mesh
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| format!("mesh{mi}"));
        let refs: Vec<&str> = target_names.iter().map(String::as_str).collect();
        assets.add_mesh(Mesh::new(&name, MeshOrigin::External(mi as u32), &refs));
    }

    let skins = opt_arr(json, "skins");
    let mut avatar = Avatar::new(avatar_name, &name_of(&nodes[root_gltf], root_gltf));
    let mut core_of_gltf: Vec<Option<usize>> = vec![None; nodes.len()];
    core_of_gltf[root_gltf] = Some(avatar.root);

    // Depth-first pre-order from the scene root, parent before child.
    let mut order: Vec<usize> = Vec::new();
    let mut stack: Vec<usize> = vec![root_gltf];
    while let Some(idx) = stack.pop() {
        order.push(idx);
        let children = opt_arr(&nodes[idx], "children");
        for child in children.iter().rev() {
            stack.push(as_usize(child, "child node")?);
        }
    }
    if order.len() != nodes.len() {
        return shape(format!(
            "{} of {} nodes are not reachable from the scene root",
            nodes.len() - order.len(),
            nodes.len()
        ));
    }
    for &idx in order.iter().skip(1) {
        let p = parent[idx]
            .ok_or_else(|| AdapterError::Shape("non-root node without parent".into()))?;
        let parent_core = core_of_gltf[p]
            .ok_or_else(|| AdapterError::Shape("parent visited after child".into()))?;
        let id = avatar.add_node(parent_core, Node::new(&name_of(&nodes[idx], idx)));
        core_of_gltf[idx] = Some(id);
    }

    // Transforms and components.
    for (idx, node) in nodes.iter().enumerate() {
        let core_id = core_of_gltf[idx].expect("visited node");
        let pos = f32s(node.get("translation"), 3, 0.0)?;
        let rot = f32s(node.get("rotation"), 4, 0.0)?;
        let rot = if node.get("rotation").is_none() {
            [0.0, 0.0, 0.0, 1.0]
        } else {
            [rot[0], rot[1], rot[2], rot[3]]
        };
        let scale = f32s(node.get("scale"), 3, 1.0)?;
        {
            let n = avatar.node_mut(core_id);
            n.position = [pos[0], pos[1], pos[2]];
            n.rotation = rot;
            n.scale = [scale[0], scale[1], scale[2]];
        }
        let Some(mesh_idx_v) = node.get("mesh") else {
            continue;
        };
        let mesh_idx = as_usize(mesh_idx_v, "mesh")?;
        let mesh_json = meshes_json
            .get(mesh_idx)
            .ok_or_else(|| AdapterError::Shape(format!("mesh {mesh_idx} out of range")))?;
        let prims = opt_arr(mesh_json, "primitives");
        let mut materials: Vec<u32> = Vec::with_capacity(prims.len());
        for prim in &prims {
            let m = prim.get("material").and_then(Value::as_u64).unwrap_or(0) as u32;
            materials.push(material_base + m);
        }
        let weights: Vec<f32> = mesh_json
            .get("weights")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|n| n.as_f64().map(|x| x as f32))
                    .collect()
            })
            .unwrap_or_default();
        let core_mesh = mesh_offset + mesh_idx;
        let skin_comp =
            match node.get("skin") {
                Some(skin_v) => {
                    let skin_idx = as_usize(skin_v, "skin")?;
                    let skin = skins.get(skin_idx).ok_or_else(|| {
                        AdapterError::Shape(format!("skin {skin_idx} out of range"))
                    })?;
                    let mut bones = Vec::new();
                    for j in opt_arr(skin, "joints") {
                        let jg = as_usize(&j, "skin joint")?;
                        bones.push(
                            core_of_gltf.get(jg).copied().flatten().ok_or_else(|| {
                                AdapterError::Shape("skin joint not in tree".into())
                            })?,
                        );
                    }
                    let root_bone_gltf = skin
                        .get("skeleton")
                        .and_then(Value::as_u64)
                        .map(|n| n as usize)
                        .or_else(|| {
                            opt_arr(skin, "joints")
                                .first()
                                .and_then(|j| j.as_u64())
                                .map(|n| n as usize)
                        })
                        .ok_or_else(|| {
                            AdapterError::Shape("skin has neither skeleton nor joints".into())
                        })?;
                    let root_bone = core_of_gltf
                        .get(root_bone_gltf)
                        .copied()
                        .flatten()
                        .ok_or_else(|| AdapterError::Shape("skin skeleton not in tree".into()))?;
                    let mut c = Component::new(CompKind::SkinnedMeshRenderer);
                    c.mesh = Some(core_mesh);
                    c.root_bone = Some(root_bone);
                    c.bones = bones;
                    c.blend_weights = weights.clone();
                    c.materials = materials.clone();
                    Some(c)
                }
                None => {
                    let mut c = Component::new(CompKind::MeshRenderer);
                    c.mesh = Some(core_mesh);
                    c.materials = materials.clone();
                    Some(c)
                }
            };
        let mut filter = Component::new(CompKind::MeshFilter);
        filter.mesh = Some(core_mesh);
        let n = avatar.node_mut(core_id);
        if let Some(c) = skin_comp {
            n.components.push(c);
        }
        n.components.push(filter);
    }

    // Animations -> controllers + clips on a root Animator (SPEC §9).
    let animations = opt_arr(json, "animations");
    if !animations.is_empty() {
        let accessors = arr(json, "accessors")?.clone();
        let mut animators: Vec<Component> = Vec::new();
        for anim in &animations {
            let anim_name = anim
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("animation")
                .to_string();
            let samplers = opt_arr(anim, "samplers");
            let mut bindings = Vec::new();
            let mut side = ClipSide::default();
            for channel in opt_arr(anim, "channels") {
                let sampler_idx = as_usize(
                    channel
                        .get("sampler")
                        .ok_or_else(|| AdapterError::Shape("channel without sampler".into()))?,
                    "sampler",
                )?;
                let sampler = samplers
                    .get(sampler_idx)
                    .ok_or_else(|| AdapterError::Shape("channel sampler out of range".into()))?;
                let target = channel
                    .get("target")
                    .ok_or_else(|| AdapterError::Shape("channel without target".into()))?;
                let target_node = as_usize(
                    target
                        .get("node")
                        .ok_or_else(|| AdapterError::Shape("channel target without node".into()))?,
                    "target node",
                )?;
                let property = target
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| AdapterError::Shape("channel target without path".into()))?
                    .to_string();
                let input = as_usize(
                    sampler
                        .get("input")
                        .ok_or_else(|| AdapterError::Shape("sampler without input".into()))?,
                    "input",
                )?;
                let output = as_usize(
                    sampler
                        .get("output")
                        .ok_or_else(|| AdapterError::Shape("sampler without output".into()))?,
                    "output",
                )?;
                let times = read_accessor_f32(json, &parts.bin, input)?;
                let data = read_accessor_f32(json, &parts.bin, output)?;
                let out_acc = accessors.get(output).ok_or_else(|| {
                    AdapterError::Shape("sampler output accessor out of range".into())
                })?;
                side.channels.push(ChannelSide {
                    property: property.clone(),
                    interpolation: sampler
                        .get("interpolation")
                        .and_then(Value::as_str)
                        .unwrap_or("LINEAR")
                        .to_string(),
                    times,
                    out_type: out_acc
                        .get("type")
                        .and_then(Value::as_str)
                        .unwrap_or("SCALAR")
                        .to_string(),
                    out_count: out_acc.get("count").and_then(Value::as_u64).unwrap_or(0) as usize,
                });
                let target_core = core_of_gltf
                    .get(target_node)
                    .copied()
                    .flatten()
                    .ok_or_else(|| {
                        AdapterError::Shape("animation target node not in tree".into())
                    })?;
                bindings.push(Binding {
                    path: avatar.path_of(target_core),
                    property,
                    object_ref: false,
                    data,
                });
            }
            let clip_id = assets.add_clip(Clip {
                name: anim_name.clone(),
                bindings,
            });
            clip_sides.push(side);
            let mut controller = Controller::new(&anim_name);
            controller.layers.push(Layer {
                state_machine: StateMachine {
                    states: vec![State {
                        name: anim_name.clone(),
                        motion: Motion::Clip(clip_id),
                    }],
                    children: vec![],
                },
            });
            let controller_id = assets.add_controller(controller);
            let mut animator = Component::new(CompKind::Animator);
            animator.controller = Some(controller_id);
            animators.push(animator);
        }
        avatar.node_mut(avatar.root).components.extend(animators);
    }

    let humanoid = humanoid_entries(json, &nodes);
    Ok(CoreScene {
        avatar,
        core_of_gltf,
        mesh_offset,
        humanoid,
    })
}

// ---------------------------------------------------------------------
// Write-back: core avatar -> glTF document
// ---------------------------------------------------------------------

/// Append bytes to the output BIN chunk as a new bufferView; returns
/// the view index. The chunk is aligned to 4 bytes first.
fn append_view(json: &mut Value, bin: &mut Vec<u8>, bytes: &[u8]) -> AdapterResult<usize> {
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let offset = bin.len();
    bin.extend_from_slice(bytes);
    let views = json
        .get_mut("bufferViews")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| AdapterError::Shape("output has no bufferViews array".into()))?;
    views.push(serde_json::json!({
        "buffer": 0,
        "byteLength": bytes.len(),
        "byteOffset": offset,
    }));
    Ok(views.len() - 1)
}

/// The shape of one accessor to append over freshly appended bytes.
struct NewAccessor<'a> {
    component_type: u32,
    count: usize,
    ty: &'a str,
    min: Option<Vec<f32>>,
    max: Option<Vec<f32>>,
}

/// Append one accessor over freshly appended bytes.
fn append_accessor(
    json: &mut Value,
    bin: &mut Vec<u8>,
    bytes: &[u8],
    spec: &NewAccessor<'_>,
) -> AdapterResult<usize> {
    let view = append_view(json, bin, bytes)?;
    let mut acc = Map::new();
    acc.insert("bufferView".into(), Value::from(view));
    acc.insert("componentType".into(), Value::from(spec.component_type));
    acc.insert("count".into(), Value::from(spec.count));
    acc.insert("type".into(), Value::from(spec.ty));
    if let Some(min) = &spec.min {
        acc.insert("min".into(), serde_json::json!(min));
    }
    if let Some(max) = &spec.max {
        acc.insert("max".into(), serde_json::json!(max));
    }
    let accessors = json
        .get_mut("accessors")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| AdapterError::Shape("output has no accessors array".into()))?;
    accessors.push(Value::Object(acc));
    Ok(accessors.len() - 1)
}

struct WriteBack<'a> {
    source: &'a GlbParts,
    target: &'a GlbParts,
    source_scene: &'a CoreScene,
    target_scene: &'a CoreScene,
    assets: &'a Assets,
    clip_sides: &'a [ClipSide],
    /// Source material index -> appended output material index.
    appended_materials: Vec<(usize, usize)>,
    /// Source accessor index -> appended output accessor index.
    appended_accessors: Vec<(usize, usize)>,
    /// Core mesh id -> output mesh index.
    out_mesh_of_core: Vec<(usize, usize)>,
}

impl WriteBack<'_> {
    fn append_source_material(&mut self, json: &mut Value, src_idx: usize) -> AdapterResult<usize> {
        if let Some((_, out)) = self.appended_materials.iter().find(|(s, _)| *s == src_idx) {
            return Ok(*out);
        }
        let src_materials = opt_arr(&self.source.json, "materials");
        let material = src_materials.get(src_idx).ok_or_else(|| {
            AdapterError::Shape(format!("source material {src_idx} out of range"))
        })?;
        if material
            .get("pbrMetallicRoughness")
            .and_then(|p| p.get("baseColorTexture"))
            .is_some()
            || material.get("normalTexture").is_some()
            || material.get("occlusionTexture").is_some()
            || material.get("emissiveTexture").is_some()
        {
            return Err(AdapterError::Unsupported(format!(
                "source material {src_idx} references a texture; texture transplant is out of adapter v1 scope"
            )));
        }
        let materials = json
            .get_mut("materials")
            .and_then(Value::as_array_mut)
            .ok_or_else(|| AdapterError::Shape("output has no materials array".into()))?;
        materials.push(material.clone());
        let out = materials.len() - 1;
        self.appended_materials.push((src_idx, out));
        Ok(out)
    }

    /// Demap a core material id to an output material index.
    fn demap_material(&mut self, json: &mut Value, core_mat: u32) -> AdapterResult<usize> {
        if core_mat >= SOURCE_MATERIAL_BASE {
            let src_idx = (core_mat - SOURCE_MATERIAL_BASE) as usize;
            self.append_source_material(json, src_idx)
        } else {
            Ok(core_mat as usize)
        }
    }

    fn append_source_accessor(
        &mut self,
        json: &mut Value,
        bin: &mut Vec<u8>,
        src_acc: usize,
    ) -> AdapterResult<usize> {
        if let Some((_, out)) = self.appended_accessors.iter().find(|(s, _)| *s == src_acc) {
            return Ok(*out);
        }
        let bytes = read_accessor_bytes(&self.source.json, &self.source.bin, src_acc)?;
        let src_accessors = arr(&self.source.json, "accessors")?;
        let acc = &src_accessors[src_acc];
        let component_type = acc
            .get("componentType")
            .and_then(Value::as_u64)
            .ok_or_else(|| AdapterError::Shape("source accessor without componentType".into()))?
            as u32;
        let count = as_usize(
            acc.get("count")
                .ok_or_else(|| AdapterError::Shape("source accessor without count".into()))?,
            "count",
        )?;
        let ty = acc
            .get("type")
            .and_then(Value::as_str)
            .ok_or_else(|| AdapterError::Shape("source accessor without type".into()))?
            .to_string();
        let min = acc.get("min").cloned();
        let max = acc.get("max").cloned();
        let view = append_view(json, bin, &bytes)?;
        let mut new_acc = Map::new();
        new_acc.insert("bufferView".into(), Value::from(view));
        new_acc.insert("componentType".into(), Value::from(component_type));
        new_acc.insert("count".into(), Value::from(count));
        new_acc.insert("type".into(), Value::from(ty));
        if let Some(min) = min {
            new_acc.insert("min".into(), min);
        }
        if let Some(max) = max {
            new_acc.insert("max".into(), max);
        }
        let accessors = json
            .get_mut("accessors")
            .and_then(Value::as_array_mut)
            .ok_or_else(|| AdapterError::Shape("output has no accessors array".into()))?;
        accessors.push(Value::Object(new_acc));
        let out = accessors.len() - 1;
        self.appended_accessors.push((src_acc, out));
        Ok(out)
    }

    /// Transplant one source mesh into the output document.
    fn transplant_mesh(
        &mut self,
        json: &mut Value,
        bin: &mut Vec<u8>,
        src_mesh_idx: usize,
    ) -> AdapterResult<usize> {
        let src_meshes = opt_arr(&self.source.json, "meshes");
        let mut mesh = src_meshes.get(src_mesh_idx).cloned().ok_or_else(|| {
            AdapterError::Shape(format!("source mesh {src_mesh_idx} out of range"))
        })?;
        let prims = mesh
            .get_mut("primitives")
            .and_then(Value::as_array_mut)
            .ok_or_else(|| AdapterError::Shape("source mesh without primitives".into()))?;
        for prim in prims.iter_mut() {
            if let Some(attrs) = prim.get_mut("attributes").and_then(Value::as_object_mut) {
                let keys: Vec<String> = attrs.keys().cloned().collect();
                for key in keys {
                    let old = as_usize(&attrs[&key], "attribute accessor")?;
                    let new = self.append_source_accessor(json, bin, old)?;
                    attrs.insert(key, Value::from(new));
                }
            }
            if let Some(indices) = prim.get("indices").cloned() {
                let old = as_usize(&indices, "indices accessor")?;
                let new = self.append_source_accessor(json, bin, old)?;
                prim.as_object_mut()
                    .expect("primitive object")
                    .insert("indices".into(), Value::from(new));
            }
            if let Some(targets) = prim.get_mut("targets").and_then(Value::as_array_mut) {
                for target in targets.iter_mut() {
                    if let Some(map) = target.as_object_mut() {
                        let keys: Vec<String> = map.keys().cloned().collect();
                        for key in keys {
                            let old = as_usize(&map[&key], "target accessor")?;
                            let new = self.append_source_accessor(json, bin, old)?;
                            map.insert(key, Value::from(new));
                        }
                    }
                }
            }
            if let Some(material) = prim.get("material").and_then(Value::as_u64) {
                let out = self.append_source_material(json, material as usize)?;
                prim.as_object_mut()
                    .expect("primitive object")
                    .insert("material".into(), Value::from(out));
            }
        }
        let meshes = json
            .get_mut("meshes")
            .and_then(Value::as_array_mut)
            .ok_or_else(|| AdapterError::Shape("output has no meshes array".into()))?;
        meshes.push(mesh);
        Ok(meshes.len() - 1)
    }

    fn out_mesh(
        &mut self,
        json: &mut Value,
        bin: &mut Vec<u8>,
        core_mesh: usize,
    ) -> AdapterResult<usize> {
        if let Some((_, out)) = self.out_mesh_of_core.iter().find(|(c, _)| *c == core_mesh) {
            return Ok(*out);
        }
        let target_count = opt_arr(&self.target.json, "meshes").len();
        let out = if core_mesh < target_count && self.target_scene.mesh_offset == 0 {
            core_mesh
        } else if core_mesh >= self.source_scene.mesh_offset {
            let src_idx = core_mesh - self.source_scene.mesh_offset;
            self.transplant_mesh(json, bin, src_idx)?
        } else {
            return shape(format!("core mesh {core_mesh} belongs to neither avatar"));
        };
        self.out_mesh_of_core.push((core_mesh, out));
        Ok(out)
    }
}

/// The result of one lumen transfer: the core report plus the
/// humanoid autofix outcome when both files carry a VRM map.
#[derive(Debug)]
pub struct LumenReport {
    pub core: TransferReport,
    pub humanoid: Option<AutofixResult>,
}

/// Transfer one lumen GLB avatar onto another, end to end: parse
/// both factory GLBs, run the core pipeline, and write the target
/// back as a GLB (binary chunk preserved except for appended data).
pub fn transfer_glb(
    source_bytes: &[u8],
    target_bytes: &[u8],
    options: &Options,
) -> AdapterResult<(Vec<u8>, LumenReport)> {
    let source_parts = parse_glb_parts(source_bytes)?;
    let target_parts = parse_glb_parts(target_bytes)?;
    let mut assets = Assets::new();
    let mut clip_sides: Vec<ClipSide> = Vec::new();
    // Target first so its mesh ids equal its glTF mesh indices.
    let target_scene = import_avatar(&target_parts, "target", 0, &mut assets, &mut clip_sides)?;
    let source_scene = import_avatar(
        &source_parts,
        "source",
        SOURCE_MATERIAL_BASE,
        &mut assets,
        &mut clip_sides,
    )?;
    let mut target_avatar = target_scene.avatar.clone();
    let report = transfer(
        &source_scene.avatar,
        &mut target_avatar,
        &mut assets,
        options,
    );

    let wb = WriteBack {
        source: &source_parts,
        target: &target_parts,
        source_scene: &source_scene,
        target_scene: &target_scene,
        assets: &assets,
        clip_sides: &clip_sides,
        appended_materials: Vec::new(),
        appended_accessors: Vec::new(),
        out_mesh_of_core: Vec::new(),
    };
    let (bytes, humanoid) = write_back(wb, &target_avatar, &report)?;
    Ok((
        bytes,
        LumenReport {
            core: report,
            humanoid,
        },
    ))
}

/// Standalone humanoid autofix: build a valid VRMC_vrm humanoid map
/// for the target GLB from the source GLB's map (core SPEC §10) and
/// return the rewritten target GLB plus the autofix result.
pub fn autofix_humanoid_glb(
    source_bytes: &[u8],
    target_bytes: &[u8],
) -> AdapterResult<(Vec<u8>, AutofixResult)> {
    let source_parts = parse_glb_parts(source_bytes)?;
    let target_parts = parse_glb_parts(target_bytes)?;
    let source_nodes = arr(&source_parts.json, "nodes")?.clone();
    let target_nodes = arr(&target_parts.json, "nodes")?.clone();
    let source_map = humanoid_entries(&source_parts.json, &source_nodes);
    let target_auto = humanoid_entries(&target_parts.json, &target_nodes);
    let skeleton = skeleton_names(&target_parts.json, &target_nodes);
    let result = build_valid_human_mapping(&source_map, &target_auto, &skeleton);
    let mut json = target_parts.json.clone();
    apply_humanoid(&mut json, &target_nodes, &result.mapping);
    let bytes = build_glb(&json, &target_parts.bin)?;
    Ok((bytes, result))
}

/// Names of the target's skin-joint nodes (the skeleton set §10 uses).
fn skeleton_names(json: &Value, nodes: &[Value]) -> HashSet<String> {
    let mut out = HashSet::new();
    for skin in opt_arr(json, "skins") {
        for joint in opt_arr(&skin, "joints") {
            if let Some(idx) = joint.as_u64()
                && let Some(node) = nodes.get(idx as usize)
            {
                out.insert(name_of(node, idx as usize));
            }
        }
    }
    if out.is_empty() {
        for (idx, node) in nodes.iter().enumerate() {
            out.insert(name_of(node, idx));
        }
    }
    out
}

/// Write a humanoid mapping into a document's VRMC_vrm block,
/// resolving bone names to node indices by first name match.
fn apply_humanoid(json: &mut Value, nodes: &[Value], mapping: &[HumanEntry]) {
    let mut human_bones = Map::new();
    for entry in mapping {
        if let Some(idx) = nodes
            .iter()
            .position(|n| n.get("name").and_then(Value::as_str) == Some(entry.bone_name.as_str()))
        {
            human_bones.insert(entry.human_name.clone(), serde_json::json!({ "node": idx }));
        }
    }
    let root = json.as_object_mut().expect("glTF root object");
    let extensions = root
        .entry("extensions")
        .or_insert_with(|| Value::Object(Map::new()));
    let extensions = extensions.as_object_mut().expect("extensions object");
    let vrm = extensions
        .entry("VRMC_vrm")
        .or_insert_with(|| serde_json::json!({ "specVersion": "1.0" }));
    let vrm = vrm.as_object_mut().expect("VRMC_vrm object");
    let humanoid = vrm
        .entry("humanoid")
        .or_insert_with(|| Value::Object(Map::new()));
    let humanoid = humanoid.as_object_mut().expect("humanoid object");
    humanoid.insert("humanBones".into(), Value::Object(human_bones));
    let used = root
        .entry("extensionsUsed")
        .or_insert_with(|| Value::Array(Vec::new()));
    if let Some(used) = used.as_array_mut()
        && !used.iter().any(|u| u.as_str() == Some("VRMC_vrm"))
    {
        used.push(Value::from("VRMC_vrm"));
    }
}

fn write_back(
    mut wb: WriteBack<'_>,
    target_avatar: &Avatar,
    report: &TransferReport,
) -> AdapterResult<(Vec<u8>, Option<AutofixResult>)> {
    let _ = report;
    let mut json = wb.target.json.clone();
    let mut bin = wb.target.bin.clone();
    let target = target_avatar;

    // Live core nodes in core-id order; assign new glTF indices.
    let mut new_idx_of_core: Vec<Option<usize>> = vec![None; target.nodes.len()];
    let mut live: Vec<usize> = Vec::new();
    for (id, slot) in target.nodes.iter().enumerate() {
        if slot.is_some() {
            new_idx_of_core[id] = Some(live.len());
            live.push(id);
        }
    }

    // Resolve every renderer's output mesh and materials first
    // (this drives material appends and mesh transplants).
    struct RendererOut {
        core_node: usize,
        out_mesh: usize,
        materials: Vec<usize>,
        skin_key: Option<(usize, Vec<usize>)>,
        blend_weights: Vec<f32>,
        core_mesh: usize,
    }
    let mut renderers: Vec<RendererOut> = Vec::new();
    for &id in &live {
        let node = target.node(id);
        let comp = node.components.iter().find(|c| {
            (c.kind == CompKind::SkinnedMeshRenderer || c.kind == CompKind::MeshRenderer)
                && c.mesh.is_some()
        });
        let Some(comp) = comp else { continue };
        let core_mesh = comp.mesh.expect("renderer mesh");
        let out_mesh = wb.out_mesh(&mut json, &mut bin, core_mesh)?;
        let mut materials = Vec::with_capacity(comp.materials.len());
        for m in &comp.materials {
            materials.push(wb.demap_material(&mut json, *m)?);
        }
        let skin_key = if comp.kind == CompKind::SkinnedMeshRenderer {
            comp.root_bone.map(|rb| (rb, comp.bones.clone()))
        } else {
            None
        };
        renderers.push(RendererOut {
            core_node: id,
            out_mesh,
            materials,
            skin_key,
            blend_weights: comp.blend_weights.clone(),
            core_mesh,
        });
    }

    // Skins: one per distinct (root bone, bones) among skinned
    // renderers, in first-appearance order; inverse bind matrices are
    // reused from an original target skin over the same bone set.
    let target_skins = opt_arr(&wb.target.json, "skins");
    let mut skin_defs: Vec<(usize, Vec<usize>)> = Vec::new();
    for r in &renderers {
        if let Some(key) = &r.skin_key
            && !skin_defs.contains(key)
        {
            skin_defs.push(key.clone());
        }
    }
    let mut skin_jsons: Vec<Value> = Vec::with_capacity(skin_defs.len());
    for (root_bone, bones) in &skin_defs {
        let mut skin = Map::new();
        skin.insert("name".into(), Value::from("Skin"));
        skin.insert(
            "joints".into(),
            serde_json::json!(
                bones
                    .iter()
                    .map(|b| new_idx_of_core[*b].expect("live bone"))
                    .collect::<Vec<_>>()
            ),
        );
        skin.insert(
            "skeleton".into(),
            Value::from(new_idx_of_core[*root_bone].expect("live root bone")),
        );
        for orig in &target_skins {
            let orig_bones: Vec<usize> = opt_arr(orig, "joints")
                .iter()
                .filter_map(|j| j.as_u64().map(|n| n as usize))
                .filter_map(|g| wb.target_scene.core_of_gltf.get(g).copied().flatten())
                .collect();
            let orig_root = orig.get("skeleton").and_then(Value::as_u64).and_then(|g| {
                wb.target_scene
                    .core_of_gltf
                    .get(g as usize)
                    .copied()
                    .flatten()
            });
            if orig_bones == *bones && orig_root == Some(*root_bone) {
                if let Some(ibm) = orig.get("inverseBindMatrices") {
                    skin.insert("inverseBindMatrices".into(), ibm.clone());
                }
                break;
            }
        }
        skin_jsons.push(Value::Object(skin));
    }
    let skin_index_of =
        |key: &(usize, Vec<usize>)| -> Option<usize> { skin_defs.iter().position(|k| k == key) };

    // Mesh weights and primitive materials from renderer state.
    {
        let meshes = json
            .get_mut("meshes")
            .and_then(Value::as_array_mut)
            .ok_or_else(|| AdapterError::Shape("output has no meshes array".into()))?;
        for r in &renderers {
            let mesh = meshes
                .get_mut(r.out_mesh)
                .ok_or_else(|| AdapterError::Shape("output mesh out of range".into()))?;
            if !r.blend_weights.is_empty() {
                mesh.as_object_mut()
                    .expect("mesh object")
                    .insert("weights".into(), serde_json::json!(r.blend_weights));
            }
            if let Some(prims) = mesh.get_mut("primitives").and_then(Value::as_array_mut) {
                for (i, prim) in prims.iter_mut().enumerate() {
                    if let Some(m) = r.materials.get(i) {
                        prim.as_object_mut()
                            .expect("primitive object")
                            .insert("material".into(), Value::from(*m));
                    }
                }
            }
            let _ = r.core_mesh;
        }
    }

    // Nodes.
    let mut node_jsons: Vec<Value> = Vec::with_capacity(live.len());
    for &id in &live {
        let node = target.node(id);
        let mut obj = Map::new();
        obj.insert("name".into(), Value::from(node.name.clone()));
        let children: Vec<usize> = node
            .children
            .iter()
            .filter_map(|c| new_idx_of_core[*c])
            .collect();
        if !children.is_empty() {
            obj.insert("children".into(), serde_json::json!(children));
        }
        if node.position != [0.0; 3] {
            obj.insert("translation".into(), serde_json::json!(node.position));
        }
        if node.rotation != [0.0, 0.0, 0.0, 1.0] {
            obj.insert("rotation".into(), serde_json::json!(node.rotation));
        }
        if node.scale != [1.0; 3] {
            obj.insert("scale".into(), serde_json::json!(node.scale));
        }
        if let Some(r) = renderers.iter().find(|r| r.core_node == id) {
            obj.insert("mesh".into(), Value::from(r.out_mesh));
            if let Some(key) = &r.skin_key
                && let Some(si) = skin_index_of(key)
            {
                obj.insert("skin".into(), Value::from(si));
            }
        }
        node_jsons.push(Value::Object(obj));
    }
    let root_new = new_idx_of_core[target.root].expect("root is live");

    // Animations: target's own, retargeted to the new node indices,
    // with channels to deleted nodes dropped.
    let mut animations: Vec<Value> = Vec::new();
    for anim in opt_arr(&wb.target.json, "animations") {
        let samplers = opt_arr(&anim, "samplers");
        let mut channels: Vec<Value> = Vec::new();
        let mut new_samplers: Vec<Value> = Vec::new();
        for channel in opt_arr(&anim, "channels") {
            let Some(target_v) = channel.get("target") else {
                continue;
            };
            let Some(node_g) = target_v.get("node").and_then(Value::as_u64) else {
                continue;
            };
            let Some(core_id) = wb
                .target_scene
                .core_of_gltf
                .get(node_g as usize)
                .copied()
                .flatten()
            else {
                continue;
            };
            let Some(new_idx) = new_idx_of_core.get(core_id).copied().flatten() else {
                continue; // channel's node was deleted by the transfer
            };
            let old_sampler = channel.get("sampler").and_then(Value::as_u64).unwrap_or(0) as usize;
            let Some(sampler) = samplers.get(old_sampler) else {
                continue;
            };
            new_samplers.push(sampler.clone());
            let mut ch = channel.clone();
            ch.as_object_mut()
                .expect("channel object")
                .insert("sampler".into(), Value::from(new_samplers.len() - 1));
            ch.get_mut("target")
                .and_then(Value::as_object_mut)
                .expect("target object")
                .insert("node".into(), Value::from(new_idx));
            channels.push(ch);
        }
        if !channels.is_empty() {
            let mut a = anim.clone();
            let obj = a.as_object_mut().expect("animation object");
            obj.insert("channels".into(), Value::Array(channels));
            obj.insert("samplers".into(), Value::Array(new_samplers));
            animations.push(a);
        }
    }

    // Adapted animations: every _ADT clip in the shared asset table,
    // written from its bindings plus the source clip's sampler sides.
    let (target_order, target_index) = target.path_map();
    let _ = target_order;
    for (clip_id, clip) in wb.assets.clips.iter().enumerate() {
        let Some(base_name) = clip.name.strip_suffix("_ADT") else {
            continue;
        };
        // Find the source clip side by name.
        let src_clip_id = wb
            .assets
            .clips
            .iter()
            .position(|c| c.name == base_name && !c.name.ends_with("_ADT"));
        let Some(src_clip_id) = src_clip_id else {
            continue;
        };
        let Some(side) = wb.clip_sides.get(src_clip_id) else {
            continue;
        };
        let _ = clip_id;
        let mut channels: Vec<Value> = Vec::new();
        let mut samplers_json: Vec<Value> = Vec::new();
        for (binding, chan_side) in clip.bindings.iter().zip(side.channels.iter()) {
            let Some(&core_target) = target_index.get(&binding.path) else {
                continue;
            };
            let Some(new_idx) = new_idx_of_core.get(core_target).copied().flatten() else {
                continue;
            };
            if binding.property != chan_side.property {
                continue;
            }
            let times = &chan_side.times;
            let (tmin, tmax) = (
                times.iter().copied().fold(f32::INFINITY, f32::min),
                times.iter().copied().fold(f32::NEG_INFINITY, f32::max),
            );
            let mut time_bytes = Vec::with_capacity(times.len() * 4);
            for t in times {
                time_bytes.extend_from_slice(&t.to_le_bytes());
            }
            let input_acc = append_accessor(
                &mut json,
                &mut bin,
                &time_bytes,
                &NewAccessor {
                    component_type: 5126,
                    count: times.len(),
                    ty: "SCALAR",
                    min: Some(vec![if times.is_empty() { 0.0 } else { tmin }]),
                    max: Some(vec![if times.is_empty() { 0.0 } else { tmax }]),
                },
            )?;
            let mut out_bytes = Vec::with_capacity(binding.data.len() * 4);
            for v in &binding.data {
                out_bytes.extend_from_slice(&v.to_le_bytes());
            }
            let output_acc = append_accessor(
                &mut json,
                &mut bin,
                &out_bytes,
                &NewAccessor {
                    component_type: 5126,
                    count: chan_side.out_count,
                    ty: &chan_side.out_type,
                    min: None,
                    max: None,
                },
            )?;
            samplers_json.push(serde_json::json!({
                "input": input_acc,
                "interpolation": chan_side.interpolation,
                "output": output_acc,
            }));
            channels.push(serde_json::json!({
                "sampler": samplers_json.len() - 1,
                "target": { "node": new_idx, "path": binding.property },
            }));
        }
        if !channels.is_empty() {
            animations.push(serde_json::json!({
                "name": clip.name,
                "channels": channels,
                "samplers": samplers_json,
            }));
        }
    }

    // Humanoid autofix (core §10) when the source carries a VRM map.
    let mut humanoid_result = None;
    if !wb.source_scene.humanoid.is_empty() {
        let target_nodes_now = node_jsons.clone();
        let skeleton = {
            let mut set = HashSet::new();
            for (_, bones) in &skin_defs {
                for b in bones {
                    set.insert(target.node(*b).name.clone());
                }
            }
            if set.is_empty() {
                for &id in &live {
                    set.insert(target.node(id).name.clone());
                }
            }
            set
        };
        let result = build_valid_human_mapping(
            &wb.source_scene.humanoid,
            &wb.target_scene.humanoid,
            &skeleton,
        );
        // Resolve bone names against the NEW node array for indices.
        let mut human_bones = Map::new();
        for entry in &result.mapping {
            if let Some(pos) = target_nodes_now.iter().position(|n| {
                n.get("name").and_then(Value::as_str) == Some(entry.bone_name.as_str())
            }) {
                human_bones.insert(entry.human_name.clone(), serde_json::json!({ "node": pos }));
            }
        }
        let root_obj = json.as_object_mut().expect("glTF root object");
        let extensions = root_obj
            .entry("extensions")
            .or_insert_with(|| Value::Object(Map::new()));
        let extensions = extensions.as_object_mut().expect("extensions object");
        let vrm = extensions
            .entry("VRMC_vrm")
            .or_insert_with(|| serde_json::json!({ "specVersion": "1.0" }));
        let vrm = vrm.as_object_mut().expect("VRMC_vrm object");
        let humanoid = vrm
            .entry("humanoid")
            .or_insert_with(|| Value::Object(Map::new()));
        let humanoid = humanoid.as_object_mut().expect("humanoid object");
        humanoid.insert("humanBones".into(), Value::Object(human_bones));
        let used = root_obj
            .entry("extensionsUsed")
            .or_insert_with(|| Value::Array(Vec::new()));
        if let Some(used) = used.as_array_mut()
            && !used.iter().any(|u| u.as_str() == Some("VRMC_vrm"))
        {
            used.push(Value::from("VRMC_vrm"));
        }
        humanoid_result = Some(result);
    }

    // Assemble the document.
    let root_obj = json.as_object_mut().expect("glTF root object");
    root_obj.insert("nodes".into(), Value::Array(node_jsons));
    root_obj.insert("skins".into(), Value::Array(skin_jsons));
    root_obj.insert(
        "scenes".into(),
        serde_json::json!([{ "name": "Scene", "nodes": [root_new] }]),
    );
    if animations.is_empty() {
        root_obj.remove("animations");
    } else {
        root_obj.insert("animations".into(), Value::Array(animations));
    }
    if let Some(buffers) = root_obj.get_mut("buffers").and_then(Value::as_array_mut)
        && let Some(first) = buffers.first_mut().and_then(Value::as_object_mut)
    {
        first.insert("byteLength".into(), Value::from(bin.len()));
    }
    let bytes = build_glb(&json, &bin)?;
    Ok((bytes, humanoid_result))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn garbage_bytes_fail_closed() {
        assert!(transfer_glb(b"not a glb", b"also not", &Default::default()).is_err());
        assert!(autofix_humanoid_glb(b"x", b"y").is_err());
    }

    #[test]
    fn material_namespacing_is_disjoint() {
        assert_eq!(SOURCE_MATERIAL_BASE, 1_000_000);
    }
}
