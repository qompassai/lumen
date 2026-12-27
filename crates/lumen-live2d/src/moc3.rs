//! The moc3 version-5 reader: the recovered format layout,
//! validated all-or-nothing in the census reader's style —
//! a model whose sections do not reconcile is refused, never
//! half-published. The section map below is the recovered
//! evidence (offset-table entry → meaning); entries the
//! evidence does not name are not read.
//!
//! On top of the census map, this reader recovers the
//! binding key values (entries 75/77; see the crate docs for
//! the verification) and the deformer table (read and
//! counted — posing through deformers is refused by the
//! evaluator, not by the reader: shipped models carry
//! deformers and still load).

use crate::{Live2dResult, malformed, unsupported};

/// Offset-table entries in the version-5 layout (the
/// recovered map; the writer's constants mirror these).
const COUNT_INFO_ENTRY: usize = 0;
const CANVAS_INFO_ENTRY: usize = 1;
const PART_IDS_ENTRY: usize = 3;
const PART_PARENT_INDICES_ENTRY: usize = 9;
const DEFORMER_IDS_ENTRY: usize = 11;
const DEFORMER_PARENT_PART_ENTRY: usize = 15;
const DEFORMER_PARENT_DEFORMER_ENTRY: usize = 16;
const DEFORMER_TYPES_ENTRY: usize = 17;
const WARP_KEYFORM_COUNTS_ENTRY: usize = 21;
const WARP_ROWS_ENTRY: usize = 23;
const WARP_COLS_ENTRY: usize = 24;
const ROTATION_KEYFORM_COUNTS_ENTRY: usize = 27;
const ROTATION_BASE_ANGLES_ENTRY: usize = 28;
const DRAWABLE_IDS_ENTRY: usize = 33;
const MESH_KEYFORM_BEGINS_ENTRY: usize = 35;
const MESH_KEYFORM_COUNTS_ENTRY: usize = 36;
const MESH_PARENT_PART_INDICES_ENTRY: usize = 39;
const MESH_PARENT_DEFORMER_INDICES_ENTRY: usize = 40;
const MESH_TEXTURE_NUMBERS_ENTRY: usize = 41;
const DRAWABLE_FLAGS_ENTRY: usize = 42;
const MESH_VERTEX_COUNTS_ENTRY: usize = 43;
const MESH_UV_BEGIN_INDICES_ENTRY: usize = 44;
const MESH_POSITION_INDEX_BEGIN_INDICES_ENTRY: usize = 45;
const MESH_POSITION_INDEX_COUNTS_ENTRY: usize = 46;
const MESH_MASK_BEGIN_INDICES_ENTRY: usize = 47;
const MESH_MASK_COUNTS_ENTRY: usize = 48;
const PARAMETER_IDS_ENTRY: usize = 50;
const PARAMETER_MAXIMA_ENTRY: usize = 51;
const PARAMETER_MINIMA_ENTRY: usize = 52;
const PARAMETER_DEFAULTS_ENTRY: usize = 53;
const PARAM_BINDING_BEGINS_ENTRY: usize = 56;
const PARAM_BINDING_COUNTS_ENTRY: usize = 57;
const MESH_KEYFORM_OPACITIES_ENTRY: usize = 68;
const MESH_KEYFORM_DRAW_ORDERS_ENTRY: usize = 69;
const MESH_KEYFORM_POSITION_BEGINS_ENTRY: usize = 70;
const KEYFORM_POSITIONS_ENTRY: usize = 71;
const BINDING_TARGET_INDICES_ENTRY: usize = 72;
const BINDING_KEYFORM_BEGINS_ENTRY: usize = 73;
const BINDING_KEY_BEGINS_ENTRY: usize = 75;
const BINDING_KEY_COUNTS_ENTRY: usize = 76;
const BINDING_KEY_VALUES_ENTRY: usize = 77;
const UVS_ENTRY: usize = 78;
const POSITION_INDICES_ENTRY: usize = 79;
const DRAWABLE_MASKS_ENTRY: usize = 80;
const DRAW_ORDER_GROUP_OBJECT_BEGINS_ENTRY: usize = 81;
const DRAW_ORDER_GROUP_OBJECT_COUNTS_ENTRY: usize = 82;
const DRAW_ORDER_GROUP_MAXIMUMS_ENTRY: usize = 84;
const DRAW_ORDER_GROUP_MINIMUMS_ENTRY: usize = 85;
const DRAW_ORDER_OBJECT_TYPES_ENTRY: usize = 86;
const DRAW_ORDER_OBJECT_INDICES_ENTRY: usize = 87;

/// Count-info field indices the reader consumes.
const COUNT_PARTS: usize = 0;
const COUNT_DEFORMERS: usize = 1;
const COUNT_WARP: usize = 2;
const COUNT_ROTATION: usize = 3;
const COUNT_DRAWABLES: usize = 4;
const COUNT_PARAMETERS: usize = 5;
const COUNT_ART_MESH_KEYFORMS: usize = 9;
const COUNT_KEYFORM_POSITIONS: usize = 10;
const COUNT_PARAM_BINDINGS: usize = 13;
const COUNT_UVS: usize = 15;
const COUNT_POSITION_INDICES: usize = 16;
const COUNT_DRAWABLE_MASKS: usize = 17;
const COUNT_DRAW_ORDER_GROUPS: usize = 18;
const COUNT_DRAW_ORDER_GROUP_OBJECTS: usize = 19;

