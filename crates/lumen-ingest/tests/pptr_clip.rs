//! PPtr sprite-swap decode controls (host-gap L3).
//!
//! Fixtures are SYNTHETIC documents built to the shape the
//! W12 lane verified on a real title's clips (51-frame dense
//! window @ 60 fps, one typeID-212 PPtr binding, 7 mapping
//! entries with a repeated tail sprite, streamed keys stepping
//! 0..6). No game artefact is a fixture; the real-artefact
//! gate runs on primo against the decrypted set of record and
//! is reported in the lane record, not in this tree.
//!
//! Positive controls ride along: a dense-float clip MUST
//! refuse by name as a different storage class, an unresolved
//! mapping MUST refuse, and a stream that does not end on its
//! tail sentinel MUST refuse as truncated.

use lumen_ingest::pptr_clip::decode_sprite_swap_clip;
use serde_json::{Value, json};

/// Encodes one streamed frame in the verified grammar:
/// [time bits][key count][per key: index, 0, 0, 0, value bits].
fn frame(time: f32, keys: &[(u32, f32)]) -> Vec<u32> {
    let mut out = vec![time.to_bits(), keys.len() as u32];
    for (index, value) in keys {
        out.extend([*index, 0, 0, 0, value.to_bits()]);
    }
    out
}

fn head_frame(keys: &[(u32, f32)]) -> Vec<u32> {
    // The head frame's time slot is the -FLT_MAX sentinel.
    let mut out = vec![0xFF7F_FFFF, keys.len() as u32];
    for (index, value) in keys {
        out.extend([*index, 0, 0, 0, value.to_bits()]);
    }
    out
}

fn tail_frame() -> Vec<u32> {
    vec![0x7F80_0000, 0]
}

/// The Idle-shaped synthetic control: same window, binding,
/// mapping count and key pattern as the verified control.
fn idle_shaped() -> Value {
    let mut data = head_frame(&[(0, 0.0)]);
    for (t, v) in [
        (0.13333334f32, 1.0f32),
        (0.25, 2.0),
        (0.41666666, 3.0),
        (0.56666666, 4.0),
        (0.7, 5.0),
        (0.8, 6.0),
    ] {
        data.extend(frame(t, &[(0, v)]));
    }
    data.extend(tail_frame());
    json!({
        "format": "unity-streamed-clip/1",
        "name": "Idle",
        "sample_rate": 60.0,
        "dense_clip": {"frame_count": 51, "curve_count": 0, "sample_rate": 60.0, "begin_time": 0.0},
        "streamed_clip": {"curve_count": 0, "discrete_curve_count": 1, "data": data},
        "bindings": [{"type_id": 212, "path": 1619415391, "attribute": 0, "is_pptr_curve": true}],
        "pptr_curve_mapping": [
            {"name": "sprite_idle_000"}, {"name": "sprite_idle_001"},
            {"name": "sprite_idle_002"}, {"name": "sprite_idle_003"},
            {"name": "sprite_idle_004"}, {"name": "sprite_idle_005"},
            {"name": "sprite_idle_005"}
        ]
    })
}

#[test]
fn idle_shaped_clip_reproduces_the_verified_structure() {
    let clip = decode_sprite_swap_clip(&idle_shaped()).expect("decode");
    // Window: 51-frame dense window @ 60 fps from begin 0.
    assert_eq!(clip.frame_count, 51);
    assert_eq!(clip.sample_rate, 60.0);
    assert_eq!(clip.begin_time, 0.0);
    // Binding: the one generic SpriteRenderer binding.
    assert_eq!(clip.binding.type_id, 212);
    assert_eq!(clip.binding.index, 0);
    // Mapping count: 7, repeats kept (the table is a sequence).
    assert_eq!(clip.sprite_table.len(), 7);
    // Keys: the head frame's key holds at begin_time; the rest
    // step in stream order through mappings 0..6.
    assert_eq!(clip.keys.len(), 7);
    assert_eq!(clip.keys[0].time, 0.0);
    assert_eq!(clip.keys[0].mapping_index, 0);
    assert_eq!(clip.keys[6].mapping_index, 6);
    assert_eq!(
        clip.sprite_sequence(),
        vec![
            "sprite_idle_000",
            "sprite_idle_001",
            "sprite_idle_002",
            "sprite_idle_003",
            "sprite_idle_004",
            "sprite_idle_005",
            "sprite_idle_005"
        ]
    );
}

