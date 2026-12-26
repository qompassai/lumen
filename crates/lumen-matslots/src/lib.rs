//! lumen-matslots — semantic material slots + baked Color-ID mask for
//! exported GLB assets (clean-room, lumen tree, 2026-12-25).
//!
//! Contract:
//! * A GLB whose materials are named `mat_*` exposes those materials as
//!   named material slots. An explicit assignment API can name slots for
//!   materials that do not follow the convention.
//! * [`bake`] rasterizes every slot primitive's triangles in UV space
//!   into an RGBA Color-ID mask, embeds the mask in the GLB as a PNG
//!   image + texture, and writes the slot table into the GLB's root
//!   `extras` under the key `lumen_matslots` (encoding below).
//! * [`recolor`] takes a GLB + a slot→colour map and emits a NEW GLB:
//!   base-colour texture texels are multiply-tinted only where the mask
//!   carries that slot's ID colour. The input bytes are never mutated.
//!   A slotted material with no base-colour texture gets its
//!   `baseColorFactor` tinted instead, and the report says so.
//! * [`TintLookup`] + [`tint_pixel`] are the in-engine contract: the
//!   slot table + mask are the only data a renderer needs for
//!   one-draw-call part tinting, and `tint_pixel` is the CPU reference
//!   for the tint math a shader mirrors.
//!
//! Slot-table encoding (root `extras.lumen_matslots`, JSON):
//! `{ "version": 1, "mask_texture": <texture index>,
//!    "mask_image": <image index>, "mask_width": W, "mask_height": H,
//!    "slots": [ { "name": "mat_*", "material": <material index>,
//!                 "id": [r, g, b, a] }, ... ] }`
//! ID colours are assigned by slot ordinal: ordinal+1 packed little
//! endian into (r, g, b) with a = 255, so IDs are unique for up to
//! 2^24-1 slots by construction. Mask background is [0, 0, 0, 0]
//! (no slot). All failures are named [`MatError`]s; nothing panics on
//! malformed input.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// Key under root `extras` carrying the slot table.
pub const EXTRAS_KEY: &str = "lumen_matslots";
/// Slot-table format version written by [`bake`].
pub const TABLE_VERSION: u32 = 1;
/// Default mask edge length in texels.
pub const DEFAULT_MASK_SIZE: u32 = 256;
/// Mask background: no slot.
pub const NO_SLOT: [u8; 4] = [0, 0, 0, 0];

/// Every failure this crate reports. Fail-closed: malformed assets,
/// unknown slots and mask/slot mismatches are named errors, never
/// panics and never silent partial output.
#[derive(Debug)]
pub enum MatError {
    /// The bytes are not a well-formed GLB / glTF document.
    MalformedGlb(String),
    /// The GLB carries no `lumen_matslots` slot table (run bake first).
    MissingSlotTable,
    /// No `mat_*` materials and no explicit assignments were given.
    NoSlots,
    /// A slot name does not start with `mat_`.
    InvalidSlotName(String),
    /// The recolor map names a slot the asset does not expose.
    UnknownSlot(String),
    /// The mask and the slot table disagree (unknown ID colour in the
    /// mask, bad material index, mask size mismatch, ...).
    MaskSlotMismatch(String),
    /// A construct this crate deliberately does not handle (external
    /// image URI, non-PNG image, strided/unsupported accessor, ...).
    Unsupported(String),
    /// PNG decode/encode failed.
    Image(String),
    /// JSON (de)serialization failed.
    Json(serde_json::Error),
}

impl fmt::Display for MatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MatError::MalformedGlb(m) => write!(f, "malformed GLB: {m}"),
            MatError::MissingSlotTable => {
                write!(
                    f,
                    "missing slot table: GLB has no lumen_matslots extras (bake first)"
                )
            }
            MatError::NoSlots => write!(f, "no slots: no mat_* materials and no assignments"),
            MatError::InvalidSlotName(n) => {
                write!(f, "invalid slot name {n:?}: must start with mat_")
            }
            MatError::UnknownSlot(n) => write!(f, "unknown slot {n:?} in recolor map"),
            MatError::MaskSlotMismatch(m) => write!(f, "mask/slot mismatch: {m}"),
            MatError::Unsupported(m) => write!(f, "unsupported: {m}"),
            MatError::Image(m) => write!(f, "image error: {m}"),
            MatError::Json(e) => write!(f, "json error: {e}"),
        }
    }
}

impl std::error::Error for MatError {}

impl From<serde_json::Error> for MatError {
    fn from(e: serde_json::Error) -> Self {
        MatError::Json(e)
    }
}

pub type Result<T> = std::result::Result<T, MatError>;

fn malformed(msg: impl Into<String>) -> MatError {
    MatError::MalformedGlb(msg.into())
}