/// Bounds, restated from the census reader's limits (this
/// crate carries its own constants; it does not depend on
/// the census crate).
pub const PARTS_MAX: usize = 100_000;
/// See [`PARTS_MAX`].
pub const DRAWABLES_MAX: usize = 100_000;
/// See [`PARTS_MAX`].
pub const PARAMETERS_MAX: usize = 100_000;
/// See [`PARTS_MAX`].
pub const ART_MESH_KEYFORMS_MAX: usize = 1_000_000;
/// See [`PARTS_MAX`].
pub const KEYFORM_POSITIONS_MAX: usize = 33_554_432;
/// See [`PARTS_MAX`].
pub const UV_VALUES_MAX: usize = 33_554_432;
/// See [`PARTS_MAX`].
pub const POSITION_INDICES_MAX: usize = 33_554_432;
/// See [`PARTS_MAX`].
pub const DRAWABLE_MASKS_MAX: usize = 33_554_432;
/// See [`PARTS_MAX`].
pub const DRAW_ORDER_GROUPS_MAX: usize = 100_000;
/// See [`PARTS_MAX`].
pub const DRAW_ORDER_GROUP_OBJECTS_MAX: usize = 1_000_000;
/// Bytes in one ID slot.
pub const ID_SLOT_BYTES: usize = 64;

/// The moc3 canvas: the model-to-pixel mapping the file
/// declares.
#[derive(Debug, Clone, PartialEq)]
pub struct CanvasInfo {
    /// Texture pixels per model unit.
    pub pixels_per_unit: f32,
    /// Canvas pixel position of model (0, 0), as (x, y).
    pub origin: [f32; 2],
    /// Canvas width in pixels.
    pub width: f32,
    /// Canvas height in pixels.
    pub height: f32,
}

/// One part of the rig (a grouping node; parts carry no
/// transform in the recovered layout).
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    /// The part's ID.
    pub id: String,
    /// Parent part index, or −1 for a root part.
    pub parent: i32,
}

/// One parameter and its range.
#[derive(Debug, Clone, PartialEq)]
pub struct Parameter {
    /// The parameter's ID.
    pub id: String,
    /// Minimum value.
    pub min: f32,
    /// Maximum value.
    pub max: f32,
    /// Default value (the rest pose's value).
    pub default: f32,
}

/// The two deformer kinds the format's table names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeformerKind {
    /// Warp deformer (type 0).
    Warp,
    /// Rotation deformer (type 1).
    Rotation,
}

/// One row of the deformer table. The table is read and
/// counted; deformer keyform *data* is not in the recovered
/// layout, so deformers are never posed (see crate docs).
#[derive(Debug, Clone, PartialEq)]
pub struct DeformerInfo {
    /// The deformer's ID.
    pub id: String,
    /// Warp or rotation.
    pub kind: DeformerKind,
    /// Parent part index, or −1.
    pub parent_part: i32,
    /// Parent deformer index, or −1.
    pub parent_deformer: i32,
    /// The deformer's stored keyform count.
    pub keyform_count: i32,
    /// Warp grid rows (warp deformers only).
    pub grid_rows: Option<i32>,
    /// Warp grid columns (warp deformers only).
    pub grid_cols: Option<i32>,
    /// Base angle in degrees (rotation deformers only).
    pub base_angle: Option<f32>,
}

/// One stored keyform of one drawable.
#[derive(Debug, Clone, PartialEq)]
pub struct Keyform {
    /// Vertex positions, (x, y) pairs in model units, in
    /// the drawable's vertex order.
    pub positions: Vec<f32>,
    /// The keyform's opacity.
    pub opacity: f32,
    /// The keyform's draw order.
    pub draw_order: f32,
}

/// One drawable (art mesh) with its full geometry.
#[derive(Debug, Clone, PartialEq)]
pub struct Drawable {
    /// The drawable's ID.
    pub id: String,
    /// Parent part index, or −1.
    pub parent_part: i32,
    /// Parent deformer index, or −1 when the drawable is
    /// not deformer-parented (always −1 in estate flat
    /// rigs).
    pub parent_deformer: i32,
    /// Texture number (an index into the model set's
    /// texture list).
    pub texture: i32,
    /// The drawable flags byte (carried, not interpreted).
    pub flags: u8,
    /// UV pairs in vertex order.
    pub uvs: Vec<f32>,
    /// Triangle indices (i16 in the file).
    pub indices: Vec<i16>,
    /// Clipping-mask drawable indices (−1 = no-mask
    /// sentinel). Carried, not applied by the v1 raster
    /// path.
    pub masks: Vec<i32>,
    /// Stored keyforms, in the file's keyform order.
    pub keyforms: Vec<Keyform>,
}

/// One parameter binding: a parameter driving one keyform
/// target with a fixed set of keys.
#[derive(Debug, Clone, PartialEq)]
pub struct Binding {
    /// The driving parameter's index.
    pub parameter: usize,
    /// The target index as the format records it. In
    /// estate-authored files the target is the drawable
    /// index (the writer convention the evaluator uses);
    /// shipped files address the format's own keyform-object
    /// space, which the recovered evidence does not map to
    /// drawables.
    pub target: i32,
    /// The binding's keyform begin as the format records
    /// it (the writer convention: the drawable's global
    /// keyform begin).
    pub keyform_begin: i32,
    /// The binding's key count (entry 76).
    pub key_count: usize,
    /// The binding's key values, recovered from entries
    /// 75/77 when those sections validate; empty when the
    /// binary carries no key sections.
    pub keys: Vec<f32>,
}

/// One draw-order group.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawOrderGroup {
    /// The group's minimum draw order.
    pub minimum: i32,
    /// The group's maximum draw order.
    pub maximum: i32,
    /// The ordered objects, as (type, index) pairs
    /// (type 0 = drawable, 1 = part).
    pub objects: Vec<(i32, i32)>,
}

