//! Bounded, fail-closed GLB (binary glTF 2.0) scene loading.
//!
//! Loads exactly the surface `game3d/1` evaluates: node TRS
//! hierarchy, triangle primitives with POSITION (+ JOINTS_0 /
//! WEIGHTS_0 for skinned primitives), skins with inverse bind
//! matrices, and TRS animation channels. Everything else is
//! either ignored by documented scope (textures, cameras,
//! lights, morph targets — see the crate contract) or refused
//! by name (node `matrix`, sparse accessors, non-triangle
//! primitives, `weights` animation paths).
//!
//! Parsing is a pure function of the input bytes. All offset
//! arithmetic is checked; all counts are limit-checked before
//! allocation.

use serde_json::Value;

use crate::limits::*;
use crate::math::{Mat4, Quat, Vec3};
use crate::{Game3dResult, err};

#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    pub nodes: Vec<Node>,
    /// Scene root node indices, in file order.
    pub roots: Vec<usize>,
    pub meshes: Vec<Mesh>,
    pub skins: Vec<Skin>,
    pub animations: Vec<Animation>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub name: Option<String>,
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
    pub mesh: Option<usize>,
    pub skin: Option<usize>,
    pub children: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Mesh {
    pub name: Option<String>,
    pub primitives: Vec<Primitive>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Primitive {
    pub positions: Vec<Vec3>,
    pub indices: Vec<u32>,
    /// Per-vertex joint indices, present iff `weights` is.
    pub joints: Option<Vec<[u16; 4]>>,
    /// Per-vertex skin weights, present iff `joints` is.
    pub weights: Option<Vec<[f64; 4]>>,
    /// Material base colour factor (linear RGBA).
    pub color: [f64; 4],
}

#[derive(Debug, Clone, PartialEq)]
pub struct Skin {
    pub joints: Vec<usize>,
    pub inverse_bind: Vec<Mat4>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Animation {
    pub name: Option<String>,
    pub channels: Vec<Channel>,
    /// Last keyframe time across all samplers (seconds).
    pub duration: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Channel {
    pub node: usize,
    pub path: Path,
    pub interp: Interp,
    pub times: Vec<f64>,
    pub values: Values,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Path {
    Translation,
    Rotation,
    Scale,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interp {
    Step,
    Linear,
    CubicSpline,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Values {
    Vec3(Vec<Vec3>),
    Quat(Vec<Quat>),
}

// ---------- JSON field helpers (typed refusals, never guesses) ----------

fn field<'a>(v: &'a Value, key: &str) -> Game3dResult<&'a Value> {
    v.get(key)
        .ok_or_else(|| crate::Game3dError::new("LG3-003", format!("missing field `{key}`")))
}

fn opt_arr<'a>(v: &'a Value, key: &str) -> Game3dResult<Option<&'a Vec<Value>>> {
    match v.get(key) {
        None => Ok(None),
        Some(Value::Array(a)) => Ok(Some(a)),
        Some(_) => err("LG3-003", format!("field `{key}` is not an array")),
    }
}

fn arr<'a>(v: &'a Value, key: &str) -> Game3dResult<&'a Vec<Value>> {
    opt_arr(v, key)?
        .ok_or_else(|| crate::Game3dError::new("LG3-003", format!("missing array `{key}`")))
}

fn usize_field(v: &Value, key: &str) -> Game3dResult<Option<usize>> {
    match v.get(key) {
        None => Ok(None),
        Some(Value::Number(n)) => match n.as_u64() {
            Some(u) => usize::try_from(u).map(Some).map_err(|_| {
                crate::Game3dError::new("LG3-003", format!("field `{key}` too large"))
            }),
            None => err(
                "LG3-003",
                format!("field `{key}` is not an unsigned integer"),
            ),
        },
        Some(_) => err("LG3-003", format!("field `{key}` is not a number")),
    }
}

fn req_usize(v: &Value, key: &str) -> Game3dResult<usize> {
    usize_field(v, key)?
        .ok_or_else(|| crate::Game3dError::new("LG3-003", format!("missing field `{key}`")))
}