/// One named material slot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Slot {
    /// Slot name; always starts with `mat_`.
    pub name: String,
    /// Index into the GLB's `materials` array.
    pub material: usize,
    /// This slot's Color-ID in the mask, RGBA.
    pub id: [u8; 4],
}

/// The slot table baked into a GLB's root extras.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotTable {
    pub version: u32,
    /// Index into `textures` of the mask texture.
    pub mask_texture: usize,
    /// Index into `images` of the mask image.
    pub mask_image: usize,
    pub mask_width: u32,
    pub mask_height: u32,
    pub slots: Vec<Slot>,
}

impl SlotTable {
    /// The slot with this ID colour, if any.
    pub fn slot_by_id(&self, id: [u8; 4]) -> Option<&Slot> {
        self.slots.iter().find(|s| s.id == id)
    }
    /// The slot with this name, if any.
    pub fn slot_by_name(&self, name: &str) -> Option<&Slot> {
        self.slots.iter().find(|s| s.name == name)
    }
}

/// ID colour for a slot ordinal: ordinal+1 packed LE into (r, g, b).
fn id_for_ordinal(ordinal: usize) -> [u8; 4] {
    let v = (ordinal + 1) as u32;
    [
        (v & 0xff) as u8,
        ((v >> 8) & 0xff) as u8,
        ((v >> 16) & 0xff) as u8,
        255,
    ]
}

/// The tint math, as a pure function: per-channel multiply,
/// `out = round(base * tint / 255)`, alpha unchanged. This is the CPU
/// reference for the shader-side tint in the in-engine contract.
pub fn tint_pixel(base: [u8; 4], tint: [u8; 3]) -> [u8; 4] {
    let mul = |b: u8, t: u8| -> u8 { ((u32::from(b) * u32::from(t) + 127) / 255) as u8 };
    [
        mul(base[0], tint[0]),
        mul(base[1], tint[1]),
        mul(base[2], tint[2]),
        base[3],
    ]
}

// ---------------------------------------------------------------- GLB

const GLB_MAGIC: u32 = 0x4654_6c67; // "glTF"
const CHUNK_JSON: u32 = 0x4e4f_534a; // "JSON"
const CHUNK_BIN: u32 = 0x004e_4942; // "BIN\0"

/// A parsed GLB: the JSON document plus the binary chunk. Unknown
/// chunks are dropped on serialize (documented; the JSON and BIN
/// chunks are the whole contract this crate touches).
#[derive(Debug, Clone)]
pub struct Glb {
    pub json: serde_json::Value,
    pub bin: Vec<u8>,
}

impl Glb {
    pub fn parse(bytes: &[u8]) -> Result<Glb> {
        if bytes.len() < 12 {
            return Err(malformed("shorter than the 12-byte GLB header"));
        }
        let u32le = |o: usize| -> u32 {
            u32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]])
        };
        if u32le(0) != GLB_MAGIC {
            return Err(malformed("bad magic (not a GLB)"));
        }
        if u32le(4) != 2 {
            return Err(malformed("GLB version is not 2"));
        }
        if (u32le(8) as usize) < bytes.len() {
            // Tolerate trailing bytes; the declared length bounds chunks.
        }
        let total = (u32le(8) as usize).min(bytes.len());
        let mut json: Option<serde_json::Value> = None;
        let mut bin: Vec<u8> = Vec::new();
        let mut off = 12usize;
        while off + 8 <= total {
            let len = u32le(off) as usize;
            let kind = u32le(off + 4);
            let start = off + 8;
            if start + len > total {
                return Err(malformed("chunk overruns the GLB length"));
            }
            match kind {
                CHUNK_JSON => {
                    if json.is_some() {
                        return Err(malformed("duplicate JSON chunk"));
                    }
                    json = Some(serde_json::from_slice(&bytes[start..start + len])?);
                }
                CHUNK_BIN => bin = bytes[start..start + len].to_vec(),
                _ => {} // unknown chunk: skipped, dropped on serialize
            }
            off = start + len;
        }
        let json = json.ok_or_else(|| malformed("no JSON chunk"))?;
        if !json.is_object() {
            return Err(malformed("JSON chunk is not an object"));
        }
        Ok(Glb { json, bin })
    }

    pub fn serialize(&self) -> Result<Vec<u8>> {
        let mut json_bytes = serde_json::to_vec(&self.json)?;
        while !json_bytes.len().is_multiple_of(4) {
            json_bytes.push(b' ');
        }
        let mut bin = self.bin.clone();
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let total = 12 + 8 + json_bytes.len() + if bin.is_empty() { 0 } else { 8 + bin.len() };
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(&GLB_MAGIC.to_le_bytes());
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&(total as u32).to_le_bytes());
        out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&CHUNK_JSON.to_le_bytes());
        out.extend_from_slice(&json_bytes);
        if !bin.is_empty() {
            out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
            out.extend_from_slice(&CHUNK_BIN.to_le_bytes());
            out.extend_from_slice(&bin);
        }
        Ok(out)
    }

    fn array<'a>(&'a self, key: &str) -> &'a [serde_json::Value] {
        self.json
            .get(key)
            .and_then(|v| v.as_array())
            .map_or(&[], |a| a)
    }

    /// Raw bytes of an embedded image (bufferView-backed only).
    pub fn image_bytes(&self, image_index: usize) -> Result<Vec<u8>> {
        let img = self
            .array("images")
            .get(image_index)
            .ok_or_else(|| malformed(format!("image index {image_index} out of range")))?;
        if img.get("uri").is_some() {
            return Err(MatError::Unsupported(format!(
                "image {image_index} is an external URI; only embedded images are supported"
            )));
        }
        let view = img
            .get("bufferView")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| malformed(format!("image {image_index} has no bufferView")))?
            as usize;
        self.buffer_view_bytes(view)
    }

    /// Raw bytes covered by a bufferView of buffer 0.
    pub fn buffer_view_bytes(&self, view_index: usize) -> Result<Vec<u8>> {
        let view = self
            .array("bufferViews")
            .get(view_index)
            .ok_or_else(|| malformed(format!("bufferView index {view_index} out of range")))?;
        if view.get("buffer").and_then(|v| v.as_u64()).unwrap_or(0) != 0 {
            return Err(MatError::Unsupported(
                "bufferView on a non-zero buffer".into(),
            ));
        }
        let offset = view.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        let length = view
            .get("byteLength")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| malformed(format!("bufferView {view_index} has no byteLength")))?
            as usize;
        self.bin
            .get(offset..offset + length)
            .map(|s| s.to_vec())
            .ok_or_else(|| malformed(format!("bufferView {view_index} overruns the BIN chunk")))
    }
}

