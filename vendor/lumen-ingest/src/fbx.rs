//! The FBX native reader (format-ingest plan, FBX rung —
//! drei-parity census gap 2): a clean-room reader for the
//! Kaydara FBX binary format, written from the format's
//! public documentation (the binary node-record layout as
//! documented by the Blender Foundation's FBX documentation
//! project and the Autodesk FBX SDK references). It reads a
//! binary FBX into a typed [`FbxScene`] — scene-graph
//! hierarchy, geometry, material assignments, skinning, and
//! animation curves — plus the census record the ingest
//! layer pins into its Decision-7 record set.
//!
//! Convention sheet (claims, each verified by a control in
//! `tests/fbx_controls.rs` or the lane's differential gate
//! against the pinned Blender build, not by inspection):
//!
//! - **Versions.** The corpus census (77 files, 2026-12-15)
//!   found binary FBX only: v7200 ×1, v7400 ×73, v7500 ×1,
//!   v7700 ×2, and **no ASCII FBX anywhere**. This reader
//!   accepts binary v7000–v7700 (both node-record widths:
//!   32-bit below v7500, 64-bit at v7500+) and refuses other
//!   versions and the ASCII form **by name** — ASCII is a
//!   named non-goal until a consumer needs it (census
//!   evidence above).
//! - **Geometry.** Vertices are FBX `double` triples, carried
//!   as f32 in the estate frame the source declares — the
//!   reader does **not** re-axis or re-scale: the file's
//!   `GlobalSettings` (up axis, unit scale factor) ride the
//!   census, and frame conversion is the profile/mapping
//!   layer's act, exactly as SMD keys stay in profile units.
//!   Polygons triangulate by fan; a wrong fan is
//!   census-visible in the differential (vertex/triangle
//!   counts and bounding boxes reconcile per file).
//! - **Transforms.** A model's local matrix is
//!   `T * (PreRotation * LclRotation) * S`, the FBX SDK's
//!   composition minus the pivot terms: `RotationPivot`,
//!   `ScalingPivot`, `RotationOffset`, `ScalingOffset`, and
//!   `PostRotation` are censused and named as a loss when a
//!   file carries non-default values, never silently
//!   applied or silently dropped. Rest world positions
//!   accumulate the composed locals up the connection
//!   hierarchy.
//! - **Skinning and animation are carried** because the
//!   corpus census shows estate assets carrying them
//!   (44/77 files carry Skin/Cluster deformers; 5/77 carry
//!   animation stacks, 3 with curves). BlendShape deformers
//!   (4/77) are **counted, never carried** — the channel
//!   census rides the record as a named loss, as the SMD
//!   reader treats vertex animation.
//! - **Refuse, don't guess.** Unsupported node versions,
//!   array encodings, layer mapping/reference types, and
//!   geometry classes are refusals or named losses — never
//!   a quiet approximation.

use std::collections::HashMap;

use serde_json::{Value, json};

use crate::math::{EulerOrder, Quat, Vec3, q_from_euler, q_mul};
use crate::{IngestError, IngestResult};

/// The FBX adapter's identity, pinned into every FBX census
/// document.
pub const FBX_ADAPTER_ID: &str = "lumen-ingest-fbx/1";

/// The FBX record document format stamp.
pub const FBX_RECORD_FORMAT: &str = "lumen-ingest-fbx-record/1";

/// Largest source file the reader accepts, bytes. The
/// largest corpus FBX is ~74 MB; the bound is headroom,
/// not a target.
pub const FBX_FILE_MAX_BYTES: usize = 512 * 1024 * 1024;
/// Largest total node-record count in one file.
pub const FBX_NODES_MAX: usize = 1_000_000;
/// Largest property count on one node record.
pub const FBX_PROPERTIES_MAX: u64 = 1_000_000;
/// Largest element count in one property array.
pub const FBX_ARRAY_ELEMENTS_MAX: usize = 1 << 28;
/// Largest decompressed array payload, bytes (zip-bomb
/// guard for encoding-1 arrays).
pub const FBX_ARRAY_BYTES_MAX: usize = 512 * 1024 * 1024;
/// Deepest node-record nesting accepted.
pub const FBX_DEPTH_MAX: usize = 64;
/// Largest object count in the Objects section.
pub const FBX_OBJECTS_MAX: usize = 1_000_000;
/// FBX time unit: ticks per second (FBX SDK `FBX_TIME`
/// constant, from the public documentation).
pub const FBX_TICKS_PER_SECOND: f64 = 46_186_158_000.0;

fn format_error(message: impl Into<String>) -> IngestError {
    IngestError::new("LMN-ING-FBX-FORMAT", message)
}

fn unsupported(message: impl Into<String>) -> IngestError {
    IngestError::new("LMN-ING-FBX-UNSUPPORTED", message)
}

// ---------------------------------------------------------------------
// Binary node-record parser (structure only)
// ---------------------------------------------------------------------

/// One decoded property value.
#[derive(Debug, Clone, PartialEq)]
enum Prop {
    I16(i16),
    Bool(bool),
    I32(i32),
    F32(f32),
    F64(f64),
    I64(i64),
    Str(Vec<u8>),
    Raw(Vec<u8>),
    F32s(Vec<f32>),
    F64s(Vec<f64>),
    I32s(Vec<i32>),
    I64s(Vec<i64>),
    Bools(Vec<bool>),
    Bytes(Vec<u8>),
}

impl Prop {
    fn as_i64(&self) -> Option<i64> {
        match self {
            Prop::I16(v) => Some(i64::from(*v)),
            Prop::I32(v) => Some(i64::from(*v)),
            Prop::I64(v) => Some(*v),
            _ => None,
        }
    }

