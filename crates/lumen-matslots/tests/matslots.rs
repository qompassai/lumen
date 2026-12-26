//! Integration tests over a procedural fixture GLB built in the
//! test: two quads, two slots. Quad A owns the left half of UV space,
//! quad B the right half; both materials share one 16x16
//! base-colour texture of a flat (200, 180, 160) colour.

use lumen_matslots::{
    Glb, MatError, TintLookup, bake, bake_with_options, read_slot_table, recolor,
};
use std::collections::BTreeMap;

const BASE: [u8; 4] = [200, 180, 160, 255];

fn solid_png(size: u32, rgba: [u8; 4]) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(size, size, image::Rgba(rgba));
    let mut out = Vec::new();
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

/// Build the fixture. `names` are the two material names;
/// `trim_textured` controls whether material 1 has a base-colour
/// texture (false exercises the baseColorFactor fallback).
fn fixture(names: [&str; 2], trim_textured: bool) -> Vec<u8> {
    let png = solid_png(16, BASE);
    let mut bin: Vec<u8> = Vec::new();
    let push = |bin: &mut Vec<u8>, data: &[u8]| -> usize {
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let off = bin.len();
        bin.extend_from_slice(data);
        off
    };
    // Positions are irrelevant to the mask (UV space rules) but a
    // real GLB carries them; two quads in the XZ... XY plane.
    let positions: Vec<f32> = vec![
        -1.0, -1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 1.0, 0.0, -1.0, 1.0, 0.0, // A
        0.0, -1.0, 0.0, 1.0, -1.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0, // B
    ];
    let pos_bytes: Vec<u8> = positions.iter().flat_map(|f| f.to_le_bytes()).collect();
    let pos_off = push(&mut bin, &pos_bytes);
    let uvs: Vec<f32> = vec![
        0.0, 0.0, 0.5, 0.0, 0.5, 1.0, 0.0, 1.0, // A: left half
        0.5, 0.0, 1.0, 0.0, 1.0, 1.0, 0.5, 1.0, // B: right half
    ];
    let uv_bytes: Vec<u8> = uvs.iter().flat_map(|f| f.to_le_bytes()).collect();
    let uv_off = push(&mut bin, &uv_bytes);
    let idx_a: Vec<u8> = [0u16, 1, 2, 0, 2, 3]
        .iter()
        .flat_map(|i| i.to_le_bytes())
        .collect();
    let idx_a_off = push(&mut bin, &idx_a);
    let idx_b: Vec<u8> = [4u16, 5, 6, 4, 6, 7]
        .iter()
        .flat_map(|i| i.to_le_bytes())
        .collect();
    let idx_b_off = push(&mut bin, &idx_b);
    let img_off = push(&mut bin, &png);

    let textured = |name: &str| {
        serde_json::json!({
            "name": name,
            "pbrMetallicRoughness": { "baseColorTexture": { "index": 0 } }
        })
    };
    let trim = if trim_textured {
        textured(names[1])
    } else {
        serde_json::json!({ "name": names[1], "pbrMetallicRoughness": {} })
    };
    let json = serde_json::json!({
        "asset": { "version": "2.0" },
        "buffers": [{ "byteLength": bin.len() }],
        "bufferViews": [
            { "buffer": 0, "byteOffset": pos_off, "byteLength": pos_bytes.len(), "target": 34962 },
            { "buffer": 0, "byteOffset": uv_off, "byteLength": uv_bytes.len(), "target": 34962 },
            { "buffer": 0, "byteOffset": idx_a_off, "byteLength": idx_a.len(), "target": 34963 },
            { "buffer": 0, "byteOffset": idx_b_off, "byteLength": idx_b.len(), "target": 34963 },
            { "buffer": 0, "byteOffset": img_off, "byteLength": png.len() }
        ],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 8, "type": "VEC3" },
            { "bufferView": 1, "componentType": 5126, "count": 8, "type": "VEC2" },
            { "bufferView": 2, "componentType": 5123, "count": 6, "type": "SCALAR" },
            { "bufferView": 3, "componentType": 5123, "count": 6, "type": "SCALAR" }
        ],
        "images": [{ "bufferView": 4, "mimeType": "image/png" }],
        "textures": [{ "source": 0 }],
        "materials": [textured(names[0]), trim],
        "meshes": [
            { "primitives": [{ "attributes": { "POSITION": 0, "TEXCOORD_0": 1 }, "indices": 2, "material": 0 }] },
            { "primitives": [{ "attributes": { "POSITION": 0, "TEXCOORD_0": 1 }, "indices": 3, "material": 1 }] }
        ],
        "nodes": [{ "mesh": 0 }, { "mesh": 1 }],
        "scenes": [{ "nodes": [0, 1] }],
        "scene": 0
    });
    Glb { json, bin }.serialize().unwrap()
}

fn decode_image(glb_bytes: &[u8], image_index: usize) -> image::RgbaImage {
    let glb = Glb::parse(glb_bytes).unwrap();
    let bytes = glb.image_bytes(image_index).unwrap();
    image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
        .unwrap()
        .to_rgba8()
}

fn map_of(pairs: &[(&str, [u8; 3])]) -> BTreeMap<String, [u8; 3]> {
    pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
}