/// Rebuild the BIN chunk from per-view data, remapping every
/// bufferView's offset/length and `buffers[0].byteLength`. Other
/// bufferView fields (target, byteStride, ...) are preserved.
fn rebuild_bin(glb: &mut Glb, mut views_data: Vec<Vec<u8>>) -> Result<()> {
    let old_views = glb.array("bufferViews").to_vec();
    if old_views.len() != views_data.len() {
        return Err(malformed("bufferView count changed during rebuild"));
    }
    let mut new_bin: Vec<u8> = Vec::new();
    let mut new_views = Vec::with_capacity(old_views.len());
    for (mut view, data) in old_views.into_iter().zip(views_data.iter_mut()) {
        while !new_bin.len().is_multiple_of(4) {
            new_bin.push(0);
        }
        let offset = new_bin.len();
        let length = data.len();
        new_bin.append(data);
        let obj = view
            .as_object_mut()
            .ok_or_else(|| malformed("bufferView is not an object"))?;
        obj.insert("byteOffset".into(), offset.into());
        obj.insert("byteLength".into(), length.into());
        new_views.push(view);
    }
    glb.json["bufferViews"] = new_views.into();
    if let Some(first) = glb
        .json
        .get_mut("buffers")
        .and_then(|b| b.as_array_mut())
        .and_then(|buffers| buffers.first_mut())
        .and_then(|b| b.as_object_mut())
    {
        first.insert("byteLength".into(), new_bin.len().into());
    }
    glb.bin = new_bin;
    Ok(())
}

/// All bufferView payloads, in order.
fn all_view_data(glb: &Glb) -> Result<Vec<Vec<u8>>> {
    (0..glb.array("bufferViews").len())
        .map(|i| glb.buffer_view_bytes(i))
        .collect()
}

/// Replace one embedded image's bytes (BIN rebuilt, offsets remapped).
fn replace_image(glb: &mut Glb, image_index: usize, data: Vec<u8>) -> Result<()> {
    let view = glb
        .array("images")
        .get(image_index)
        .and_then(|i| i.get("bufferView"))
        .and_then(|v| v.as_u64())
        .ok_or_else(|| malformed(format!("image {image_index} has no bufferView")))?
        as usize;
    let mut views = all_view_data(glb)?;
    *views
        .get_mut(view)
        .ok_or_else(|| malformed("image bufferView out of range"))? = data;
    rebuild_bin(glb, views)
}

