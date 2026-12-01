//! Internal mesh machinery for lumen-garment-build.
//!
//! The torogao builder reuses the torogao-meshfit library
//! (S0 census, GLB access, S3 transfer, S6 sink). That
//! library does not exist on the lumen side and the two
//! engines may not depend on each other, so this crate
//! carries its own implementation of the same semantics:
//! a fail-closed GLB reader with sparse-accessor support,
//! primitive/skin/node extraction, an S0-style intake
//! census (finite-geometry refusal), the W-5 geometry hash,
//! nearest-vertex weight transfer (exact scan; ties break
//! to the lower base index, so the answer equals the grid
//! search's), the canonical 65-joint name table, and the
//! deterministic BIN sink. Written for this crate from the
//! glTF 2.0 spec and the foundry design's stated semantics.

use std::fmt;

/// Error type for the internal mesh machinery. Call sites in
/// `body` / `build` map these onto the builder's GWB-* codes,
/// exactly where the torogao builder maps its library errors.
#[derive(Debug)]
pub enum MError {
    GlbContainer { detail: String },
    GlbStructure { detail: String },
    TooLarge { what: &'static str, limit: usize, actual: usize },
    UnsupportedAccessor { detail: String },
    UnsupportedPrimitiveMode { mode: u64 },
    NonFiniteGeometry { attribute: &'static str, index: usize },
    CorrespondenceHashMismatch { expected: String, actual: String },
}

impl fmt::Display for MError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MError::GlbContainer { detail } => write!(f, "GLB container: {detail}"),
            MError::GlbStructure { detail } => write!(f, "GLB structure: {detail}"),
            MError::TooLarge { what, limit, actual } => {
                write!(f, "{what} too large: {actual} bytes over limit {limit}")
            }
            MError::UnsupportedAccessor { detail } => write!(f, "unsupported accessor: {detail}"),
            MError::UnsupportedPrimitiveMode { mode } => {
                write!(f, "unsupported primitive mode {mode} (triangles only)")
            }
            MError::NonFiniteGeometry { attribute, index } => {
                write!(f, "non-finite {attribute} at index {index}")
            }
            MError::CorrespondenceHashMismatch { expected, actual } => {
                write!(f, "correspondence hash mismatch: expected {expected}, actual {actual}")
            }
        }
    }
}

impl std::error::Error for MError {}

pub type MResult<T> = Result<T, MError>;

pub mod glb {
//! Minimal, fail-closed GLB (glTF 2.0 binary) container access.
//!
//! The crate reads generated/captured GLBs — untrusted input — so
//! every length is checked before it is used, every accessor read
//! is bounds-checked against the BIN chunk, and encodings this
//! crate does not decode (non-triangle draw modes at the geometry
//! layer) are refused by name rather than approximated. Sparse
//! accessors ARE decoded (Phase 2: admitted rigs in this estate
//! encode morph targets sparsely) under strict validation —
//! sparse indices must be strictly increasing and inside the
//! accessor's count, or the read refuses. Serialization is
//! byte-deterministic: object keys are sorted explicitly by
//! construction (see `sort_keys`) — serde_json's own map
//! ordering is a feature-dependent default and is not relied
//! on — the JSON chunk is space-padded and the BIN chunk
//! zero-padded to 4-byte alignment, per the glTF spec.

use serde_json::Value;

use super::{MError, MResult};

/// Whole-file budget for an intake GLB (generator output for one
/// character stays far below this; the cap exists so a hostile or
/// corrupt file cannot force an unbounded allocation).
pub const GLB_BYTES_MAX: usize = 512 * 1024 * 1024;
/// JSON chunk budget inside the GLB.
pub const GLB_JSON_BYTES_MAX: usize = 64 * 1024 * 1024;

const GLB_MAGIC: u32 = 0x4654_6C67; // "glTF"
const GLB_VERSION: u32 = 2;
const CHUNK_JSON: u32 = 0x4E4F_534A; // "JSON"
const CHUNK_BIN: u32 = 0x004E_4942; // "BIN\0"

/// A parsed GLB: the JSON document plus the binary chunk bytes.
#[derive(Debug, Clone)]
pub struct GlbDocument {
    /// The glTF JSON document, kept as a value so stages can read
    /// structure (nodes, skins, meshes) without a second schema.
    pub json: Value,
    /// The BIN chunk contents (may be empty for JSON-only GLBs).
    pub bin: Vec<u8>,
}

fn read_u32(bytes: &[u8], offset: usize) -> MResult<u32> {
    let end = offset
        .checked_add(4)
        .ok_or_else(|| MError::GlbContainer {
            detail: "chunk header overflows file".to_string(),
        })?;
    let slice = bytes
        .get(offset..end)
        .ok_or_else(|| MError::GlbContainer {
            detail: "truncated chunk header".to_string(),
        })?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// `value` rebuilt with every object's keys in sorted
/// order, recursively: keys are collected into a BTreeMap
/// and reinserted in that order, so serialisation emits
/// sorted keys whether serde_json's map is BTreeMap-backed
/// or insertion-ordered under its `preserve_order` feature,
/// which workspace feature unification can switch on from
/// another crate.
fn sort_keys(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let sorted: serde_json::Map<String, Value> = map
                .iter()
                .collect::<std::collections::BTreeMap<_, _>>()
                .into_iter()
                .map(|(key, val)| (key.clone(), sort_keys(val)))
                .collect();
            Value::Object(sorted)
        }
        Value::Array(items) => Value::Array(items.iter().map(sort_keys).collect()),
        other => other.clone(),
    }
}

