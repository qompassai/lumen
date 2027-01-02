//! Battery for the layering surface: format mirrors, format
//! round-trips, and the layering rule's invariants. Every
//! expectation is stated in the test; the mirrors are checked
//! against hand-computed values, not against the Python they
//! mirror (the corpus proof cross-checks the two implementations
//! on real data).

use std::io::Write;

use clip_layering::layer::{layer_clip, sha256_hex};
use clip_layering::npz::{
    NpyArray, parse_npy, read_store, write_npy_f64, write_npy_u8, write_store,
};
use clip_layering::params::{Params, parse_params};
use clip_layering::series::{build_series, eval_scalar, parse_meta, percentile, sample_quat};
use motion_scene_core::secondary::{DepthCurve, SolverBlock};

fn test_params() -> Params {
    Params {
        nodes: 8,
        node_radius: 0.02,
        surface_thickness: 0.005,
        substeps: 4,
        constraint_iterations: 8,
        solver: SolverBlock {
            omega: DepthCurve::Constant(10.0),
            zeta: DepthCurve::Constant(0.38),
            gravity: [0.0, -49.03325, 0.0],
            wind: None,
            distance_weight: 0.5,
            bending_weight: 0.5,
            friction: 0.0,
            motion_max_distance: None,
            angle_restoration: Some(DepthCurve::Keys(vec![(0.0, 1.0), (1.0, 0.2045)])),
            angle_limit: None,
        },
        sha256: "test".into(),
    }
}

/// A synthetic census store: one principal scalar channel (a
/// smooth oscillation), one quaternion channel, one sub-threshold
/// scalar channel.
fn synthetic_store() -> Vec<u8> {
    let meta = serde_json::json!({
        "name": "synthetic",
        "sample_rate": 60.0,
        "n_channels": 3,
        "channels": [
            {"key": "ch0000", "name": "float|Arm|angle", "kind": "float", "n_keys": 5},
            {"key": "ch0001", "name": "quat|Arm|", "kind": "quat", "n_keys": 2},
            {"key": "ch0002", "name": "float|Arm|tiny", "kind": "float", "n_keys": 2},
        ],
    });
    let big: Vec<f64> = [
        [0.0, 0.0, 0.0, 0.0],
        [0.5, 1.0, 0.0, 0.0],
        [1.0, 0.0, 0.0, 0.0],
        [1.5, -1.0, 0.0, 0.0],
        [2.0, 0.0, 0.0, 0.0],
    ]
    .iter()
    .flatten()
    .copied()
    .collect();
    let quat: Vec<f64> = [
        [0.0, 0.0, 0.0, 0.0, 1.0],
        [2.0, 0.0, 0.2588190451, 0.0, 0.9659258263],
    ]
    .iter()
    .flatten()
    .copied()
    .collect();
    let tiny: Vec<f64> = [[0.0, 0.0, 0.0, 0.0], [2.0, 0.001, 0.0, 0.0]]
        .iter()
        .flatten()
        .copied()
        .collect();
    write_store(&[
        ("ch0000.npy".into(), write_npy_f64((5, 4), &big)),
        ("ch0001.npy".into(), write_npy_f64((2, 5), &quat)),
        ("ch0002.npy".into(), write_npy_f64((2, 4), &tiny)),
        (
            "_meta.npy".into(),
            write_npy_u8(meta.to_string().as_bytes()),
        ),
    ])
}

#[test]
fn npz_round_trip_and_deterministic_writer() {
    let bytes = synthetic_store();
    let store = read_store(&bytes).expect("synthetic store reads");
    assert_eq!(store.members.len(), 4);
    match &store.get("ch0000.npy").unwrap().array {
        NpyArray::F64 { shape, data } => {
            assert_eq!(*shape, (5, 4));
            assert_eq!(data.len(), 20);
            assert_eq!(data[4], 0.5); // second key's time
        }
        _ => panic!("ch0000 is not f64"),
    }
    // The writer is a pure function of the member list.
    let members: Vec<(String, Vec<u8>)> = store
        .members
        .iter()
        .map(|m| (m.name.clone(), m.raw_npy.clone()))
        .collect();
    assert_eq!(write_store(&members), bytes);
}