/// Append a new embedded image + texture in one consistent pass:
/// the placeholder view object is added first so the BIN rebuild's
/// view count agrees, then offsets are remapped over the full data.
/// Returns (image index, texture index).
fn append_image_texture(glb: &mut Glb, png: Vec<u8>, name: &str) -> Result<(usize, usize)> {
    let mut views = all_view_data(glb)?;
    views.push(png);
    let view_index = views.len() - 1;
    let mut views_json = glb.array("bufferViews").to_vec();
    views_json.push(serde_json::json!({
        "buffer": 0, "byteOffset": 0, "byteLength": 0, "name": name
    }));
    glb.json["bufferViews"] = views_json.into();
    if glb.json.get("buffers").is_none() {
        glb.json["buffers"] = serde_json::json!([{ "byteLength": 0 }]);
    }
    rebuild_bin(glb, views)?;
    let mut images = glb.array("images").to_vec();
    let image_index = images.len();
    images.push(serde_json::json!({
        "bufferView": view_index, "mimeType": "image/png", "name": name
    }));
    glb.json["images"] = images.into();
    let mut textures = glb.array("textures").to_vec();
    let texture_index = textures.len();
    textures.push(serde_json::json!({ "source": image_index, "name": name }));
    glb.json["textures"] = textures.into();
    Ok((image_index, texture_index))
}

// ---------------------------------------------------------- accessors

/// Raw element bytes of an accessor, honouring bufferView byteStride.
fn accessor_elements(glb: &Glb, accessor_index: usize) -> Result<(Vec<Vec<u8>>, u32, String)> {
    let acc = glb
        .array("accessors")
        .get(accessor_index)
        .ok_or_else(|| malformed(format!("accessor index {accessor_index} out of range")))?;
    let component_type = acc
        .get("componentType")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| malformed("accessor has no componentType"))? as u32;
    let count = acc
        .get("count")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| malformed("accessor has no count"))? as usize;
    let ty = acc
        .get("type")
        .and_then(|v| v.as_str())
        .ok_or_else(|| malformed("accessor has no type"))?
        .to_string();
    let comp_size = match component_type {
        5120 | 5121 => 1,
        5122 | 5123 => 2,
        5125 | 5126 => 4,
        other => {
            return Err(MatError::Unsupported(format!(
                "accessor componentType {other}"
            )));
        }
    };
    let ncomp = match ty.as_str() {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" => 4,
        other => return Err(MatError::Unsupported(format!("accessor type {other}"))),
    };
    let elem_size = comp_size * ncomp;
    let view_index = acc
        .get("bufferView")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| {
            MatError::Unsupported("accessor without bufferView (sparse/zero-filled)".into())
        })? as usize;
    let view = glb
        .array("bufferViews")
        .get(view_index)
        .ok_or_else(|| malformed("accessor bufferView out of range"))?;
    let stride = view
        .get("byteStride")
        .and_then(|v| v.as_u64())
        .map_or(elem_size, |s| s as usize);
    if stride < elem_size {
        return Err(malformed(
            "bufferView byteStride smaller than the element size",
        ));
    }
    let view_offset = view.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
    let acc_offset = acc.get("byteOffset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
    let base = view_offset + acc_offset;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let start = base + i * stride;
        let elem = glb
            .bin
            .get(start..start + elem_size)
            .ok_or_else(|| malformed("accessor overruns the BIN chunk"))?;
        out.push(elem.to_vec());
    }
    Ok((out, component_type, ty))
}

fn read_indices(glb: &Glb, accessor_index: usize) -> Result<Vec<u32>> {
    let (elems, ct, ty) = accessor_elements(glb, accessor_index)?;
    if ty != "SCALAR" {
        return Err(MatError::Unsupported(format!("index accessor type {ty}")));
    }
    elems
        .iter()
        .map(|e| match ct {
            5121 => Ok(u32::from(e[0])),
            5123 => Ok(u32::from(u16::from_le_bytes([e[0], e[1]]))),
            5125 => Ok(u32::from_le_bytes([e[0], e[1], e[2], e[3]])),
            other => Err(MatError::Unsupported(format!(
                "index componentType {other}"
            ))),
        })
        .collect()
}

fn read_uvs(glb: &Glb, accessor_index: usize) -> Result<Vec<[f32; 2]>> {
    let (elems, ct, ty) = accessor_elements(glb, accessor_index)?;
    if ty != "VEC2" {
        return Err(MatError::Unsupported(format!(
            "TEXCOORD_0 accessor type {ty}"
        )));
    }
    let one = |e: &[u8], i: usize| -> Result<f32> {
        Ok(match ct {
            5126 => f32::from_le_bytes([e[i * 4], e[i * 4 + 1], e[i * 4 + 2], e[i * 4 + 3]]),
            5121 => f32::from(e[i]) / 255.0,
            5123 => {
                let v = u16::from_le_bytes([e[i * 2], e[i * 2 + 1]]);
                f32::from(v) / 65535.0
            }
            other => {
                return Err(MatError::Unsupported(format!(
                    "TEXCOORD_0 componentType {other}"
                )));
            }
        })
    };
    elems.iter().map(|e| Ok([one(e, 0)?, one(e, 1)?])).collect()
}