/// A parsed moc3: every section the recovered layout
/// names, validated as a whole.
#[derive(Debug, Clone, PartialEq)]
pub struct Moc3Model {
    /// The canvas info.
    pub canvas: CanvasInfo,
    /// Parts in file order.
    pub parts: Vec<Part>,
    /// Parameters in file order.
    pub parameters: Vec<Parameter>,
    /// The deformer table (never posed; see crate docs).
    pub deformers: Vec<DeformerInfo>,
    /// Drawables in file order, with geometry.
    pub drawables: Vec<Drawable>,
    /// All bindings, in file order.
    pub bindings: Vec<Binding>,
    /// Per-parameter binding indices into `bindings`,
    /// partitioning it exactly.
    pub parameter_bindings: Vec<Vec<usize>>,
    /// Draw-order groups.
    pub draw_order_groups: Vec<DrawOrderGroup>,
    /// Whether the binding key values were recovered from
    /// entries 75/77 (false for keyless binaries, which
    /// evaluate on evenly spaced keys).
    pub keys_recovered: bool,
}

impl Moc3Model {
    /// The index of the parameter with this ID.
    pub fn parameter_index(&self, id: &str) -> Option<usize> {
        self.parameters.iter().position(|p| p.id == id)
    }

    /// The bindings driving one drawable under the estate
    /// writer convention (target = drawable index), in flat
    /// binding-array order.
    pub fn bindings_for_drawable(&self, drawable: usize) -> Vec<&Binding> {
        self.bindings
            .iter()
            .filter(|binding| binding.target == drawable as i32)
            .collect()
    }
}

// ----------------------------------------------------------------
// Byte readers (bounds-checked; None = section unreadable)
// ----------------------------------------------------------------

fn read_u32le(bytes: &[u8], offset: usize) -> Option<u32> {
    let raw: [u8; 4] = bytes.get(offset..offset + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(raw))
}

fn read_i32_array(bytes: &[u8], offset: u32, count: usize) -> Option<Vec<i32>> {
    let mut out = Vec::with_capacity(count);
    let mut at = offset as usize;
    for _ in 0..count {
        let raw: [u8; 4] = bytes.get(at..at + 4)?.try_into().ok()?;
        out.push(i32::from_le_bytes(raw));
        at += 4;
    }
    Some(out)
}

fn read_f32_array(bytes: &[u8], offset: u32, count: usize) -> Option<Vec<f32>> {
    let mut out = Vec::with_capacity(count);
    let mut at = offset as usize;
    for _ in 0..count {
        let raw: [u8; 4] = bytes.get(at..at + 4)?.try_into().ok()?;
        out.push(f32::from_le_bytes(raw));
        at += 4;
    }
    Some(out)
}

fn read_i16_array(bytes: &[u8], offset: u32, count: usize) -> Option<Vec<i16>> {
    let mut out = Vec::with_capacity(count);
    let mut at = offset as usize;
    for _ in 0..count {
        let raw: [u8; 2] = bytes.get(at..at + 2)?.try_into().ok()?;
        out.push(i16::from_le_bytes(raw));
        at += 2;
    }
    Some(out)
}

fn read_id_table(bytes: &[u8], offset: u32, count: usize, what: &str) -> Live2dResult<Vec<String>> {
    let mut out = Vec::with_capacity(count);
    let base = offset as usize;
    for index in 0..count {
        let start = base + index * ID_SLOT_BYTES;
        let slot = bytes.get(start..start + ID_SLOT_BYTES).ok_or_else(|| {
            malformed(format!("{what} ID table overruns the file at row {index}"))
        })?;
        let end = slot
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(ID_SLOT_BYTES);
        if end == 0 || !slot[..end].iter().all(|byte| (0x20..=0x7E).contains(byte)) {
            return Err(malformed(format!(
                "{what} ID at row {index} is not printable ASCII in its slot"
            )));
        }
        out.push(String::from_utf8_lossy(&slot[..end]).into_owned());
    }
    Ok(out)
}

fn checked_range(begin: i32, count: i32, table_len: usize) -> Option<(usize, usize)> {
    if begin < 0 || count < 0 {
        return None;
    }
    let begin = begin as usize;
    let end = begin.checked_add(count as usize)?;
    if end > table_len {
        return None;
    }
    Some((begin, end))
}

fn bounded(value: i64, max: usize) -> Option<usize> {
    if value < 0 || value as usize > max {
        return None;
    }
    Some(value as usize)
}

// ----------------------------------------------------------------
// The parse
// ----------------------------------------------------------------

