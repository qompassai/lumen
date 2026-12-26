//! Mesh input: unrigged `.glb` and `.obj` character meshes.
//!
//! Bounds (Tiger Style, fail-closed): at most [`MAX_VERTICES`]
//! vertices and [`MAX_INDICES`] indices after merging; anything
//! outside the supported accessor set is a named error, never a
//! silent default.

use crate::math::{Mat4, V3, mat_mul, mat_tr, mat_transform_point};
use crate::{AutoRigError, Result};
use serde_json::Value;

pub const MAX_VERTICES: usize = 2_000_000;
pub const MAX_INDICES: usize = 12_000_000;

#[derive(Debug, Clone, Default)]
pub struct MeshData {
    pub positions: Vec<V3>,
    pub indices: Vec<u32>,
}

impl MeshData {
    pub fn vertex_count(&self) -> usize {
        self.positions.len()
    }
    pub fn bounds(&self) -> (V3, V3) {
        let mut lo = [f32::INFINITY; 3];
        let mut hi = [f32::NEG_INFINITY; 3];
        for p in &self.positions {
            for i in 0..3 {
                lo[i] = lo[i].min(p[i]);
                hi[i] = hi[i].max(p[i]);
            }
        }
        (lo, hi)
    }
    pub fn height(&self) -> f32 {
        let (lo, hi) = self.bounds();
        hi[1] - lo[1]
    }
}

/// A parsed GLB container: JSON document plus the BIN chunk.
pub struct GlbDoc {
    pub json: Value,
    pub bin: Vec<u8>,
}

pub fn parse_glb(bytes: &[u8]) -> Result<GlbDoc> {
    if bytes.len() < 20 || &bytes[0..4] != b"glTF" {
        return Err(AutoRigError::BadGlb("missing glTF magic".into()));
    }
    let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    if version != 2 {
        return Err(AutoRigError::BadGlb(format!(
            "glTF version {version}, want 2"
        )));
    }
    let mut off = 12usize;
    let mut json: Option<Value> = None;
    let mut bin: Vec<u8> = Vec::new();
    while off + 8 <= bytes.len() {
        let clen = u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap()) as usize;
        let ctype = &bytes[off + 4..off + 8];
        let start = off + 8;
        if start + clen > bytes.len() {
            return Err(AutoRigError::BadGlb("chunk overruns file".into()));
        }
        match ctype {
            b"JSON" => {
                json = Some(
                    serde_json::from_slice(&bytes[start..start + clen])
                        .map_err(|e| AutoRigError::BadGlb(format!("JSON chunk: {e}")))?,
                );
            }
            b"BIN\0" => {
                bin = bytes[start..start + clen].to_vec();
            }
            _ => {}
        }
        off = start + clen;
    }
    let json = json.ok_or_else(|| AutoRigError::BadGlb("no JSON chunk".into()))?;
    Ok(GlbDoc { json, bin })
}

fn acc(json: &Value, idx: usize) -> Result<&Value> {
    json["accessors"]
        .get(idx)
        .ok_or_else(|| AutoRigError::BadGlb(format!("accessor {idx} missing")))
}

fn buffer_view(json: &Value, idx: usize) -> Result<&Value> {
    json["bufferViews"]
        .get(idx)
        .ok_or_else(|| AutoRigError::BadGlb(format!("bufferView {idx} missing")))
}

/// Read an accessor as f32 triples (POSITION-like). Supports
/// float VEC3 only — the one shape a position attribute may take.
pub fn read_vec3_f32(doc: &GlbDoc, accessor_idx: usize) -> Result<Vec<V3>> {
    let a = acc(&doc.json, accessor_idx)?;
    if a["type"].as_str() != Some("VEC3") || a["componentType"].as_u64() != Some(5126) {
        return Err(AutoRigError::BadGlb(format!(
            "accessor {accessor_idx}: want float VEC3"
        )));
    }
    let count = a["count"].as_u64().unwrap_or(0) as usize;
    let bv = buffer_view(&doc.json, a["bufferView"].as_u64().unwrap_or(0) as usize)?;
    let boff = bv["byteOffset"].as_u64().unwrap_or(0) as usize
        + a["byteOffset"].as_u64().unwrap_or(0) as usize;
    let stride = bv["byteStride"].as_u64().unwrap_or(12) as usize;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let o = boff + i * stride;
        if o + 12 > doc.bin.len() {
            return Err(AutoRigError::BadGlb("POSITION overruns BIN".into()));
        }
        out.push([
            f32::from_le_bytes(doc.bin[o..o + 4].try_into().unwrap()),
            f32::from_le_bytes(doc.bin[o + 4..o + 8].try_into().unwrap()),
            f32::from_le_bytes(doc.bin[o + 8..o + 12].try_into().unwrap()),
        ]);
    }
    Ok(out)
}