    fn as_f64(&self) -> Option<f64> {
        match self {
            Prop::F32(v) => Some(f64::from(*v)),
            Prop::F64(v) => Some(*v),
            Prop::I32(v) => Some(f64::from(*v)),
            Prop::I64(v) => Some(*v as f64),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<String> {
        match self {
            Prop::Str(bytes) => Some(decode_name(bytes)),
            _ => None,
        }
    }
}

/// FBX name bytes are UTF-8 by convention; a writer that
/// used a legacy codepage must not refuse the whole file
/// over a display string (structure keys on ids, never on
/// names), so decoding is lossy and the caller censuses
/// whether any replacement happened.
fn decode_name(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn name_was_lossy(bytes: &[u8]) -> bool {
    std::str::from_utf8(bytes).is_err()
}

/// One node record: a name, typed properties, children.
#[derive(Debug, Clone, PartialEq)]
struct RawNode {
    name: String,
    name_lossy: bool,
    props: Vec<Prop>,
    children: Vec<RawNode>,
}

impl RawNode {
    fn child(&self, name: &str) -> Option<&RawNode> {
        self.children.iter().find(|c| c.name == name)
    }

    fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a RawNode> + 'a {
        self.children.iter().filter(move |c| c.name == name)
    }
}

struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize, what: &str) -> IngestResult<&'a [u8]> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| format_error(format!("{what}: offset overflow")))?;
        let slice = self
            .bytes
            .get(self.pos..end)
            .ok_or_else(|| format_error(format!("{what}: truncated at byte {}", self.pos)))?;
        self.pos = end;
        Ok(slice)
    }

    fn u8(&mut self, what: &str) -> IngestResult<u8> {
        Ok(self.take(1, what)?[0])
    }

    fn u32(&mut self, what: &str) -> IngestResult<u32> {
        let b = self.take(4, what)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn u64(&mut self, what: &str) -> IngestResult<u64> {
        let b = self.take(8, what)?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    fn i16(&mut self, what: &str) -> IngestResult<i16> {
        let b = self.take(2, what)?;
        Ok(i16::from_le_bytes([b[0], b[1]]))
    }

    fn i32(&mut self, what: &str) -> IngestResult<i32> {
        let b = self.take(4, what)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn i64(&mut self, what: &str) -> IngestResult<i64> {
        let b = self.take(8, what)?;
        Ok(i64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    fn f32(&mut self, what: &str) -> IngestResult<f32> {
        let b = self.take(4, what)?;
        Ok(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn f64(&mut self, what: &str) -> IngestResult<f64> {
        let b = self.take(8, what)?;
        Ok(f64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }
}

/// The parsed file header.
struct Header {
    version: u32,
    /// Node-record integer width: 4 below v7500, 8 at v7500+.
    wide: bool,
}

fn parse_header(bytes: &[u8]) -> IngestResult<Header> {
    const MAGIC: &[u8; 23] = b"Kaydara FBX Binary  \x00\x1a\x00";
    if bytes.len() < 27 {
        return Err(format_error("file is shorter than the 27-byte FBX header"));
    }
    if bytes.starts_with(b"; FBX") || bytes.starts_with(b";FBX") {
        return Err(unsupported(
            "ASCII FBX is a named non-goal: the corpus census found no ASCII FBX in the estate corpus",
        ));
    }
    if &bytes[..23] != MAGIC {
        return Err(format_error(
            "missing the Kaydara FBX binary magic — not a binary FBX file",
        ));
    }
    let version = u32::from_le_bytes([bytes[23], bytes[24], bytes[25], bytes[26]]);
    if !(7000..=7700).contains(&version) {
        return Err(unsupported(format!(
            "FBX version {version}: this reader covers binary v7000-v7700 (the corpus census found v7200/v7400/v7500/v7700)"
        )));
    }
    Ok(Header {
        version,
        wide: version >= 7500,
    })
}

struct Parser {
    header: Header,
    nodes_seen: usize,
}

impl Parser {
    fn field(&self, cur: &mut Cursor, what: &str) -> IngestResult<u64> {
        if self.header.wide {
            cur.u64(what)
        } else {
            Ok(u64::from(cur.u32(what)?))
        }
    }

    fn null_len(&self) -> usize {
        if self.header.wide { 25 } else { 13 }
    }

    /// Parses one node record at the cursor. A null record
    /// (the list sentinel) returns `Ok(None)`.
    fn parse_node(&mut self, cur: &mut Cursor, depth: usize) -> IngestResult<Option<RawNode>> {
        if depth > FBX_DEPTH_MAX {
            return Err(format_error(format!(
                "node nesting deeper than {FBX_DEPTH_MAX} levels"
            )));
        }
        self.nodes_seen += 1;
        if self.nodes_seen > FBX_NODES_MAX {
            return Err(format_error(format!(
                "more than {FBX_NODES_MAX} node records in one file"
            )));
        }
        let start = cur.pos;
        let end_offset = self.field(cur, "node end offset")?;
        let num_props = self.field(cur, "node property count")?;
        let prop_len = self.field(cur, "node property list length")?;
        let name_len = usize::from(cur.u8("node name length")?);
        if end_offset == 0 && num_props == 0 && prop_len == 0 && name_len == 0 {
            // Null record: the header fields ARE the record.
            let want = start + self.null_len();
            if cur.pos != want {
                return Err(format_error("null record has a malformed width"));
            }
            return Ok(None);
        }
        let end = usize::try_from(end_offset)
            .map_err(|_| format_error("node end offset does not fit an offset"))?;
        if end > cur.bytes.len() || end <= start {
            return Err(format_error(format!(
                "node end offset {end} is outside the file ({} bytes) or not past its start {start}",
                cur.bytes.len()
            )));
        }
        if num_props > FBX_PROPERTIES_MAX {
            return Err(format_error(format!(
                "node at byte {start} declares {num_props} properties (bound {FBX_PROPERTIES_MAX})"
            )));
        }
        let name_bytes = cur.take(name_len, "node name")?;
        let name = decode_name(name_bytes);
        let name_lossy = name_was_lossy(name_bytes);
        let props_start = cur.pos;
        let mut props = Vec::new();
        for _ in 0..num_props {
            props.push(self.parse_prop(cur, &name)?);
        }
        let props_end = props_start
            .checked_add(usize::try_from(prop_len).unwrap_or(usize::MAX))
            .ok_or_else(|| format_error("property list length overflow"))?;
        if cur.pos != props_end {
            return Err(format_error(format!(
                "node {name:?}: properties occupy {} bytes but the record declares {prop_len}",
                cur.pos - props_start
            )));
        }
        if cur.pos > end {
            return Err(format_error(format!(
                "node {name:?}: properties overrun its record end"
            )));
        }
        let mut children = Vec::new();
        if cur.pos < end {
            // A node whose record ends right after its property
            // list carries no children and no terminating null
            // record — the shape the common exporters write for
            // leaf nodes. Anything between the property list and
            // the record end must hold the child list plus its
            // terminating null record.
            if end - cur.pos < self.null_len() {
                return Err(format_error(format!(
                    "node {name:?}: child list region of {} bytes cannot hold the null record",
                    end - cur.pos
                )));
            }
            let children_end = end - self.null_len();
            while cur.pos < children_end {
                match self.parse_node(cur, depth + 1)? {
                    Some(child) => children.push(child),
                    None => {
                        return Err(format_error(format!(
                            "node {name:?}: a null record appears before the child list ends"
                        )));
                    }
                }
            }
            if cur.pos != children_end {
                return Err(format_error(format!(
                    "node {name:?}: child list overruns its record end"
                )));
            }
            // The terminating null record.
            match self.parse_node(cur, depth + 1)? {
                None => {}
                Some(_) => {
                    return Err(format_error(format!(
                        "node {name:?}: child list is not terminated by a null record"
                    )));
                }
            }
            if cur.pos != end {
                return Err(format_error(format!(
                    "node {name:?}: record ends at {} but its end offset says {end}",
                    cur.pos
                )));
            }
        }
        Ok(Some(RawNode {
            name,
            name_lossy,
            props,
            children,
        }))
    }

    fn parse_prop(&mut self, cur: &mut Cursor, node: &str) -> IngestResult<Prop> {
        let ty = cur.u8("property type")?;
        match ty {
            b'Y' => Ok(Prop::I16(cur.i16("i16 property")?)),
            b'C' => Ok(Prop::Bool(cur.u8("bool property")? != 0)),
            b'I' => Ok(Prop::I32(cur.i32("i32 property")?)),
            b'F' => Ok(Prop::F32(cur.f32("f32 property")?)),
            b'D' => Ok(Prop::F64(cur.f64("f64 property")?)),
            b'L' => Ok(Prop::I64(cur.i64("i64 property")?)),
            b'S' => {
                let len = usize::try_from(cur.u32("string length")?)
                    .map_err(|_| format_error("string length overflow"))?;
                Ok(Prop::Str(cur.take(len, "string property")?.to_vec()))
            }
            b'R' => {
                let len = usize::try_from(cur.u32("raw length")?)
                    .map_err(|_| format_error("raw length overflow"))?;
                Ok(Prop::Raw(cur.take(len, "raw property")?.to_vec()))
            }
            b'f' | b'd' | b'l' | b'i' | b'c' | b'b' => self.parse_array(cur, node, ty),
            other => Err(format_error(format!(
                "node {node:?}: unknown property type byte 0x{other:02x} at byte {}",
                cur.pos - 1
            ))),
        }
    }

    fn parse_array(&mut self, cur: &mut Cursor, node: &str, ty: u8) -> IngestResult<Prop> {
        let elem_size: usize = match ty {
            b'f' | b'i' => 4,
            b'd' | b'l' => 8,
            b'c' | b'b' => 1,
            _ => unreachable!(),
        };
        let len = usize::try_from(cur.u32("array length")?)
            .map_err(|_| format_error("array length overflow"))?;
        if len > FBX_ARRAY_ELEMENTS_MAX {
            return Err(format_error(format!(
                "node {node:?}: array of {len} elements exceeds the bound {FBX_ARRAY_ELEMENTS_MAX}"
            )));
        }
        let encoding = cur.u32("array encoding")?;
        let comp_len = usize::try_from(cur.u32("array compressed length")?)
            .map_err(|_| format_error("array compressed length overflow"))?;
        let want_bytes = len
            .checked_mul(elem_size)
            .ok_or_else(|| format_error("array byte length overflow"))?;
        if want_bytes > FBX_ARRAY_BYTES_MAX {
            return Err(format_error(format!(
                "node {node:?}: array payload of {want_bytes} bytes exceeds the bound {FBX_ARRAY_BYTES_MAX}"
            )));
        }
        let raw: Vec<u8> = match encoding {
            0 => cur.take(want_bytes, "array payload")?.to_vec(),
            1 => {
                let packed = cur.take(comp_len, "compressed array payload")?;
                use std::io::Read;
                let mut out = Vec::with_capacity(want_bytes);
                let mut decoder = flate2::read::ZlibDecoder::new(packed);
                decoder
                    .read_to_end(&mut out)
                    .map_err(|e| format_error(format!("node {node:?}: zlib array payload: {e}")))?;
                if out.len() != want_bytes {
                    return Err(format_error(format!(
                        "node {node:?}: zlib array payload inflates to {} bytes, expected {want_bytes}",
                        out.len()
                    )));
                }
                out
            }
            other => {
                return Err(unsupported(format!(
                    "node {node:?}: array encoding {other} (only 0 = stored and 1 = zlib are documented)"
                )));
            }
        };
        let mut acur = Cursor {
            bytes: &raw,
            pos: 0,
        };
        let prop = match ty {
            b'f' => {
                let mut v = Vec::with_capacity(len);
                for _ in 0..len {
                    v.push(acur.f32("f32 array")?);
                }
                Prop::F32s(v)
            }
            b'd' => {
                let mut v = Vec::with_capacity(len);
                for _ in 0..len {
                    v.push(acur.f64("f64 array")?);
                }
                Prop::F64s(v)
            }
            b'i' => {
                let mut v = Vec::with_capacity(len);
                for _ in 0..len {
                    v.push(acur.i32("i32 array")?);
                }
                Prop::I32s(v)
            }
            b'l' => {
                let mut v = Vec::with_capacity(len);
                for _ in 0..len {
                    v.push(acur.i64("i64 array")?);
                }
                Prop::I64s(v)
            }
            b'c' => {
                let mut v = Vec::with_capacity(len);
                for _ in 0..len {
                    v.push(acur.u8("bool array")? != 0);
                }
                Prop::Bools(v)
            }
            _ => Prop::Bytes(raw),
        };
        Ok(prop)
    }
}

// ---------------------------------------------------------------------
// Typed scene (the carried representation)
// ---------------------------------------------------------------------

/// One scene-graph node (an FBX `Model` object): hierarchy,
/// local rest transform, and its geometry link.
#[derive(Debug, Clone, PartialEq)]
pub struct FbxNode {
    /// FBX object id.
    pub id: i64,
    /// Object name (the part before the `\0\x01` class split).
    pub name: String,
    /// Model class (`Mesh`, `LimbNode`, `Null`, `Camera`, …).
    pub class: String,
    /// Parent node index in [`FbxScene::nodes`], or `None`
    /// for a scene root.
    pub parent: Option<usize>,
    /// `Lcl Translation`, FBX units.
    pub translation: Vec3,
    /// `Lcl Rotation`, Euler degrees, composed under
    /// `rotation_order`.
    pub rotation_euler_deg: Vec3,
    /// `PreRotation`, Euler degrees (FBX default XYZ order).
    pub pre_rotation_euler_deg: Vec3,
    /// `Lcl Scaling`.
    pub scaling: Vec3,
    /// The model's rotation order (Properties70
    /// `RotationOrder`).
    pub rotation_order: EulerOrder,
    /// Rest world position, accumulated composed locals —
    /// the field the glTF ingest record calls
    /// `rest_position`.
    pub rest_world_position: Vec3,
    /// Index into [`FbxScene::geometries`], when the model
    /// carries a mesh.
    pub geometry: Option<usize>,
    /// Indices into [`FbxScene::materials`], in connection
    /// order (layer material indices address this list).
    pub materials: Vec<usize>,
}

/// One geometry (an FBX `Geometry` object of class `Mesh`),
/// triangulated, with per-corner layer data aligned to the
/// triangle stream.
#[derive(Debug, Clone, PartialEq)]
pub struct FbxGeometry {
    /// FBX object id.
    pub id: i64,
    /// Object name.
    pub name: String,
    /// Control-point positions (f32 narrows the file's f64;
    /// the census records the source width).
    pub vertices: Vec<[f32; 3]>,
    /// Triangulated control-point indices (fan per polygon).
    pub indices: Vec<[u32; 3]>,
    /// Per-corner normals, `3 * indices.len()` entries
    /// aligned corner-for-corner with `indices`, when the
    /// file carries a normal layer.
    pub corner_normals: Option<Vec<[f32; 3]>>,
    /// Per-corner UVs, aligned as `corner_normals`.
    pub corner_uvs: Option<Vec<[f32; 2]>>,
    /// Per-triangle material slot (an index into the owning
    /// model's material list), when the file carries a
    /// material layer; `AllSame` fills one slot throughout.
    pub triangle_materials: Option<Vec<i32>>,
    /// Source polygon count before triangulation.
    pub polygons: usize,
}

/// One material (an FBX `Material` object).
#[derive(Debug, Clone, PartialEq)]
pub struct FbxMaterial {
    /// FBX object id.
    pub id: i64,
    /// Object name.
    pub name: String,
    /// `DiffuseColor` from Properties70, when declared.
    pub diffuse: Option<Vec3>,
}

/// One skin cluster: the weights one bone exerts on one
/// geometry.
#[derive(Debug, Clone, PartialEq)]
pub struct FbxCluster {
    /// FBX object id of the Cluster deformer.
    pub id: i64,
    /// Bone node index in [`FbxScene::nodes`], resolved
    /// through the connection graph; `None` when the file
    /// links the cluster to no model (a named census loss,
    /// not a refusal — the weights still carry).
    pub bone: Option<usize>,
    /// Control-point indices the weights address.
    pub indexes: Vec<u32>,
    /// Per-index weights, parallel to `indexes`.
    pub weights: Vec<f32>,
    /// The cluster `Transform` matrix (row-major 4x4, as
    /// stored).
    pub transform: [f64; 16],
    /// The cluster `TransformLink` matrix (row-major 4x4,
    /// as stored).
    pub transform_link: [f64; 16],
}

/// One skin (an FBX `Deformer` of class `Skin`) bound to a
/// geometry.
#[derive(Debug, Clone, PartialEq)]
pub struct FbxSkin {
    /// FBX object id of the Skin deformer.
    pub id: i64,
    /// Geometry index in [`FbxScene::geometries`].
    pub geometry: usize,
    /// Clusters, in file order.
    pub clusters: Vec<FbxCluster>,
}

/// One animation curve: keys for one component of one
/// property of one node.
#[derive(Debug, Clone, PartialEq)]
pub struct FbxCurve {
    /// Target node index in [`FbxScene::nodes`], when the
    /// curve node's connection resolves to a model.
    pub target: Option<usize>,
    /// The animated property (`Lcl Translation`, …).
    pub property: String,
    /// The component (`d|X`, `d|Y`, `d|Z`, or `d` for a
    /// scalar property).
    pub component: String,
    /// Key times, FBX ticks (see [`FBX_TICKS_PER_SECOND`]).
    pub times: Vec<i64>,
    /// Key values, parallel to `times`.
    pub values: Vec<f32>,
}

/// One animation layer: the curves it groups.
#[derive(Debug, Clone, PartialEq)]
pub struct FbxAnimLayer {
    /// Layer name.
    pub name: String,
    /// Curves, in file order.
    pub curves: Vec<FbxCurve>,
}

/// One animation stack (an FBX `AnimationStack` object).
#[derive(Debug, Clone, PartialEq)]
pub struct FbxAnimStack {
    /// Stack name.
    pub name: String,
    /// Layers, in file order.
    pub layers: Vec<FbxAnimLayer>,
}

/// The carried scene: everything downstream surfaces see,
/// shaped so an FBX asset reads identically to a glTF one
/// (nodes with rest positions, meshes with tallies and
/// material lists, a skeleton subset, skins, animations).
#[derive(Debug, Clone, PartialEq)]
pub struct FbxScene {
    /// FBX binary version (7400, 7500, …).
    pub version: u32,
    /// GlobalSettings `UpAxis` (0=X, 1=Y, 2=Z), as declared.
    pub up_axis: Option<i64>,
    /// GlobalSettings `UnitScaleFactor` (centimetres per
    /// unit), as declared.
    pub unit_scale_factor: Option<f64>,
    /// Scene-graph nodes, in file order.
    pub nodes: Vec<FbxNode>,
    /// Geometries, in file order.
    pub geometries: Vec<FbxGeometry>,
    /// Materials, in file order.
    pub materials: Vec<FbxMaterial>,
    /// Skins, in file order.
    pub skins: Vec<FbxSkin>,
    /// Animation stacks, in file order.
    pub animations: Vec<FbxAnimStack>,
}

/// Per-geometry tallies for the record (mirrors the glTF
/// ingest record's `MeshSummary`, plus the geometry
/// statistics the differential gate reconciles).
#[derive(Debug, Clone, PartialEq)]
pub struct FbxMeshSummary {
    /// Geometry name.
    pub name: String,
    /// Owning node name, when linked.
    pub model: Option<String>,
    /// Control-point (vertex) count.
    pub vertices: usize,
    /// Source polygon count.
    pub polygons: usize,
    /// Triangle count after fan triangulation.
    pub triangles: usize,
    /// Material names on the owning model, in slot order.
    pub materials: Vec<String>,
    /// Whether a normal layer was carried.
    pub has_normals: bool,
    /// Whether a UV layer was carried.
    pub has_uvs: bool,
    /// Bounding box minimum over control points.
    pub bbox_min: [f32; 3],
    /// Bounding box maximum over control points.
    pub bbox_max: [f32; 3],
    /// Mean control point.
    pub centroid: [f32; 3],
}

/// The FBX census (format `lumen-ingest-fbx-record/1`):
/// the adapter-side half of the Decision-7 ingest record
/// for an FBX ingest — source pin, node/mesh/skin/animation
/// census, the named losses the format and this rung
/// impose.
#[derive(Debug, Clone, PartialEq)]
pub struct FbxCensus {
    /// SHA-256 of the source file's bytes.
    pub source_file_sha256: String,
    /// Source file length in bytes.
    pub source_bytes: usize,
    /// FBX binary version.
    pub fbx_version: u32,
    /// The file's `Creator` string, when present.
    pub creator: Option<String>,
    /// GlobalSettings up axis, as declared.
    pub up_axis: Option<i64>,
    /// GlobalSettings unit scale factor, as declared.
    pub unit_scale_factor: Option<f64>,
    /// Total node records parsed (structure census).
    pub node_records: usize,
    /// Object counts by class.
    pub models: usize,
    /// Geometry objects carried.
    pub geometries: usize,
    /// Material objects.
    pub materials: usize,
    /// Skin deformers carried.
    pub skins: usize,
    /// Clusters across all skins.
    pub clusters: usize,
    /// Animation stacks / curves / keys carried.
    pub animation_stacks: usize,
    /// Animation curves carried.
    pub animation_curves: usize,
    /// Animation keys across all curves.
    pub animation_keys: usize,
    /// BlendShape deformers counted, never carried.
    pub blendshape_deformers: usize,
    /// BlendShape channels counted, never carried.
    pub blendshape_channels: usize,
    /// Texture + Video objects counted, never carried.
    pub media_objects: usize,
    /// Per-geometry summaries.
    pub meshes: Vec<FbxMeshSummary>,
    /// Named losses (format-imposed and rung-imposed).
    pub losses: Vec<String>,
}

impl FbxCensus {
    /// The census as a JSON document.
    pub fn to_value(&self) -> Value {
        json!({
            "format": FBX_RECORD_FORMAT,
            "adapter": FBX_ADAPTER_ID,
            "provenance": {
                "source_fbx_sha256": self.source_file_sha256,
                "source_bytes": self.source_bytes,
                "fbx_version": self.fbx_version,
                "creator": self.creator,
            },
            "global_settings": {
                "up_axis": self.up_axis,
                "unit_scale_factor": self.unit_scale_factor,
            },
            "census": {
                "node_records": self.node_records,
                "models": self.models,
                "geometries": self.geometries,
                "materials": self.materials,
                "skins": self.skins,
                "clusters": self.clusters,
                "animation_stacks": self.animation_stacks,
                "animation_curves": self.animation_curves,
                "animation_keys": self.animation_keys,
                "blendshape_deformers": self.blendshape_deformers,
                "blendshape_channels": self.blendshape_channels,
                "media_objects": self.media_objects,
            },
            "meshes": self.meshes.iter().map(|m| json!({
                "name": m.name,
                "model": m.model,
                "vertices": m.vertices,
                "polygons": m.polygons,
                "triangles": m.triangles,
                "materials": m.materials,
                "has_normals": m.has_normals,
                "has_uvs": m.has_uvs,
                "bbox_min": m.bbox_min,
                "bbox_max": m.bbox_max,
                "centroid": m.centroid,
            })).collect::<Vec<_>>(),
            "losses": self.losses,
        })
    }
}

/// A completed read: the carried scene plus the census.
#[derive(Debug, Clone, PartialEq)]
pub struct FbxRead {
    /// The scene in the estate ingest representation.
    pub scene: FbxScene,
    /// The census document data.
    pub census: FbxCensus,
}

// ---------------------------------------------------------------------
// Properties70 access
// ---------------------------------------------------------------------

/// A `Properties70` property set, keyed by property name.
/// Value slices are cloned (they are a handful of scalars
/// per property); the parse tree is not borrowed from.
struct Props70 {
    /// name → the P node's value properties (from index 4).
    values: HashMap<String, Vec<Prop>>,
}

fn props70(node: &RawNode) -> Props70 {
    let mut values = HashMap::new();
    if let Some(p70) = node.child("Properties70") {
        for p in p70.children_named("P") {
            if let Some(name) = p.props.first().and_then(Prop::as_str) {
                let tail = if p.props.len() > 4 {
                    p.props[4..].to_vec()
                } else {
                    Vec::new()
                };
                values.insert(name, tail);
            }
        }
    }
    Props70 { values }
}

impl Props70 {
    fn get_f64x3(&self, name: &str) -> Option<Vec3> {
        let v = self.values.get(name)?;
        if v.len() < 3 {
            return None;
        }
        Some([v[0].as_f64()?, v[1].as_f64()?, v[2].as_f64()?])
    }

    fn get_f64(&self, name: &str) -> Option<f64> {
        self.values.get(name)?.first()?.as_f64()
    }

    fn get_i64(&self, name: &str) -> Option<i64> {
        self.values.get(name)?.first()?.as_i64()
    }
}

// ---------------------------------------------------------------------
// Scene assembly
// ---------------------------------------------------------------------

/// One object from the Objects section, before resolution.
struct Object<'a> {
    id: i64,
    name: String,
    class: String,
    node: &'a RawNode,
}

/// Splits an FBX object name property (`Name\0\x01Class`).
fn split_object_name(raw: &str) -> String {
    match raw.split_once("\u{0}\u{1}") {
        Some((name, _)) => name.to_string(),
        None => raw.to_string(),
    }
}

/// One connection record.
#[derive(Debug, Clone)]
struct Conn {
    kind: String,
    src: i64,
    dst: i64,
    property: Option<String>,
}

fn parse_connections(root: Option<&RawNode>) -> Vec<Conn> {
    let mut out = Vec::new();
    if let Some(conns) = root {
        for c in conns.children_named("C") {
            let (Some(kind), Some(src), Some(dst)) = (
                c.props.first().and_then(Prop::as_str),
                c.props.get(1).and_then(Prop::as_i64),
                c.props.get(2).and_then(Prop::as_i64),
            ) else {
                continue;
            };
            out.push(Conn {
                kind,
                src,
                dst,
                property: c.props.get(3).and_then(Prop::as_str),
            });
        }
    }
    out
}

impl Conn {
    fn is_oo(&self) -> bool {
        self.kind == "OO"
    }
}

/// OO children of `dst`, in file order.
fn oo_children<'c>(conns: &'c [Conn], dst: i64) -> impl Iterator<Item = i64> + 'c {
    conns
        .iter()
        .filter(move |c| c.is_oo() && c.dst == dst)
        .map(|c| c.src)
}

/// The OO parent of `src`, when one exists.
fn oo_parent(conns: &[Conn], src: i64) -> Option<i64> {
    conns
        .iter()
        .find(|c| c.is_oo() && c.src == src)
        .map(|c| c.dst)
}

/// All OO parents of `src`, in file order. Most objects have
/// exactly one; some exporters additionally attach a deformer
/// to the scene root (id 0), so single-parent lookups that
/// need a specific target kind must select from the full set.
fn oo_parents<'c>(conns: &'c [Conn], src: i64) -> impl Iterator<Item = i64> + 'c {
    conns
        .iter()
        .filter(move |c| c.is_oo() && c.src == src)
        .map(|c| c.dst)
}

fn rotation_order(value: i64) -> IngestResult<EulerOrder> {
    match value {
        0 => Ok(EulerOrder::Xyz),
        1 => Ok(EulerOrder::Xzy),
        2 => Ok(EulerOrder::Yzx),
        3 => Ok(EulerOrder::Yxz),
        4 => Ok(EulerOrder::Zxy),
        5 => Ok(EulerOrder::Zyx),
        other => Err(unsupported(format!(
            "RotationOrder {other}: only the six Euler orders are documented (6 is the spheric order)"
        ))),
    }
}

type Mat4 = [[f64; 4]; 4];

fn mat_mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [[0.0; 4]; 4];
    for (r, row) in out.iter_mut().enumerate() {
        for (c, cell) in row.iter_mut().enumerate() {
            *cell = (0..4).map(|k| a[r][k] * b[k][c]).sum();
        }
    }
    out
}

fn mat_from_trs(t: Vec3, q: Quat, s: Vec3) -> Mat4 {
    let [x, y, z, w] = crate::math::q_norm(q);
    let (xx, yy, zz) = (x * x, y * y, z * z);
    let (xy, xz, yz) = (x * y, x * z, y * z);
    let (wx, wy, wz) = (w * x, w * y, w * z);
    let r = [
        [1.0 - 2.0 * (yy + zz), 2.0 * (xy - wz), 2.0 * (xz + wy)],
        [2.0 * (xy + wz), 1.0 - 2.0 * (xx + zz), 2.0 * (yz - wx)],
        [2.0 * (xz - wy), 2.0 * (yz + wx), 1.0 - 2.0 * (xx + yy)],
    ];
    [
        [r[0][0] * s[0], r[0][1] * s[1], r[0][2] * s[2], t[0]],
        [r[1][0] * s[0], r[1][1] * s[1], r[1][2] * s[2], t[1]],
        [r[2][0] * s[0], r[2][1] * s[1], r[2][2] * s[2], t[2]],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

fn as_f64_vec(prop: &Prop, what: &str) -> IngestResult<Vec<f64>> {
    match prop {
        Prop::F64s(v) => Ok(v.clone()),
        Prop::F32s(v) => Ok(v.iter().map(|x| f64::from(*x)).collect()),
        _ => Err(format_error(format!(
            "{what}: expected a float array property"
        ))),
    }
}

fn as_i32_vec(prop: &Prop, what: &str) -> IngestResult<Vec<i32>> {
    match prop {
        Prop::I32s(v) => Ok(v.clone()),
        Prop::I64s(v) => {
            let mut out = Vec::with_capacity(v.len());
            for x in v {
                out.push(
                    i32::try_from(*x).map_err(|_| {
                        format_error(format!("{what}: index {x} does not fit an i32"))
                    })?,
                );
            }
            Ok(out)
        }
        _ => Err(format_error(format!(
            "{what}: expected an integer array property"
        ))),
    }
}

fn layer_mapping(node: &RawNode, what: &str) -> IngestResult<(String, String)> {
    let mapping = node
        .child("MappingInformationType")
        .and_then(|n| n.props.first())
        .and_then(Prop::as_str)
        .ok_or_else(|| format_error(format!("{what}: missing MappingInformationType")))?;
    let reference = node
        .child("ReferenceInformationType")
        .and_then(|n| n.props.first())
        .and_then(Prop::as_str)
        .ok_or_else(|| format_error(format!("{what}: missing ReferenceInformationType")))?;
    Ok((mapping, reference))
}

/// Resolves one layer element to per-corner values aligned
/// with the triangulated corner stream. `corners` holds
/// (stream position, control-point index, polygon index)
/// per output corner.
fn resolve_layer<T: Copy>(
    what: &str,
    mapping: &str,
    reference: &str,
    data: &[T],
    index: Option<&[i32]>,
    corners: &[(usize, u32, usize)],
) -> IngestResult<Vec<T>> {
    let value_at = |source: usize| -> IngestResult<T> {
        let at = match reference {
            "Direct" => source,
            "IndexToDirect" => {
                let idx = index.ok_or_else(|| {
                    format_error(format!(
                        "{what}: IndexToDirect reference without an index array"
                    ))
                })?;
                let raw = idx.get(source).ok_or_else(|| {
                    format_error(format!("{what}: index array has no entry {source}"))
                })?;
                usize::try_from(*raw)
                    .map_err(|_| format_error(format!("{what}: negative layer index {raw}")))?
            }
            other => {
                return Err(unsupported(format!(
                    "{what}: ReferenceInformationType {other:?} (only Direct and IndexToDirect are documented)"
                )));
            }
        };
        data.get(at).copied().ok_or_else(|| {
            format_error(format!(
                "{what}: layer data has no entry {at} ({} entries)",
                data.len()
            ))
        })
    };
    let mut out = Vec::with_capacity(corners.len());
    for &(stream, control, polygon) in corners {
        let source = match mapping {
            "ByPolygonVertex" => stream,
            // "ByVertice" is the historical Kaydara spelling of
            // the per-control-point mapping (the corpus carries
            // it); same semantics, same resolution.
            "ByControlPoint" | "ByVertex" | "ByVertice" => control as usize,
            "ByPolygon" => polygon,
            "AllSame" => 0,
            other => {
                return Err(unsupported(format!(
                    "{what}: MappingInformationType {other:?} (only ByPolygonVertex, ByControlPoint/ByVertice, ByPolygon, AllSame are carried)"
                )));
            }
        };
        out.push(value_at(source)?);
    }
    Ok(out)
}

/// Extracts one Mesh geometry object.
fn extract_geometry(obj: &Object, losses: &mut Vec<String>) -> IngestResult<FbxGeometry> {
    let node = obj.node;
    let what = format!("geometry {:?}", obj.name);
    let vertices_node = node
        .child("Vertices")
        .ok_or_else(|| format_error(format!("{what}: missing Vertices")))?;
    let verts_raw = as_f64_vec(
        vertices_node
            .props
            .first()
            .ok_or_else(|| format_error(format!("{what}: Vertices carries no array")))?,
        &what,
    )?;
    if verts_raw.len() % 3 != 0 {
        return Err(format_error(format!(
            "{what}: Vertices length {} is not a multiple of 3",
            verts_raw.len()
        )));
    }
    let vertices: Vec<[f32; 3]> = verts_raw
        .as_chunks::<3>()
        .0
        .iter()
        .map(|c| [c[0] as f32, c[1] as f32, c[2] as f32])
        .collect();
    let pvi_node = node
        .child("PolygonVertexIndex")
        .ok_or_else(|| format_error(format!("{what}: missing PolygonVertexIndex")))?;
    let pvi = as_i32_vec(
        pvi_node
            .props
            .first()
            .ok_or_else(|| format_error(format!("{what}: PolygonVertexIndex carries no array")))?,
        &what,
    )?;
    // Decode polygons: (control indices, stream positions).
    let mut polygons: Vec<Vec<u32>> = Vec::new();
    let mut polygon_corners: Vec<Vec<usize>> = Vec::new();
    let mut current: Vec<u32> = Vec::new();
    let mut current_corners: Vec<usize> = Vec::new();
    for (stream, &v) in pvi.iter().enumerate() {
        let (index, ends) = if v < 0 { (-v - 1, true) } else { (v, false) };
        let index = u32::try_from(index)
            .map_err(|_| format_error(format!("{what}: polygon vertex index {v} is invalid")))?;
        if usize::try_from(index).unwrap_or(usize::MAX) >= vertices.len() {
            return Err(format_error(format!(
                "{what}: polygon vertex index {index} is outside the {} vertices",
                vertices.len()
            )));
        }
        current.push(index);
        current_corners.push(stream);
        if ends {
            if current.len() < 3 {
                return Err(format_error(format!(
                    "{what}: polygon {} has {} vertices (fewer than 3)",
                    polygons.len(),
                    current.len()
                )));
            }
            polygons.push(std::mem::take(&mut current));
            polygon_corners.push(std::mem::take(&mut current_corners));
        }
    }
    if !current.is_empty() {
        return Err(format_error(format!(
            "{what}: the last polygon is not terminated (no negative index)"
        )));
    }
    // Fan triangulation + the parallel corner stream.
    let mut indices: Vec<[u32; 3]> = Vec::new();
    let mut corners: Vec<(usize, u32, usize)> = Vec::new();
    for (poly_idx, poly) in polygons.iter().enumerate() {
        let pc = &polygon_corners[poly_idx];
        for i in 1..poly.len() - 1 {
            indices.push([poly[0], poly[i], poly[i + 1]]);
            corners.push((pc[0], poly[0], poly_idx));
            corners.push((pc[i], poly[i], poly_idx));
            corners.push((pc[i + 1], poly[i + 1], poly_idx));
        }
    }
    // Layers.
    let mut corner_normals = None;
    let mut corner_uvs = None;
    let mut triangle_materials = None;
    for child in &node.children {
        match child.name.as_str() {
            "LayerElementNormal" => {
                let (mapping, reference) = layer_mapping(child, &what)?;
                let data_node = child
                    .child("Normals")
                    .ok_or_else(|| format_error(format!("{what}: normal layer without Normals")))?;
                let raw = as_f64_vec(
                    data_node
                        .props
                        .first()
                        .ok_or_else(|| format_error(format!("{what}: Normals carries no array")))?,
                    &what,
                )?;
                if raw.len() % 3 != 0 {
                    return Err(format_error(format!(
                        "{what}: Normals length {} is not a multiple of 3",
                        raw.len()
                    )));
                }
                let data: Vec<[f32; 3]> = raw
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|c| [c[0] as f32, c[1] as f32, c[2] as f32])
                    .collect();
                let index = match child.child("NormalsIndex") {
                    Some(n) => Some(as_i32_vec(
                        n.props.first().ok_or_else(|| {
                            format_error(format!("{what}: NormalsIndex carries no array"))
                        })?,
                        &what,
                    )?),
                    None => None,
                };
                corner_normals = Some(resolve_layer(
                    &format!("{what} normals"),
                    &mapping,
                    &reference,
                    &data,
                    index.as_deref(),
                    &corners,
                )?);
            }
            "LayerElementUV" => {
                let (mapping, reference) = layer_mapping(child, &what)?;
                let data_node = child
                    .child("UV")
                    .ok_or_else(|| format_error(format!("{what}: UV layer without UV")))?;
                let raw = as_f64_vec(
                    data_node
                        .props
                        .first()
                        .ok_or_else(|| format_error(format!("{what}: UV carries no array")))?,
                    &what,
                )?;
                if raw.len() % 2 != 0 {
                    return Err(format_error(format!(
                        "{what}: UV length {} is not a multiple of 2",
                        raw.len()
                    )));
                }
                let data: Vec<[f32; 2]> = raw
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|c| [c[0] as f32, c[1] as f32])
                    .collect();
                let index = match child.child("UVIndex") {
                    Some(n) => Some(as_i32_vec(
                        n.props.first().ok_or_else(|| {
                            format_error(format!("{what}: UVIndex carries no array"))
                        })?,
                        &what,
                    )?),
                    None => None,
                };
                corner_uvs = Some(resolve_layer(
                    &format!("{what} UVs"),
                    &mapping,
                    &reference,
                    &data,
                    index.as_deref(),
                    &corners,
                )?);
            }
            "LayerElementMaterial" => {
                let (mapping, _reference) = layer_mapping(child, &what)?;
                let data_node = child.child("Materials").ok_or_else(|| {
                    format_error(format!("{what}: material layer without Materials"))
                })?;
                let data = as_i32_vec(
                    data_node.props.first().ok_or_else(|| {
                        format_error(format!("{what}: Materials carries no array"))
                    })?,
                    &what,
                )?;
                let mut per_polygon = Vec::with_capacity(polygons.len());
                for poly_idx in 0..polygons.len() {
                    let slot = match mapping.as_str() {
                        "ByPolygon" => {
                            let raw = data.get(poly_idx).ok_or_else(|| {
                                format_error(format!(
                                    "{what}: material layer has no entry for polygon {poly_idx}"
                                ))
                            })?;
                            *raw
                        }
                        "AllSame" => *data.first().ok_or_else(|| {
                            format_error(format!("{what}: AllSame material layer is empty"))
                        })?,
                        other => {
                            return Err(unsupported(format!(
                                "{what}: material MappingInformationType {other:?} (only ByPolygon and AllSame are carried)"
                            )));
                        }
                    };
                    per_polygon.push(slot);
                }
                let mut per_triangle = Vec::with_capacity(indices.len());
                for (poly_idx, poly) in polygons.iter().enumerate() {
                    for _ in 0..poly.len() - 2 {
                        per_triangle.push(per_polygon[poly_idx]);
                    }
                }
                triangle_materials = Some(per_triangle);
            }
            "Vertices" | "PolygonVertexIndex" | "Edges" | "Layer" | "Geometry" => {}
            other if other.starts_with("LayerElement") => {
                losses.push(format!(
                    "layer element {other} on geometry {:?} counted, never carried",
                    obj.name
                ));
            }
            _ => {}
        }
    }
    Ok(FbxGeometry {
        id: obj.id,
        name: obj.name.clone(),
        vertices,
        indices,
        corner_normals,
        corner_uvs,
        triangle_materials,
        polygons: polygons.len(),
    })
}

/// Reads one binary FBX file into the carried scene plus
/// its census record.
pub fn read_fbx(bytes: &[u8]) -> IngestResult<FbxRead> {
    if bytes.len() > FBX_FILE_MAX_BYTES {
        return Err(format_error(format!(
            "file of {} bytes exceeds the bound {FBX_FILE_MAX_BYTES}",
            bytes.len()
        )));
    }
    let header = parse_header(bytes)?;
    let version = header.version;
    let mut parser = Parser {
        header,
        nodes_seen: 0,
    };
    let mut cur = Cursor { bytes, pos: 27 };
    let mut roots: Vec<RawNode> = Vec::new();
    loop {
        if cur.pos >= bytes.len() {
            break;
        }
        match parser.parse_node(&mut cur, 0)? {
            Some(node) => roots.push(node),
            None => break,
        }
    }
    let node_records = parser.nodes_seen;

    let objects_node = roots
        .iter()
        .find(|n| n.name == "Objects")
        .ok_or_else(|| format_error("missing the Objects section"))?;
    if objects_node.children.len() > FBX_OBJECTS_MAX {
        return Err(format_error(format!(
            "more than {FBX_OBJECTS_MAX} objects in one file"
        )));
    }
    let conns = parse_connections(roots.iter().find(|n| n.name == "Connections"));

    let mut losses: Vec<String> = Vec::new();
    if !roots.iter().any(|n| n.name == "Connections") {
        losses.push(
            "the file carries no Connections section; hierarchy, material, skin, and animation links are all unresolvable"
                .to_string(),
        );
    }
    let mut lossy_names = 0usize;
    let mut objects: Vec<Object> = Vec::with_capacity(objects_node.children.len());
    for child in &objects_node.children {
        let Some(id) = child.props.first().and_then(Prop::as_i64) else {
            continue;
        };
        if let Some(Prop::Str(raw)) = child.props.get(1)
            && name_was_lossy(raw)
        {
            lossy_names += 1;
        }
        let name = child
            .props
            .get(1)
            .and_then(Prop::as_str)
            .map(|s| split_object_name(&s))
            .unwrap_or_default();
        let class = child
            .props
            .get(2)
            .and_then(Prop::as_str)
            .unwrap_or_default();
        objects.push(Object {
            id,
            name,
            class,
            node: child,
        });
    }
    if lossy_names > 0 {
        losses.push(format!(
            "{lossy_names} object names were not valid UTF-8 and were decoded lossily (structure keys on ids, never names)"
        ));
    }

    let by_id: HashMap<i64, &Object> = objects.iter().map(|o| (o.id, o)).collect();
    let kind_of = |obj: &Object| -> &'static str {
        match obj.node.name.as_str() {
            "Model" => "model",
            "Geometry" => "geometry",
            "Material" => "material",
            "Deformer" => "deformer",
            "AnimationStack" => "stack",
            "AnimationLayer" => "layer",
            "AnimationCurveNode" => "curvenode",
            "AnimationCurve" => "curve",
            _ => "other",
        }
    };

    // Global settings.
    let (up_axis, unit_scale_factor) = match roots.iter().find(|n| n.name == "GlobalSettings") {
        Some(gs) => {
            let p = props70(gs);
            (p.get_i64("UpAxis"), p.get_f64("UnitScaleFactor"))
        }
        None => (None, None),
    };
    let creator = roots
        .iter()
        .find(|n| n.name == "FBXHeaderExtension")
        .and_then(|h| h.child("Creator"))
        .and_then(|c| c.props.first())
        .and_then(Prop::as_str);

    // Geometries (Mesh class carried; other classes censused).
    let mut geometries: Vec<FbxGeometry> = Vec::new();
    let mut geometry_index: HashMap<i64, usize> = HashMap::new();
    let mut non_mesh_classes: HashMap<String, usize> = HashMap::new();
    for obj in objects.iter().filter(|o| o.node.name == "Geometry") {
        if obj.class == "Mesh" {
            let geo = extract_geometry(obj, &mut losses)?;
            geometry_index.insert(obj.id, geometries.len());
            geometries.push(geo);
        } else {
            *non_mesh_classes.entry(obj.class.clone()).or_default() += 1;
        }
    }
    let mut non_mesh_sorted: Vec<(&String, &usize)> = non_mesh_classes.iter().collect();
    non_mesh_sorted.sort();
    for (class, count) in non_mesh_sorted {
        losses.push(format!(
            "geometry objects of class {class:?} counted, never carried: {count}"
        ));
    }

    // Materials.
    let mut materials: Vec<FbxMaterial> = Vec::new();
    let mut material_index: HashMap<i64, usize> = HashMap::new();
    for obj in objects.iter().filter(|o| o.node.name == "Material") {
        let p = props70(obj.node);
        material_index.insert(obj.id, materials.len());
        materials.push(FbxMaterial {
            id: obj.id,
            name: obj.name.clone(),
            diffuse: p.get_f64x3("DiffuseColor"),
        });
    }

    // Nodes (Models) + local transforms.
    let mut model_index: HashMap<i64, usize> = HashMap::new();
    for obj in objects.iter().filter(|o| o.node.name == "Model") {
        model_index.insert(obj.id, model_index.len());
    }
    let mut pivot_models = 0usize;
    let mut geometric_models = 0usize;
    let mut nodes: Vec<FbxNode> = Vec::with_capacity(model_index.len());
    let mut locals: Vec<(Vec3, Quat, Vec3)> = Vec::with_capacity(model_index.len());
    for obj in objects.iter().filter(|o| o.node.name == "Model") {
        let p = props70(obj.node);
        let translation = p.get_f64x3("Lcl Translation").unwrap_or([0.0, 0.0, 0.0]);
        let rotation = p.get_f64x3("Lcl Rotation").unwrap_or([0.0, 0.0, 0.0]);
        let pre_rotation = p.get_f64x3("PreRotation").unwrap_or([0.0, 0.0, 0.0]);
        let scaling = p.get_f64x3("Lcl Scaling").unwrap_or([1.0, 1.0, 1.0]);
        let order = rotation_order(p.get_i64("RotationOrder").unwrap_or(0))?;
        for name in [
            "RotationPivot",
            "ScalingPivot",
            "RotationOffset",
            "ScalingOffset",
            "PostRotation",
        ] {
            if let Some(v) = p.get_f64x3(name)
                && v != [0.0, 0.0, 0.0]
            {
                pivot_models += 1;
                break;
            }
        }
        let geo_default = |name: &str, d: Vec3| p.get_f64x3(name).unwrap_or(d);
        if geo_default("GeometricTranslation", [0.0, 0.0, 0.0]) != [0.0, 0.0, 0.0]
            || geo_default("GeometricRotation", [0.0, 0.0, 0.0]) != [0.0, 0.0, 0.0]
            || geo_default("GeometricScaling", [1.0, 1.0, 1.0]) != [1.0, 1.0, 1.0]
        {
            geometric_models += 1;
        }
        let parent = oo_parent(&conns, obj.id).and_then(|pid| model_index.get(&pid).copied());
        let geometry =
            oo_children(&conns, obj.id).find_map(|cid| geometry_index.get(&cid).copied());
        let node_materials: Vec<usize> = oo_children(&conns, obj.id)
            .filter_map(|cid| material_index.get(&cid).copied())
            .collect();
        let q = q_mul(
            q_from_euler(EulerOrder::Xyz, pre_rotation, true),
            q_from_euler(order, rotation, true),
        );
        locals.push((translation, q, scaling));
        nodes.push(FbxNode {
            id: obj.id,
            name: obj.name.clone(),
            class: obj.class.clone(),
            parent,
            translation,
            rotation_euler_deg: rotation,
            pre_rotation_euler_deg: pre_rotation,
            scaling,
            rotation_order: order,
            rest_world_position: [0.0, 0.0, 0.0],
            geometry,
            materials: node_materials,
        });
    }
    if pivot_models > 0 {
        losses.push(format!(
            "models with non-default pivot properties counted, pivot terms not applied: {pivot_models}"
        ));
    }
    if geometric_models > 0 {
        losses.push(format!(
            "models with non-default Geometric* transforms counted, geometric transforms not applied: {geometric_models}"
        ));
    }
    // Rest world positions: composed locals up the hierarchy.
    {
        let mut memo: Vec<Option<Mat4>> = vec![None; nodes.len()];
        fn resolve(
            idx: usize,
            nodes: &[FbxNode],
            locals: &[(Vec3, Quat, Vec3)],
            memo: &mut [Option<Mat4>],
            visiting: &mut Vec<bool>,
        ) -> IngestResult<Mat4> {
            if let Some(m) = memo[idx] {
                return Ok(m);
            }
            if visiting[idx] {
                return Err(format_error(format!(
                    "model hierarchy has a cycle at node {:?}",
                    nodes[idx].name
                )));
            }
            visiting[idx] = true;
            let (t, q, s) = locals[idx];
            let local = mat_from_trs(t, q, s);
            let world = match nodes[idx].parent {
                Some(p) => {
                    let parent_world = resolve(p, nodes, locals, memo, visiting)?;
                    mat_mul(&parent_world, &local)
                }
                None => local,
            };
            visiting[idx] = false;
            memo[idx] = Some(world);
            Ok(world)
        }
        let mut visiting = vec![false; nodes.len()];
        for i in 0..nodes.len() {
            let world = resolve(i, &nodes, &locals, &mut memo, &mut visiting)?;
            nodes[i].rest_world_position = [world[0][3], world[1][3], world[2][3]];
        }
    }

    // Skins + clusters.
    let mut skins: Vec<FbxSkin> = Vec::new();
    let mut cluster_transform_absent = 0usize;
    for obj in objects
        .iter()
        .filter(|o| o.node.name == "Deformer" && o.class == "Skin")
    {
        // A skin's geometry link is the OO parent that IS a
        // geometry: exporters may also emit an OO attachment
        // to the scene root (id 0) ahead of it, and a
        // first-match parent lookup would land on the root.
        let parents: Vec<i64> = oo_parents(&conns, obj.id).collect();
        let Some(&geo_id) = parents.iter().find(|id| geometry_index.contains_key(id)) else {
            if parents.is_empty() {
                losses.push(format!(
                    "skin deformer {:?} is not connected to a geometry; not carried",
                    obj.name
                ));
            } else {
                losses.push(format!(
                    "skin deformer {:?} targets a geometry that was not carried; not carried",
                    obj.name
                ));
            }
            continue;
        };
        let geo_idx = geometry_index[&geo_id];
        let vertex_count = geometries[geo_idx].vertices.len();
        let mut clusters = Vec::new();
        for cluster_id in oo_children(&conns, obj.id) {
            let Some(cobj) = by_id.get(&cluster_id) else {
                continue;
            };
            if kind_of(cobj) != "deformer" || cobj.class != "Cluster" {
                continue;
            }
            let cnode = cobj.node;
            let indexes_raw = match cnode.child("Indexes") {
                Some(n) => as_i32_vec(
                    n.props.first().ok_or_else(|| {
                        format_error(format!("cluster {:?}: Indexes carries no array", cobj.name))
                    })?,
                    "cluster indexes",
                )?,
                None => Vec::new(),
            };
            let weights_raw = match cnode.child("Weights") {
                Some(n) => as_f64_vec(
                    n.props.first().ok_or_else(|| {
                        format_error(format!("cluster {:?}: Weights carries no array", cobj.name))
                    })?,
                    "cluster weights",
                )?,
                None => Vec::new(),
            };
            if indexes_raw.len() != weights_raw.len() {
                return Err(format_error(format!(
                    "cluster {:?}: {} indexes but {} weights",
                    cobj.name,
                    indexes_raw.len(),
                    weights_raw.len()
                )));
            }
            let mut indexes = Vec::with_capacity(indexes_raw.len());
            for raw in &indexes_raw {
                let idx = u32::try_from(*raw).map_err(|_| {
                    format_error(format!(
                        "cluster {:?}: negative vertex index {raw}",
                        cobj.name
                    ))
                })?;
                if usize::try_from(idx).unwrap_or(usize::MAX) >= vertex_count {
                    return Err(format_error(format!(
                        "cluster {:?}: vertex index {idx} is outside the geometry's {vertex_count} vertices",
                        cobj.name
                    )));
                }
                indexes.push(idx);
            }
            let matrix = |name: &str| -> IngestResult<Option<[f64; 16]>> {
                match cnode.child(name) {
                    Some(n) => {
                        let v = as_f64_vec(
                            n.props.first().ok_or_else(|| {
                                format_error(format!(
                                    "cluster {:?}: {name} carries no array",
                                    cobj.name
                                ))
                            })?,
                            "cluster matrix",
                        )?;
                        if v.len() != 16 {
                            return Err(format_error(format!(
                                "cluster {:?}: {name} has {} elements, expected 16",
                                cobj.name,
                                v.len()
                            )));
                        }
                        let mut out = [0.0; 16];
                        out.copy_from_slice(&v);
                        Ok(Some(out))
                    }
                    None => Ok(None),
                }
            };
            let transform = matrix("Transform")?;
            let transform_link = matrix("TransformLink")?;
            if transform.is_none() || transform_link.is_none() {
                cluster_transform_absent += 1;
            }
            let bone = oo_children(&conns, cobj.id).find_map(|bid| model_index.get(&bid).copied());
            if bone.is_none() {
                losses.push(format!(
                    "cluster {:?} links to no model; its weights carry with a null bone",
                    cobj.name
                ));
            }
            clusters.push(FbxCluster {
                id: cobj.id,
                bone,
                indexes,
                weights: weights_raw.iter().map(|w| *w as f32).collect(),
                transform: transform.unwrap_or([
                    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
                ]),
                transform_link: transform_link.unwrap_or([
                    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
                ]),
            });
        }
        skins.push(FbxSkin {
            id: obj.id,
            geometry: geo_idx,
            clusters,
        });
    }
    if cluster_transform_absent > 0 {
        losses.push(format!(
            "clusters with an absent Transform or TransformLink counted, identity carried: {cluster_transform_absent}"
        ));
    }

    // Animation stacks.
    let mut animations: Vec<FbxAnimStack> = Vec::new();
    let mut curve_attr_arrays = 0usize;
    let mut unresolved_curve_targets = 0usize;
    for stack in objects.iter().filter(|o| o.node.name == "AnimationStack") {
        let mut layers = Vec::new();
        for layer_id in oo_children(&conns, stack.id) {
            let Some(lobj) = by_id.get(&layer_id) else {
                continue;
            };
            if kind_of(lobj) != "layer" {
                continue;
            }
            let mut curves = Vec::new();
            for cn_id in oo_children(&conns, layer_id) {
                let Some(cnobj) = by_id.get(&cn_id) else {
                    continue;
                };
                if kind_of(cnobj) != "curvenode" {
                    continue;
                }
                // The curve node's own OP connection names
                // its target object + property.
                let mut target: Option<usize> = None;
                let mut property = String::new();
                for c in conns.iter().filter(|c| c.kind == "OP" && c.src == cn_id) {
                    property = c.property.clone().unwrap_or_default();
                    target = model_index.get(&c.dst).copied();
                    if target.is_none() && by_id.contains_key(&c.dst) {
                        unresolved_curve_targets += 1;
                    }
                }
                for c in conns.iter().filter(|c| c.kind == "OP" && c.dst == cn_id) {
                    let Some(cobj) = by_id.get(&c.src) else {
                        continue;
                    };
                    if kind_of(cobj) != "curve" {
                        continue;
                    }
                    let times = match cobj.node.child("KeyTime") {
                        Some(n) => match n.props.first() {
                            Some(Prop::I64s(v)) => v.clone(),
                            Some(Prop::I32s(v)) => v.iter().map(|x| i64::from(*x)).collect(),
                            _ => {
                                return Err(format_error(format!(
                                    "animation curve on {property:?}: KeyTime is not an integer array"
                                )));
                            }
                        },
                        None => Vec::new(),
                    };
                    let values = match cobj.node.child("KeyValueFloat") {
                        Some(n) => match n.props.first() {
                            Some(Prop::F32s(v)) => v.clone(),
                            Some(Prop::F64s(v)) => v.iter().map(|x| *x as f32).collect(),
                            _ => {
                                return Err(format_error(format!(
                                    "animation curve on {property:?}: KeyValueFloat is not a float array"
                                )));
                            }
                        },
                        None => Vec::new(),
                    };
                    if times.len() != values.len() {
                        return Err(format_error(format!(
                            "animation curve on {property:?}: {} key times but {} values",
                            times.len(),
                            values.len()
                        )));
                    }
                    if cobj.node.child("KeyAttrDataFloat").is_some() {
                        curve_attr_arrays += 1;
                    }
                    curves.push(FbxCurve {
                        target,
                        property: property.clone(),
                        component: c.property.clone().unwrap_or_else(|| "d".to_string()),
                        times,
                        values,
                    });
                }
            }
            layers.push(FbxAnimLayer {
                name: lobj.name.clone(),
                curves,
            });
        }
        animations.push(FbxAnimStack {
            name: stack.name.clone(),
            layers,
        });
    }
    if curve_attr_arrays > 0 {
        losses.push(format!(
            "animation curves with tangent/attribute arrays counted, attributes never carried (keys carry time + value only): {curve_attr_arrays}"
        ));
    }
    if unresolved_curve_targets > 0 {
        losses.push(format!(
            "animation curve nodes targeting non-model objects counted, target carried as null: {unresolved_curve_targets}"
        ));
    }

    // Remaining censused-never-carried classes.
    let blendshape_deformers = objects
        .iter()
        .filter(|o| o.node.name == "Deformer" && o.class == "BlendShape")
        .count();
    let blendshape_channels = objects
        .iter()
        .filter(|o| o.node.name == "Deformer" && o.class == "BlendShapeChannel")
        .count();
    if blendshape_deformers > 0 || blendshape_channels > 0 {
        losses.push(format!(
            "blendshape deformers counted, never carried: {blendshape_deformers} deformers, {blendshape_channels} channels"
        ));
    }
    let media_objects = objects
        .iter()
        .filter(|o| o.node.name == "Texture" || o.node.name == "Video")
        .count();
    if media_objects > 0 {
        losses.push(format!(
            "texture/video objects counted, never carried: {media_objects}"
        ));
    }
    let pose_objects = objects.iter().filter(|o| o.node.name == "Pose").count();
    if pose_objects > 0 {
        losses.push(format!(
            "pose objects counted, never carried: {pose_objects} (cluster Transform/TransformLink matrices are the carried bind data)"
        ));
    }
    let character_objects = objects
        .iter()
        .filter(|o| o.node.name == "Character")
        .count();
    if character_objects > 0 {
        losses.push(format!(
            "character constraint objects counted, never carried: {character_objects}"
        ));
    }

    // Mesh summaries for the record.
    let meshes: Vec<FbxMeshSummary> = geometries
        .iter()
        .enumerate()
        .map(|(gi, g)| {
            let owner = nodes.iter().find(|n| n.geometry == Some(gi));
            let (mut lo, mut hi, mut sum) = ([f32::MAX; 3], [f32::MIN; 3], [0.0f64; 3]);
            for v in &g.vertices {
                for a in 0..3 {
                    lo[a] = lo[a].min(v[a]);
                    hi[a] = hi[a].max(v[a]);
                    sum[a] += f64::from(v[a]);
                }
            }
            let n = g.vertices.len().max(1) as f64;
            FbxMeshSummary {
                name: g.name.clone(),
                model: owner.map(|o| o.name.clone()),
                vertices: g.vertices.len(),
                polygons: g.polygons,
                triangles: g.indices.len(),
                materials: owner
                    .map(|o| {
                        o.materials
                            .iter()
                            .map(|&mi| materials[mi].name.clone())
                            .collect()
                    })
                    .unwrap_or_default(),
                has_normals: g.corner_normals.is_some(),
                has_uvs: g.corner_uvs.is_some(),
                bbox_min: if g.vertices.is_empty() { [0.0; 3] } else { lo },
                bbox_max: if g.vertices.is_empty() { [0.0; 3] } else { hi },
                centroid: [
                    (sum[0] / n) as f32,
                    (sum[1] / n) as f32,
                    (sum[2] / n) as f32,
                ],
            }
        })
        .collect();

    let census = FbxCensus {
        source_file_sha256: lumen_engine::canonical::sha256_hex(bytes),
        source_bytes: bytes.len(),
        fbx_version: version,
        creator,
        up_axis,
        unit_scale_factor,
        node_records,
        models: nodes.len(),
        geometries: geometries.len(),
        materials: materials.len(),
        skins: skins.len(),
        clusters: skins.iter().map(|s| s.clusters.len()).sum(),
        animation_stacks: animations.len(),
        animation_curves: animations
            .iter()
            .flat_map(|s| &s.layers)
            .map(|l| l.curves.len())
            .sum(),
        animation_keys: animations
            .iter()
            .flat_map(|s| &s.layers)
            .flat_map(|l| &l.curves)
            .map(|c| c.times.len())
            .sum(),
        blendshape_deformers,
        blendshape_channels,
        media_objects,
        meshes,
        losses,
    };

    Ok(FbxRead {
        scene: FbxScene {
            version,
            up_axis,
            unit_scale_factor,
            nodes,
            geometries,
            materials,
            skins,
            animations,
        },
        census,
    })
}