impl GlbDocument {
    /// Parse a GLB byte string. Refuses: bad magic, wrong version,
    /// declared length disagreeing with the actual length, missing
    /// or non-first JSON chunk, oversized chunks, invalid UTF-8 or
    /// JSON in the JSON chunk.
    pub fn parse(bytes: &[u8]) -> MResult<GlbDocument> {
        if bytes.len() > GLB_BYTES_MAX {
            return Err(MError::TooLarge {
                what: "GLB file",
                limit: GLB_BYTES_MAX,
                actual: bytes.len(),
            });
        }
        if bytes.len() < 12 {
            return Err(MError::GlbContainer {
                detail: "shorter than the 12-byte GLB header".to_string(),
            });
        }
        if read_u32(bytes, 0)? != GLB_MAGIC {
            return Err(MError::GlbContainer {
                detail: "magic is not \"glTF\"".to_string(),
            });
        }
        if read_u32(bytes, 4)? != GLB_VERSION {
            return Err(MError::GlbContainer {
                detail: "GLB version is not 2".to_string(),
            });
        }
        let declared = read_u32(bytes, 8)? as usize;
        if declared != bytes.len() {
            return Err(MError::GlbContainer {
                detail: format!("declared length {declared} != actual {}", bytes.len()),
            });
        }
        let mut offset = 12usize;
        let mut json: Option<Value> = None;
        let mut bin: Vec<u8> = Vec::new();
        while offset < bytes.len() {
            let chunk_len = read_u32(bytes, offset)? as usize;
            let chunk_type = read_u32(bytes, offset + 4)?;
            let data_start = offset
                .checked_add(8)
                .ok_or_else(|| MError::GlbContainer {
                    detail: "chunk offset overflow".to_string(),
                })?;
            let data_end = data_start
                .checked_add(chunk_len)
                .filter(|end| *end <= bytes.len())
                .ok_or_else(|| MError::GlbContainer {
                    detail: "chunk extends past end of file".to_string(),
                })?;
            let data = &bytes[data_start..data_end];
            match chunk_type {
                CHUNK_JSON => {
                    if json.is_some() || offset != 12 {
                        return Err(MError::GlbContainer {
                            detail: "JSON chunk must be first and unique".to_string(),
                        });
                    }
                    if chunk_len > GLB_JSON_BYTES_MAX {
                        return Err(MError::TooLarge {
                            what: "GLB JSON chunk",
                            limit: GLB_JSON_BYTES_MAX,
                            actual: chunk_len,
                        });
                    }
                    let text =
                        std::str::from_utf8(data).map_err(|_| MError::GlbContainer {
                            detail: "JSON chunk is not UTF-8".to_string(),
                        })?;
                    json = Some(serde_json::from_str(text.trim_end()).map_err(|err| {
                        MError::GlbContainer {
                            detail: format!("JSON parse: {err}"),
                        }
                    })?);
                }
                CHUNK_BIN => {
                    if !bin.is_empty() {
                        return Err(MError::GlbContainer {
                            detail: "duplicate BIN chunk".to_string(),
                        });
                    }
                    bin = data.to_vec();
                }
                _ => {
                    return Err(MError::GlbContainer {
                        detail: format!("unknown chunk type {chunk_type:#010x}"),
                    });
                }
            }
            offset = data_end;
        }
        let json = json.ok_or_else(|| MError::GlbContainer {
            detail: "no JSON chunk".to_string(),
        })?;
        Ok(GlbDocument { json, bin })
    }

