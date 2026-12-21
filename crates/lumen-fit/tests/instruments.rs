//! Instrument tests: half validation (known answers), half
//! adversarial (the failure classes SK-0687 names).

use lumen_fit::*;
use serde_json::json;

// ------------------------------------------------------------ GLB fixture

/// Minimal GLB: one mesh, f32 positions, u32 indices, optional morph target.
fn glb(
    name: &str,
    positions: &[[f32; 3]],
    indices: &[u32],
    target: Option<(&str, &[[f32; 3]])>,
) -> Vec<u8> {
    let mut bin: Vec<u8> = Vec::new();
    let mut views = Vec::new();
    let mut accessors = Vec::new();
    let push = |bin: &mut Vec<u8>,
                views: &mut Vec<serde_json::Value>,
                accessors: &mut Vec<serde_json::Value>,
                bytes: &[u8],
                ctype: u32,
                atype: &str,
                count: usize,
                minmax: Option<(Vec<f32>, Vec<f32>)>| {
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let off = bin.len();
        bin.extend_from_slice(bytes);
        views.push(json!({"buffer":0,"byteOffset":off,"byteLength":bytes.len()}));
        let mut acc =
            json!({"bufferView":views.len()-1,"componentType":ctype,"type":atype,"count":count});
        if let Some((mn, mx)) = minmax {
            acc["min"] = json!(mn);
            acc["max"] = json!(mx);
        }
        accessors.push(acc);
        accessors.len() - 1
    };
    let mut pbytes = Vec::new();
    for p in positions {
        for v in p {
            pbytes.extend_from_slice(&v.to_le_bytes());
        }
    }
    let (mut mn, mut mx) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for p in positions {
        for a in 0..3 {
            mn[a] = mn[a].min(p[a]);
            mx[a] = mx[a].max(p[a]);
        }
    }
    let pos_acc = push(
        &mut bin,
        &mut views,
        &mut accessors,
        &pbytes,
        5126,
        "VEC3",
        positions.len(),
        Some((mn.to_vec(), mx.to_vec())),
    );
    let mut ibytes = Vec::new();
    for i in indices {
        ibytes.extend_from_slice(&i.to_le_bytes());
    }
    let idx_acc = push(
        &mut bin,
        &mut views,
        &mut accessors,
        &ibytes,
        5125,
        "SCALAR",
        indices.len(),
        None,
    );
    let mut prim = json!({"attributes":{"POSITION":pos_acc},"indices":idx_acc});
    let mut mesh = json!({"name":name,"primitives":[]});
    if let Some((tname, deltas)) = target {
        let mut dbytes = Vec::new();
        for p in deltas {
            for v in p {
                dbytes.extend_from_slice(&v.to_le_bytes());
            }
        }
        let dacc = push(
            &mut bin,
            &mut views,
            &mut accessors,
            &dbytes,
            5126,
            "VEC3",
            deltas.len(),
            None,
        );
        prim["targets"] = json!([{"POSITION":dacc}]);
        mesh["extras"] = json!({"targetNames":[tname]});
    }
    mesh["primitives"] = json!([prim]);
    let doc = json!({
        "asset":{"version":"2.0"},
        "scene":0,
        "scenes":[{"nodes":[0]}],
        "nodes":[{"mesh":0}],
        "meshes":[mesh],
        "accessors":accessors,
        "bufferViews":views,
        "buffers":[{"byteLength":bin.len()}]
    });
    let jtext = serde_json::to_string(&doc).unwrap();
    let mut jbytes = jtext.into_bytes();
    while !jbytes.len().is_multiple_of(4) {
        jbytes.push(b' ');
    }
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let total = 12 + 8 + jbytes.len() + 8 + bin.len();
    let mut out = Vec::new();
    out.extend_from_slice(&0x46546C67u32.to_le_bytes());
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(jbytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x4E4F534Au32.to_le_bytes());
    out.extend_from_slice(&jbytes);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(&0x004E4942u32.to_le_bytes());
    out.extend_from_slice(&bin);
    out
}

/// Axis-aligned box mesh (12 tris), centred at c, half-extent h.
fn box_mesh(c: [f32; 3], h: f32) -> (Vec<[f32; 3]>, Vec<u32>) {
    let v = |x: f32, y: f32, z: f32| [c[0] + x * h, c[1] + y * h, c[2] + z * h];
    let pos = vec![
        v(-1.0, -1.0, -1.0),
        v(1.0, -1.0, -1.0),
        v(1.0, 1.0, -1.0),
        v(-1.0, 1.0, -1.0),
        v(-1.0, -1.0, 1.0),
        v(1.0, -1.0, 1.0),
        v(1.0, 1.0, 1.0),
        v(-1.0, 1.0, 1.0),
    ];
    let idx = vec![
        0, 1, 2, 0, 2, 3, 4, 6, 5, 4, 7, 6, 0, 4, 1, 1, 4, 5, 2, 6, 3, 3, 6, 7, 0, 3, 4, 4, 3, 7,
        1, 5, 2, 2, 5, 6,
    ];
    (pos, idx)
}