// --------------------------------------------------------------- bake

/// Derive slot assignments from material names: every material named
/// `mat_*` becomes a slot. Returns (material index, slot name) pairs
/// in material order.
pub fn derive_assignments(glb: &Glb) -> Vec<(usize, String)> {
    glb.array("materials")
        .iter()
        .enumerate()
        .filter_map(|(i, m)| {
            let name = m.get("name").and_then(|n| n.as_str())?;
            name.starts_with("mat_").then(|| (i, name.to_string()))
        })
        .collect()
}

/// Bake with the default mask size; slots derived from `mat_*` names.
pub fn bake(glb_bytes: &[u8]) -> Result<(Vec<u8>, SlotTable)> {
    bake_with_options(glb_bytes, None, DEFAULT_MASK_SIZE)
}

/// Bake the Color-ID mask + slot table into a GLB.
///
/// `assignments` overrides name derivation: (material index, slot
/// name) pairs; names must start with `mat_` and be unique, as must
/// material indices. The mask is rasterized in UV space from each
/// slotted primitive's indexed triangles (`TEXCOORD_0`); a slotted
/// primitive without indices or UVs fails closed.
pub fn bake_with_options(
    glb_bytes: &[u8],
    assignments: Option<&[(usize, String)]>,
    mask_size: u32,
) -> Result<(Vec<u8>, SlotTable)> {
    if mask_size == 0 || mask_size > 8192 {
        return Err(MatError::Unsupported(format!(
            "mask size {mask_size} out of range 1..=8192"
        )));
    }
    let mut glb = Glb::parse(glb_bytes)?;
    let derived;
    let assignments: &[(usize, String)] = match assignments {
        Some(a) => a,
        None => {
            derived = derive_assignments(&glb);
            &derived
        }
    };
    if assignments.is_empty() {
        return Err(MatError::NoSlots);
    }
    let materials_len = glb.array("materials").len();
    let mut slots: Vec<Slot> = Vec::with_capacity(assignments.len());
    for (ordinal, (material, name)) in assignments.iter().enumerate() {
        if !name.starts_with("mat_") {
            return Err(MatError::InvalidSlotName(name.clone()));
        }
        if *material >= materials_len {
            return Err(malformed(format!(
                "assignment for slot {name} names material {material}, out of range"
            )));
        }
        if slots
            .iter()
            .any(|s: &Slot| s.name == *name || s.material == *material)
        {
            return Err(malformed(format!(
                "duplicate slot name or material in assignments: {name}"
            )));
        }
        slots.push(Slot {
            name: name.clone(),
            material: *material,
            id: id_for_ordinal(ordinal),
        });
    }
    let slot_of_material: BTreeMap<usize, [u8; 4]> =
        slots.iter().map(|s| (s.material, s.id)).collect();

    // Rasterize in UV space. Later primitives paint over earlier
    // ones; iteration order (mesh, primitive, triangle) is the
    // document order, so the mask is deterministic.
    let (w, h) = (mask_size as usize, mask_size as usize);
    let mut mask = vec![0u8; w * h * 4];
    for mesh in glb.array("meshes").to_vec().iter() {
        let primitives = mesh
            .get("primitives")
            .and_then(|p| p.as_array())
            .cloned()
            .unwrap_or_default();
        for prim in &primitives {
            let Some(material) = prim.get("material").and_then(|m| m.as_u64()) else {
                continue;
            };
            let Some(&id) = slot_of_material.get(&(material as usize)) else {
                continue;
            };
            let indices_acc = prim
                .get("indices")
                .and_then(|v| v.as_u64())
                .ok_or_else(|| {
                    MatError::Unsupported(format!(
                        "slotted primitive (material {material}) has no indices; bake needs indexed triangles"
                    ))
                })? as usize;
            let uv_acc = prim
                .get("attributes")
                .and_then(|a| a.get("TEXCOORD_0"))
                .and_then(|v| v.as_u64())
                .ok_or_else(|| {
                    MatError::Unsupported(format!(
                        "slotted primitive (material {material}) has no TEXCOORD_0; bake needs UVs"
                    ))
                })? as usize;
            let indices = read_indices(&glb, indices_acc)?;
            let uvs = read_uvs(&glb, uv_acc)?;
            for tri in indices.as_chunks::<3>().0 {
                let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
                let (ua, ub, uc) = (
                    *uvs.get(a)
                        .ok_or_else(|| malformed("index overruns TEXCOORD_0"))?,
                    *uvs.get(b)
                        .ok_or_else(|| malformed("index overruns TEXCOORD_0"))?,
                    *uvs.get(c)
                        .ok_or_else(|| malformed("index overruns TEXCOORD_0"))?,
                );
                rasterize(&mut mask, w, h, ua, ub, uc, id);
            }
        }
    }

    let mask_img = image::RgbaImage::from_raw(mask_size, mask_size, mask)
        .ok_or_else(|| MatError::Image("mask buffer size mismatch".into()))?;
    let mut png: Vec<u8> = Vec::new();
    image::DynamicImage::ImageRgba8(mask_img)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .map_err(|e| MatError::Image(e.to_string()))?;

    let (mask_image, mask_texture) = append_image_texture(&mut glb, png, "lumen_matslots_id_mask")?;
    let table = SlotTable {
        version: TABLE_VERSION,
        mask_texture,
        mask_image,
        mask_width: mask_size,
        mask_height: mask_size,
        slots,
    };
    let root = glb
        .json
        .as_object_mut()
        .ok_or_else(|| malformed("JSON root is not an object"))?;
    let extras = root
        .entry("extras")
        .or_insert_with(|| serde_json::json!({}));
    let extras = extras
        .as_object_mut()
        .ok_or_else(|| malformed("root extras is not an object"))?;
    extras.insert(EXTRAS_KEY.into(), serde_json::to_value(&table)?);
    let bytes = glb.serialize()?;
    Ok((bytes, table))
}