    /// Serialize deterministically. The same document always
    /// produces the same bytes — the M5 twin-run gate relies on
    /// it. Keys are sorted by construction (`sort_keys`), so
    /// the bytes do not depend on the build's serde_json
    /// feature set.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut json_bytes =
            serde_json::to_vec(&sort_keys(&self.json)).expect("document serializes");
        while json_bytes.len() % 4 != 0 {
            json_bytes.push(b' ');
        }
        let mut bin_bytes = self.bin.clone();
        while bin_bytes.len() % 4 != 0 {
            bin_bytes.push(0);
        }
        let total = 12 + 8 + json_bytes.len() + 8 + bin_bytes.len();
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(&GLB_MAGIC.to_le_bytes());
        out.extend_from_slice(&GLB_VERSION.to_le_bytes());
        out.extend_from_slice(&(total as u32).to_le_bytes());
        out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&CHUNK_JSON.to_le_bytes());
        out.extend_from_slice(&json_bytes);
        out.extend_from_slice(&(bin_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&CHUNK_BIN.to_le_bytes());
        out.extend_from_slice(&bin_bytes);
        out
    }

    fn accessor(&self, index: usize) -> MResult<&Value> {
        self.json
            .get("accessors")
            .and_then(Value::as_array)
            .and_then(|list| list.get(index))
            .ok_or_else(|| MError::GlbStructure {
                detail: format!("accessor {index} missing"),
            })
    }

    /// Element count declared by an accessor.
    pub fn accessor_count(&self, index: usize) -> MResult<usize> {
        let accessor = self.accessor(index)?;
        accessor
            .get("count")
            .and_then(Value::as_u64)
            .map(|count| count as usize)
            .ok_or_else(|| MError::GlbStructure {
                detail: format!("accessor {index} has no count"),
            })
    }

    /// Raw decoded components of an accessor as f32, row-major,
    /// `count * components` long. Integer component types are
    /// converted by value (NOT normalized — callers that need
    /// normalized weights use [`Self::accessor_weights`]).
    pub fn accessor_f32(&self, index: usize) -> MResult<Vec<f32>> {
        let raw = self.accessor_raw(index)?;
        let mut out = Vec::with_capacity(raw.values.len());
        for value in &raw.values {
            out.push(value.as_f32());
        }
        Ok(out)
    }

    /// Decode an accessor as VEC3 f32 rows.
    pub fn accessor_vec3(&self, index: usize) -> MResult<Vec<[f32; 3]>> {
        let flat = self.accessor_f32(index)?;
        if flat.len() % 3 != 0 {
            return Err(MError::GlbStructure {
                detail: format!("accessor {index} component count not divisible by 3"),
            });
        }
        Ok(flat.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect())
    }

    /// Decode an index accessor to u32 (u8/u16/u32 sources).
    pub fn accessor_indices(&self, index: usize) -> MResult<Vec<u32>> {
        let raw = self.accessor_raw(index)?;
        let mut out = Vec::with_capacity(raw.values.len());
        for value in &raw.values {
            out.push(value.as_u32()?);
        }
        Ok(out)
    }

    /// Decode a JOINTS_0 accessor to u16 rows of 4.
    pub fn accessor_joints(&self, index: usize) -> MResult<Vec<[u16; 4]>> {
        let raw = self.accessor_raw(index)?;
        if raw.components != 4 {
            return Err(MError::GlbStructure {
                detail: format!("accessor {index} is not VEC4"),
            });
        }
        let mut out = Vec::with_capacity(raw.values.len() / 4);
        for row in raw.values.chunks_exact(4) {
            out.push([
                row[0].as_u16()?,
                row[1].as_u16()?,
                row[2].as_u16()?,
                row[3].as_u16()?,
            ]);
        }
        Ok(out)
    }

    /// Decode a WEIGHTS_0 accessor to f32 rows of 4, applying the
    /// glTF normalization rule for integer component types.
    pub fn accessor_weights(&self, index: usize) -> MResult<Vec<[f32; 4]>> {
        let raw = self.accessor_raw(index)?;
        if raw.components != 4 {
            return Err(MError::GlbStructure {
                detail: format!("accessor {index} is not VEC4"),
            });
        }
        let mut out = Vec::with_capacity(raw.values.len() / 4);
        for row in raw.values.chunks_exact(4) {
            out.push([
                row[0].as_normalized_f32(),
                row[1].as_normalized_f32(),
                row[2].as_normalized_f32(),
                row[3].as_normalized_f32(),
            ]);
        }
        Ok(out)
    }

    fn accessor_raw(&self, index: usize) -> MResult<RawAccessor> {
        let accessor = self.accessor(index)?;
        let component_type = accessor
            .get("componentType")
            .and_then(Value::as_u64)
            .ok_or_else(|| MError::GlbStructure {
                detail: format!("accessor {index} has no componentType"),
            })?;
        let type_name = accessor
            .get("type")
            .and_then(Value::as_str)
            .ok_or_else(|| MError::GlbStructure {
                detail: format!("accessor {index} has no type"),
            })?;
        let components = match type_name {
            "SCALAR" => 1,
            "VEC2" => 2,
            "VEC3" => 3,
            "VEC4" => 4,
            "MAT4" => 16,
            other => {
                return Err(MError::UnsupportedAccessor {
                    detail: format!("accessor type {other}"),
                });
            }
        };
        let count = self.accessor_count(index)?;
        let normalized = accessor
            .get("normalized")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let sparse = accessor.get("sparse");
        // Dense base values: from the accessor's bufferView when
        // one is declared; an accessor with no bufferView is
        // legal only as the all-zeros base of a sparse accessor.
        let mut values = match accessor.get("bufferView").and_then(Value::as_u64) {
            Some(view_index) => {
                let byte_offset = accessor
                    .get("byteOffset")
                    .and_then(Value::as_u64)
                    .unwrap_or(0) as usize;
                self.decode_dense(
                    index,
                    view_index as usize,
                    byte_offset,
                    component_type,
                    components,
                    count,
                    normalized,
                )?
            }
            None if sparse.is_some() => {
                let zero = ComponentValue::read(&[0, 0, 0, 0], component_type, normalized)?;
                vec![zero; count * components]
            }
            None => {
                return Err(MError::GlbStructure {
                    detail: format!("accessor {index} has no bufferView and is not sparse"),
                });
            }
        };
        if let Some(sparse) = sparse {
            self.apply_sparse(
                index,
                sparse,
                component_type,
                components,
                count,
                normalized,
                &mut values,
            )?;
        }
        Ok(RawAccessor { values, components })
    }

    /// Decode `count` tightly-typed elements from one bufferView
    /// of the BIN chunk, honouring the view's declared byteStride.
    /// Every read is bounds-checked against both the view and the
    /// BIN chunk before it happens.
    #[allow(clippy::too_many_arguments)]
    fn decode_dense(
        &self,
        accessor_index: usize,
        view_index: usize,
        byte_offset: usize,
        component_type: u64,
        components: usize,
        count: usize,
        normalized: bool,
    ) -> MResult<Vec<ComponentValue>> {
        let view = self
            .json
            .get("bufferViews")
            .and_then(Value::as_array)
            .and_then(|list| list.get(view_index))
            .ok_or_else(|| MError::GlbStructure {
                detail: format!("bufferView {view_index} missing"),
            })?;
        if view.get("buffer").and_then(Value::as_u64) != Some(0) {
            return Err(MError::UnsupportedAccessor {
                detail: "accessor does not read the BIN chunk (buffer 0)".to_string(),
            });
        }
        let view_offset = view.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
        let view_length = view
            .get("byteLength")
            .and_then(Value::as_u64)
            .ok_or_else(|| MError::GlbStructure {
                detail: format!("bufferView {view_index} has no byteLength"),
            })? as usize;
        let component_bytes = component_size(component_type)?;
        let element_bytes = component_bytes * components;
        let stride = view
            .get("byteStride")
            .and_then(Value::as_u64)
            .map(|stride| stride as usize)
            .unwrap_or(element_bytes);
        if stride < element_bytes {
            return Err(MError::UnsupportedAccessor {
                detail: format!("byteStride {stride} < element size {element_bytes}"),
            });
        }
        let mut values = Vec::with_capacity(count * components);
        for element in 0..count {
            let element_offset = view_offset
                .checked_add(byte_offset)
                .and_then(|base| base.checked_add(element * stride))
                .ok_or_else(|| MError::GlbContainer {
                    detail: "accessor offset overflow".to_string(),
                })?;
            if element_offset + element_bytes > view_offset + view_length
                || element_offset + element_bytes > self.bin.len()
            {
                return Err(MError::GlbContainer {
                    detail: format!("accessor {accessor_index} reads past its bufferView"),
                });
            }
            for component in 0..components {
                let at = element_offset + component * component_bytes;
                values.push(ComponentValue::read(
                    &self.bin[at..at + component_bytes],
                    component_type,
                    normalized,
                )?);
            }
        }
        Ok(values)
    }

    /// Apply a sparse accessor's overrides onto its dense base
    /// values (glTF 2.0 §3.6.5). Validation is strict, per the
    /// spec's own requirements: the sparse count must be positive
    /// and no larger than the accessor count, the index component
    /// type must be an unsigned integer type, indices must be
    /// strictly increasing, and every index must address an
    /// element inside the accessor. Any violation refuses the
    /// read — a malformed sparse accessor is never approximated.
    #[allow(clippy::too_many_arguments)]
    fn apply_sparse(
        &self,
        index: usize,
        sparse: &Value,
        component_type: u64,
        components: usize,
        count: usize,
        normalized: bool,
        values: &mut [ComponentValue],
    ) -> MResult<()> {
        let refuse = |detail: String| MError::GlbStructure { detail };
        let sparse_count = sparse
            .get("count")
            .and_then(Value::as_u64)
            .ok_or_else(|| refuse(format!("accessor {index} sparse has no count")))?
            as usize;
        if sparse_count == 0 || sparse_count > count {
            return Err(refuse(format!(
                "accessor {index} sparse count {sparse_count} outside 1..={count}"
            )));
        }
        let indices_spec = sparse
            .get("indices")
            .ok_or_else(|| refuse(format!("accessor {index} sparse has no indices")))?;
        let index_type = indices_spec
            .get("componentType")
            .and_then(Value::as_u64)
            .ok_or_else(|| {
                refuse(format!(
                    "accessor {index} sparse indices have no componentType"
                ))
            })?;
        if !matches!(index_type, 5121 | 5123 | 5125) {
            return Err(refuse(format!(
                "accessor {index} sparse indices componentType {index_type} \
                 is not an unsigned integer type"
            )));
        }
        let indices_view = indices_spec
            .get("bufferView")
            .and_then(Value::as_u64)
            .ok_or_else(|| {
                refuse(format!(
                    "accessor {index} sparse indices have no bufferView"
                ))
            })? as usize;
        let indices_offset = indices_spec
            .get("byteOffset")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        let raw_indices = self.decode_dense(
            index,
            indices_view,
            indices_offset,
            index_type,
            1,
            sparse_count,
            false,
        )?;
        let values_spec = sparse
            .get("values")
            .ok_or_else(|| refuse(format!("accessor {index} sparse has no values")))?;
        let values_view = values_spec
            .get("bufferView")
            .and_then(Value::as_u64)
            .ok_or_else(|| refuse(format!("accessor {index} sparse values have no bufferView")))?
            as usize;
        let values_offset = values_spec
            .get("byteOffset")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;
        let overrides = self.decode_dense(
            index,
            values_view,
            values_offset,
            component_type,
            components,
            sparse_count,
            normalized,
        )?;
        let mut previous: Option<u32> = None;
        for (slot, raw_index) in raw_indices.iter().enumerate() {
            let element = raw_index.as_u32()?;
            if element as usize >= count {
                return Err(refuse(format!(
                    "accessor {index} sparse index {element} outside count {count}"
                )));
            }
            if previous.is_some_and(|prior| element <= prior) {
                return Err(refuse(format!(
                    "accessor {index} sparse indices are not strictly increasing"
                )));
            }
            previous = Some(element);
            let base = element as usize * components;
            values[base..base + components]
                .copy_from_slice(&overrides[slot * components..(slot + 1) * components]);
        }
        Ok(())
    }
}