// ---------------------------------------------------------------------
// Animation conversion: FbxScene curves -> SourceMotion -> clip
// ---------------------------------------------------------------------

use lumen_engine::rig::Rig;

use crate::mapping::Mapping;
use crate::motion::{JointChannel, JointKey, RotationKey, SourceMotion};
use crate::profile::Profile;
use crate::retarget::{IngestOutput, IngestRequest, ingest};

/// Largest frame rate the motion conversion accepts, frames
/// per second (a bound, not a target: FBX key times are
/// exact ticks, and the rate only sets the integer grid the
/// keys land on).
pub const FBX_FRAME_RATE_MAX: f64 = 1_000.0;
/// Largest key count in one converted channel.
pub const FBX_MOTION_KEYS_MAX: usize = 1_000_000;

/// A converted animation stack: the source motion plus the
/// named losses the conversion imposed.
#[derive(Debug, Clone, PartialEq)]
pub struct FbxMotionRead {
    /// The motion in profile space, ready for the retarget
    /// core.
    pub motion: SourceMotion,
    /// The converted stack's name.
    pub stack_name: String,
    /// Named losses (conversion-imposed).
    pub losses: Vec<String>,
}

/// One component curve of one node, keyed by integer frame
/// after tick conversion: `(frame, value)` in frame order.
type ComponentSeries = Vec<(i64, f64)>;