fn num_arr(v: &Value, len: usize) -> Game3dResult<Vec<f64>> {
    let a = match v {
        Value::Array(a) => a,
        _ => return err("LG3-003", "expected a number array"),
    };
    if a.len() != len {
        return err(
            "LG3-003",
            format!("expected {len} numbers, found {}", a.len()),
        );
    }
    let mut out = Vec::with_capacity(len);
    for n in a {
        let f = n
            .as_f64()
            .ok_or_else(|| crate::Game3dError::new("LG3-003", "array element is not a number"))?;
        if !f.is_finite() {
            return err("LG3-011", "non-finite number in glTF JSON");
        }
        out.push(f);
    }
    Ok(out)
}

fn name_of(v: &Value) -> Option<String> {
    v.get("name").and_then(Value::as_str).map(str::to_owned)
}

// ---------- binary accessor access ----------

struct Bin<'a> {
    bytes: &'a [u8],
    views: &'a Vec<Value>,
    accessors: &'a Vec<Value>,
}

struct Accessor {
    offset: usize,
    stride: usize,
    count: usize,
    comp: u64,
    ty: String,
}

impl<'a> Bin<'a> {
    fn accessor(&self, idx: usize) -> Game3dResult<Accessor> {
        let acc = self.accessors.get(idx).ok_or_else(|| {
            crate::Game3dError::new("LG3-008", format!("accessor index {idx} out of range"))
        })?;
        if acc.get("sparse").is_some() {
            return err("LG3-006", "sparse accessors are not supported");
        }
        let view_idx = req_usize(acc, "bufferView")?;
        let view = self.views.get(view_idx).ok_or_else(|| {
            crate::Game3dError::new(
                "LG3-008",
                format!("bufferView index {view_idx} out of range"),
            )
        })?;
        if req_usize(view, "buffer")? != 0 {
            return err("LG3-005", "only buffer 0 (the GLB BIN chunk) is supported");
        }
        let comp = field(acc, "componentType")?
            .as_u64()
            .ok_or_else(|| crate::Game3dError::new("LG3-003", "componentType is not a number"))?;
        let ty = field(acc, "type")?
            .as_str()
            .ok_or_else(|| crate::Game3dError::new("LG3-003", "accessor type is not a string"))?
            .to_owned();
        let count = req_usize(acc, "count")?;
        if count > MAX_ACCESSOR_ELEMENTS {
            return err(
                "LG3-009",
                format!("accessor count {count} exceeds the limit"),
            );
        }
        let comp_size = match comp {
            5120 | 5121 => 1usize,
            5122 | 5123 => 2,
            5125 | 5126 => 4,
            _ => return err("LG3-005", format!("unsupported componentType {comp}")),
        };
        let ncomp = match ty.as_str() {
            "SCALAR" => 1usize,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" => 4,
            "MAT4" => 16,
            _ => return err("LG3-005", format!("unsupported accessor type {ty}")),
        };
        let elem = comp_size
            .checked_mul(ncomp)
            .ok_or_else(|| crate::Game3dError::new("LG3-004", "accessor element size overflow"))?;
        let view_off = usize_field(view, "byteOffset")?.unwrap_or(0);
        let view_len = req_usize(view, "byteLength")?;
        let acc_off = usize_field(acc, "byteOffset")?.unwrap_or(0);
        let stride = match usize_field(view, "byteStride")? {
            Some(s) => {
                if s < elem || s % comp_size != 0 {
                    return err(
                        "LG3-004",
                        "bufferView byteStride is invalid for the accessor",
                    );
                }
                s
            }
            None => elem,
        };
        let start = view_off
            .checked_add(acc_off)
            .ok_or_else(|| crate::Game3dError::new("LG3-004", "accessor offset overflow"))?;
        // The accessor's last element must end inside its view.
        if count > 0 {
            let last =
                start
                    .checked_add((count - 1).checked_mul(stride).ok_or_else(|| {
                        crate::Game3dError::new("LG3-004", "accessor span overflow")
                    })?)
                    .and_then(|s| s.checked_add(elem))
                    .ok_or_else(|| crate::Game3dError::new("LG3-004", "accessor span overflow"))?;
            if last > view_off + view_len || last > self.bytes.len() {
                return err("LG3-004", "accessor extends past its bufferView");
            }
        }
        Ok(Accessor {
            offset: start,
            stride,
            count,
            comp,
            ty,
        })
    }