#[test]
fn npz_reads_deflated_members() {
    // numpy's savez_compressed writes deflate members; build one
    // by hand and read it back.
    let payload = write_npy_f64((1, 4), &[0.0, 1.0, 0.0, 0.0]);
    let mut enc = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    enc.write_all(&payload).unwrap();
    let compressed = enc.finish().unwrap();
    let mut crc = flate2::Crc::new();
    crc.update(&payload);
    let crc = crc.sum();
    let name = b"ch0000.npy";
    let mut zip = Vec::new();
    zip.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
    zip.extend_from_slice(&20u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&8u16.to_le_bytes()); // deflate
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0x21u16.to_le_bytes());
    zip.extend_from_slice(&crc.to_le_bytes());
    zip.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
    zip.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    zip.extend_from_slice(&(name.len() as u16).to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(name);
    zip.extend_from_slice(&compressed);
    let cd_at = zip.len() as u32;
    zip.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
    zip.extend_from_slice(&20u16.to_le_bytes());
    zip.extend_from_slice(&20u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&8u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0x21u16.to_le_bytes());
    zip.extend_from_slice(&crc.to_le_bytes());
    zip.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
    zip.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    zip.extend_from_slice(&(name.len() as u16).to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0u32.to_le_bytes());
    zip.extend_from_slice(&0u32.to_le_bytes());
    zip.extend_from_slice(name);
    let cd_len = zip.len() as u32 - cd_at;
    zip.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());
    zip.extend_from_slice(&1u16.to_le_bytes());
    zip.extend_from_slice(&1u16.to_le_bytes());
    zip.extend_from_slice(&cd_len.to_le_bytes());
    zip.extend_from_slice(&cd_at.to_le_bytes());
    zip.extend_from_slice(&0u16.to_le_bytes());

    let store = read_store(&zip).expect("deflated store reads");
    match &store.get("ch0000.npy").unwrap().array {
        NpyArray::F64 { data, .. } => assert_eq!(data, &vec![0.0, 1.0, 0.0, 0.0]),
        _ => panic!("ch0000 is not f64"),
    }
}

#[test]
fn eval_scalar_mirror_hand_values() {
    // Zero tangents: Hermite midpoint of (0,0)->(1,1) is 0.5.
    let keys = [[0.0, 0.0, 0.0, 0.0], [1.0, 1.0, 0.0, 0.0]];
    let out = eval_scalar(&keys, &[0.5]);
    assert!((out[0] - 0.5).abs() < 1e-15);
    // Stepped out-slope (|slope| >= 1e17): the segment holds v0.
    let keys = [[0.0, 2.0, 0.0, 1e17], [1.0, 5.0, 0.0, 0.0]];
    let out = eval_scalar(&keys, &[0.25, 0.99]);
    assert_eq!(out, vec![2.0, 2.0]);
    // Outside the key range the end values hold.
    let keys = [[1.0, 3.0, 0.0, 0.0], [2.0, 4.0, 0.0, 0.0]];
    let out = eval_scalar(&keys, &[0.0, 3.0]);
    assert_eq!(out, vec![3.0, 4.0]);
}

#[test]
fn sample_quat_mirror_hand_values() {
    // A key and its negation are the same rotation: nlerp with
    // sign alignment holds identity throughout.
    let keys = [[0.0, 0.0, 0.0, 0.0, 1.0], [1.0, 0.0, 0.0, 0.0, -1.0]];
    let out = sample_quat(&keys, &[0.5]);
    assert!((out[0][3] - 1.0).abs() < 1e-12, "w stays 1: {:?}", out[0]);
}

#[test]
fn percentile_mirror_hand_value() {
    let vals: Vec<f64> = (1..=20).map(f64::from).collect();
    // rank = 0.95 * 19 = 18.05 -> 19 + 0.05 * (20 - 19).
    assert!((percentile(&vals, 95.0) - 19.05).abs() < 1e-12);
}