#[test]
fn second_clip_decodes_with_its_sprite_sequence_in_order() {
    // A multi-binding clip: two float bindings share the
    // stream; the PPtr curve is binding 2, and only its keys
    // are the swap. Out-of-order mapping steps must come back
    // in stream order, not sorted.
    let mut data = head_frame(&[(0, 1.0), (1, 0.0), (2, 0.0)]);
    data.extend(frame(0.0, &[(0, 1.0), (1, 0.0)]));
    data.extend(frame(0.05, &[(2, 2.0)]));
    data.extend(frame(0.11666667, &[(2, 1.0)]));
    data.extend(frame(0.21666667, &[(2, 3.0)]));
    data.extend(tail_frame());
    let doc = json!({
        "format": "unity-streamed-clip/1",
        "name": "Damage",
        "sample_rate": 60.0,
        "dense_clip": {"frame_count": 86, "curve_count": 0, "sample_rate": 60.0, "begin_time": 0.0},
        "streamed_clip": {"curve_count": 2, "discrete_curve_count": 1, "data": data},
        "bindings": [
            {"type_id": 1, "path": 0, "attribute": 2086281974, "is_pptr_curve": false},
            {"type_id": 1, "path": 0, "attribute": 2086281974, "is_pptr_curve": false},
            {"type_id": 212, "path": 0, "attribute": 0, "is_pptr_curve": true}
        ],
        "pptr_curve_mapping": [
            {"name": "sprite_damage_000"}, {"name": "sprite_damage_001"},
            {"name": "sprite_damage_000"}, {"name": "sprite_damage_002"}
        ]
    });
    let clip = decode_sprite_swap_clip(&doc).expect("decode");
    assert_eq!(clip.binding.index, 2);
    // Key values are mapping indices (0, 2, 1, 3 in stream
    // order); names resolve through the table, whose entry 2
    // repeats sprite_damage_000.
    assert_eq!(
        clip.sprite_sequence(),
        vec![
            "sprite_damage_000",
            "sprite_damage_000",
            "sprite_damage_001",
            "sprite_damage_002"
        ]
    );
    let times: Vec<f32> = clip.keys.iter().map(|k| k.time).collect();
    assert_eq!(times, vec![0.0, 0.05, 0.11666667, 0.21666667]);
}

#[test]
fn dense_float_clip_refuses_by_name_as_a_different_storage_class() {
    let mut doc = idle_shaped();
    doc["dense_clip"]["curve_count"] = json!(2);
    doc["dense_clip"]["frame_count"] = json!(51);
    let err = decode_sprite_swap_clip(&doc).unwrap_err();
    assert_eq!(err.code(), "dense_float_storage");
}

#[test]
fn unresolved_mapping_and_truncated_stream_refuse_by_name() {
    let mut doc = idle_shaped();
    doc["pptr_curve_mapping"][3] = json!({"name": null});
    let err = decode_sprite_swap_clip(&doc).unwrap_err();
    assert_eq!(err.code(), "unresolved_pptr_mapping");

    let mut doc = idle_shaped();
    let data = doc["streamed_clip"]["data"].as_array().unwrap().clone();
    doc["streamed_clip"]["data"] = Value::Array(data[..data.len() - 2].to_vec());
    let err = decode_sprite_swap_clip(&doc).unwrap_err();
    assert_eq!(err.code(), "truncated_streamed_data");
}