/// Parses and validates one moc3's bytes. All-or-nothing:
/// any section that fails its identities refuses the model.
pub fn parse_moc3(bytes: &[u8]) -> Live2dResult<Moc3Model> {
    if bytes.len() < 68 {
        return Err(malformed(
            "moc3 is shorter than its header and offset table",
        ));
    }
    if &bytes[..4] != b"MOC3" {
        return Err(unsupported("not a moc3 (bad magic)"));
    }
    if bytes[4] != 5 {
        return Err(unsupported(format!(
            "moc3 version {} is not implemented (supported: 5 — the offset-table layout is verified only for version 5)",
            bytes[4]
        )));
    }
    if bytes[5] != 0 {
        return Err(unsupported(format!(
            "moc3 byte-order flag {} is not implemented (supported: 0, little-endian)",
            bytes[5]
        )));
    }
    let count_info_at = read_u32le(bytes, 64 + COUNT_INFO_ENTRY * 4)
        .ok_or_else(|| malformed("moc3 offset table is truncated"))?
        as usize;
    if count_info_at < 68 || !(count_info_at - 64).is_multiple_of(4) {
        return Err(malformed(format!(
            "moc3 count-info offset {count_info_at} does not follow the offset table"
        )));
    }
    let entry_count = (count_info_at - 64) / 4;
    if entry_count <= DRAW_ORDER_OBJECT_INDICES_ENTRY {
        return Err(unsupported(format!(
            "moc3 offset table holds {entry_count} entries; the verified version-5 layout needs at least {}",
            DRAW_ORDER_OBJECT_INDICES_ENTRY + 1
        )));
    }
    let mut offsets = Vec::with_capacity(entry_count);
    for index in 0..entry_count {
        offsets.push(
            read_u32le(bytes, 64 + index * 4)
                .ok_or_else(|| malformed("moc3 offset table is truncated"))?,
        );
    }
    // Every entry must point inside the file (an entry may
    // point exactly at EOF — empty sections do in shipped
    // files).
    for (index, offset) in offsets.iter().enumerate() {
        if *offset as usize > bytes.len() {
            return Err(malformed(format!(
                "moc3 offset table entry {index} points at {offset}, beyond the {} bytes present",
                bytes.len()
            )));
        }
    }
    let count_field = |field: usize| -> Live2dResult<i64> {
        let raw = read_u32le(bytes, count_info_at + field * 4)
            .ok_or_else(|| malformed("moc3 count info is truncated"))?;
        Ok(raw as i32 as i64)
    };
    let part_count = bounded(count_field(COUNT_PARTS)?, PARTS_MAX)
        .ok_or_else(|| malformed("moc3 part count is out of bounds"))?;
    let deformer_count = count_field(COUNT_DEFORMERS)?;
    let warp_count = count_field(COUNT_WARP)?;
    let rotation_count = count_field(COUNT_ROTATION)?;
    let drawable_count = bounded(count_field(COUNT_DRAWABLES)?, DRAWABLES_MAX)
        .ok_or_else(|| malformed("moc3 drawable count is out of bounds"))?;
    let parameter_count = bounded(count_field(COUNT_PARAMETERS)?, PARAMETERS_MAX)
        .ok_or_else(|| malformed("moc3 parameter count is out of bounds"))?;
    if deformer_count < 0
        || warp_count < 0
        || rotation_count < 0
        || deformer_count != warp_count + rotation_count
    {
        return Err(malformed(
            "moc3 deformer counts do not reconcile (total != warp + rotation)",
        ));
    }
    let deformer_count = deformer_count as usize;
    let warp_count = warp_count as usize;
    let rotation_count = rotation_count as usize;

    // Canvas.
    let canvas_values = read_f32_array(bytes, offsets[CANVAS_INFO_ENTRY], 5)
        .ok_or_else(|| malformed("moc3 canvas info is unreadable"))?;
    let canvas = CanvasInfo {
        pixels_per_unit: canvas_values[0],
        origin: [canvas_values[1], canvas_values[2]],
        width: canvas_values[3],
        height: canvas_values[4],
    };
    if !canvas_values.iter().all(|value| value.is_finite())
        || canvas.pixels_per_unit <= 0.0
        || canvas.width <= 0.0
        || canvas.height <= 0.0
    {
        return Err(malformed("moc3 canvas info is not finite and positive"));
    }

    // IDs and ranges.
    let part_ids = read_id_table(bytes, offsets[PART_IDS_ENTRY], part_count, "part")?;
    let drawable_ids = read_id_table(
        bytes,
        offsets[DRAWABLE_IDS_ENTRY],
        drawable_count,
        "drawable",
    )?;
    let parameter_ids = read_id_table(
        bytes,
        offsets[PARAMETER_IDS_ENTRY],
        parameter_count,
        "parameter",
    )?;
    let maxima = read_f32_array(bytes, offsets[PARAMETER_MAXIMA_ENTRY], parameter_count)
        .ok_or_else(|| malformed("moc3 parameter maxima are unreadable"))?;
    let minima = read_f32_array(bytes, offsets[PARAMETER_MINIMA_ENTRY], parameter_count)
        .ok_or_else(|| malformed("moc3 parameter minima are unreadable"))?;
    let defaults = read_f32_array(bytes, offsets[PARAMETER_DEFAULTS_ENTRY], parameter_count)
        .ok_or_else(|| malformed("moc3 parameter defaults are unreadable"))?;
    let mut parameters = Vec::with_capacity(parameter_count);
    for index in 0..parameter_count {
        let (min, max, default) = (minima[index], maxima[index], defaults[index]);
        if !min.is_finite() || !max.is_finite() || !default.is_finite() || min > max {
            return Err(malformed(format!(
                "moc3 parameter {} range [{min}, {max}] default {default} is not a finite range",
                parameter_ids[index]
            )));
        }
        parameters.push(Parameter {
            id: parameter_ids[index].clone(),
            min,
            max,
            default,
        });
    }

    // Parts.
    let part_parents = read_i32_array(bytes, offsets[PART_PARENT_INDICES_ENTRY], part_count)
        .ok_or_else(|| malformed("moc3 part parent table is unreadable"))?;
    let mut parts = Vec::with_capacity(part_count);
    for (index, id) in part_ids.into_iter().enumerate() {
        let parent = part_parents[index];
        if parent < -1 || (parent >= 0 && parent as usize >= part_count) {
            return Err(malformed(format!(
                "moc3 part {id} parent {parent} is out of range"
            )));
        }
        parts.push(Part { id, parent });
    }

    let deformers = parse_deformers(
        bytes,
        &offsets,
        deformer_count,
        warp_count,
        rotation_count,
        part_count,
    )?;

    let drawables = parse_geometry(
        bytes,
        &offsets,
        part_count,
        deformer_count,
        drawable_count,
        drawable_ids,
        count_field(COUNT_ART_MESH_KEYFORMS)?,
        count_field(COUNT_KEYFORM_POSITIONS)?,
        count_field(COUNT_UVS)?,
        count_field(COUNT_POSITION_INDICES)?,
        count_field(COUNT_DRAWABLE_MASKS)?,
    )?;

    let (bindings, parameter_bindings) = parse_bindings(
        bytes,
        &offsets,
        &parameters,
        count_field(COUNT_PARAM_BINDINGS)?,
    )?;

    let draw_order_groups = parse_draw_order(
        bytes,
        &offsets,
        drawable_count,
        part_count,
        count_field(COUNT_DRAW_ORDER_GROUPS)?,
        count_field(COUNT_DRAW_ORDER_GROUP_OBJECTS)?,
    )?;

    let keys_recovered =
        bindings.iter().all(|binding| !binding.keys.is_empty()) || bindings.is_empty();
    Ok(Moc3Model {
        canvas,
        parts,
        parameters,
        deformers,
        drawables,
        bindings,
        parameter_bindings,
        draw_order_groups,
        keys_recovered,
    })
}

