//! The moc3 writer: an estate flat-rig spec → a `.moc3`
//! binary (version 5), its `.model3.json`, and any physics /
//! motion / expression companions the spec carries. The
//! section layout is the recovered version-5 map (the
//! reader's, in `moc3`); every count identity the readers
//! check holds by construction.
//!
//! Two honesty notes, carried from the format evidence:
//!
//! - Count-info fields whose semantics the evidence does
//!   not cover are written 0 and named here: fields 7, 11,
//!   12, 14, and 20–31. Fields written from true totals are
//!   the reader-verified ones (0, 4, 5, 9, 10, 13, 15–19)
//!   plus field 6 (part count — the value both censused
//!   specimens carry) and field 8 (total rotation keyform
//!   counts — 0 here; this writer emits no deformers).
//!   Whether a commercial Cubism runtime accepts a file
//!   with the unverified fields at 0 is UNVERIFIED — no
//!   Live2D runtime exists on the estate to load-test
//!   against; the gate is the estate readers' round-trip.
//! - Sections the writer does not emit point at the file's
//!   end offset — the shipped files' own convention for
//!   empty sections.
//!
//! Where this writer goes beyond fathom's: it emits the
//! binding key sections (entry 75 begins, entry 77 values)
//! recovered by this crate's reader work, so a lumen-written
//! model is self-contained for evaluation. Fathom's reader
//! ignores those entries; its round-trip is unaffected.
//!
//! Keyform order convention: a drawable bound by parameters
//! p1, p2, … (in the order its bindings are listed) with key
//! counts k1, k2, … holds k1 × k2 × … keyforms, ordered with
//! p1's key index varying slowest. The spec supplies
//! positions in that order; validation checks the count.

use std::path::Path;

use serde_json::{Map, Value, json};

use crate::spec::Spec;
use crate::{Live2dResult, io_failed, malformed};

/// Offset-table entries in the version-5 layout (shipped
/// files carry 480; the count-info entry terminates the
/// table, so the count info lands at 64 + 480 × 4 = 1984,
/// the offset observed in shipped specimens).
const ENTRY_COUNT: usize = 480;
/// The count-info block's size in shipped files.
const COUNT_INFO_BYTES: usize = 256;

const COUNT_INFO_ENTRY: usize = 0;
const CANVAS_INFO_ENTRY: usize = 1;
const PART_IDS_ENTRY: usize = 3;
const PART_BLOCK_ZERO_ENTRY: usize = 4;
const PART_KEYFORM_BEGINS_ENTRY: usize = 5;
const PART_BLOCK_ONES_A_ENTRY: usize = 6;
const PART_BLOCK_ONES_B_ENTRY: usize = 7;
const PART_BLOCK_ONES_C_ENTRY: usize = 8;
const PART_PARENT_INDICES_ENTRY: usize = 9;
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

/// The ID slot width in bytes.
const ID_SLOT_BYTES: usize = 64;