#[test]
fn bake_two_slots_mask_halves() {
    let src = fixture(["mat_coat", "mat_trim"], true);
    let (baked, table) = bake_with_options(&src, None, 16).unwrap();
    assert_eq!(table.slots.len(), 2);
    assert_eq!(table.slots[0].name, "mat_coat");
    assert_eq!(table.slots[1].name, "mat_trim");
    assert_ne!(table.slots[0].id, table.slots[1].id);
    // Slot table round-trips back out of the baked GLB.
    assert_eq!(read_slot_table(&baked).unwrap(), table);
    // Mask: left half coat, right half trim, no background texels.
    let mask = decode_image(&baked, table.mask_image);
    for y in 0..16 {
        for x in 0..16 {
            let want = if x < 8 {
                table.slots[0].id
            } else {
                table.slots[1].id
            };
            assert_eq!(mask.get_pixel(x, y).0, want, "mask texel ({x},{y})");
        }
    }
    // The renderer-side lookup agrees.
    let lookup = TintLookup::from_glb(&baked).unwrap();
    assert_eq!(lookup.slot_at_uv(0.25, 0.5).unwrap().name, "mat_coat");
    assert_eq!(lookup.slot_at_uv(0.75, 0.5).unwrap().name, "mat_trim");
}

#[test]
fn recolor_tints_only_the_named_slot() {
    let src = fixture(["mat_coat", "mat_trim"], true);
    let src_before = src.clone();
    let (baked, _table) = bake_with_options(&src, None, 16).unwrap();
    let (out, report) = recolor(&baked, &map_of(&[("mat_coat", [255, 0, 0])])).unwrap();
    assert_eq!(report.texels_changed["mat_coat"], 128);
    assert_eq!(report.texture_tinted, vec!["mat_coat".to_string()]);
    assert!(report.factor_tinted.is_empty());
    let before = decode_image(&baked, 0);
    let after = decode_image(&out, 0);
    for y in 0..16 {
        for x in 0..16 {
            let (b, a) = (before.get_pixel(x, y).0, after.get_pixel(x, y).0);
            if x < 8 {
                assert_eq!(a, [200, 0, 0, 255], "tinted texel ({x},{y})");
            } else {
                assert_eq!(a, b, "untouched texel ({x},{y}) must be byte-identical");
                assert_eq!(a, BASE);
            }
        }
    }
    // Non-destructive: the input bytes were not mutated.
    assert_eq!(src, src_before);
}

#[test]
fn recolor_without_texture_falls_back_to_factor() {
    let src = fixture(["mat_coat", "mat_trim"], false);
    let (baked, _table) = bake_with_options(&src, None, 16).unwrap();
    let (out, report) = recolor(&baked, &map_of(&[("mat_trim", [255, 0, 0])])).unwrap();
    assert_eq!(report.factor_tinted, vec!["mat_trim".to_string()]);
    assert!(report.texture_tinted.is_empty());
    let glb = Glb::parse(&out).unwrap();
    let factor = glb.json["materials"][1]["pbrMetallicRoughness"]["baseColorFactor"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(
        factor,
        vec![
            serde_json::json!(1.0),
            serde_json::json!(0.0),
            serde_json::json!(0.0),
            serde_json::json!(1.0)
        ]
    );
}

#[test]
fn explicit_assignment_api_names_slots() {
    // Materials not named mat_* derive no slots...
    let src = fixture(["coat", "trim"], true);
    assert!(matches!(bake(&src), Err(MatError::NoSlots)));
    // ...until the explicit assignment API names them.
    let assignments = vec![
        (0usize, "mat_coat".to_string()),
        (1usize, "mat_trim".to_string()),
    ];
    let (_baked, table) = bake_with_options(&src, Some(&assignments), 16).unwrap();
    assert_eq!(table.slots.len(), 2);
    // And a bad name fails closed.
    let bad = vec![(0usize, "coat".to_string())];
    assert!(matches!(
        bake_with_options(&src, Some(&bad), 16),
        Err(MatError::InvalidSlotName(_))
    ));
}

// ------------------------------------------------------- adversarial

#[test]
fn recolor_unknown_slot_fails_closed() {
    let src = fixture(["mat_coat", "mat_trim"], true);
    let (baked, _t) = bake_with_options(&src, None, 16).unwrap();
    assert!(matches!(
        recolor(&baked, &map_of(&[("mat_nope", [1, 2, 3])])),
        Err(MatError::UnknownSlot(_))
    ));
}

#[test]
fn recolor_without_bake_fails_closed() {
    let src = fixture(["mat_coat", "mat_trim"], true);
    assert!(matches!(
        recolor(&src, &map_of(&[("mat_coat", [1, 2, 3])])),
        Err(MatError::MissingSlotTable)
    ));
}

#[test]
fn mask_slot_mismatch_fails_closed() {
    let src = fixture(["mat_coat", "mat_trim"], true);
    let (baked, _t) = bake_with_options(&src, None, 16).unwrap();
    // Tamper: drop mat_trim from the slot table while the mask still
    // carries its ID colour.
    let mut glb = Glb::parse(&baked).unwrap();
    glb.json["extras"]["lumen_matslots"]["slots"]
        .as_array_mut()
        .unwrap()
        .retain(|s| s["name"] != "mat_trim");
    let tampered = glb.serialize().unwrap();
    assert!(matches!(
        recolor(&tampered, &map_of(&[("mat_coat", [9, 9, 9])])),
        Err(MatError::MaskSlotMismatch(_))
    ));
}

#[test]
fn truncated_and_garbage_glb_fail_closed() {
    let src = fixture(["mat_coat", "mat_trim"], true);
    let truncated = &src[..src.len() / 2];
    assert!(matches!(bake(truncated), Err(MatError::MalformedGlb(_))));
    assert!(matches!(
        recolor(truncated, &map_of(&[("mat_coat", [1, 1, 1])])),
        Err(MatError::MalformedGlb(_))
    ));
    assert!(matches!(bake(b"garbage"), Err(MatError::MalformedGlb(_))));
}