/// The deformer table (entries 11, 15–17, 21, 23, 24, 27,
/// 28), validated as the census reader validates it.
fn parse_deformers(
    bytes: &[u8],
    offsets: &[u32],
    deformer_count: usize,
    warp_count: usize,
    rotation_count: usize,
    part_count: usize,
) -> Live2dResult<Vec<DeformerInfo>> {
    if deformer_count == 0 {
        return Ok(Vec::new());
    }
    let fail = || malformed("moc3 deformer table does not validate");
    let ids = read_id_table(
        bytes,
        offsets[DEFORMER_IDS_ENTRY],
        deformer_count,
        "deformer",
    )?;
    let types =
        read_i32_array(bytes, offsets[DEFORMER_TYPES_ENTRY], deformer_count).ok_or_else(fail)?;
    let parent_parts = read_i32_array(bytes, offsets[DEFORMER_PARENT_PART_ENTRY], deformer_count)
        .ok_or_else(fail)?;
    let parent_deformers = read_i32_array(
        bytes,
        offsets[DEFORMER_PARENT_DEFORMER_ENTRY],
        deformer_count,
    )
    .ok_or_else(fail)?;
    let warp_rows = read_i32_array(bytes, offsets[WARP_ROWS_ENTRY], warp_count).ok_or_else(fail)?;
    let warp_cols = read_i32_array(bytes, offsets[WARP_COLS_ENTRY], warp_count).ok_or_else(fail)?;
    let warp_keyforms =
        read_i32_array(bytes, offsets[WARP_KEYFORM_COUNTS_ENTRY], warp_count).ok_or_else(fail)?;
    let rotation_keyforms = read_i32_array(
        bytes,
        offsets[ROTATION_KEYFORM_COUNTS_ENTRY],
        rotation_count,
    )
    .ok_or_else(fail)?;
    let base_angles = read_f32_array(bytes, offsets[ROTATION_BASE_ANGLES_ENTRY], rotation_count)
        .ok_or_else(fail)?;
    if types.iter().filter(|t| **t == 0).count() != warp_count
        || types.iter().filter(|t| **t == 1).count() != rotation_count
        || warp_rows.iter().any(|v| *v <= 0)
        || warp_cols.iter().any(|v| *v <= 0)
        || warp_keyforms.iter().any(|v| *v <= 0)
        || rotation_keyforms.iter().any(|v| *v <= 0)
        || base_angles.iter().any(|v| !v.is_finite())
    {
        return Err(fail());
    }
    let mut rows = Vec::with_capacity(deformer_count);
    let (mut warp_ordinal, mut rotation_ordinal) = (0_usize, 0_usize);
    for index in 0..deformer_count {
        if parent_parts[index] < -1
            || parent_parts[index] >= part_count as i32
            || parent_deformers[index] < -1
            || parent_deformers[index] >= deformer_count as i32
        {
            return Err(fail());
        }
        let row = match types[index] {
            0 => {
                let row = DeformerInfo {
                    id: ids[index].clone(),
                    kind: DeformerKind::Warp,
                    parent_part: parent_parts[index],
                    parent_deformer: parent_deformers[index],
                    keyform_count: warp_keyforms[warp_ordinal],
                    grid_rows: Some(warp_rows[warp_ordinal]),
                    grid_cols: Some(warp_cols[warp_ordinal]),
                    base_angle: None,
                };
                warp_ordinal += 1;
                row
            }
            1 => {
                let row = DeformerInfo {
                    id: ids[index].clone(),
                    kind: DeformerKind::Rotation,
                    parent_part: parent_parts[index],
                    parent_deformer: parent_deformers[index],
                    keyform_count: rotation_keyforms[rotation_ordinal],
                    grid_rows: None,
                    grid_cols: None,
                    base_angle: Some(base_angles[rotation_ordinal]),
                };
                rotation_ordinal += 1;
                row
            }
            _ => return Err(fail()),
        };
        rows.push(row);
    }
    Ok(rows)
}