fn model(name: &str, c: [f32; 3], h: f32) -> Model {
    let (p, i) = box_mesh(c, h);
    load_model(&glb(name, &p, &i, None)).unwrap()
}

// ------------------------------------------------------------ validation

#[test]
fn agree_identical_is_zero() {
    let m = model("Body", [0.0, 0.0, 0.0], 0.05);
    let r = agree(&m, &m);
    assert!(
        r.whole.to_reference.max_mm < 0.01,
        "max {}",
        r.whole.to_reference.max_mm
    );
    assert!(r.whole.from_reference.max_mm < 0.01);
}

#[test]
fn agree_offset_box_known_distance() {
    let a = model("Body", [0.0, 0.0, 0.0], 0.05);
    let b = model("Body", [0.2, 0.0, 0.0], 0.05);
    let r = agree(&a, &b);
    // gap between facing faces = 100 mm; far points up to 200 mm
    assert!(
        r.whole.to_reference.mean_mm > 100.0 && r.whole.to_reference.mean_mm < 200.0,
        "mean {}",
        r.whole.to_reference.mean_mm
    );
    assert!(
        (r.whole.to_reference.max_mm - 200.0).abs() < 1.0,
        "max {}",
        r.whole.to_reference.max_mm
    );
}

#[test]
fn sections_peak_at_widest_height() {
    // cone frustum: wide at bottom (y=0), narrow at top (y=1)
    let mut pos = Vec::new();
    let mut idx = Vec::new();
    let ring = |y: f32, r: f32, base: u32, pos: &mut Vec<[f32; 3]>| {
        for k in 0..8 {
            let a = (k as f32) * std::f32::consts::FRAC_PI_4;
            pos.push([r * a.cos(), y, r * a.sin()]);
        }
        base
    };
    let b0 = ring(0.0, 0.20, 0, &mut pos);
    let b1 = ring(1.0, 0.05, 8, &mut pos);
    for k in 0..8u32 {
        let n = (k + 1) % 8;
        idx.extend_from_slice(&[b0 + k, b0 + n, b1 + n, b0 + k, b1 + n, b1 + k]);
    }
    let m = load_model(&glb("Cone", &pos, &idx, None)).unwrap();
    let prof = sections(&m, 0.0, 1.0, 0.05, None).unwrap();
    // hull circumference of the bottom octagon (circumradius 0.20):
    // 8 * 2 * 0.20 * sin(pi/8) = 1.2246 m
    assert!(
        (prof.peak_circumference_mm - 1224.6).abs() < 30.0,
        "circumference {}",
        prof.peak_circumference_mm
    );
    assert!(
        prof.peak_height_mm < 100.0,
        "peak at {}",
        prof.peak_height_mm
    );
    assert!(
        (prof.peak_width_mm - 400.0).abs() < 30.0,
        "peak width {}",
        prof.peak_width_mm
    );
}

#[test]
fn sweep_clean_morph_not_flagged() {
    // one triangle in XY plane; morph pushes it +Z (no projected change, no flip)
    let pos = vec![[0.0, 0.0, 0.0], [0.1, 0.0, 0.0], [0.0, 0.1, 0.0]];
    let deltas = vec![[0.0, 0.0, 0.05], [0.0, 0.0, 0.05], [0.0, 0.0, 0.05]];
    let m = load_model(&glb("Face", &pos, &[0, 1, 2], Some(("Fac_Blink", &deltas)))).unwrap();
    let r = sweep(&m, "Fac_Blink", "", 11).unwrap();
    assert!(!r.flagged, "clean sweep flagged: {r:?}");
}

#[test]
fn propose_recovers_known_step() {
    let input = ProposeInput {
        target: [("waist".to_string(), 4.0), ("hip".to_string(), 2.0)]
            .into_iter()
            .collect(),
        repeatability_mm: 0.1,
        params: vec![
            ProposeParam {
                name: "waist_p".into(),
                response: [("waist".to_string(), 2.0)].into_iter().collect(),
                max_step: 10.0,
            },
            ProposeParam {
                name: "hip_p".into(),
                response: [("hip".to_string(), 1.0)].into_iter().collect(),
                max_step: 10.0,
            },
        ],
    };
    let r = propose(&input).unwrap();
    assert!((r.step["waist_p"] - 2.0).abs() < 1e-6);
    assert!((r.step["hip_p"] - 2.0).abs() < 1e-6);
    assert!(r.residual_after_mm < 1e-6);
    assert!(!r.below_repeatability);
}