    fn elem(&self, a: &Accessor, i: usize) -> &[u8] {
        let at = a.offset + i * a.stride;
        let size = match a.comp {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            _ => 4,
        } * match a.ty.as_str() {
            "SCALAR" => 1,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" => 4,
            _ => 16,
        };
        &self.bytes[at..at + size]
    }

    fn f32s(&self, a: &Accessor, i: usize) -> Game3dResult<Vec<f32>> {
        let raw = self.elem(a, i);
        let n = raw.len() / 4;
        let mut out = Vec::with_capacity(n);
        for k in 0..n {
            let v = f32::from_le_bytes(raw[k * 4..k * 4 + 4].try_into().unwrap());
            if !v.is_finite() {
                return err("LG3-011", "non-finite float in binary data");
            }
            out.push(v);
        }
        Ok(out)
    }

    fn read_vec3s(&self, idx: usize) -> Game3dResult<Vec<Vec3>> {
        let a = self.accessor(idx)?;
        if a.comp != 5126 || a.ty != "VEC3" {
            return err("LG3-005", "expected a float VEC3 accessor");
        }
        let mut out = Vec::with_capacity(a.count);
        for i in 0..a.count {
            let v = self.f32s(&a, i)?;
            out.push(Vec3::new(f64::from(v[0]), f64::from(v[1]), f64::from(v[2])));
        }
        Ok(out)
    }

    fn read_vec4s(&self, idx: usize) -> Game3dResult<Vec<[f64; 4]>> {
        let a = self.accessor(idx)?;
        if a.comp != 5126 || a.ty != "VEC4" {
            return err("LG3-005", "expected a float VEC4 accessor");
        }
        let mut out = Vec::with_capacity(a.count);
        for i in 0..a.count {
            let v = self.f32s(&a, i)?;
            out.push([
                f64::from(v[0]),
                f64::from(v[1]),
                f64::from(v[2]),
                f64::from(v[3]),
            ]);
        }
        Ok(out)
    }

    fn read_mat4s(&self, idx: usize) -> Game3dResult<Vec<Mat4>> {
        let a = self.accessor(idx)?;
        if a.comp != 5126 || a.ty != "MAT4" {
            return err("LG3-005", "expected a float MAT4 accessor");
        }
        let mut out = Vec::with_capacity(a.count);
        for i in 0..a.count {
            let v = self.f32s(&a, i)?;
            let mut m = [0.0f64; 16];
            for (slot, x) in m.iter_mut().zip(v.iter()) {
                *slot = f64::from(*x);
            }
            out.push(Mat4 { m });
        }
        Ok(out)
    }

    fn read_scalars(&self, idx: usize) -> Game3dResult<Vec<f64>> {
        let a = self.accessor(idx)?;
        if a.comp != 5126 || a.ty != "SCALAR" {
            return err("LG3-005", "expected a float SCALAR accessor");
        }
        let mut out = Vec::with_capacity(a.count);
        for i in 0..a.count {
            out.push(f64::from(self.f32s(&a, i)?[0]));
        }
        Ok(out)
    }

    fn read_indices(&self, idx: usize) -> Game3dResult<Vec<u32>> {
        let a = self.accessor(idx)?;
        if a.ty != "SCALAR" {
            return err("LG3-005", "index accessor must be SCALAR");
        }
        let mut out = Vec::with_capacity(a.count);
        for i in 0..a.count {
            let raw = self.elem(&a, i);
            let v = match a.comp {
                5121 => raw[0] as u32,
                5123 => u16::from_le_bytes(raw.try_into().unwrap()) as u32,
                5125 => u32::from_le_bytes(raw.try_into().unwrap()),
                _ => return err("LG3-005", "index componentType must be u8/u16/u32"),
            };
            out.push(v);
        }
        Ok(out)
    }