#[test]
fn layering_end_to_end_invariants() {
    let input = synthetic_store();
    let params = test_params();
    let outcome = layer_clip(&input, &params, &sha256_hex(&input)).expect("synthetic clip layers");
    assert!(!outcome.passthrough);
    assert_eq!(
        outcome.layered_channels,
        vec!["float|Arm|angle".to_string()]
    );

    let in_store = read_store(&input).unwrap();
    let out_store = read_store(&outcome.bytes).unwrap();
    // Untouched members are byte-identical payloads.
    for name in ["ch0001.npy", "ch0002.npy"] {
        assert_eq!(
            in_store.get(name).unwrap().raw_npy,
            out_store.get(name).unwrap().raw_npy,
            "{name} must pass through byte-for-byte"
        );
    }
    // The layered artefact still parses under the instrument's
    // construction, starts exactly at the source's first value,
    // and its motion was actually re-performed.
    let meta = parse_meta(&out_store).unwrap();
    let (_, _, _, series) = build_series(&out_store, &meta).unwrap();
    let layered = series.iter().find(|s| s.name == "float|Arm|angle").unwrap();
    assert_eq!(layered.values[0], 0.0);
    let in_meta = parse_meta(&in_store).unwrap();
    let (_, _, _, in_series) = build_series(&in_store, &in_meta).unwrap();
    let raw = in_series
        .iter()
        .find(|s| s.name == "float|Arm|angle")
        .unwrap();
    let max_delta = layered
        .values
        .iter()
        .zip(raw.values.iter())
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f64, f64::max);
    assert!(
        max_delta > 1e-3,
        "layered motion must differ from raw (max delta {max_delta})"
    );
    // Provenance is stamped.
    let prov = &meta.document["layering"];
    assert_eq!(prov["surface"], "clip-layering/1");
    assert_eq!(prov["layered_channels"][0], "float|Arm|angle");
    // Determinism: the same (input, params) yields the same bytes.
    let again = layer_clip(&input, &params, &sha256_hex(&input)).unwrap();
    assert_eq!(again.bytes, outcome.bytes);
}

#[test]
fn passthrough_when_nothing_is_layerable() {
    // A quat-only clip: no scalar channel exists to layer.
    let meta = serde_json::json!({
        "name": "quat-only",
        "sample_rate": 60.0,
        "n_channels": 1,
        "channels": [
            {"key": "ch0000", "name": "quat|Arm|", "kind": "quat", "n_keys": 2},
        ],
    });
    let quat: Vec<f64> = [[0.0, 0.0, 0.0, 0.0, 1.0], [1.0, 0.0, 0.0, 0.0, 1.0]]
        .iter()
        .flatten()
        .copied()
        .collect();
    let input = write_store(&[
        ("ch0000.npy".into(), write_npy_f64((2, 5), &quat)),
        (
            "_meta.npy".into(),
            write_npy_u8(meta.to_string().as_bytes()),
        ),
    ]);
    let outcome = layer_clip(&input, &test_params(), &sha256_hex(&input)).unwrap();
    assert!(outcome.passthrough);
    assert_eq!(outcome.bytes, input);
}

#[test]
fn refusals_are_named_not_panics() {
    let e = layer_clip(b"this is not a zip", &test_params(), "x").unwrap_err();
    assert_eq!(e.code, "TG-LAYER-NPZ");
    let e = parse_params(b"{\"format\": \"other/9\"}").unwrap_err();
    assert_eq!(e.code, "TG-LAYER-PARAMS");
    // An npy of an unsupported descr refuses by name.
    let mut raw = b"\x93NUMPY".to_vec();
    raw.extend_from_slice(&[1, 0]);
    let dict = "{'descr': '<f4', 'fortran_order': False, 'shape': (1, 1), }";
    let mut header = dict.as_bytes().to_vec();
    let total = 10 + header.len() + 1;
    header.resize(header.len() + (64 - (total % 64)) % 64, b' ');
    header.push(b'\n');
    raw.extend_from_slice(&(header.len() as u16).to_le_bytes());
    raw.extend_from_slice(&header);
    raw.extend_from_slice(&[0, 0, 0, 0]);
    let e = parse_npy(&raw).unwrap_err();
    assert_eq!(e.code, "TG-LAYER-NPZ");
}

#[test]
fn params_json_round_trip() {
    let doc = serde_json::json!({
        "format": "clip-layering-params/1",
        "chain": {"nodes": 8, "node_radius": 0.02, "surface_thickness": 0.005,
                  "substeps": 4, "constraint_iterations": 8},
        "solver": {
            "omega": {"constant": 10.7615},
            "zeta": {"constant": 0.3786},
            "gravity": [0.0, -49.05, 0.0],
            "wind": null,
            "distance_weight": 0.25,
            "bending_weight": 0.5,
            "friction": 0.1,
            "motion_max_distance": null,
            "angle_restoration": {"keys": [[0.0, 1.0], [1.0, 0.2045]]},
            "angle_limit": null,
        },
    });
    let p = parse_params(doc.to_string().as_bytes()).unwrap();
    assert_eq!(p.nodes, 8);
    assert!((p.solver.omega.sample(0.5) - 10.7615).abs() < 1e-12);
    let rest = p.solver.angle_restoration.expect("restoration present");
    assert!((rest.sample(1.0) - 0.2045).abs() < 1e-12);
    assert_eq!(p.sha256.len(), 64);
}