/// Fill one UV triangle in the mask (pixel centres, barycentric).
fn rasterize(
    mask: &mut [u8],
    w: usize,
    h: usize,
    a: [f32; 2],
    b: [f32; 2],
    c: [f32; 2],
    id: [u8; 4],
) {
    let px = |uv: [f32; 2]| [uv[0] * w as f32, uv[1] * h as f32];
    let (a, b, c) = (px(a), px(b), px(c));
    let denom = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
    if denom.abs() < f32::EPSILON {
        return; // degenerate in UV space: paints nothing
    }
    let min_x = a[0].min(b[0]).min(c[0]).floor().max(0.0) as usize;
    let min_y = a[1].min(b[1]).min(c[1]).floor().max(0.0) as usize;
    let max_x = ((a[0].max(b[0]).max(c[0]).ceil() as i64).clamp(0, w as i64 - 1)) as usize;
    let max_y = ((a[1].max(b[1]).max(c[1]).ceil() as i64).clamp(0, h as i64 - 1)) as usize;
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let p = [x as f32 + 0.5, y as f32 + 0.5];
            let w0 = ((b[1] - c[1]) * (p[0] - c[0]) + (c[0] - b[0]) * (p[1] - c[1])) / denom;
            let w1 = ((c[1] - a[1]) * (p[0] - c[0]) + (a[0] - c[0]) * (p[1] - c[1])) / denom;
            let w2 = 1.0 - w0 - w1;
            if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                let i = (y * w + x) * 4;
                mask[i..i + 4].copy_from_slice(&id);
            }
        }
    }
}

// ------------------------------------------------------------ recolor

/// Read the slot table baked into a GLB.
pub fn read_slot_table(glb_bytes: &[u8]) -> Result<SlotTable> {
    let glb = Glb::parse(glb_bytes)?;
    read_slot_table_of(&glb)
}

fn read_slot_table_of(glb: &Glb) -> Result<SlotTable> {
    let raw = glb
        .json
        .get("extras")
        .and_then(|e| e.get(EXTRAS_KEY))
        .ok_or(MatError::MissingSlotTable)?;
    let table: SlotTable = serde_json::from_value(raw.clone())?;
    if table.version != TABLE_VERSION {
        return Err(MatError::Unsupported(format!(
            "slot table version {} (this crate writes {TABLE_VERSION})",
            table.version
        )));
    }
    Ok(table)
}

/// Decode an embedded PNG image to RGBA8.
fn decode_png(bytes: &[u8], what: &str) -> Result<image::RgbaImage> {
    image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .map(|d| d.to_rgba8())
        .map_err(|e| MatError::Image(format!("{what}: {e}")))
}

fn encode_png(img: &image::RgbaImage) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    image::DynamicImage::ImageRgba8(img.clone())
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .map_err(|e| MatError::Image(e.to_string()))?;
    Ok(out)
}

/// What a recolor did, per slot.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecolorReport {
    /// Texels tinted per slot name (base-colour texture path).
    pub texels_changed: BTreeMap<String, usize>,
    /// Slots tinted through their base-colour texture.
    pub texture_tinted: Vec<String>,
    /// Slots with no base-colour texture: `baseColorFactor` tinted.
    pub factor_tinted: Vec<String>,
}