fn component_size(component_type: u64) -> MResult<usize> {
    match component_type {
        5120 | 5121 => Ok(1),
        5122 | 5123 => Ok(2),
        5125 | 5126 => Ok(4),
        other => Err(MError::UnsupportedAccessor {
            detail: format!("componentType {other}"),
        }),
    }
}

struct RawAccessor {
    values: Vec<ComponentValue>,
    components: usize,
}

#[derive(Clone, Copy)]
struct ComponentValue {
    bits: u32,
    kind: ComponentKind,
    normalized: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ComponentKind {
    I8,
    U8,
    I16,
    U16,
    U32,
    F32,
}

impl ComponentValue {
    fn read(bytes: &[u8], component_type: u64, normalized: bool) -> MResult<ComponentValue> {
        let (bits, kind) = match component_type {
            5120 => (
                i8::from_le_bytes([bytes[0]]) as i32 as u32,
                ComponentKind::I8,
            ),
            5121 => (bytes[0] as u32, ComponentKind::U8),
            5122 => (
                i16::from_le_bytes([bytes[0], bytes[1]]) as i32 as u32,
                ComponentKind::I16,
            ),
            5123 => (
                u16::from_le_bytes([bytes[0], bytes[1]]) as u32,
                ComponentKind::U16,
            ),
            5125 => (
                u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
                ComponentKind::U32,
            ),
            5126 => (
                f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]).to_bits(),
                ComponentKind::F32,
            ),
            other => {
                return Err(MError::UnsupportedAccessor {
                    detail: format!("componentType {other}"),
                });
            }
        };
        Ok(ComponentValue {
            bits,
            kind,
            normalized,
        })
    }

    fn as_f32(self) -> f32 {
        match self.kind {
            ComponentKind::F32 => f32::from_bits(self.bits),
            ComponentKind::I8 => self.bits as i8 as i32 as f32,
            ComponentKind::U8 => self.bits as f32,
            ComponentKind::I16 => self.bits as i16 as i32 as f32,
            ComponentKind::U16 => self.bits as f32,
            ComponentKind::U32 => self.bits as f32,
        }
    }

    fn as_normalized_f32(self) -> f32 {
        if !self.normalized {
            return self.as_f32();
        }
        match self.kind {
            ComponentKind::U8 => self.bits as f32 / 255.0,
            ComponentKind::U16 => self.bits as f32 / 65_535.0,
            ComponentKind::I8 => (self.bits as i8 as f32 / 127.0).max(-1.0),
            ComponentKind::I16 => (self.bits as i16 as f32 / 32_767.0).max(-1.0),
            _ => self.as_f32(),
        }
    }

    fn as_u32(self) -> MResult<u32> {
        match self.kind {
            ComponentKind::U8 | ComponentKind::U16 | ComponentKind::U32 => Ok(self.bits),
            _ => Err(MError::GlbStructure {
                detail: "index accessor is not an unsigned integer type".to_string(),
            }),
        }
    }

    fn as_u16(self) -> MResult<u16> {
        match self.kind {
            ComponentKind::U8 => Ok(self.bits as u16),
            ComponentKind::U16 => Ok(self.bits as u16),
            _ => Err(MError::GlbStructure {
                detail: "joint accessor is not an unsigned byte/short type".to_string(),
            }),
        }
    }
}

}