    fn read_joints(&self, idx: usize) -> Game3dResult<Vec<[u16; 4]>> {
        let a = self.accessor(idx)?;
        if a.ty != "VEC4" {
            return err("LG3-005", "JOINTS_0 must be VEC4");
        }
        let mut out = Vec::with_capacity(a.count);
        for i in 0..a.count {
            let raw = self.elem(&a, i);
            let mut j = [0u16; 4];
            match a.comp {
                5121 => {
                    for k in 0..4 {
                        j[k] = raw[k] as u16;
                    }
                }
                5123 => {
                    for k in 0..4 {
                        j[k] = u16::from_le_bytes(raw[k * 2..k * 2 + 2].try_into().unwrap());
                    }
                }
                _ => return err("LG3-005", "JOINTS_0 componentType must be u8/u16"),
            }
            out.push(j);
        }
        Ok(out)
    }

    fn read_weights(&self, idx: usize) -> Game3dResult<Vec<[f64; 4]>> {
        let a = self.accessor(idx)?;
        if a.ty != "VEC4" {
            return err("LG3-005", "WEIGHTS_0 must be VEC4");
        }
        let mut out = Vec::with_capacity(a.count);
        for i in 0..a.count {
            let raw = self.elem(&a, i);
            let mut w = [0.0f64; 4];
            match a.comp {
                5126 => {
                    let v = self.f32s(&a, i)?;
                    for k in 0..4 {
                        w[k] = f64::from(v[k]);
                    }
                }
                5121 => {
                    for k in 0..4 {
                        w[k] = f64::from(raw[k]) / 255.0;
                    }
                }
                5123 => {
                    for k in 0..4 {
                        w[k] = f64::from(u16::from_le_bytes(
                            raw[k * 2..k * 2 + 2].try_into().unwrap(),
                        )) / 65535.0;
                    }
                }
                _ => return err("LG3-005", "WEIGHTS_0 componentType must be float/u8/u16"),
            }
            out.push(w);
        }
        Ok(out)
    }
}

// ---------- the loader ----------