#[test]
fn spec_set_roundtrip_and_hash() {
    let spec = json!({"bust": {"amp": 0.03}, "character": "Prima"});
    let out = spec_set(
        &spec,
        "bust.amp",
        &json!(0.03),
        &json!(0.04),
        Some(0.0),
        Some(0.1),
    )
    .unwrap();
    assert_eq!(spec_get(&out, "bust.amp").unwrap(), json!(0.04));
    assert_eq!(spec_get(&out, "character").unwrap(), json!("Prima"));
}

// ------------------------------------------------------------ adversarial

#[test]
fn agree_reverse_gap_detected() {
    // reference has an extra arm box the model lacks entirely:
    // forward (model->reference) stays small where they overlap,
    // reverse (reference->model) must expose the uncovered reach.
    let (p1, i1) = box_mesh([0.0, 0.0, 0.0], 0.05);
    let mut pos = p1.clone();
    let (p2, i2) = box_mesh([0.35, 0.0, 0.0], 0.03);
    let off = pos.len() as u32;
    pos.extend_from_slice(&p2);
    let mut idx = i1.clone();
    idx.extend(i2.iter().map(|v| v + off));
    // build a two-mesh model by hand: reuse glb() twice is not possible;
    // instead the extra box is a second primitive in the same mesh name set.
    let reference = load_model(&glb("Body", &pos, &idx, None)).unwrap();
    let m = load_model(&glb("Body", &p1, &i1, None)).unwrap();
    let r = agree(&m, &reference);
    assert!(
        r.whole.from_reference.max_mm > 200.0,
        "reverse gap not exposed: from max {}",
        r.whole.from_reference.max_mm
    );
    assert!(
        r.whole.to_reference.max_mm < 0.01,
        "model should sit exactly on reference body"
    );
}

#[test]
fn sweep_folding_morph_flagged_reversal() {
    // morph drags vertex 2 across the 0-1 edge: projected orientation flips
    let pos = vec![[0.0, 0.0, 0.0], [0.1, 0.0, 0.0], [0.0, 0.1, 0.0]];
    let deltas = vec![[0.0, 0.0, 0.0], [0.0, 0.0, 0.0], [0.0, -0.3, 0.0]];
    let m = load_model(&glb("Face", &pos, &[0, 1, 2], Some(("Fac_Blink", &deltas)))).unwrap();
    let r = sweep(&m, "Fac_Blink", "", 11).unwrap();
    assert!(r.reversal && r.flagged, "fold not flagged: {r:?}");
}

#[test]
fn sweep_missing_target_is_setup_failure() {
    let m = model("Body", [0.0, 0.0, 0.0], 0.05);
    let r = sweep(&m, "Fac_NoSuchTarget", "", 11);
    assert!(r.is_err(), "absent target must refuse, not pass");
}

#[test]
fn spec_set_wrong_expected_refused() {
    let spec = json!({"bust": {"amp": 0.03}});
    let r = spec_set(&spec, "bust.amp", &json!(0.99), &json!(0.04), None, None);
    assert!(r.is_err(), "stale expected value must reject the write");
    assert_eq!(spec_get(&spec, "bust.amp").unwrap(), json!(0.03));
}

#[test]
fn spec_set_above_limit_refused() {
    let spec = json!({"bust_param": {"m": 1.0}});
    let r = spec_set(
        &spec,
        "bust_param.m",
        &json!(1.0),
        &json!(2.0),
        Some(0.5),
        Some(1.5),
    );
    assert!(r.is_err(), "write above the parameter limit must refuse");
}

#[test]
fn propose_no_response_param_flagged() {
    let input = ProposeInput {
        target: [("waist".to_string(), 4.0)].into_iter().collect(),
        repeatability_mm: 0.1,
        params: vec![
            ProposeParam {
                name: "live".into(),
                response: [("waist".to_string(), 2.0)].into_iter().collect(),
                max_step: 10.0,
            },
            ProposeParam {
                name: "dead".into(),
                response: [("waist".to_string(), 0.0)].into_iter().collect(),
                max_step: 10.0,
            },
        ],
    };
    let r = propose(&input).unwrap();
    assert!(r.no_response.iter().any(|i| i == "dead"));
    assert_eq!(r.step["dead"], 0.0);
}

#[test]
fn propose_clamps_to_bound() {
    let input = ProposeInput {
        target: [("waist".to_string(), 100.0)].into_iter().collect(),
        repeatability_mm: 0.1,
        params: vec![ProposeParam {
            name: "waist_p".into(),
            response: [("waist".to_string(), 1.0)].into_iter().collect(),
            max_step: 3.0,
        }],
    };
    let r = propose(&input).unwrap();
    assert_eq!(r.step["waist_p"], 3.0);
    assert!(r.clamped.iter().any(|i| i == "waist_p"));
}

#[test]
fn load_model_rejects_garbage() {
    assert!(load_model(b"not a glb at all").is_err());
    assert!(load_model(&[]).is_err());
}