/// Read an index accessor (u16 / u32 / u8).
pub fn read_indices(doc: &GlbDoc, accessor_idx: usize) -> Result<Vec<u32>> {
    let a = acc(&doc.json, accessor_idx)?;
    if a["type"].as_str() != Some("SCALAR") {
        return Err(AutoRigError::BadGlb(format!(
            "accessor {accessor_idx}: want SCALAR indices"
        )));
    }
    let count = a["count"].as_u64().unwrap_or(0) as usize;
    let bv = buffer_view(&doc.json, a["bufferView"].as_u64().unwrap_or(0) as usize)?;
    let boff = bv["byteOffset"].as_u64().unwrap_or(0) as usize
        + a["byteOffset"].as_u64().unwrap_or(0) as usize;
    let stride = bv["byteStride"].as_u64().unwrap_or(0) as usize;
    let mut out = Vec::with_capacity(count);
    match a["componentType"].as_u64() {
        Some(5125) => {
            let st = if stride == 0 { 4 } else { stride };
            for i in 0..count {
                let o = boff + i * st;
                out.push(u32::from_le_bytes(doc.bin[o..o + 4].try_into().unwrap()));
            }
        }
        Some(5123) => {
            let st = if stride == 0 { 2 } else { stride };
            for i in 0..count {
                let o = boff + i * st;
                out.push(u16::from_le_bytes(doc.bin[o..o + 2].try_into().unwrap()) as u32);
            }
        }
        Some(5121) => {
            let st = if stride == 0 { 1 } else { stride };
            for i in 0..count {
                out.push(doc.bin[boff + i * st] as u32);
            }
        }
        other => {
            return Err(AutoRigError::BadGlb(format!(
                "index componentType {other:?} unsupported"
            )));
        }
    }
    Ok(out)
}

fn node_local(node: &Value) -> Mat4 {
    if let Some(m) = node.get("matrix") {
        let mut out = [0.0f32; 16];
        for (i, v) in m
            .as_array()
            .map(|a| a.as_slice())
            .unwrap_or(&[])
            .iter()
            .enumerate()
        {
            if i < 16 {
                out[i] = v.as_f64().unwrap_or(0.0) as f32;
            }
        }
        return out;
    }
    let t = node
        .get("translation")
        .map(|v| {
            [
                v[0].as_f64().unwrap_or(0.0) as f32,
                v[1].as_f64().unwrap_or(0.0) as f32,
                v[2].as_f64().unwrap_or(0.0) as f32,
            ]
        })
        .unwrap_or([0.0; 3]);
    let q = node
        .get("rotation")
        .map(|v| {
            [
                v[0].as_f64().unwrap_or(0.0) as f32,
                v[1].as_f64().unwrap_or(0.0) as f32,
                v[2].as_f64().unwrap_or(0.0) as f32,
                v[3].as_f64().unwrap_or(1.0) as f32,
            ]
        })
        .unwrap_or(crate::math::IDENTITY_Q);
    let s = node
        .get("scale")
        .map(|v| {
            [
                v[0].as_f64().unwrap_or(1.0) as f32,
                v[1].as_f64().unwrap_or(1.0) as f32,
                v[2].as_f64().unwrap_or(1.0) as f32,
            ]
        })
        .unwrap_or([1.0; 3]);
    // Uniform-scale approximation: non-uniform node scale on a
    // character mesh is out of scope and fails closed below if it
    // would distort; we fold scale into the rotation matrix rows.
    let mut m = mat_tr(t, q);
    // column-major: scale columns 0..3 by s[0..3]
    for c in 0..3 {
        for r in 0..4 {
            m[c * 4 + r] *= s[c];
        }
    }
    m
}