pub mod geom {
//! Geometry extraction from a parsed GLB: per-primitive mesh
//! data, node world transforms, and skin structure.
//!
//! Matrices are `[f32; 16]` in glTF column-major order throughout
//! the crate. All extraction is fail-closed: a primitive without
//! POSITION or indices, or with a draw mode other than triangles,
//! is refused by name rather than partially decoded.

use serde_json::Value;

use super::glb::GlbDocument;
use super::{MError, MResult};

/// One decoded mesh primitive (a pipeline "part").
#[derive(Debug, Clone)]
pub struct PrimitiveData {
    /// Vertex positions, model space.
    pub positions: Vec<[f32; 3]>,
    /// Vertex normals, when the primitive carries NORMAL.
    pub normals: Option<Vec<[f32; 3]>>,
    /// First UV set, when the primitive carries TEXCOORD_0.
    pub uvs: Option<Vec<[f32; 2]>>,
    /// Triangle indices into the position array.
    pub indices: Vec<u32>,
    /// JOINTS_0 rows, when skinned.
    pub joints: Option<Vec<[u16; 4]>>,
    /// WEIGHTS_0 rows (normalized), when skinned.
    pub weights: Option<Vec<[f32; 4]>>,
    /// Morph target names (mesh extras.targetNames), in order.
    pub morph_names: Vec<String>,
    /// Morph target POSITION deltas, parallel to `morph_names`.
    pub morph_positions: Vec<Vec<[f32; 3]>>,
}

/// A named part: one primitive of one mesh, with its stable part
/// name (the disposition plan and manifest refer to parts by it).
#[derive(Debug, Clone)]
pub struct MeshPart {
    /// `<mesh name>[#<primitive index>]` — mesh name when the GLB
    /// names the mesh, else `mesh<index>`.
    pub name: String,
    /// Index into the document's meshes array.
    pub mesh_index: usize,
    /// Index into that mesh's primitives array.
    pub primitive_index: usize,
    /// Decoded geometry.
    pub data: PrimitiveData,
}

fn accessor_index(attributes: &Value, key: &str) -> Option<usize> {
    attributes
        .get(key)
        .and_then(Value::as_u64)
        .map(|value| value as usize)
}

fn decode_primitive(doc: &GlbDocument, primitive: &Value) -> MResult<PrimitiveData> {
    let mode = primitive.get("mode").and_then(Value::as_u64).unwrap_or(4);
    if mode != 4 {
        return Err(MError::UnsupportedPrimitiveMode { mode });
    }
    let attributes = primitive
        .get("attributes")
        .ok_or_else(|| MError::GlbStructure {
            detail: "primitive has no attributes".to_string(),
        })?;
    let position_index =
        accessor_index(attributes, "POSITION").ok_or_else(|| MError::GlbStructure {
            detail: "primitive has no POSITION".to_string(),
        })?;
    let positions = doc.accessor_vec3(position_index)?;
    let normals = match accessor_index(attributes, "NORMAL") {
        Some(index) => Some(doc.accessor_vec3(index)?),
        None => None,
    };
    let uvs = match accessor_index(attributes, "TEXCOORD_0") {
        Some(index) => {
            let flat = doc.accessor_f32(index)?;
            if flat.len() % 2 != 0 {
                return Err(MError::GlbStructure {
                    detail: "TEXCOORD_0 component count is odd".to_string(),
                });
            }
            Some(flat.chunks_exact(2).map(|c| [c[0], c[1]]).collect())
        }
        None => None,
    };
    let index_accessor = primitive
        .get("indices")
        .and_then(Value::as_u64)
        .ok_or_else(|| MError::GlbStructure {
            detail: "primitive has no index accessor (non-indexed geometry is refused)".to_string(),
        })? as usize;
    let indices = doc.accessor_indices(index_accessor)?;
    let joints = match accessor_index(attributes, "JOINTS_0") {
        Some(index) => Some(doc.accessor_joints(index)?),
        None => None,
    };
    let weights = match accessor_index(attributes, "WEIGHTS_0") {
        Some(index) => Some(doc.accessor_weights(index)?),
        None => None,
    };
    let mut morph_positions = Vec::new();
    if let Some(targets) = primitive.get("targets").and_then(Value::as_array) {
        for target in targets {
            let target_index =
                accessor_index(target, "POSITION").ok_or_else(|| MError::GlbStructure {
                    detail: "morph target without POSITION".to_string(),
                })?;
            morph_positions.push(doc.accessor_vec3(target_index)?);
        }
    }
    Ok(PrimitiveData {
        positions,
        normals,
        uvs,
        indices,
        joints,
        weights,
        morph_names: Vec::new(),
        morph_positions,
    })
}

/// Decode every mesh primitive in the document into named parts.
pub fn extract_parts(doc: &GlbDocument) -> MResult<Vec<MeshPart>> {
    let meshes = doc
        .json
        .get("meshes")
        .and_then(Value::as_array)
        .ok_or_else(|| MError::GlbStructure {
            detail: "document has no meshes array".to_string(),
        })?;
    let mut parts = Vec::new();
    for (mesh_index, mesh) in meshes.iter().enumerate() {
        let mesh_name = mesh
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| format!("mesh{mesh_index}"));
        let target_names: Vec<String> = mesh
            .get("extras")
            .and_then(|extras| extras.get("targetNames"))
            .and_then(Value::as_array)
            .map(|names| {
                names
                    .iter()
                    .filter_map(|name| name.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let primitives = mesh
            .get("primitives")
            .and_then(Value::as_array)
            .ok_or_else(|| MError::GlbStructure {
                detail: format!("mesh {mesh_index} has no primitives"),
            })?;
        // Mesh-level targetNames name the mesh's morph targets
        // as a whole. In a multi-primitive mesh the targets may
        // live on one primitive only (the canonical base's
        // encoding: 9 primitives, targets on the last), so the
        // names bind to the primitives that actually carry
        // targets; a primitive without targets takes no names.
        // Fail-closed is preserved: a target-carrying primitive
        // whose count disagrees with the names refuses, and
        // names that no primitive's targets answer to refuse.
        let mut names_bound = false;
        for (primitive_index, primitive) in primitives.iter().enumerate() {
            let mut data = decode_primitive(doc, primitive)?;
            if !target_names.is_empty() && !data.morph_positions.is_empty() {
                if target_names.len() != data.morph_positions.len() {
                    return Err(MError::GlbStructure {
                        detail: format!(
                            "mesh {mesh_name}: {} targetNames for {} morph targets",
                            target_names.len(),
                            data.morph_positions.len()
                        ),
                    });
                }
                data.morph_names = target_names.clone();
                names_bound = true;
            }
            parts.push(MeshPart {
                name: format!("{mesh_name}#{primitive_index}"),
                mesh_index,
                primitive_index,
                data,
            });
        }
        if !target_names.is_empty() && !names_bound {
            return Err(MError::GlbStructure {
                detail: format!(
                    "mesh {mesh_name}: {} targetNames for 0 morph targets",
                    target_names.len()
                ),
            });
        }
    }
    Ok(parts)
}

/// A node's world transform and attachments.
#[derive(Debug, Clone)]
pub struct NodeInfo {
    /// Node name, when the document names it.
    pub name: Option<String>,
    /// World transform, column-major.
    pub world: [f32; 16],
    /// Mesh index, when the node carries one.
    pub mesh: Option<usize>,
    /// Skin index, when the node is skinned.
    pub skin: Option<usize>,
}

/// Identity matrix, column-major.
pub const MAT4_IDENTITY: [f32; 16] = [
    1.0, 0.0, 0.0, 0.0, //
    0.0, 1.0, 0.0, 0.0, //
    0.0, 0.0, 1.0, 0.0, //
    0.0, 0.0, 0.0, 1.0,
];

/// Column-major 4x4 product `a * b`.
pub fn mat4_mul(a: &[f32; 16], b: &[f32; 16]) -> [f32; 16] {
    let mut out = [0.0f32; 16];
    for column in 0..4 {
        for row in 0..4 {
            let mut sum = 0.0f32;
            for k in 0..4 {
                sum += a[k * 4 + row] * b[column * 4 + k];
            }
            out[column * 4 + row] = sum;
        }
    }
    out
}

/// Apply a column-major matrix to a point (w = 1, no perspective
/// divide — glTF node transforms are affine).
pub fn transform_point(matrix: &[f32; 16], point: [f32; 3]) -> [f32; 3] {
    let [x, y, z] = point;
    [
        matrix[0] * x + matrix[4] * y + matrix[8] * z + matrix[12],
        matrix[1] * x + matrix[5] * y + matrix[9] * z + matrix[13],
        matrix[2] * x + matrix[6] * y + matrix[10] * z + matrix[14],
    ]
}

fn node_local_matrix(node: &Value) -> MResult<[f32; 16]> {
    if let Some(matrix) = node.get("matrix").and_then(Value::as_array) {
        if matrix.len() != 16 {
            return Err(MError::GlbStructure {
                detail: "node matrix does not have 16 elements".to_string(),
            });
        }
        let mut out = [0.0f32; 16];
        for (slot, value) in out.iter_mut().zip(matrix.iter()) {
            *slot = value.as_f64().ok_or_else(|| MError::GlbStructure {
                detail: "node matrix element is not a number".to_string(),
            })? as f32;
        }
        return Ok(out);
    }
    let t = read_vec(node, "translation", [0.0, 0.0, 0.0]);
    let q = read_vec4(node, "rotation", [0.0, 0.0, 0.0, 1.0]);
    let s = read_vec(node, "scale", [1.0, 1.0, 1.0]);
    let [qx, qy, qz, qw] = q;
    // Rotation matrix from a unit quaternion (glTF quaternions are
    // stored x, y, z, w), written directly in column-major order.
    let r = [
        1.0 - 2.0 * (qy * qy + qz * qz),
        2.0 * (qx * qy + qz * qw),
        2.0 * (qx * qz - qy * qw),
        0.0,
        2.0 * (qx * qy - qz * qw),
        1.0 - 2.0 * (qx * qx + qz * qz),
        2.0 * (qy * qz + qx * qw),
        0.0,
        2.0 * (qx * qz + qy * qw),
        2.0 * (qy * qz - qx * qw),
        1.0 - 2.0 * (qx * qx + qy * qy),
        0.0,
        0.0,
        0.0,
        0.0,
        1.0,
    ];
    let scaled = [
        r[0] * s[0],
        r[1] * s[0],
        r[2] * s[0],
        r[3], //
        r[4] * s[1],
        r[5] * s[1],
        r[6] * s[1],
        r[7], //
        r[8] * s[2],
        r[9] * s[2],
        r[10] * s[2],
        r[11], //
        t[0],
        t[1],
        t[2],
        1.0,
    ];
    Ok(scaled)
}

fn read_vec(node: &Value, key: &str, default: [f32; 3]) -> [f32; 3] {
    match node.get(key).and_then(Value::as_array) {
        Some(values) if values.len() == 3 => [
            values[0].as_f64().unwrap_or(0.0) as f32,
            values[1].as_f64().unwrap_or(0.0) as f32,
            values[2].as_f64().unwrap_or(0.0) as f32,
        ],
        _ => default,
    }
}

fn read_vec4(node: &Value, key: &str, default: [f32; 4]) -> [f32; 4] {
    match node.get(key).and_then(Value::as_array) {
        Some(values) if values.len() == 4 => [
            values[0].as_f64().unwrap_or(0.0) as f32,
            values[1].as_f64().unwrap_or(0.0) as f32,
            values[2].as_f64().unwrap_or(0.0) as f32,
            values[3].as_f64().unwrap_or(1.0) as f32,
        ],
        _ => default,
    }
}

/// World transforms for every node, walking the scene graph from
/// the default scene's roots. Nodes unreachable from the scene
/// keep identity transforms and are still reported.
pub fn node_world_transforms(doc: &GlbDocument) -> MResult<Vec<NodeInfo>> {
    let nodes = doc
        .json
        .get("nodes")
        .and_then(Value::as_array)
        .ok_or_else(|| MError::GlbStructure {
            detail: "document has no nodes array".to_string(),
        })?;
    let mut infos: Vec<NodeInfo> = nodes
        .iter()
        .map(|node| NodeInfo {
            name: node.get("name").and_then(Value::as_str).map(str::to_string),
            world: MAT4_IDENTITY,
            mesh: node.get("mesh").and_then(Value::as_u64).map(|v| v as usize),
            skin: node.get("skin").and_then(Value::as_u64).map(|v| v as usize),
        })
        .collect();
    let scene_index = doc.json.get("scene").and_then(Value::as_u64).unwrap_or(0) as usize;
    let roots: Vec<usize> = doc
        .json
        .get("scenes")
        .and_then(Value::as_array)
        .and_then(|scenes| scenes.get(scene_index))
        .and_then(|scene| scene.get("nodes"))
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(Value::as_u64)
                .map(|v| v as usize)
                .collect()
        })
        .unwrap_or_default();
    // Iterative DFS with an explicit stack (no recursion over
    // document-controlled depth) and a visited bound.
    let mut stack: Vec<(usize, [f32; 16])> =
        roots.iter().map(|root| (*root, MAT4_IDENTITY)).collect();
    let mut visited = 0usize;
    while let Some((index, parent_world)) = stack.pop() {
        visited += 1;
        if visited > nodes.len() {
            return Err(MError::GlbStructure {
                detail: "node graph has a cycle or duplicate parenting".to_string(),
            });
        }
        let node = &nodes[index];
        let world = mat4_mul(&parent_world, &node_local_matrix(node)?);
        infos[index].world = world;
        if let Some(children) = node.get("children").and_then(Value::as_array) {
            for child in children.iter().filter_map(Value::as_u64) {
                stack.push((child as usize, world));
            }
        }
    }
    Ok(infos)
}

/// A decoded skin: joint names in skin order, their node indices,
/// and inverse bind matrices.
#[derive(Debug, Clone)]
pub struct SkinInfo {
    /// Joint names parallel to `joint_nodes` (empty string when a
    /// joint node is unnamed).
    pub joint_names: Vec<String>,
    /// Node index per joint.
    pub joint_nodes: Vec<usize>,
    /// Inverse bind matrices, column-major, parallel to joints.
    pub inverse_bind: Vec<[f32; 16]>,
}

/// Decode one skin from the document.
pub fn extract_skin(doc: &GlbDocument, skin_index: usize) -> MResult<SkinInfo> {
    let skin = doc
        .json
        .get("skins")
        .and_then(Value::as_array)
        .and_then(|list| list.get(skin_index))
        .ok_or_else(|| MError::GlbStructure {
            detail: format!("skin {skin_index} missing"),
        })?;
    let nodes = doc
        .json
        .get("nodes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let joint_nodes: Vec<usize> = skin
        .get("joints")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(Value::as_u64)
                .map(|v| v as usize)
                .collect()
        })
        .ok_or_else(|| MError::GlbStructure {
            detail: format!("skin {skin_index} has no joints"),
        })?;
    let joint_names = joint_nodes
        .iter()
        .map(|node| {
            nodes
                .get(*node)
                .and_then(|node| node.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        })
        .collect();
    let ibm_index = skin
        .get("inverseBindMatrices")
        .and_then(Value::as_u64)
        .ok_or_else(|| MError::GlbStructure {
            detail: format!("skin {skin_index} has no inverseBindMatrices"),
        })? as usize;
    let flat = doc.accessor_f32(ibm_index)?;
    if flat.len() != joint_nodes.len() * 16 {
        return Err(MError::GlbStructure {
            detail: "inverseBindMatrices count does not match joint count".to_string(),
        });
    }
    let inverse_bind = flat
        .chunks_exact(16)
        .map(|chunk| {
            let mut matrix = [0.0f32; 16];
            matrix.copy_from_slice(chunk);
            matrix
        })
        .collect();
    Ok(SkinInfo {
        joint_names,
        joint_nodes,
        inverse_bind,
    })
}

/// Axis-aligned bounds of a position set: (min, max).
pub fn bounds(positions: &[[f32; 3]]) -> ([f32; 3], [f32; 3]) {
    assert!(!positions.is_empty(), "bounds of an empty position set");
    let mut min = positions[0];
    let mut max = positions[0];
    for point in positions {
        for axis in 0..3 {
            min[axis] = min[axis].min(point[axis]);
            max[axis] = max[axis].max(point[axis]);
        }
    }
    (min, max)
}

/// Euclidean distance between two points.
pub fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}
}