/// Drawable geometry (entries 35–48, 68–71, 78–80) with
/// every count identity the census reader checks.
#[allow(clippy::too_many_arguments)]
fn parse_geometry(
    bytes: &[u8],
    offsets: &[u32],
    part_count: usize,
    deformer_count: usize,
    drawable_count: usize,
    drawable_ids: Vec<String>,
    keyforms_total_raw: i64,
    keyform_positions_total_raw: i64,
    uv_total_raw: i64,
    index_total_raw: i64,
    masks_total_raw: i64,
) -> Live2dResult<Vec<Drawable>> {
    let fail = |what: &str| malformed(format!("moc3 geometry does not validate: {what}"));
    let keyforms_total = bounded(keyforms_total_raw, ART_MESH_KEYFORMS_MAX)
        .ok_or_else(|| fail("art-mesh keyform total out of bounds"))?;
    let keyform_positions_total = bounded(keyform_positions_total_raw, KEYFORM_POSITIONS_MAX)
        .ok_or_else(|| fail("keyform position total out of bounds"))?;
    let uv_total =
        bounded(uv_total_raw, UV_VALUES_MAX).ok_or_else(|| fail("UV total out of bounds"))?;
    let index_total = bounded(index_total_raw, POSITION_INDICES_MAX)
        .ok_or_else(|| fail("position index total out of bounds"))?;
    let masks_total = bounded(masks_total_raw, DRAWABLE_MASKS_MAX)
        .ok_or_else(|| fail("drawable mask total out of bounds"))?;
    let read_i32 = |entry: usize, count: usize, what: &str| {
        read_i32_array(bytes, offsets[entry], count).ok_or_else(|| fail(what))
    };
    let vertex_counts = read_i32(MESH_VERTEX_COUNTS_ENTRY, drawable_count, "vertex counts")?;
    let uv_begins = read_i32(MESH_UV_BEGIN_INDICES_ENTRY, drawable_count, "UV begins")?;
    let index_begins = read_i32(
        MESH_POSITION_INDEX_BEGIN_INDICES_ENTRY,
        drawable_count,
        "index begins",
    )?;
    let index_counts = read_i32(
        MESH_POSITION_INDEX_COUNTS_ENTRY,
        drawable_count,
        "index counts",
    )?;
    let mask_begins = read_i32(MESH_MASK_BEGIN_INDICES_ENTRY, drawable_count, "mask begins")?;
    let mask_counts = read_i32(MESH_MASK_COUNTS_ENTRY, drawable_count, "mask counts")?;
    let texture_numbers = read_i32(
        MESH_TEXTURE_NUMBERS_ENTRY,
        drawable_count,
        "texture numbers",
    )?;
    let parent_deformers = read_i32(
        MESH_PARENT_DEFORMER_INDICES_ENTRY,
        drawable_count,
        "parent deformers",
    )?;
    let parent_parts = read_i32(
        MESH_PARENT_PART_INDICES_ENTRY,
        drawable_count,
        "parent parts",
    )?;
    let keyform_begins = read_i32(MESH_KEYFORM_BEGINS_ENTRY, drawable_count, "keyform begins")?;
    let keyform_counts = read_i32(MESH_KEYFORM_COUNTS_ENTRY, drawable_count, "keyform counts")?;
    let flags_start = offsets[DRAWABLE_FLAGS_ENTRY] as usize;
    let flags = bytes
        .get(flags_start..flags_start + drawable_count)
        .ok_or_else(|| fail("drawable flags"))?;
    let keyform_opacities =
        read_f32_array(bytes, offsets[MESH_KEYFORM_OPACITIES_ENTRY], keyforms_total)
            .ok_or_else(|| fail("keyform opacities"))?;
    let keyform_draw_orders = read_f32_array(
        bytes,
        offsets[MESH_KEYFORM_DRAW_ORDERS_ENTRY],
        keyforms_total,
    )
    .ok_or_else(|| fail("keyform draw orders"))?;
    let keyform_position_begins = read_i32_array(
        bytes,
        offsets[MESH_KEYFORM_POSITION_BEGINS_ENTRY],
        keyforms_total,
    )
    .ok_or_else(|| fail("keyform position begins"))?;
    let keyform_positions = read_f32_array(
        bytes,
        offsets[KEYFORM_POSITIONS_ENTRY],
        keyform_positions_total,
    )
    .ok_or_else(|| fail("keyform positions"))?;
    let uvs = read_f32_array(bytes, offsets[UVS_ENTRY], uv_total).ok_or_else(|| fail("UVs"))?;
    let position_indices = read_i16_array(bytes, offsets[POSITION_INDICES_ENTRY], index_total)
        .ok_or_else(|| fail("position indices"))?;
    let all_masks = read_i32_array(bytes, offsets[DRAWABLE_MASKS_ENTRY], masks_total)
        .ok_or_else(|| fail("drawable masks"))?;
    if !uvs.iter().all(|v| v.is_finite())
        || !keyform_positions.iter().all(|v| v.is_finite())
        || !keyform_opacities.iter().all(|v| v.is_finite())
        || !keyform_draw_orders.iter().all(|v| v.is_finite())
    {
        return Err(fail("a geometry array carries a non-finite value"));
    }
    let mut uv_sum: usize = 0;
    let mut index_sum: usize = 0;
    for index in 0..drawable_count {
        if vertex_counts[index] < 0 || index_counts[index] < 0 {
            return Err(fail("a drawable count is negative"));
        }
        uv_sum = uv_sum
            .checked_add(
                (vertex_counts[index] as usize)
                    .checked_mul(2)
                    .ok_or_else(|| fail("UV sum overflow"))?,
            )
            .ok_or_else(|| fail("UV sum overflow"))?;
        index_sum = index_sum
            .checked_add(index_counts[index] as usize)
            .ok_or_else(|| fail("index sum overflow"))?;
    }
    if uv_sum != uv_total || index_sum != index_total {
        return Err(fail(
            "per-drawable tables do not reconcile with the global totals",
        ));
    }
    let mut drawables = Vec::with_capacity(drawable_count);
    for index in 0..drawable_count {
        let vertex_count = vertex_counts[index];
        let (uv_begin, uv_end) = checked_range(
            uv_begins[index],
            vertex_count
                .checked_mul(2)
                .ok_or_else(|| fail("vertex count overflow"))?,
            uv_total,
        )
        .ok_or_else(|| fail("a drawable UV window is out of range"))?;
        let (index_begin, index_end) =
            checked_range(index_begins[index], index_counts[index], index_total)
                .ok_or_else(|| fail("a drawable index window is out of range"))?;
        let indices = &position_indices[index_begin..index_end];
        if indices
            .iter()
            .any(|vertex| *vertex < 0 || *vertex as i32 >= vertex_count)
        {
            return Err(fail("an index names a vertex outside its drawable"));
        }
        let (mask_begin, mask_end) =
            checked_range(mask_begins[index], mask_counts[index], masks_total)
                .ok_or_else(|| fail("a drawable mask window is out of range"))?;
        let masks = &all_masks[mask_begin..mask_end];
        if masks
            .iter()
            .any(|mask| *mask < -1 || (*mask >= 0 && *mask as usize >= drawable_count))
        {
            return Err(fail("a mask names a drawable outside the model"));
        }
        if texture_numbers[index] < 0
            || parent_deformers[index] < -1
            || parent_deformers[index] >= deformer_count as i32
            || parent_parts[index] < -1
            || parent_parts[index] >= part_count as i32
        {
            return Err(fail("a drawable parent/texture index is out of range"));
        }
        let (keyform_begin, keyform_end) =
            checked_range(keyform_begins[index], keyform_counts[index], keyforms_total)
                .ok_or_else(|| fail("a drawable keyform window is out of range"))?;
        if keyform_begin == keyform_end {
            return Err(fail("a drawable carries no keyforms"));
        }
        let mut keyforms = Vec::with_capacity(keyform_end - keyform_begin);
        for keyform in keyform_begin..keyform_end {
            let (begin, end) = checked_range(
                keyform_position_begins[keyform],
                vertex_count
                    .checked_mul(2)
                    .ok_or_else(|| fail("vertex count overflow"))?,
                keyform_positions_total,
            )
            .ok_or_else(|| fail("a keyform position window is out of range"))?;
            keyforms.push(Keyform {
                positions: keyform_positions[begin..end].to_vec(),
                opacity: keyform_opacities[keyform],
                draw_order: keyform_draw_orders[keyform],
            });
        }
        drawables.push(Drawable {
            id: drawable_ids[index].clone(),
            parent_part: parent_parts[index],
            parent_deformer: parent_deformers[index],
            texture: texture_numbers[index],
            flags: flags[index],
            uvs: uvs[uv_begin..uv_end].to_vec(),
            indices: indices.to_vec(),
            masks: masks.to_vec(),
            keyforms,
        });
    }
    Ok(drawables)
}