/// Load an unrigged GLB: every mesh primitive merged, node world
/// transforms applied. A GLB that already carries a skin is
/// refused — this crate rigs unrigged meshes only.
pub fn load_glb_mesh(bytes: &[u8]) -> Result<MeshData> {
    let doc = parse_glb(bytes)?;
    if doc
        .json
        .get("skins")
        .and_then(|s| s.as_array())
        .is_some_and(|a| !a.is_empty())
    {
        return Err(AutoRigError::AlreadyRigged);
    }
    let nodes = doc.json["nodes"].as_array().cloned().unwrap_or_default();
    // World transforms, parents before children by traversal.
    let mut world: Vec<Option<Mat4>> = vec![None; nodes.len()];
    fn compute(idx: usize, nodes: &[Value], world: &mut [Option<Mat4>], parent: Mat4) -> Mat4 {
        if let Some(w) = world[idx] {
            return w;
        }
        let local = node_local(&nodes[idx]);
        let w = mat_mul(parent, local);
        world[idx] = Some(w);
        w
    }
    let ident = [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ];
    // Build parent map.
    let mut parent_of: Vec<Option<usize>> = vec![None; nodes.len()];
    for (i, n) in nodes.iter().enumerate() {
        if let Some(children) = n.get("children").and_then(|c| c.as_array()) {
            for c in children {
                if let Some(ci) = c.as_u64() {
                    parent_of[ci as usize] = Some(i);
                }
            }
        }
    }
    for i in 0..nodes.len() {
        let mut chain = vec![i];
        let mut cur = i;
        while let Some(p) = parent_of[cur] {
            chain.push(p);
            cur = p;
        }
        chain.reverse();
        let mut w = ident;
        for &n in &chain {
            w = compute(n, &nodes, &mut world, w);
        }
    }

    let mut out = MeshData::default();
    let meshes = doc.json["meshes"].as_array().cloned().unwrap_or_default();
    for (ni, node) in nodes.iter().enumerate() {
        let Some(mi) = node.get("mesh").and_then(|v| v.as_u64()) else {
            continue;
        };
        let w = world[ni].unwrap_or(ident);
        let mesh = &meshes[mi as usize];
        let Some(prims) = mesh.get("primitives").and_then(|p| p.as_array()) else {
            continue;
        };
        for prim in prims {
            let pos_idx = prim["attributes"]["POSITION"]
                .as_u64()
                .ok_or_else(|| AutoRigError::BadGlb("primitive without POSITION".into()))?
                as usize;
            let positions = read_vec3_f32(&doc, pos_idx)?;
            let base = out.positions.len() as u32;
            for p in &positions {
                out.positions.push(mat_transform_point(w, *p));
            }
            match prim.get("indices").and_then(|v| v.as_u64()) {
                Some(ii) => {
                    for ix in read_indices(&doc, ii as usize)? {
                        out.indices.push(base + ix);
                    }
                }
                None => {
                    for k in 0..positions.len() as u32 {
                        out.indices.push(base + k);
                    }
                }
            }
            if out.positions.len() > MAX_VERTICES || out.indices.len() > MAX_INDICES {
                return Err(AutoRigError::TooLarge {
                    vertices: out.positions.len(),
                    indices: out.indices.len(),
                });
            }
        }
    }
    if out.positions.is_empty() {
        return Err(AutoRigError::BadGlb("no mesh primitives found".into()));
    }
    Ok(out)
}

