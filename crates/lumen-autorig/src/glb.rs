//! GLB emission of the rigged artefact, and read-back of a
//! rigged GLB for the census CLI.
//!
//! Emission is hand-rolled over serde_json (the workspace's
//! existing glTF-adjacent dependency set; no new external
//! crates): one BIN chunk, fixed accessor order, sorted JSON
//! keys — the same input always produces byte-identical bytes
//! (the determinism gate twin-runs the whole pipeline).

use crate::clips::Clip;
use crate::math::mat_translation;
use crate::mesh::{GlbDoc, MeshData, parse_glb, read_indices, read_vec3_f32};
use crate::skeleton::{JOINT_COUNT, Skeleton};
use crate::weights::SkinWeights;
use crate::{AutoRigError, Result};
use serde_json::{Value, json};

struct BinBuilder {
    data: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl BinBuilder {
    fn new() -> Self {
        Self {
            data: Vec::new(),
            views: Vec::new(),
            accessors: Vec::new(),
        }
    }
    fn pad4(&mut self) {
        while !self.data.len().is_multiple_of(4) {
            self.data.push(0);
        }
    }
    /// Append a tightly-packed accessor; returns its index.
    fn push(&mut self, bytes: &[u8], component: u32, ty: &str, count: usize) -> usize {
        self.pad4();
        let off = self.data.len();
        self.data.extend_from_slice(bytes);
        self.views.push(json!({
            "buffer": 0, "byteOffset": off, "byteLength": bytes.len()
        }));
        let view = self.views.len() - 1;
        self.accessors.push(json!({
            "bufferView": view, "componentType": component, "count": count, "type": ty
        }));
        self.accessors.len() - 1
    }
    fn push_vec3(&mut self, v: &[[f32; 3]]) -> usize {
        let mut b = Vec::with_capacity(v.len() * 12);
        for p in v {
            for x in p {
                b.extend_from_slice(&x.to_le_bytes());
            }
        }
        self.push(&b, 5126, "VEC3", v.len())
    }
    fn push_vec4_f(&mut self, v: &[[f32; 4]]) -> usize {
        let mut b = Vec::with_capacity(v.len() * 16);
        for p in v {
            for x in p {
                b.extend_from_slice(&x.to_le_bytes());
            }
        }
        self.push(&b, 5126, "VEC4", v.len())
    }
    fn push_vec4_u16(&mut self, v: &[[u16; 4]]) -> usize {
        let mut b = Vec::with_capacity(v.len() * 8);
        for p in v {
            for x in p {
                b.extend_from_slice(&x.to_le_bytes());
            }
        }
        self.push(&b, 5123, "VEC4", v.len())
    }
    fn push_scalar_f(&mut self, v: &[f32]) -> usize {
        let mut b = Vec::with_capacity(v.len() * 4);
        for x in v {
            b.extend_from_slice(&x.to_le_bytes());
        }
        self.push(&b, 5126, "SCALAR", v.len())
    }
}

/// Serialize the rigged character to GLB bytes.
pub fn write_glb(
    mesh: &MeshData,
    normals: &[[f32; 3]],
    skel: &Skeleton,
    weights: &SkinWeights,
    clips: &[Clip],
) -> Result<Vec<u8>> {
    let mut bin = BinBuilder::new();
    let pos_acc = bin.push_vec3(&mesh.positions);
    // min/max required on POSITION by the glTF spec
    let (lo, hi) = mesh.bounds();
    bin.accessors[pos_acc]["min"] = json!([lo[0], lo[1], lo[2]]);
    bin.accessors[pos_acc]["max"] = json!([hi[0], hi[1], hi[2]]);
    let nrm_acc = bin.push_vec3(normals);
    let jnt_acc = bin.push_vec4_u16(&weights.joints);
    let wgt_acc = bin.push_vec4_f(&weights.weights);
    let mut ib = Vec::with_capacity(mesh.indices.len() * 4);
    for ix in &mesh.indices {
        ib.extend_from_slice(&ix.to_le_bytes());
    }
    let idx_acc = bin.push(&ib, 5125, "SCALAR", mesh.indices.len());
    // inverse bind matrices: T(-pos), column-major MAT4
    let mut ibm_bytes = Vec::with_capacity(JOINT_COUNT * 64);
    for j in &skel.joints {
        let m = mat_translation(crate::math::scale(j.pos, -1.0));
        for x in m {
            ibm_bytes.extend_from_slice(&x.to_le_bytes());
        }
    }
    let ibm_acc = bin.push(&ibm_bytes, 5126, "MAT4", JOINT_COUNT);

    // animations
    let mut animations: Vec<Value> = Vec::new();
    for clip in clips {
        let n = clip.frames.len();
        let times: Vec<f32> = (0..n).map(|i| i as f32 / crate::clips::FPS).collect();
        let time_acc = bin.push_scalar_f(&times);
        let mut channels: Vec<Value> = Vec::new();
        let mut samplers: Vec<Value> = Vec::new();
        // Hips translation channel (local T + per-frame dy)
        let hips = crate::skeleton::J_HIPS;
        let hips_local = crate::math::sub(
            skel.joints[hips].pos,
            skel.joints[skel.joints[hips].parent.unwrap()].pos,
        );
        let trans: Vec<[f32; 3]> = clip
            .frames
            .iter()
            .map(|f| [hips_local[0], hips_local[1] + f.hips_dy, hips_local[2]])
            .collect();
        let trans_acc = bin.push_vec3(&trans);
        samplers.push(json!({"input": time_acc, "output": trans_acc, "interpolation": "LINEAR"}));
        channels.push(json!({
            "sampler": 0,
            "target": {"node": hips, "path": "translation"}
        }));
        // rotation channels for joints that move
        for j in 0..JOINT_COUNT {
            let moves = clip
                .frames
                .iter()
                .any(|f| f.rotations[j] != crate::math::IDENTITY_Q);
            if !moves {
                continue;
            }
            let rots: Vec<[f32; 4]> = clip.frames.iter().map(|f| f.rotations[j]).collect();
            let rot_acc = bin.push_vec4_f(&rots);
            samplers.push(json!({"input": time_acc, "output": rot_acc, "interpolation": "LINEAR"}));
            channels.push(json!({
                "sampler": samplers.len() - 1,
                "target": {"node": j, "path": "rotation"}
            }));
        }
        animations.push(json!({
            "name": clip.name, "channels": channels, "samplers": samplers
        }));
    }

    // nodes: joints 0..21, mesh node 22
    let mut nodes: Vec<Value> = Vec::new();
    for (i, j) in skel.joints.iter().enumerate() {
        let local = match j.parent {
            Some(p) => crate::math::sub(j.pos, skel.joints[p].pos),
            None => j.pos,
        };
        let children: Vec<usize> = (0..JOINT_COUNT)
            .filter(|&k| skel.joints[k].parent == Some(i))
            .collect();
        let mut node = json!({
            "name": j.name,
            "translation": [local[0], local[1], local[2]]
        });
        if !children.is_empty() {
            node["children"] = json!(children);
        }
        nodes.push(node);
    }
    nodes.push(json!({"name": "character", "mesh": 0, "skin": 0}));
    let mesh_node = nodes.len() - 1;

    let doc = json!({
        "asset": {"version": "2.0", "generator": "lumen-autorig"},
        "scene": 0,
        "scenes": [{"nodes": [0, mesh_node]}],
        "nodes": nodes,
        "meshes": [{
            "primitives": [{
                "attributes": {
                    "POSITION": pos_acc, "NORMAL": nrm_acc,
                    "JOINTS_0": jnt_acc, "WEIGHTS_0": wgt_acc
                },
                "indices": idx_acc
            }]
        }],
        "skins": [{
            "joints": (0..JOINT_COUNT).collect::<Vec<_>>(),
            "inverseBindMatrices": ibm_acc,
            "skeleton": 0
        }],
        "animations": animations,
        "buffers": [{"byteLength": bin.data.len()}],
        "bufferViews": bin.views,
        "accessors": bin.accessors
    });

    let json_bytes =
        serde_json::to_vec(&doc).map_err(|e| AutoRigError::BadGlb(format!("emit JSON: {e}")))?;
    // chunk lengths in glTF include their own 4-byte padding
    let json_padded = json_bytes.len() + (4 - json_bytes.len() % 4) % 4;
    let mut bin_data = bin.data;
    while !bin_data.len().is_multiple_of(4) {
        bin_data.push(0);
    }
    let total = 12 + 8 + json_padded + 8 + bin_data.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json_padded as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json_bytes);
    out.resize(12 + 8 + json_padded, b' ');
    out.extend_from_slice(&(bin_data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&bin_data);
    debug_assert_eq!(out.len(), total);
    Ok(out)
}

/// A rigged GLB read back for census purposes.
pub struct RiggedRead {
    pub positions: Vec<[f32; 3]>,
    pub joint_names: Vec<String>,
    pub weights: SkinWeights,
    pub animation_names: Vec<String>,
}

fn read_vec4(doc: &GlbDoc, accessor_idx: usize, float: bool) -> Result<Vec<[f32; 4]>> {
    let a = &doc.json["accessors"][accessor_idx];
    if a["type"].as_str() != Some("VEC4") {
        return Err(AutoRigError::BadGlb("accessor not VEC4".into()));
    }
    let count = a["count"].as_u64().unwrap_or(0) as usize;
    let bv = &doc.json["bufferViews"][a["bufferView"].as_u64().unwrap_or(0) as usize];
    let boff = bv["byteOffset"].as_u64().unwrap_or(0) as usize
        + a["byteOffset"].as_u64().unwrap_or(0) as usize;
    let ct = a["componentType"].as_u64().unwrap_or(0);
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let mut v = [0.0f32; 4];
        match (float, ct) {
            (true, 5126) => {
                for (k, vk) in v.iter_mut().enumerate() {
                    let o = boff + i * 16 + k * 4;
                    *vk = f32::from_le_bytes(doc.bin[o..o + 4].try_into().unwrap());
                }
            }
            (false, 5123) => {
                for (k, vk) in v.iter_mut().enumerate() {
                    let o = boff + i * 8 + k * 2;
                    *vk = u16::from_le_bytes(doc.bin[o..o + 2].try_into().unwrap()) as f32;
                }
            }
            (false, 5121) => {
                for (k, vk) in v.iter_mut().enumerate() {
                    *vk = doc.bin[boff + i * 4 + k] as f32;
                }
            }
            _ => {
                return Err(AutoRigError::BadGlb(format!(
                    "unsupported VEC4 componentType {ct}"
                )));
            }
        }
        out.push(v);
    }
    Ok(out)
}