/// The binding table (entries 56, 57, 72, 73, 76) closed
/// against the count-info total, plus key recovery from
/// entries 75/77.
fn parse_bindings(
    bytes: &[u8],
    offsets: &[u32],
    parameters: &[Parameter],
    declared_total: i64,
) -> Live2dResult<(Vec<Binding>, Vec<Vec<usize>>)> {
    let fail = |what: &str| malformed(format!("moc3 bindings do not validate: {what}"));
    let parameter_count = parameters.len();
    let total = bounded(declared_total, PARAMETERS_MAX * 64)
        .ok_or_else(|| fail("the binding total is out of bounds"))?;
    let begins = read_i32_array(bytes, offsets[PARAM_BINDING_BEGINS_ENTRY], parameter_count)
        .ok_or_else(|| fail("binding begins unreadable"))?;
    let counts = read_i32_array(bytes, offsets[PARAM_BINDING_COUNTS_ENTRY], parameter_count)
        .ok_or_else(|| fail("binding counts unreadable"))?;
    if counts.iter().any(|count| *count < 0) {
        return Err(fail("a binding count is negative"));
    }
    // The ranges of the parameters that carry bindings must
    // partition [0, total) exactly.
    let mut ranges: Vec<(i32, i32)> = Vec::new();
    for index in 0..parameter_count {
        if counts[index] == 0 {
            continue;
        }
        if begins[index] < 0 {
            return Err(fail("a binding begin is negative"));
        }
        ranges.push((
            begins[index],
            begins[index]
                .checked_add(counts[index])
                .ok_or_else(|| fail("binding range overflow"))?,
        ));
    }
    ranges.sort_unstable();
    let mut cursor = 0_i32;
    for (begin, end) in &ranges {
        if *begin != cursor {
            return Err(fail("binding ranges do not partition the total"));
        }
        cursor = *end;
    }
    if cursor as usize != total {
        return Err(fail("binding ranges do not cover the total"));
    }
    let targets = read_i32_array(bytes, offsets[BINDING_TARGET_INDICES_ENTRY], total)
        .ok_or_else(|| fail("binding targets unreadable"))?;
    let keyform_begins = read_i32_array(bytes, offsets[BINDING_KEYFORM_BEGINS_ENTRY], total)
        .ok_or_else(|| fail("binding keyform begins unreadable"))?;
    let key_counts = read_i32_array(bytes, offsets[BINDING_KEY_COUNTS_ENTRY], total)
        .ok_or_else(|| fail("binding key counts unreadable"))?;
    if targets.iter().any(|v| *v < 0)
        || key_counts.iter().any(|v| *v <= 0)
        || keyform_begins.iter().any(|v| *v < 0)
    {
        return Err(fail(
            "a binding target, key count, or keyform begin is out of range",
        ));
    }
    // Key recovery (entries 75/77): present only when the
    // sections read and validate as a whole.
    let keys_by_binding = recover_keys(
        bytes,
        offsets,
        parameters,
        &begins,
        &counts,
        &key_counts,
        total,
    );
    let mut bindings = Vec::with_capacity(total);
    let mut parameter_bindings: Vec<Vec<usize>> = vec![Vec::new(); parameter_count];
    for parameter in 0..parameter_count {
        let begin = begins[parameter] as usize;
        let end = begin + counts[parameter] as usize;
        for flat in begin..end {
            parameter_bindings[parameter].push(bindings.len());
            bindings.push(Binding {
                parameter,
                target: targets[flat],
                keyform_begin: keyform_begins[flat],
                key_count: key_counts[flat] as usize,
                keys: keys_by_binding
                    .as_ref()
                    .map(|all| all[flat].clone())
                    .unwrap_or_default(),
            });
        }
    }
    Ok((bindings, parameter_bindings))
}