pub mod hash {
//! Hashing: file identity (S0 freeze) and geometry identity
//! (the Wrap W-5 correspondence binding).
//!
//! Both are SHA-256. The geometry hash is taken over a canonical
//! byte encoding — little-endian IEEE-754 bit patterns of the
//! position array followed by the index array — so the same
//! geometry hashes identically on every run and machine, and any
//! edit to the geometry invalidates sets derived from it.

use sha2::{Digest, Sha256};

/// SHA-256 of a byte string, lowercase hex, no prefix.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Geometry hash of a position/index pair, formatted
/// `sha256:<hex>` so records can carry it unambiguously.
pub fn geometry_hash(positions: &[[f32; 3]], indices: &[u32]) -> String {
    let mut hasher = Sha256::new();
    hasher.update((positions.len() as u64).to_le_bytes());
    for vertex in positions {
        for component in vertex {
            hasher.update(component.to_bits().to_le_bytes());
        }
    }
    hasher.update((indices.len() as u64).to_le_bytes());
    for index in indices {
        hasher.update(index.to_le_bytes());
    }
    let digest = hasher.finalize();
    let mut out = String::with_capacity(71);
    out.push_str("sha256:");
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

}

pub mod census {
    use super::geom;
    use super::glb::GlbDocument;
    use super::{MError, MResult};