/// Validate the mask against the slot table: size must match and
/// every non-background texel must carry a known slot ID.
fn validate_mask(table: &SlotTable, mask: &image::RgbaImage) -> Result<()> {
    if mask.width() != table.mask_width || mask.height() != table.mask_height {
        return Err(MatError::MaskSlotMismatch(format!(
            "mask is {}x{} but the slot table says {}x{}",
            mask.width(),
            mask.height(),
            table.mask_width,
            table.mask_height
        )));
    }
    for (x, y, p) in mask.enumerate_pixels() {
        if p.0 != NO_SLOT && table.slot_by_id(p.0).is_none() {
            return Err(MatError::MaskSlotMismatch(format!(
                "mask texel ({x},{y}) carries ID {:?} with no matching slot",
                p.0
            )));
        }
    }
    Ok(())
}

/// Recolor a baked GLB: `map` is slot name → RGB tint. Emits a new
/// GLB; the input bytes are untouched. Fails closed on an unknown
/// slot name, a missing slot table, or a mask/slot mismatch.
pub fn recolor(
    glb_bytes: &[u8],
    map: &BTreeMap<String, [u8; 3]>,
) -> Result<(Vec<u8>, RecolorReport)> {
    if map.is_empty() {
        return Err(MatError::Unsupported(
            "recolor map is empty; nothing to do is a caller error, not a silent copy".into(),
        ));
    }
    let mut glb = Glb::parse(glb_bytes)?;
    let table = read_slot_table_of(&glb)?;
    for name in map.keys() {
        if table.slot_by_name(name).is_none() {
            return Err(MatError::UnknownSlot(name.clone()));
        }
    }
    let materials_len = glb.array("materials").len();
    for slot in &table.slots {
        if slot.material >= materials_len {
            return Err(MatError::MaskSlotMismatch(format!(
                "slot {} names material {}, out of range",
                slot.name, slot.material
            )));
        }
    }
    let mask = decode_png(&glb.image_bytes(table.mask_image)?, "ID mask")?;
    validate_mask(&table, &mask)?;

    let mut report = RecolorReport::default();
    // Group by base-colour image so a texture shared by several
    // slotted materials is decoded and tinted exactly once.
    let mut by_image: BTreeMap<usize, Vec<(&Slot, [u8; 3])>> = BTreeMap::new();
    let mut factor_slots: Vec<(&Slot, [u8; 3])> = Vec::new();
    for (name, tint) in map {
        let slot = table.slot_by_name(name).expect("validated above");
        let material = glb.array("materials")[slot.material].clone();
        let image_index = material
            .get("pbrMetallicRoughness")
            .and_then(|p| p.get("baseColorTexture"))
            .and_then(|t| t.get("index"))
            .and_then(|i| i.as_u64())
            .and_then(|tex| {
                glb.array("textures")
                    .get(tex as usize)
                    .and_then(|t| t.get("source"))
                    .and_then(|s| s.as_u64())
                    .map(|s| s as usize)
            });
        match image_index {
            Some(img) => by_image.entry(img).or_default().push((slot, *tint)),
            None => factor_slots.push((slot, *tint)),
        }
    }
    for (image_index, jobs) in by_image {
        let mut img = decode_png(&glb.image_bytes(image_index)?, "base-colour texture")?;
        let (iw, ih) = (img.width(), img.height());
        for job_slot in &jobs {
            report.texels_changed.insert(job_slot.0.name.clone(), 0);
        }
        for y in 0..ih {
            for x in 0..iw {
                // Mask and base texture share UV space; sample the
                // mask at the proportionally scaled texel (nearest).
                let mx = (u64::from(x) * u64::from(table.mask_width) / u64::from(iw)) as u32;
                let my = (u64::from(y) * u64::from(table.mask_height) / u64::from(ih)) as u32;
                let id = mask.get_pixel(mx, my).0;
                if let Some((slot, tint)) = jobs.iter().find(|(s, _)| s.id == id) {
                    let p = img.get_pixel_mut(x, y);
                    *p = image::Rgba(tint_pixel(p.0, *tint));
                    *report
                        .texels_changed
                        .get_mut(&slot.name)
                        .expect("inserted above") += 1;
                }
            }
        }
        for (slot, _) in &jobs {
            report.texture_tinted.push(slot.name.clone());
        }
        replace_image(&mut glb, image_index, encode_png(&img)?)?;
    }
    if !factor_slots.is_empty() {
        let mut materials = glb.array("materials").to_vec();
        for (slot, tint) in &factor_slots {
            let material = &mut materials[slot.material];
            let obj = material
                .as_object_mut()
                .ok_or_else(|| malformed("material is not an object"))?;
            let pbr = obj
                .entry("pbrMetallicRoughness")
                .or_insert_with(|| serde_json::json!({}));
            let pbr = pbr
                .as_object_mut()
                .ok_or_else(|| malformed("pbrMetallicRoughness is not an object"))?;
            let alpha = pbr
                .get("baseColorFactor")
                .and_then(|f| f.as_array())
                .and_then(|a| a.get(3))
                .and_then(|a| a.as_f64())
                .unwrap_or(1.0);
            pbr.insert(
                "baseColorFactor".into(),
                serde_json::json!([
                    f64::from(tint[0]) / 255.0,
                    f64::from(tint[1]) / 255.0,
                    f64::from(tint[2]) / 255.0,
                    alpha
                ]),
            );
            report.factor_tinted.push(slot.name.clone());
        }
        glb.json["materials"] = materials.into();
    }
    report.texture_tinted.sort();
    report.factor_tinted.sort();
    Ok((glb.serialize()?, report))
}