/// Recovers per-binding key values from entries 75
/// (begins) and 77 (values). Returns None — keyless — when
/// either section is unreadable or fails validation:
/// begins must be the cumulative sums of the key counts in
/// flat binding order, and every group must be finite,
/// non-decreasing, and inside its parameter's range.
fn recover_keys(
    bytes: &[u8],
    offsets: &[u32],
    parameters: &[Parameter],
    begins: &[i32],
    counts: &[i32],
    key_counts: &[i32],
    total: usize,
) -> Option<Vec<Vec<f32>>> {
    if total == 0 {
        return Some(Vec::new());
    }
    let key_begins = read_i32_array(bytes, offsets[BINDING_KEY_BEGINS_ENTRY], total)?;
    let total_keys: usize = key_counts.iter().map(|count| *count as usize).sum();
    let values = read_f32_array(bytes, offsets[BINDING_KEY_VALUES_ENTRY], total_keys)?;
    if !values.iter().all(|value| value.is_finite()) {
        return None;
    }
    // Flat binding order is parameter-major: rebuild the
    // parameter of each flat binding. Shipped files carry
    // noise begins (0 or -1) on parameters with no bindings,
    // so only count > 0 rows are read, and those must form
    // the exact cumulative partition — anything else is
    // keyless, not a guess.
    let mut flat_parameter = vec![0_usize; total];
    let mut running = 0_i32;
    for (parameter, (begin, count)) in begins.iter().zip(counts.iter()).enumerate() {
        if *count == 0 {
            continue;
        }
        if *begin != running || *count < 0 {
            return None;
        }
        let span = &mut flat_parameter[*begin as usize..(*begin + *count) as usize];
        span.fill(parameter);
        running += *count;
    }
    if running as usize != total {
        return None;
    }
    let mut out = Vec::with_capacity(total);
    let mut cursor = 0_i32;
    for flat in 0..total {
        if key_begins[flat] != cursor {
            return None;
        }
        let count = key_counts[flat] as usize;
        let begin = cursor as usize;
        let group = &values[begin..begin + count];
        let range = &parameters[flat_parameter[flat]];
        if group.windows(2).any(|pair| pair[0] > pair[1])
            || group
                .iter()
                .any(|value| *value < range.min - 1e-6 || *value > range.max + 1e-6)
        {
            return None;
        }
        out.push(group.to_vec());
        cursor += key_counts[flat];
    }
    Some(out)
}

/// The draw-order group table (entries 81–87).
fn parse_draw_order(
    bytes: &[u8],
    offsets: &[u32],
    drawable_count: usize,
    part_count: usize,
    groups_total_raw: i64,
    objects_total_raw: i64,
) -> Live2dResult<Vec<DrawOrderGroup>> {
    let fail = |what: &str| malformed(format!("moc3 draw order does not validate: {what}"));
    let groups_total = bounded(groups_total_raw, DRAW_ORDER_GROUPS_MAX)
        .ok_or_else(|| fail("group total out of bounds"))?;
    let objects_total = bounded(objects_total_raw, DRAW_ORDER_GROUP_OBJECTS_MAX)
        .ok_or_else(|| fail("group object total out of bounds"))?;
    let begins = read_i32_array(
        bytes,
        offsets[DRAW_ORDER_GROUP_OBJECT_BEGINS_ENTRY],
        groups_total,
    )
    .ok_or_else(|| fail("group begins unreadable"))?;
    let counts = read_i32_array(
        bytes,
        offsets[DRAW_ORDER_GROUP_OBJECT_COUNTS_ENTRY],
        groups_total,
    )
    .ok_or_else(|| fail("group counts unreadable"))?;
    let maximums = read_i32_array(
        bytes,
        offsets[DRAW_ORDER_GROUP_MAXIMUMS_ENTRY],
        groups_total,
    )
    .ok_or_else(|| fail("group maximums unreadable"))?;
    let minimums = read_i32_array(
        bytes,
        offsets[DRAW_ORDER_GROUP_MINIMUMS_ENTRY],
        groups_total,
    )
    .ok_or_else(|| fail("group minimums unreadable"))?;
    let types = read_i32_array(bytes, offsets[DRAW_ORDER_OBJECT_TYPES_ENTRY], objects_total)
        .ok_or_else(|| fail("object types unreadable"))?;
    let indices = read_i32_array(
        bytes,
        offsets[DRAW_ORDER_OBJECT_INDICES_ENTRY],
        objects_total,
    )
    .ok_or_else(|| fail("object indices unreadable"))?;
    let mut groups = Vec::with_capacity(groups_total);
    for group in 0..groups_total {
        if minimums[group] > maximums[group] {
            return Err(fail("a group's minimum exceeds its maximum"));
        }
        let (begin, end) = checked_range(begins[group], counts[group], objects_total)
            .ok_or_else(|| fail("a group's object window is out of range"))?;
        let mut objects = Vec::with_capacity(end - begin);
        for at in begin..end {
            let valid = match types[at] {
                0 => indices[at] >= 0 && indices[at] < drawable_count as i32,
                1 => indices[at] >= 0 && indices[at] < part_count as i32,
                _ => false,
            };
            if !valid {
                return Err(fail("a group names an object that does not exist"));
            }
            objects.push((types[at], indices[at]));
        }
        groups.push(DrawOrderGroup {
            minimum: minimums[group],
            maximum: maximums[group],
            objects,
        });
    }
    Ok(groups)
}