    /// S0-style intake: parse, decode every part, refuse
    /// non-finite geometry by name. The builder records the
    /// body GLB by its file sha256, so the census record
    /// itself is not retained.
    pub fn intake(bytes: &[u8], _source_name: &str, _note: &str) -> MResult<()> {
        let doc = GlbDocument::parse(bytes)?;
        let parts = geom::extract_parts(&doc)?;
        if parts.is_empty() {
            return Err(MError::GlbStructure {
                detail: "document contains no mesh primitives".to_string(),
            });
        }
        for part in &parts {
            for (index, vertex) in part.data.positions.iter().enumerate() {
                if !vertex.iter().all(|c| c.is_finite()) {
                    return Err(MError::NonFiniteGeometry { attribute: "POSITION", index });
                }
            }
            if let Some(normals) = &part.data.normals {
                for (index, normal) in normals.iter().enumerate() {
                    if !normal.iter().all(|c| c.is_finite()) {
                        return Err(MError::NonFiniteGeometry { attribute: "NORMAL", index });
                    }
                }
            }
            for (target, deltas) in part.data.morph_positions.iter().enumerate() {
                for (index, delta) in deltas.iter().enumerate() {
                    if !delta.iter().all(|c| c.is_finite()) {
                        return Err(MError::NonFiniteGeometry {
                            attribute: "morph target POSITION",
                            index: target * deltas.len() + index,
                        });
                    }
                }
            }
        }
        Ok(())
    }
}

pub mod transfer {
    use super::geom::PrimitiveData;
    use super::hash::geometry_hash;
    use super::{MError, MResult};

    /// A base->target vertex correspondence, hash-bound on
    /// both ends (Wrap W-5).
    #[derive(Debug, Clone)]
    pub struct Correspondence {
        pub base_geometry_hash: String,
        pub target_geometry_hash: String,
        pub nearest_base_vertex: Vec<u32>,
    }

    /// Build the correspondence. The nearest base vertex is
    /// found by exact scan in index order: a candidate wins
    /// only on a strictly smaller f32 distance, so ties
    /// resolve to the lower index — the same win rule the
    /// torogao side's grid search documents, hence the same
    /// correspondence.
    pub fn build_correspondence(
        base: &PrimitiveData,
        target: &PrimitiveData,
        expected_base_hash: &str,
    ) -> MResult<Correspondence> {
        let base_hash = geometry_hash(&base.positions, &base.indices);
        if base_hash != expected_base_hash {
            return Err(MError::CorrespondenceHashMismatch {
                expected: expected_base_hash.to_string(),
                actual: base_hash,
            });
        }
        let nearest_base_vertex = target
            .positions
            .iter()
            .map(|q| {
                let mut best: Option<(u32, f32)> = None;
                for (i, p) in base.positions.iter().enumerate() {
                    let d = super::geom::distance(*q, *p);
                    if best.map_or(true, |(_, bd)| d < bd) {
                        best = Some((i as u32, d));
                    }
                }
                best.expect("base is non-empty").0
            })
            .collect();
        Ok(Correspondence {
            base_geometry_hash: base_hash,
            target_geometry_hash: geometry_hash(&target.positions, &target.indices),
            nearest_base_vertex,
        })
    }

    /// Transferred skinning for the target.
    #[derive(Debug, Clone)]
    pub struct TransferResult {
        pub joints: Vec<[u16; 4]>,
        pub weights: Vec<[f32; 4]>,
    }

    /// Copy the base's skin rows through the correspondence,
    /// normalizing each row to sum 1; a zero-sum base row
    /// refuses (a corrupt base — transfer would invent
    /// skinning).
    pub fn transfer_weights(
        base: &PrimitiveData,
        correspondence: &Correspondence,
    ) -> MResult<TransferResult> {
        let base_joints = base.joints.as_ref().ok_or_else(|| MError::GlbStructure {
            detail: "base part has no JOINTS_0".to_string(),
        })?;
        let base_weights = base.weights.as_ref().ok_or_else(|| MError::GlbStructure {
            detail: "base part has no WEIGHTS_0".to_string(),
        })?;
        if correspondence.base_geometry_hash != geometry_hash(&base.positions, &base.indices) {
            return Err(MError::CorrespondenceHashMismatch {
                expected: correspondence.base_geometry_hash.clone(),
                actual: geometry_hash(&base.positions, &base.indices),
            });
        }
        let mut joints = Vec::with_capacity(correspondence.nearest_base_vertex.len());
        let mut weights = Vec::with_capacity(correspondence.nearest_base_vertex.len());
        for nearest in &correspondence.nearest_base_vertex {
            let source = *nearest as usize;
            let row = base_weights[source];
            let sum: f32 = row.iter().sum();
            if sum <= 0.0 {
                return Err(MError::GlbStructure {
                    detail: format!("base vertex {source} carries zero total skin weight"),
                });
            }
            joints.push(base_joints[source]);
            weights.push([row[0] / sum, row[1] / sum, row[2] / sum, row[3] / sum]);
        }
        Ok(TransferResult { joints, weights })
    }
}

pub mod glb_build {
//! Deterministic GLB assembly: a BIN sink that appends accessor
//! payloads with 4-byte alignment and records the bufferView /
//! accessor tables, so the pipeline's export (S6) and the test
//! fixtures build GLBs through one code path.
//!
//! Determinism: accessors are appended in call order, padding
//! is zero bytes, and the JSON side is serialized by
//! [`crate::glb::GlbDocument::to_bytes`]. The same inputs always
//! produce the same bytes — the M5 twin-run gate relies on it.

use serde_json::{Value, json};

/// Accumulates BIN payloads and their glTF tables.
#[derive(Default)]
pub struct BinSink {
    bin: Vec<u8>,
    buffer_views: Vec<Value>,
    accessors: Vec<Value>,
}

impl BinSink {
    /// An empty sink.
    pub fn new() -> BinSink {
        BinSink::default()
    }

    fn align4(&mut self) {
        while self.bin.len() % 4 != 0 {
            self.bin.push(0);
        }
    }