/// Load a scene from GLB bytes. Pure; refuses per the crate
/// contract with `LG3-` codes.
pub fn load_glb(bytes: &[u8]) -> Game3dResult<Scene> {
    if bytes.len() > MAX_GLB_BYTES {
        return err("LG3-009", "GLB exceeds the byte limit");
    }
    if bytes.len() < 20 {
        return err("LG3-001", "too short to be a GLB");
    }
    let u32_at = |at: usize| -> u32 { u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) };
    if u32_at(0) != 0x4654_6C67 {
        // 0x46546C67 = "glTF"
        return err("LG3-001", "bad GLB magic");
    }
    if u32_at(4) != 2 {
        return err("LG3-001", "GLB version must be 2");
    }
    if u32_at(8) as usize != bytes.len() {
        return err(
            "LG3-001",
            "GLB length field does not match the input length",
        );
    }
    let json_len = u32_at(12) as usize;
    if u32_at(16) != 0x4E4F_534A {
        return err("LG3-002", "first chunk must be JSON");
    }
    let json_start = 20usize;
    let json_end = json_start
        .checked_add(json_len)
        .filter(|e| *e <= bytes.len())
        .ok_or_else(|| crate::Game3dError::new("LG3-002", "JSON chunk overruns the file"))?;
    let doc: Value = serde_json::from_slice(&bytes[json_start..json_end])
        .map_err(|e| crate::Game3dError::new("LG3-003", format!("GLB JSON does not parse: {e}")))?;
    let mut bin: &[u8] = &[];
    let at = json_end;
    if at < bytes.len() {
        if at + 8 > bytes.len() {
            return err("LG3-002", "truncated chunk header after JSON");
        }
        let blen = u32_at(at) as usize;
        if u32_at(at + 4) != 0x004E_4942 {
            return err("LG3-002", "second chunk must be BIN");
        }
        let bstart = at + 8;
        let bend = bstart
            .checked_add(blen)
            .filter(|e| *e <= bytes.len())
            .ok_or_else(|| crate::Game3dError::new("LG3-002", "BIN chunk overruns the file"))?;
        bin = &bytes[bstart..bend];
    }

    let empty: Vec<Value> = Vec::new();
    let accessors = opt_arr(&doc, "accessors")?.unwrap_or(&empty);
    let views = opt_arr(&doc, "bufferViews")?.unwrap_or(&empty);
    let binr = Bin {
        bytes: bin,
        views,
        accessors,
    };

    // --- meshes ---
    let materials = opt_arr(&doc, "materials")?.unwrap_or(&empty);
    let mut meshes = Vec::new();
    let mut total_vertices: usize = 0;
    if let Some(mesh_arr) = opt_arr(&doc, "meshes")? {
        for m in mesh_arr {
            let mut primitives = Vec::new();
            for p in arr(m, "primitives")? {
                if let Some(mode) = usize_field(p, "mode")?
                    && mode != 4
                {
                    return err("LG3-005", "only TRIANGLES primitives are supported");
                }
                let attrs = field(p, "attributes")?;
                let positions = binr.read_vec3s(req_usize(attrs, "POSITION")?)?;
                total_vertices = total_vertices
                    .checked_add(positions.len())
                    .ok_or_else(|| crate::Game3dError::new("LG3-009", "vertex count overflow"))?;
                if total_vertices > MAX_TOTAL_VERTICES {
                    return err("LG3-009", "total vertex count exceeds the limit");
                }
                let n = positions.len();
                let indices = match usize_field(p, "indices")? {
                    Some(ix) => {
                        let v = binr.read_indices(ix)?;
                        if v.iter().any(|&i| (i as usize) >= n) {
                            return err("LG3-008", "primitive index out of vertex range");
                        }
                        v
                    }
                    None => (0..n as u32).collect(),
                };
                let (joints, weights) = match (
                    usize_field(attrs, "JOINTS_0")?,
                    usize_field(attrs, "WEIGHTS_0")?,
                ) {
                    (Some(j), Some(w)) => {
                        let joints = binr.read_joints(j)?;
                        let weights = binr.read_weights(w)?;
                        if joints.len() != n || weights.len() != n {
                            return err(
                                "LG3-003",
                                "JOINTS_0/WEIGHTS_0 count does not match POSITION",
                            );
                        }
                        (Some(joints), Some(weights))
                    }
                    (None, None) => (None, None),
                    _ => return err("LG3-003", "JOINTS_0 and WEIGHTS_0 must appear together"),
                };
                let mut color = [1.0f64, 1.0, 1.0, 1.0];
                if let Some(mi) = usize_field(p, "material")? {
                    let mat = materials.get(mi).ok_or_else(|| {
                        crate::Game3dError::new(
                            "LG3-008",
                            format!("material index {mi} out of range"),
                        )
                    })?;
                    if let Some(pbr) = mat.get("pbrMetallicRoughness")
                        && let Some(bcf) = pbr.get("baseColorFactor")
                    {
                        let v = num_arr(bcf, 4)?;
                        color = [v[0], v[1], v[2], v[3]];
                    }
                }
                primitives.push(Primitive {
                    positions,
                    indices,
                    joints,
                    weights,
                    color,
                });
            }
            meshes.push(Mesh {
                name: name_of(m),
                primitives,
            });
        }
    }

    // --- nodes ---
    let mut nodes = Vec::new();
    if let Some(node_arr) = opt_arr(&doc, "nodes")? {
        if node_arr.len() > MAX_NODES {
            return err("LG3-009", "node count exceeds the limit");
        }
        for nd in node_arr {
            if nd.get("matrix").is_some() {
                return err(
                    "LG3-007",
                    "node `matrix` is not supported by game3d/1 (TRS only)",
                );
            }
            let translation = match nd.get("translation") {
                Some(v) => {
                    let a = num_arr(v, 3)?;
                    Vec3::new(a[0], a[1], a[2])
                }
                None => Vec3::ZERO,
            };
            let rotation = match nd.get("rotation") {
                Some(v) => {
                    let a = num_arr(v, 4)?;
                    Quat::new(a[0], a[1], a[2], a[3]).normalize()
                }
                None => Quat::IDENTITY,
            };
            let scale = match nd.get("scale") {
                Some(v) => {
                    let a = num_arr(v, 3)?;
                    Vec3::new(a[0], a[1], a[2])
                }
                None => Vec3::ONE,
            };
            if !translation.is_finite() || !rotation.is_finite() || !scale.is_finite() {
                return err("LG3-011", "non-finite node transform");
            }
            let mesh = usize_field(nd, "mesh")?;
            if let Some(mi) = mesh
                && mi >= meshes.len()
            {
                return err("LG3-008", format!("node mesh index {mi} out of range"));
            }
            let skin = usize_field(nd, "skin")?;
            let mut children = Vec::new();
            if let Some(ch) = opt_arr(nd, "children")? {
                for c in ch {
                    let ci = c.as_u64().ok_or_else(|| {
                        crate::Game3dError::new("LG3-003", "child index is not an unsigned integer")
                    })?;
                    children.push(usize::try_from(ci).map_err(|_| {
                        crate::Game3dError::new("LG3-003", "child index too large")
                    })?);
                }
            }
            nodes.push(Node {
                name: name_of(nd),
                translation,
                rotation,
                scale,
                mesh,
                skin,
                children,
            });
        }
    }
    let node_count = nodes.len();
    for nd in &nodes {
        for &c in &nd.children {
            if c >= node_count {
                return err("LG3-008", format!("child node index {c} out of range"));
            }
        }
    }

    // --- skins ---
    let mut skins = Vec::new();
    if let Some(skin_arr) = opt_arr(&doc, "skins")? {
        for sk in skin_arr {
            let mut joints = Vec::new();
            for j in arr(sk, "joints")? {
                let ji = j.as_u64().ok_or_else(|| {
                    crate::Game3dError::new("LG3-003", "skin joint is not an unsigned integer")
                })?;
                let ji = usize::try_from(ji)
                    .map_err(|_| crate::Game3dError::new("LG3-003", "skin joint too large"))?;
                if ji >= node_count {
                    return err("LG3-008", format!("skin joint node {ji} out of range"));
                }
                joints.push(ji);
            }
            let inverse_bind = match usize_field(sk, "inverseBindMatrices")? {
                Some(ix) => {
                    let v = binr.read_mat4s(ix)?;
                    if v.len() != joints.len() {
                        return err(
                            "LG3-003",
                            "inverseBindMatrices count does not match the joint count",
                        );
                    }
                    v
                }
                None => vec![Mat4::IDENTITY; joints.len()],
            };
            skins.push(Skin {
                joints,
                inverse_bind,
            });
        }
    }
    for nd in &nodes {
        if let Some(si) = nd.skin
            && si >= skins.len()
        {
            return err("LG3-008", format!("node skin index {si} out of range"));
        }
    }

    // --- roots ---
    let roots = match opt_arr(&doc, "scenes")? {
        Some(scenes) if !scenes.is_empty() => {
            let which = usize_field(&doc, "scene")?.unwrap_or(0);
            let sc = scenes.get(which).ok_or_else(|| {
                crate::Game3dError::new("LG3-008", format!("scene index {which} out of range"))
            })?;
            let mut r = Vec::new();
            if let Some(ns) = opt_arr(sc, "nodes")? {
                for n in ns {
                    let ni = n.as_u64().ok_or_else(|| {
                        crate::Game3dError::new("LG3-003", "scene node is not an unsigned integer")
                    })?;
                    let ni = usize::try_from(ni)
                        .map_err(|_| crate::Game3dError::new("LG3-003", "scene node too large"))?;
                    if ni >= node_count {
                        return err("LG3-008", format!("scene node {ni} out of range"));
                    }
                    r.push(ni);
                }
            }
            r
        }
        _ => {
            let mut is_child = vec![false; node_count];
            for nd in &nodes {
                for &c in &nd.children {
                    is_child[c] = true;
                }
            }
            (0..node_count).filter(|&i| !is_child[i]).collect()
        }
    };

    // --- animations ---
    let mut animations = Vec::new();
    let mut total_channels: usize = 0;
    if let Some(anim_arr) = opt_arr(&doc, "animations")? {
        if anim_arr.len() > MAX_ANIMATIONS {
            return err("LG3-009", "animation count exceeds the limit");
        }
        for an in anim_arr {
            let samplers = arr(an, "samplers")?;
            let mut channels = Vec::new();
            let mut duration = 0.0f64;
            for ch in arr(an, "channels")? {
                total_channels += 1;
                if total_channels > MAX_CHANNELS {
                    return err("LG3-009", "channel count exceeds the limit");
                }
                let sampler_idx = req_usize(ch, "sampler")?;
                let sampler = samplers.get(sampler_idx).ok_or_else(|| {
                    crate::Game3dError::new(
                        "LG3-008",
                        format!("sampler index {sampler_idx} out of range"),
                    )
                })?;
                let target = field(ch, "target")?;
                let node = req_usize(target, "node")?;
                if node >= node_count {
                    return err("LG3-008", format!("channel node {node} out of range"));
                }
                let path = match field(target, "path")?.as_str() {
                    Some("translation") => Path::Translation,
                    Some("rotation") => Path::Rotation,
                    Some("scale") => Path::Scale,
                    Some("weights") => {
                        return err(
                            "LG3-012",
                            "animation of morph weights is not supported by game3d/1",
                        );
                    }
                    _ => return err("LG3-003", "channel target path is not a known value"),
                };
                let interp = match sampler.get("interpolation").and_then(Value::as_str) {
                    None | Some("LINEAR") => Interp::Linear,
                    Some("STEP") => Interp::Step,
                    Some("CUBICSPLINE") => Interp::CubicSpline,
                    Some(other) => {
                        return err("LG3-005", format!("unsupported interpolation {other}"));
                    }
                };
                let times = binr.read_scalars(req_usize(sampler, "input")?)?;
                if times.is_empty() || times.len() > MAX_KEYFRAMES {
                    return err(
                        "LG3-010",
                        "sampler keyframe count is empty or over the limit",
                    );
                }
                for w in times.windows(2) {
                    if w[1].partial_cmp(&w[0]) != Some(std::cmp::Ordering::Greater) {
                        return err("LG3-010", "sampler times are not strictly increasing");
                    }
                }
                duration = duration.max(times[times.len() - 1]);
                let out_idx = req_usize(sampler, "output")?;
                let per = if interp == Interp::CubicSpline { 3 } else { 1 };
                let values = match path {
                    Path::Translation | Path::Scale => {
                        let raw = binr.read_vec3s(out_idx)?;
                        if raw.len() != times.len() * per {
                            return err("LG3-010", "sampler output count does not match its times");
                        }
                        Values::Vec3(raw)
                    }
                    Path::Rotation => {
                        let raw = binr.read_vec4s(out_idx)?;
                        if raw.len() != times.len() * per {
                            return err("LG3-010", "sampler output count does not match its times");
                        }
                        Values::Quat(
                            raw.iter()
                                .map(|q| Quat::new(q[0], q[1], q[2], q[3]).normalize())
                                .collect(),
                        )
                    }
                };
                channels.push(Channel {
                    node,
                    path,
                    interp,
                    times,
                    values,
                });
            }
            animations.push(Animation {
                name: name_of(an),
                channels,
                duration,
            });
        }
    }

    Ok(Scene {
        nodes,
        roots,
        meshes,
        skins,
        animations,
    })
}