// ------------------------------------------------------ tint contract

/// The in-engine tint contract data: a slot table plus the decoded
/// mask. A renderer uploads the mask as a texture, keeps the slot
/// table as uniforms/SSBO, and tints in one draw call by looking the
/// mask texel's ID up in the table — the same lookup implemented here
/// as the CPU reference.
#[derive(Debug, Clone)]
pub struct TintLookup {
    pub table: SlotTable,
    mask: Vec<[u8; 4]>,
}

impl TintLookup {
    /// Build from a baked GLB (validates mask against table).
    pub fn from_glb(glb_bytes: &[u8]) -> Result<TintLookup> {
        let glb = Glb::parse(glb_bytes)?;
        let table = read_slot_table_of(&glb)?;
        let mask_img = decode_png(&glb.image_bytes(table.mask_image)?, "ID mask")?;
        validate_mask(&table, &mask_img)?;
        let mask = mask_img.pixels().map(|p| p.0).collect::<Vec<[u8; 4]>>();
        Ok(TintLookup { table, mask })
    }

    /// The slot covering UV (u, v), if any (nearest texel).
    pub fn slot_at_uv(&self, u: f32, v: f32) -> Option<&Slot> {
        if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
            return None;
        }
        let x = (u * self.table.mask_width as f32) as usize;
        let y = (v * self.table.mask_height as f32) as usize;
        let id = self.mask.get(y * self.table.mask_width as usize + x)?;
        if *id == NO_SLOT {
            return None;
        }
        self.table.slot_by_id(*id)
    }

    /// Reference tint: tint `base` by the colour mapped to the slot
    /// at (u, v); returns `base` unchanged where no slot covers the
    /// UV or the slot has no entry in `map`.
    pub fn tint_at(
        &self,
        base: [u8; 4],
        u: f32,
        v: f32,
        map: &BTreeMap<String, [u8; 3]>,
    ) -> [u8; 4] {
        match self.slot_at_uv(u, v).and_then(|s| map.get(&s.name)) {
            Some(tint) => tint_pixel(base, *tint),
            None => base,
        }
    }
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tint_math_multiplies_and_keeps_alpha() {
        assert_eq!(
            tint_pixel([200, 180, 160, 77], [255, 0, 0]),
            [200, 0, 0, 77]
        );
        assert_eq!(
            tint_pixel([255, 255, 255, 255], [128, 128, 128]),
            [128, 128, 128, 255]
        );
        assert_eq!(
            tint_pixel([10, 20, 30, 40], [255, 255, 255]),
            [10, 20, 30, 40]
        );
        assert_eq!(tint_pixel([10, 20, 30, 40], [0, 0, 0]), [0, 0, 0, 40]);
    }

    #[test]
    fn id_colours_are_unique_and_not_background() {
        let ids: std::collections::BTreeSet<_> = (0..1000).map(id_for_ordinal).collect();
        assert_eq!(ids.len(), 1000);
        assert!(!ids.contains(&NO_SLOT));
    }

    #[test]
    fn slot_table_json_round_trip() {
        let table = SlotTable {
            version: TABLE_VERSION,
            mask_texture: 3,
            mask_image: 2,
            mask_width: 16,
            mask_height: 16,
            slots: vec![
                Slot {
                    name: "mat_coat".into(),
                    material: 0,
                    id: id_for_ordinal(0),
                },
                Slot {
                    name: "mat_trim".into(),
                    material: 1,
                    id: id_for_ordinal(1),
                },
            ],
        };
        let text = serde_json::to_string(&table).unwrap();
        let back: SlotTable = serde_json::from_str(&text).unwrap();
        assert_eq!(table, back);
    }

    #[test]
    fn malformed_glb_fails_closed() {
        assert!(matches!(Glb::parse(b""), Err(MatError::MalformedGlb(_))));
        assert!(matches!(
            Glb::parse(b"not a glb at all"),
            Err(MatError::MalformedGlb(_))
        ));
        assert!(matches!(
            bake(b"\x00\x01\x02\x03"),
            Err(MatError::MalformedGlb(_))
        ));
    }
}