/// Read a rigged GLB back (positions, skin, weights, clip names).
pub fn read_rigged(bytes: &[u8]) -> Result<RiggedRead> {
    let doc = parse_glb(bytes)?;
    let skin = doc
        .json
        .get("skins")
        .and_then(|s| s.get(0))
        .ok_or_else(|| AutoRigError::BadGlb("no skin".into()))?;
    let joint_nodes: Vec<usize> = skin["joints"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_u64().map(|x| x as usize))
                .collect()
        })
        .unwrap_or_default();
    let joint_names: Vec<String> = joint_nodes
        .iter()
        .map(|&n| {
            doc.json["nodes"][n]["name"]
                .as_str()
                .unwrap_or("")
                .to_string()
        })
        .collect();
    let prim = &doc.json["meshes"][0]["primitives"][0];
    let pos_idx = prim["attributes"]["POSITION"].as_u64().unwrap_or(0) as usize;
    let positions = read_vec3_f32(&doc, pos_idx)?;
    let j_idx = prim["attributes"]["JOINTS_0"]
        .as_u64()
        .ok_or_else(|| AutoRigError::BadGlb("no JOINTS_0".into()))? as usize;
    let w_idx = prim["attributes"]["WEIGHTS_0"]
        .as_u64()
        .ok_or_else(|| AutoRigError::BadGlb("no WEIGHTS_0".into()))? as usize;
    let joints4 = read_vec4(&doc, j_idx, false)?;
    let weights4 = read_vec4(&doc, w_idx, true)?;
    let _ = read_indices; // (indices not needed by the census)
    let weights = SkinWeights {
        joints: joints4
            .iter()
            .map(|v| [v[0] as u16, v[1] as u16, v[2] as u16, v[3] as u16])
            .collect(),
        weights: weights4,
    };
    let animation_names: Vec<String> = doc
        .json
        .get("animations")
        .and_then(|a| a.as_array())
        .map(|a| {
            a.iter()
                .map(|x| x["name"].as_str().unwrap_or("").to_string())
                .collect()
        })
        .unwrap_or_default();
    Ok(RiggedRead {
        positions,
        joint_names,
        weights,
        animation_names,
    })
}