/// Step-hold sample: the last key at or before `frame`, or
/// the rest component when no key precedes it. FBX key
/// tangent/interpolation data is not carried by the reader
/// (see the module convention sheet), so conversion never
/// invents an interpolation curve — the retarget core's
/// deviation-bounded resampler measures what the hold costs.
fn step_hold(series: &ComponentSeries, frame: i64, rest: f64) -> f64 {
    let mut value = rest;
    for &(key_frame, key_value) in series {
        if key_frame > frame {
            break;
        }
        value = key_value;
    }
    value
}

/// Converts one animation stack of a read FBX scene into the
/// retarget core's [`SourceMotion`], against `profile`.
///
/// Contract (the BVH adapter's discipline, applied to FBX):
/// - Every animated node must be declared by `profile`; an
///   animated joint the profile does not declare refuses by
///   name (`LMN-ING-UNKNOWN-JOINT`) rather than dropping.
/// - Key times convert from FBX ticks to integer frames at
///   the caller-declared `frame_rate` (FBX stacks declare no
///   single rate in the carried scene; like SMD's declared
///   frame time, the rate is the caller's declaration and is
///   validated, never assumed).
/// - Only `Lcl Translation` and `Lcl Rotation` curves carry.
///   `Lcl Scaling` and every other animated property are
///   counted as named losses; curves with no resolved model
///   target are counted as named losses.
/// - Per-frame keys assemble from the union of a node's key
///   frames; components sample step-hold (see [`step_hold`])
///   and fill from the node's rest transform where a
///   component has no earlier key — both named losses.
/// - Rotation keys are Euler triples under the node's own
///   declared rotation order, in degrees, exactly as the
///   reader carried them.
pub fn to_source_motion(
    scene: &FbxScene,
    profile: &Profile,
    stack_index: usize,
    frame_rate: f64,
) -> IngestResult<FbxMotionRead> {
    if !(frame_rate.is_finite() && frame_rate > 0.0 && frame_rate <= FBX_FRAME_RATE_MAX) {
        return Err(IngestError::new(
            "LMN-ING-FBX-FRAME",
            format!(
                "declared frame_rate {frame_rate} is not in (0, {FBX_FRAME_RATE_MAX}]; \
                 FBX stacks carry no single rate, so the caller must declare a sane one"
            ),
        ));
    }
    let stack = scene.animations.get(stack_index).ok_or_else(|| {
        unsupported(format!(
            "animation stack index {stack_index}: the scene carries {} stack(s)",
            scene.animations.len()
        ))
    })?;
    let ticks_per_frame = FBX_TICKS_PER_SECOND / frame_rate;
    let frame_of = |ticks: i64| -> IngestResult<i64> {
        if ticks < 0 {
            return Err(format_error(format!(
                "animation key time {ticks} ticks is negative"
            )));
        }
        Ok((ticks as f64 / ticks_per_frame).round() as i64)
    };
    let component_of = |component: &str| -> Option<usize> {
        match component {
            "d|X" => Some(0),
            "d|Y" => Some(1),
            "d|Z" => Some(2),
            _ => None,
        }
    };

    // Per-node component series, in scene node order.
    let mut translation: Vec<[ComponentSeries; 3]> =
        (0..scene.nodes.len()).map(|_| Default::default()).collect();
    let mut rotation: Vec<[ComponentSeries; 3]> =
        (0..scene.nodes.len()).map(|_| Default::default()).collect();
    let mut losses: Vec<String> = Vec::new();
    let mut scaling_curves = 0usize;
    let mut other_property_curves = 0usize;
    let mut untargeted_curves = 0usize;
    for layer in &stack.layers {
        for curve in &layer.curves {
            let Some(target) = curve.target else {
                untargeted_curves += 1;
                continue;
            };
            let series_set = match curve.property.as_str() {
                "Lcl Translation" => &mut translation,
                "Lcl Rotation" => &mut rotation,
                "Lcl Scaling" => {
                    scaling_curves += 1;
                    continue;
                }
                _ => {
                    other_property_curves += 1;
                    continue;
                }
            };
            let Some(component) = component_of(&curve.component) else {
                other_property_curves += 1;
                continue;
            };
            if curve.times.len() > FBX_MOTION_KEYS_MAX {
                return Err(format_error(format!(
                    "animation curve on {:?} carries {} keys (bound {FBX_MOTION_KEYS_MAX})",
                    scene.nodes[target].name,
                    curve.times.len()
                )));
            }
            let series = &mut series_set[target][component];
            for (&ticks, &value) in curve.times.iter().zip(curve.values.iter()) {
                series.push((frame_of(ticks)?, f64::from(value)));
            }
        }
    }
    if scaling_curves > 0 {
        losses.push(format!(
            "Lcl Scaling curves counted, never carried (SourceMotion has no scale channel): {scaling_curves}"
        ));
    }
    if other_property_curves > 0 {
        losses.push(format!(
            "animation curves on properties other than Lcl Translation/Rotation/Scaling counted, never carried: {other_property_curves}"
        ));
    }
    if untargeted_curves > 0 {
        losses.push(format!(
            "animation curves with no resolved model target counted, never carried: {untargeted_curves}"
        ));
    }

    let mut joints: Vec<JointChannel> = Vec::new();
    let mut carried_curves = false;
    for (index, node) in scene.nodes.iter().enumerate() {
        let has_translation = translation[index].iter().any(|s| !s.is_empty());
        let has_rotation = rotation[index].iter().any(|s| !s.is_empty());
        if !has_translation && !has_rotation {
            continue;
        }
        carried_curves = true;
        if profile.joint_index(&node.name).is_none() {
            return Err(IngestError::new(
                "LMN-ING-UNKNOWN-JOINT",
                format!(
                    "FBX node {:?} is animated but is not declared by profile {:?}; \
                     refusing rather than dropping it silently",
                    node.name, profile.name
                ),
            ));
        }
        for series in translation[index]
            .iter_mut()
            .chain(rotation[index].iter_mut())
        {
            series.sort_by_key(|&(frame, _)| frame);
        }
        let mut frames: Vec<i64> = Vec::new();
        for series in translation[index].iter().chain(rotation[index].iter()) {
            frames.extend(series.iter().map(|&(frame, _)| frame));
        }
        frames.sort_unstable();
        frames.dedup();
        let mut keys = Vec::with_capacity(frames.len());
        for frame in frames {
            keys.push(JointKey {
                frame,
                translation: has_translation.then(|| {
                    [
                        step_hold(&translation[index][0], frame, node.translation[0]),
                        step_hold(&translation[index][1], frame, node.translation[1]),
                        step_hold(&translation[index][2], frame, node.translation[2]),
                    ]
                }),
                rotation: has_rotation.then(|| RotationKey::Euler {
                    angles: [
                        step_hold(&rotation[index][0], frame, node.rotation_euler_deg[0]),
                        step_hold(&rotation[index][1], frame, node.rotation_euler_deg[1]),
                        step_hold(&rotation[index][2], frame, node.rotation_euler_deg[2]),
                    ],
                    order: node.rotation_order,
                    degrees: true,
                }),
            });
        }
        joints.push(JointChannel {
            joint: node.name.clone(),
            keys,
        });
    }
    if carried_curves {
        losses.push(
            "fbx motion conversion samples component curves step-hold between keys and fills \
             from the rest transform before a component's first key: the reader carries no \
             tangent/interpolation data, and no interpolation is invented"
                .to_string(),
        );
    }
    Ok(FbxMotionRead {
        motion: SourceMotion {
            profile: profile.name.clone(),
            frame_time: 1.0 / frame_rate,
            joints,
            morphs: Vec::new(),
        },
        stack_name: stack.name.clone(),
        losses,
    })
}

/// One FBX animation ingest end to end: read, convert one
/// stack, retarget through the Phase 0 core. Returns the
/// core's ingest output (frozen motion-clip/2 document plus
/// its record), the full FBX read (scene + census), and the
/// conversion losses.
#[allow(clippy::too_many_arguments)]
pub fn ingest_fbx(
    bytes: &[u8],
    profile: &Profile,
    mapping: &Mapping,
    rig: &Rig,
    rig_document: &Value,
    stack_index: usize,
    frame_rate: f64,
    request: &IngestRequest,
) -> IngestResult<(IngestOutput, FbxRead, Vec<String>)> {
    let read = read_fbx(bytes)?;
    let motion = to_source_motion(&read.scene, profile, stack_index, frame_rate)?;
    let output = ingest(profile, mapping, rig, rig_document, &motion.motion, request)?;
    Ok((output, read, motion.losses))
}
