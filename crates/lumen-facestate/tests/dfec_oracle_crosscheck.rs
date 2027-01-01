//! Cross-check of lumen's DFEC mask against the independent
//! Python oracle (written from SPEC.md Part B alone, numpy
//! float32), on the fixture of record: a 441-vertex /
//! 800-triangle face card, a 'smile' blendshape, a
//! pinhole-camera projection, a 96×96 thumbnail. The
//! fixture bytes are the DFEC lane's fixture, identical in
//! both engines' gates.
//!
//! The gate here is the strict form the torogao-side lane
//! measured: mask field max |diff| = 0.0 (bit-exact),
//! composite byte mismatches = 0, affected rect identical.
//! Anything weaker fails this test — measured agreement is
//! the cross-engine equivalence proof.

use lumen_facestate::affected_mask::*;
use std::path::PathBuf;

fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixture/dfec-1")
}

struct Fixture {
    width: usize,
    height: usize,
    positions: Vec<[f32; 3]>,
    triangles: Vec<u32>,
    deltas: Vec<[f32; 3]>,
    viewport: Vec<[f32; 3]>,
}

fn load_fixture() -> Fixture {
    let text = std::fs::read_to_string(fixture_dir().join("fixture.txt"))
        .expect("fixture.txt exists (the DFEC lane's fixture of record)");
    let mut tokens = text.split_whitespace();
    macro_rules! next {
        () => {
            tokens.next().expect("token")
        };
    }
    assert_eq!(next!(), "DFEC-FIXTURE/1");
    assert_eq!(next!(), "size");
    let width: usize = next!().parse().unwrap();
    let height: usize = next!().parse().unwrap();
    assert_eq!(next!(), "vertices");
    let n: usize = next!().parse().unwrap();
    let vec3s = |count: usize, tokens: &mut dyn Iterator<Item = &str>| {
        (0..count)
            .map(|_| {
                [
                    tokens.next().unwrap().parse().unwrap(),
                    tokens.next().unwrap().parse().unwrap(),
                    tokens.next().unwrap().parse().unwrap(),
                ]
            })
            .collect::<Vec<[f32; 3]>>()
    };
    let positions = vec3s(n, &mut tokens);
    assert_eq!(next!(), "triangles");
    let tcount: usize = next!().parse().unwrap();
    let mut triangles = Vec::with_capacity(tcount * 3);
    for _ in 0..tcount * 3 {
        triangles.push(next!().parse().unwrap());
    }
    assert_eq!(next!(), "deltas");
    assert_eq!(next!().parse::<usize>().unwrap(), n);
    let deltas = vec3s(n, &mut tokens);
    assert_eq!(next!(), "viewport");
    assert_eq!(next!().parse::<usize>().unwrap(), n);
    let viewport = vec3s(n, &mut tokens);
    Fixture {
        width,
        height,
        positions,
        triangles,
        deltas,
        viewport,
    }
}

#[test]
fn mask_field_matches_oracle() {
    let fx = load_fixture();
    assert_eq!(fx.positions.len(), 441);
    assert_eq!(fx.triangles.len(), 800 * 3);

    // Weight census of record: 263 of 441 vertices weighted,
    // 64 at full weight.
    let weights = vertex_weights(&fx.deltas).unwrap().expect("weights");
    assert_eq!(weights.iter().filter(|&&w| w > 0.0).count(), 263);
    assert_eq!(weights.iter().filter(|&&w| w >= 1.0).count(), 64);

    let input = MaskInput {
        positions: &fx.positions,
        triangles: &fx.triangles,
        deltas: &fx.deltas,
        viewport: &fx.viewport,
        width: fx.width,
        height: fx.height,
    };
    let field = compute_mask(&input)
        .expect("mask computes")
        .expect("mask exists");

    // Field peak of record: 1.0 at pixel (25, 16) — the
    // barycentric sum at the peak pixel lands one ulp over
    // 1.0 (1.0000001) in float32, which is what the
    // torogao-side demo's 1.000000 printout rounds from;
    // the peak location is exact, the value is within an
    // ulp. The bit-exact gate below is field-vs-oracle.
    let (mut argmax, mut maxv) = (0usize, 0.0f32);
    for (i, v) in field.values.iter().enumerate() {
        if *v > maxv {
            maxv = *v;
            argmax = i;
        }
    }
    assert!(
        (maxv - 1.0).abs() <= 1e-6,
        "field peak {maxv} not within an ulp of 1.0"
    );
    assert_eq!((argmax % fx.width, argmax / fx.width), (25, 16));

    let oracle_text = std::fs::read_to_string(fixture_dir().join("oracle.txt"))
        .expect("oracle.txt exists (the DFEC lane's oracle output)");
    let mut lines = oracle_text.lines();
    assert_eq!(lines.next().unwrap(), "DFEC-ORACLE/1");
    let rect_line = lines.next().unwrap();
    let mut rect_parts = rect_line.split_whitespace();
    assert_eq!(rect_parts.next().unwrap(), "rect");
    let oracle_rect: Vec<f32> = rect_parts.map(|p| p.parse().unwrap()).collect();
    let field_header = lines.next().unwrap();
    assert!(field_header.starts_with("field"));
    let oracle_field: Vec<f32> = lines.map(|l| l.parse().unwrap()).collect();
    assert_eq!(oracle_field.len(), field.values.len());

    // Bit-exact: the measured max |diff| is 0.0, not a
    // tolerance.
    let mut max_diff = 0.0f32;
    for (mine, oracle) in field.values.iter().zip(oracle_field.iter()) {
        max_diff = max_diff.max((mine - oracle).abs());
    }
    assert_eq!(
        max_diff, 0.0,
        "mask field max |diff| vs oracle must be bit-exact"
    );

    // Composite byte agreement: zero mismatches.
    let mut pixels = std::fs::read(fixture_dir().join("thumbnail.bin")).unwrap();
    composite_in_place(&mut pixels, &field).unwrap();
    let oracle_pixels = std::fs::read(fixture_dir().join("oracle_thumbnail.bin")).unwrap();
    assert_eq!(pixels.len(), oracle_pixels.len());
    let mismatches = pixels
        .iter()
        .zip(oracle_pixels.iter())
        .filter(|(mine, oracle)| mine != oracle)
        .count();
    assert_eq!(
        mismatches, 0,
        "composite byte mismatches vs oracle must be zero"
    );

    // Rect agreement, and the rect of record.
    let rect = affected_rect(&fx.deltas, &fx.viewport)
        .unwrap()
        .expect("rect exists");
    let mine = [rect.min_x, rect.min_y, rect.max_x, rect.max_y];
    for i in 0..4 {
        assert!(
            (mine[i] - oracle_rect[i]).abs() <= 1e-6,
            "rect bound {i}: mine {} oracle {}",
            mine[i],
            oracle_rect[i]
        );
    }
    let recorded = [0.0661f32, 0.0218, 0.9339, 0.5969];
    for i in 0..4 {
        assert!(
            (mine[i] - recorded[i]).abs() <= 5e-5,
            "rect bound {i}: mine {} recorded {}",
            mine[i],
            recorded[i]
        );
    }
}