fn i32_bytes(values: &[i32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

fn f32_bytes(values: &[f32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

fn id_table_bytes(ids: &[String]) -> Vec<u8> {
    let mut out = Vec::with_capacity(ids.len() * ID_SLOT_BYTES);
    for id in ids {
        let mut slot = [0_u8; ID_SLOT_BYTES];
        slot[..id.len()].copy_from_slice(id.as_bytes());
        out.extend_from_slice(&slot);
    }
    out
}

/// Builds the moc3 bytes for a validated spec.
pub fn build_moc3(spec: &Spec) -> Live2dResult<Vec<u8>> {
    let part_count = spec.parts.len();
    let parameter_count = spec.parameters.len();
    let drawable_count = spec.drawables.len();

    // Per-drawable derived tables.
    let mut vertex_counts: Vec<i32> = Vec::with_capacity(drawable_count);
    let mut uv_begins: Vec<i32> = Vec::with_capacity(drawable_count);
    let mut index_begins: Vec<i32> = Vec::with_capacity(drawable_count);
    let mut index_counts: Vec<i32> = Vec::with_capacity(drawable_count);
    let mut mask_begins: Vec<i32> = Vec::with_capacity(drawable_count);
    let mut mask_counts: Vec<i32> = Vec::with_capacity(drawable_count);
    let mut keyform_begins: Vec<i32> = Vec::with_capacity(drawable_count);
    let mut keyform_counts: Vec<i32> = Vec::with_capacity(drawable_count);
    let mut all_uvs: Vec<f32> = Vec::new();
    let mut all_indices: Vec<i16> = Vec::new();
    let mut all_masks: Vec<i32> = Vec::new();
    let mut keyform_opacities: Vec<f32> = Vec::new();
    let mut keyform_draw_orders: Vec<f32> = Vec::new();
    let mut keyform_position_begins: Vec<i32> = Vec::new();
    let mut keyform_positions: Vec<f32> = Vec::new();
    for drawable in &spec.drawables {
        vertex_counts.push((drawable.uvs.len() / 2) as i32);
        uv_begins.push(all_uvs.len() as i32);
        all_uvs.extend_from_slice(&drawable.uvs);
        index_begins.push(all_indices.len() as i32);
        index_counts.push(drawable.indices.len() as i32);
        all_indices.extend(drawable.indices.iter().map(|index| *index as i16));
        mask_begins.push(all_masks.len() as i32);
        mask_counts.push(drawable.masks.len() as i32);
        all_masks.extend_from_slice(&drawable.masks);
        keyform_begins.push(keyform_opacities.len() as i32);
        keyform_counts.push(drawable.keyforms.len() as i32);
        for keyform in &drawable.keyforms {
            keyform_position_begins.push(keyform_positions.len() as i32);
            keyform_positions.extend_from_slice(&keyform.positions);
            keyform_opacities.push(keyform.opacity);
            keyform_draw_orders.push(keyform.draw_order);
        }
    }

    // Bindings flattened in parameter order (the binding
    // table's partition order); key begins/values follow
    // the same flattening.
    let mut binding_begins: Vec<i32> = Vec::with_capacity(parameter_count);
    let mut binding_counts: Vec<i32> = Vec::with_capacity(parameter_count);
    let mut binding_targets: Vec<i32> = Vec::new();
    let mut binding_keyform_begins: Vec<i32> = Vec::new();
    let mut binding_key_counts: Vec<i32> = Vec::new();
    let mut binding_key_begins: Vec<i32> = Vec::new();
    let mut binding_key_values: Vec<f32> = Vec::new();
    for parameter in 0..parameter_count {
        binding_begins.push(binding_targets.len() as i32);
        let mut count = 0_i32;
        for binding in spec
            .bindings
            .iter()
            .filter(|binding| binding.parameter == parameter as i32)
        {
            binding_targets.push(binding.drawable);
            binding_keyform_begins.push(keyform_begins[binding.drawable as usize]);
            binding_key_counts.push(binding.keys.len() as i32);
            binding_key_begins.push(binding_key_values.len() as i32);
            binding_key_values.extend_from_slice(&binding.keys);
            count += 1;
        }
        binding_counts.push(count);
    }

    // Draw-order groups flattened.
    let mut group_begins: Vec<i32> = Vec::new();
    let mut group_counts: Vec<i32> = Vec::new();
    let mut group_maximums: Vec<i32> = Vec::new();
    let mut group_minimums: Vec<i32> = Vec::new();
    let mut object_types: Vec<i32> = Vec::new();
    let mut object_indices: Vec<i32> = Vec::new();
    for group in &spec.draw_order_groups {
        group_begins.push(object_types.len() as i32);
        group_counts.push(group.objects.len() as i32);
        group_maximums.push(group.max);
        group_minimums.push(group.min);
        for object in &group.objects {
            object_types.push(if object.kind == "drawable" { 0 } else { 1 });
            object_indices.push(object.index);
        }
    }

    let part_ids: Vec<String> = spec.parts.iter().map(|part| part.id.clone()).collect();
    let parameter_ids: Vec<String> = spec
        .parameters
        .iter()
        .map(|parameter| parameter.id.clone())
        .collect();
    let drawable_ids: Vec<String> = spec
        .drawables
        .iter()
        .map(|drawable| drawable.id.clone())
        .collect();

    let mut sections: Vec<(usize, Vec<u8>)> = vec![
        (
            CANVAS_INFO_ENTRY,
            f32_bytes(&[
                spec.canvas.pixels_per_unit,
                spec.canvas.width / 2.0,
                spec.canvas.height / 2.0,
                spec.canvas.width,
                spec.canvas.height,
            ]),
        ),
        (PART_IDS_ENTRY, id_table_bytes(&part_ids)),
        (PART_BLOCK_ZERO_ENTRY, i32_bytes(&vec![0; part_count])),
        (
            PART_KEYFORM_BEGINS_ENTRY,
            i32_bytes(&(0..part_count as i32).collect::<Vec<_>>()),
        ),
        (PART_BLOCK_ONES_A_ENTRY, i32_bytes(&vec![1; part_count])),
        (PART_BLOCK_ONES_B_ENTRY, i32_bytes(&vec![1; part_count])),
        (PART_BLOCK_ONES_C_ENTRY, i32_bytes(&vec![1; part_count])),
        (
            PART_PARENT_INDICES_ENTRY,
            i32_bytes(
                &spec
                    .parts
                    .iter()
                    .map(|part| part.parent)
                    .collect::<Vec<_>>(),
            ),
        ),
        (DRAWABLE_IDS_ENTRY, id_table_bytes(&drawable_ids)),
        (MESH_KEYFORM_BEGINS_ENTRY, i32_bytes(&keyform_begins)),
        (MESH_KEYFORM_COUNTS_ENTRY, i32_bytes(&keyform_counts)),
        (
            MESH_PARENT_PART_INDICES_ENTRY,
            i32_bytes(&spec.drawables.iter().map(|d| d.part).collect::<Vec<_>>()),
        ),
        (
            MESH_PARENT_DEFORMER_INDICES_ENTRY,
            i32_bytes(&vec![-1; drawable_count]),
        ),
        (
            MESH_TEXTURE_NUMBERS_ENTRY,
            i32_bytes(&spec.drawables.iter().map(|d| d.texture).collect::<Vec<_>>()),
        ),
        (
            DRAWABLE_FLAGS_ENTRY,
            spec.drawables
                .iter()
                .map(|d| d.flags as u8)
                .collect::<Vec<_>>(),
        ),
        (MESH_VERTEX_COUNTS_ENTRY, i32_bytes(&vertex_counts)),
        (MESH_UV_BEGIN_INDICES_ENTRY, i32_bytes(&uv_begins)),
        (
            MESH_POSITION_INDEX_BEGIN_INDICES_ENTRY,
            i32_bytes(&index_begins),
        ),
        (MESH_POSITION_INDEX_COUNTS_ENTRY, i32_bytes(&index_counts)),
        (MESH_MASK_BEGIN_INDICES_ENTRY, i32_bytes(&mask_begins)),
        (MESH_MASK_COUNTS_ENTRY, i32_bytes(&mask_counts)),
        (PARAMETER_IDS_ENTRY, id_table_bytes(&parameter_ids)),
        (
            PARAMETER_MAXIMA_ENTRY,
            f32_bytes(&spec.parameters.iter().map(|p| p.max).collect::<Vec<_>>()),
        ),
        (
            PARAMETER_MINIMA_ENTRY,
            f32_bytes(&spec.parameters.iter().map(|p| p.min).collect::<Vec<_>>()),
        ),
        (
            PARAMETER_DEFAULTS_ENTRY,
            f32_bytes(
                &spec
                    .parameters
                    .iter()
                    .map(|p| p.default)
                    .collect::<Vec<_>>(),
            ),
        ),
        (PARAM_BINDING_BEGINS_ENTRY, i32_bytes(&binding_begins)),
        (PARAM_BINDING_COUNTS_ENTRY, i32_bytes(&binding_counts)),
        (MESH_KEYFORM_OPACITIES_ENTRY, f32_bytes(&keyform_opacities)),
        (
            MESH_KEYFORM_DRAW_ORDERS_ENTRY,
            f32_bytes(&keyform_draw_orders),
        ),
        (
            MESH_KEYFORM_POSITION_BEGINS_ENTRY,
            i32_bytes(&keyform_position_begins),
        ),
        (KEYFORM_POSITIONS_ENTRY, f32_bytes(&keyform_positions)),
        (BINDING_TARGET_INDICES_ENTRY, i32_bytes(&binding_targets)),
        (
            BINDING_KEYFORM_BEGINS_ENTRY,
            i32_bytes(&binding_keyform_begins),
        ),
        (BINDING_KEY_BEGINS_ENTRY, i32_bytes(&binding_key_begins)),
        (BINDING_KEY_COUNTS_ENTRY, i32_bytes(&binding_key_counts)),
        (BINDING_KEY_VALUES_ENTRY, f32_bytes(&binding_key_values)),
        (UVS_ENTRY, f32_bytes(&all_uvs)),
        (
            POSITION_INDICES_ENTRY,
            all_indices
                .iter()
                .flat_map(|index| index.to_le_bytes())
                .collect(),
        ),
        (DRAWABLE_MASKS_ENTRY, i32_bytes(&all_masks)),
        (
            DRAW_ORDER_GROUP_OBJECT_BEGINS_ENTRY,
            i32_bytes(&group_begins),
        ),
        (
            DRAW_ORDER_GROUP_OBJECT_COUNTS_ENTRY,
            i32_bytes(&group_counts),
        ),
        (DRAW_ORDER_GROUP_MAXIMUMS_ENTRY, i32_bytes(&group_maximums)),
        (DRAW_ORDER_GROUP_MINIMUMS_ENTRY, i32_bytes(&group_minimums)),
        (DRAW_ORDER_OBJECT_TYPES_ENTRY, i32_bytes(&object_types)),
        (DRAW_ORDER_OBJECT_INDICES_ENTRY, i32_bytes(&object_indices)),
    ];
    sections.sort_by_key(|(entry, _)| *entry);

    // Count info: reader-verified fields carry the spec's
    // true totals; field 6 is the part count and field 8
    // the rotation-keyform total (0 — no deformers);
    // every other unverified field is 0 (module contract).
    let mut counts = [0_i32; 32];
    counts[0] = part_count as i32;
    counts[4] = drawable_count as i32;
    counts[5] = parameter_count as i32;
    counts[6] = part_count as i32;
    counts[9] = keyform_opacities.len() as i32;
    counts[10] = keyform_positions.len() as i32;
    counts[13] = binding_targets.len() as i32;
    counts[15] = all_uvs.len() as i32;
    counts[16] = all_indices.len() as i32;
    counts[17] = all_masks.len() as i32;
    counts[18] = spec.draw_order_groups.len() as i32;
    counts[19] = object_types.len() as i32;

    let count_info_at = 64 + ENTRY_COUNT * 4;
    let mut offsets = vec![0_u32; ENTRY_COUNT];
    offsets[COUNT_INFO_ENTRY] = count_info_at as u32;
    let mut cursor = count_info_at + COUNT_INFO_BYTES;
    let mut placed: Vec<(usize, Vec<u8>)> = Vec::with_capacity(sections.len());
    for (entry, bytes) in sections {
        cursor = cursor.next_multiple_of(4);
        offsets[entry] = cursor as u32;
        cursor += bytes.len();
        placed.push((entry, bytes));
    }
    let total = cursor;
    for offset in offsets.iter_mut() {
        if *offset == 0 {
            *offset = total as u32;
        }
    }

    let mut out = vec![0_u8; total];
    out[..4].copy_from_slice(b"MOC3");
    out[4] = 5; // version 5 — the only layout the readers verify
    out[5] = 0; // little-endian flag
    for (index, offset) in offsets.iter().enumerate() {
        out[64 + index * 4..64 + index * 4 + 4].copy_from_slice(&offset.to_le_bytes());
    }
    for (index, count) in counts.iter().enumerate() {
        out[count_info_at + index * 4..count_info_at + index * 4 + 4]
            .copy_from_slice(&count.to_le_bytes());
    }
    for (entry, bytes) in &placed {
        let at = offsets[*entry] as usize;
        out[at..at + bytes.len()].copy_from_slice(bytes);
    }
    Ok(out)
}

/// The model3.json document (Version 3) for a spec.
pub fn build_model3(spec: &Spec) -> Value {
    let mut refs = Map::new();
    refs.insert("Moc".to_string(), json!(format!("{}.moc3", spec.name)));
    refs.insert("Textures".to_string(), json!(spec.textures));
    if spec.physics.is_some() {
        refs.insert(
            "Physics".to_string(),
            json!(format!("{}.physics3.json", spec.name)),
        );
    }
    if !spec.expressions.is_empty() {
        let entries: Vec<Value> = spec
            .expressions
            .iter()
            .map(|expression| json!({"Name": expression.name, "File": expression.file}))
            .collect();
        refs.insert("Expressions".to_string(), json!(entries));
    }
    if !spec.motions.is_empty() {
        let mut groups = Map::new();
        for motion in &spec.motions {
            let group = motion.group.as_deref().unwrap_or("Idle");
            groups
                .entry(group.to_string())
                .or_insert_with(|| json!([]))
                .as_array_mut()
                .expect("motion group is an array")
                .push(json!({"File": motion.file}));
        }
        refs.insert("Motions".to_string(), Value::Object(groups));
    }
    let mut groups = Vec::new();
    if !spec.groups.eye_blink.is_empty() {
        groups
            .push(json!({"Target": "Parameter", "Name": "EyeBlink", "Ids": spec.groups.eye_blink}));
    }
    if !spec.groups.lip_sync.is_empty() {
        groups.push(json!({"Target": "Parameter", "Name": "LipSync", "Ids": spec.groups.lip_sync}));
    }
    let mut doc = Map::new();
    doc.insert("Version".to_string(), json!(3));
    doc.insert("FileReferences".to_string(), Value::Object(refs));
    if !groups.is_empty() {
        doc.insert("Groups".to_string(), json!(groups));
    }
    Value::Object(doc)
}

/// What a model-set write produced.
#[derive(Debug, Clone, PartialEq)]
pub struct WriteReport {
    /// (file name, byte count) per written file, in write
    /// order.
    pub files: Vec<(String, usize)>,
    /// Total bytes written.
    pub bytes_written: usize,
}

/// Writes one model set from a validated spec into an
/// empty directory (created when absent). Every artefact
/// is built in memory before anything touches disk: a spec
/// that fails builds nothing.
pub fn write_model_set(spec: &Spec, out_dir: &Path) -> Live2dResult<WriteReport> {
    spec.validate()?;
    let moc3 = build_moc3(spec)?;
    let model3 = build_model3(spec);
    std::fs::create_dir_all(out_dir).map_err(|error| {
        io_failed(format!(
            "cannot create output_dir {}: {error}",
            out_dir.display()
        ))
    })?;
    if std::fs::read_dir(out_dir)
        .map_err(|error| {
            io_failed(format!(
                "cannot list output_dir {}: {error}",
                out_dir.display()
            ))
        })?
        .next()
        .is_some()
    {
        return Err(malformed(
            "output_dir must be empty (a model write is atomic per call)",
        ));
    }
    let mut report = WriteReport {
        files: Vec::new(),
        bytes_written: 0,
    };
    let write_file = |name: &str, bytes: &[u8], report: &mut WriteReport| -> Live2dResult<()> {
        let path = out_dir.join(name);
        std::fs::write(&path, bytes)
            .map_err(|error| io_failed(format!("cannot write {}: {error}", path.display())))?;
        report.bytes_written += bytes.len();
        report.files.push((name.to_string(), bytes.len()));
        Ok(())
    };
    write_file(&format!("{}.moc3", spec.name), &moc3, &mut report)?;
    let model3_bytes = serde_json::to_string_pretty(&model3)
        .expect("model3 document serializes")
        .into_bytes();
    write_file(
        &format!("{}.model3.json", spec.name),
        &model3_bytes,
        &mut report,
    )?;
    if let Some(physics) = &spec.physics {
        let physics_bytes = serde_json::to_string_pretty(physics)
            .expect("physics document serializes")
            .into_bytes();
        write_file(
            &format!("{}.physics3.json", spec.name),
            &physics_bytes,
            &mut report,
        )?;
    }
    for companion in spec.motions.iter().chain(spec.expressions.iter()) {
        let bytes = serde_json::to_string_pretty(&companion.document)
            .expect("companion document serializes")
            .into_bytes();
        write_file(&companion.file, &bytes, &mut report)?;
    }
    Ok(report)
}