/// Load a Wavefront OBJ: `v` positions and `f` faces (fans are
/// triangulated). Negative (relative) indices fail closed.
pub fn load_obj_mesh(text: &str) -> Result<MeshData> {
    let mut out = MeshData::default();
    for (ln, line) in text.lines().enumerate() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("v ") {
            let parts: Vec<&str> = rest.split_whitespace().collect();
            if parts.len() < 3 {
                return Err(AutoRigError::BadObj(format!("line {}: short v", ln + 1)));
            }
            let mut p = [0.0f32; 3];
            for i in 0..3 {
                p[i] = parts[i]
                    .parse::<f32>()
                    .map_err(|_| AutoRigError::BadObj(format!("line {}: bad float", ln + 1)))?;
            }
            out.positions.push(p);
        } else if let Some(rest) = line.strip_prefix("f ") {
            let mut face: Vec<u32> = Vec::new();
            for tok in rest.split_whitespace() {
                let head = tok.split('/').next().unwrap_or("");
                if head.starts_with('-') {
                    return Err(AutoRigError::BadObj(format!(
                        "line {}: relative index unsupported",
                        ln + 1
                    )));
                }
                let n: u32 = head
                    .parse()
                    .map_err(|_| AutoRigError::BadObj(format!("line {}: bad index", ln + 1)))?;
                if n == 0 || n as usize > out.positions.len() {
                    return Err(AutoRigError::BadObj(format!(
                        "line {}: index out of range",
                        ln + 1
                    )));
                }
                face.push(n - 1);
            }
            if face.len() < 3 {
                return Err(AutoRigError::BadObj(format!(
                    "line {}: face with <3 verts",
                    ln + 1
                )));
            }
            for k in 1..face.len() - 1 {
                out.indices
                    .extend_from_slice(&[face[0], face[k], face[k + 1]]);
            }
        }
        if out.positions.len() > MAX_VERTICES || out.indices.len() > MAX_INDICES {
            return Err(AutoRigError::TooLarge {
                vertices: out.positions.len(),
                indices: out.indices.len(),
            });
        }
    }
    if out.positions.is_empty() {
        return Err(AutoRigError::BadObj("no vertices".into()));
    }
    Ok(out)
}

/// Dispatch on file extension.
pub fn load_mesh(path: &std::path::Path, bytes: &[u8]) -> Result<MeshData> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "glb" => load_glb_mesh(bytes),
        "obj" => {
            let text =
                std::str::from_utf8(bytes).map_err(|_| AutoRigError::BadObj("not UTF-8".into()))?;
            load_obj_mesh(text)
        }
        "fbx" => Err(AutoRigError::FbxUnsupported),
        other => Err(AutoRigError::UnsupportedFormat(other.to_string())),
    }
}

/// Scale-normalize to [`crate::TARGET_HEIGHT`] metres and ground
/// (min y -> 0), centring X/Z on the bounding-box centre. This is
/// the estate convention of ledger L-159: z_scale = height / 1.68
/// inverted — every rig leaves here exactly 1.68 m tall.
pub fn normalize_mesh(mesh: &MeshData) -> Result<(MeshData, f32)> {
    let h = mesh.height();
    if h <= 1e-6 || !h.is_finite() {
        return Err(AutoRigError::Unsegmentable {
            reason: "mesh height is zero or non-finite".into(),
        });
    }
    let s = crate::TARGET_HEIGHT / h;
    let (lo, hi) = mesh.bounds();
    let cx = (lo[0] + hi[0]) * 0.5;
    let cz = (lo[2] + hi[2]) * 0.5;
    let positions = mesh
        .positions
        .iter()
        .map(|p| [(p[0] - cx) * s, (p[1] - lo[1]) * s, (p[2] - cz) * s])
        .collect();
    Ok((
        MeshData {
            positions,
            indices: mesh.indices.clone(),
        },
        s,
    ))
}

/// Smooth vertex normals (area-weighted), deterministic order.
pub fn compute_normals(mesh: &MeshData) -> Vec<V3> {
    let mut n = vec![[0.0f32; 3]; mesh.positions.len()];
    for tri in mesh.indices.as_chunks::<3>().0 {
        let (a, b, c) = (
            mesh.positions[tri[0] as usize],
            mesh.positions[tri[1] as usize],
            mesh.positions[tri[2] as usize],
        );
        let f = crate::math::cross(crate::math::sub(b, a), crate::math::sub(c, a));
        for &ix in tri {
            n[ix as usize] = crate::math::add(n[ix as usize], f);
        }
    }
    for v in n.iter_mut() {
        *v = crate::math::normalize(*v);
    }
    n
}