    fn push_accessor(
        &mut self,
        payload: &[u8],
        component_type: u64,
        count: usize,
        accessor_type: &str,
        extra: Value,
    ) -> usize {
        self.align4();
        let offset = self.bin.len();
        self.bin.extend_from_slice(payload);
        self.buffer_views.push(json!({
            "buffer": 0,
            "byteOffset": offset,
            "byteLength": payload.len(),
        }));
        let view_index = self.buffer_views.len() - 1;
        let mut accessor = json!({
            "bufferView": view_index,
            "componentType": component_type,
            "count": count,
            "type": accessor_type,
        });
        if let (Some(target), Some(extra_map)) = (accessor.as_object_mut(), extra.as_object()) {
            for (key, value) in extra_map {
                target.insert(key.clone(), value.clone());
            }
        }
        self.accessors.push(accessor);
        self.accessors.len() - 1
    }

    /// Append a VEC3 f32 accessor (positions or deltas), with the
    /// min/max the glTF spec requires of POSITION accessors.
    pub fn accessor_vec3(&mut self, rows: &[[f32; 3]]) -> usize {
        let mut payload = Vec::with_capacity(rows.len() * 12);
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for row in rows {
            for (axis, component) in row.iter().enumerate() {
                min[axis] = min[axis].min(*component);
                max[axis] = max[axis].max(*component);
                payload.extend_from_slice(&component.to_le_bytes());
            }
        }
        self.push_accessor(
            &payload,
            5126,
            rows.len(),
            "VEC3",
            json!({ "min": min, "max": max }),
        )
    }

    /// Append a VEC2 f32 accessor (UVs).
    pub fn accessor_vec2(&mut self, rows: &[[f32; 2]]) -> usize {
        let mut payload = Vec::with_capacity(rows.len() * 8);
        for row in rows {
            for component in row {
                payload.extend_from_slice(&component.to_le_bytes());
            }
        }
        self.push_accessor(&payload, 5126, rows.len(), "VEC2", json!({}))
    }

    /// Append a VEC4 f32 accessor (weights).
    pub fn accessor_vec4_f32(&mut self, rows: &[[f32; 4]]) -> usize {
        let mut payload = Vec::with_capacity(rows.len() * 16);
        for row in rows {
            for component in row {
                payload.extend_from_slice(&component.to_le_bytes());
            }
        }
        self.push_accessor(&payload, 5126, rows.len(), "VEC4", json!({}))
    }

    /// Append a VEC4 u16 accessor (joints).
    pub fn accessor_vec4_u16(&mut self, rows: &[[u16; 4]]) -> usize {
        let mut payload = Vec::with_capacity(rows.len() * 8);
        for row in rows {
            for component in row {
                payload.extend_from_slice(&component.to_le_bytes());
            }
        }
        self.push_accessor(&payload, 5123, rows.len(), "VEC4", json!({}))
    }

    /// Append a SCALAR u32 index accessor.
    pub fn accessor_indices(&mut self, indices: &[u32]) -> usize {
        let mut payload = Vec::with_capacity(indices.len() * 4);
        for index in indices {
            payload.extend_from_slice(&index.to_le_bytes());
        }
        self.push_accessor(&payload, 5125, indices.len(), "SCALAR", json!({}))
    }

    /// Append a MAT4 f32 accessor (inverse bind matrices),
    /// column-major 16-tuples.
    pub fn accessor_mat4(&mut self, matrices: &[[f32; 16]]) -> usize {
        let mut payload = Vec::with_capacity(matrices.len() * 64);
        for matrix in matrices {
            for component in matrix {
                payload.extend_from_slice(&component.to_le_bytes());
            }
        }
        self.push_accessor(&payload, 5126, matrices.len(), "MAT4", json!({}))
    }

    /// The accumulated BIN bytes.
    pub fn bin(&self) -> &[u8] {
        &self.bin
    }

    /// The bufferView table.
    pub fn buffer_views(&self) -> &[Value] {
        &self.buffer_views
    }

    /// The accessor table.
    pub fn accessors(&self) -> &[Value] {
        &self.accessors
    }
}
}

pub mod skeleton {
    /// The canonical 65 joints, in skin order: (name, parent index).
    pub const CANONICAL_JOINTS: &[(&str, Option<usize>)] = &[
    ("Hips", None),
    ("Spine", Some(0)),
    ("Spine1", Some(1)),
    ("Spine2", Some(2)),
    ("Neck", Some(3)),
    ("Head", Some(4)),
    ("HeadTop_End", Some(5)),
    ("LeftShoulder", Some(3)),
    ("LeftArm", Some(7)),
    ("LeftForeArm", Some(8)),
    ("LeftHand", Some(9)),
    ("LeftHandThumb1", Some(10)),
    ("LeftHandThumb2", Some(11)),
    ("LeftHandThumb3", Some(12)),
    ("LeftHandThumb_End", Some(13)),
    ("LeftHandIndex1", Some(10)),
    ("LeftHandIndex2", Some(15)),
    ("LeftHandIndex3", Some(16)),
    ("LeftHandIndex_End", Some(17)),
    ("LeftHandMiddle1", Some(10)),
    ("LeftHandMiddle2", Some(19)),
    ("LeftHandMiddle3", Some(20)),
    ("LeftHandMiddle_End", Some(21)),
    ("LeftHandRing1", Some(10)),
    ("LeftHandRing2", Some(23)),
    ("LeftHandRing3", Some(24)),
    ("LeftHandRing_End", Some(25)),
    ("LeftHandPinky1", Some(10)),
    ("LeftHandPinky2", Some(27)),
    ("LeftHandPinky3", Some(28)),
    ("LeftHandPinky_End", Some(29)),
    ("LeftUpLeg", Some(0)),
    ("LeftLeg", Some(31)),
    ("LeftFoot", Some(32)),
    ("LeftToeBase", Some(33)),
    ("LeftToe_End", Some(34)),
    ("RightShoulder", Some(3)),
    ("RightArm", Some(36)),
    ("RightForeArm", Some(37)),
    ("RightHand", Some(38)),
    ("RightHandThumb1", Some(39)),
    ("RightHandThumb2", Some(40)),
    ("RightHandThumb3", Some(41)),
    ("RightHandThumb_End", Some(42)),
    ("RightHandIndex1", Some(39)),
    ("RightHandIndex2", Some(44)),
    ("RightHandIndex3", Some(45)),
    ("RightHandIndex_End", Some(46)),
    ("RightHandMiddle1", Some(39)),
    ("RightHandMiddle2", Some(48)),
    ("RightHandMiddle3", Some(49)),
    ("RightHandMiddle_End", Some(50)),
    ("RightHandRing1", Some(39)),
    ("RightHandRing2", Some(52)),
    ("RightHandRing3", Some(53)),
    ("RightHandRing_End", Some(54)),
    ("RightHandPinky1", Some(39)),
    ("RightHandPinky2", Some(56)),
    ("RightHandPinky3", Some(57)),
    ("RightHandPinky_End", Some(58)),
    ("RightUpLeg", Some(0)),
    ("RightLeg", Some(60)),
    ("RightFoot", Some(61)),
    ("RightToeBase", Some(62)),
    ("RightToe_End", Some(63)),
];
}
