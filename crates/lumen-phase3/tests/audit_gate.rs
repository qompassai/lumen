//! Gate tests for the lumen Phase 3 static mesh audit:
//! coplanar-surface (Z-fighting) and floating-island
//! checks, under the planted-control discipline — a
//! known defect of each kind MUST be caught, and the
//! clean fixtures MUST NOT be flagged. A zero from the
//! audit is read only alongside these planted positives.

use lumen_phase3::audit::{AuditConfig, audit_mesh};
use lumen_phase3::mesh::MeshDoc;

fn doc(positions: Vec<[f32; 3]>, faces: Vec<Vec<u32>>) -> MeshDoc {
    let n = positions.len();
    MeshDoc::new(
        positions,
        faces,
        vec![[0.0, 0.0]; n],
        vec![0.0; n],
        vec![[0; 4]; n],
        vec![[0.0; 4]; n],
    )
    .expect("fixture document is valid")
}

/// A cube of side `s` with base corner at `o` (12 tris).
fn cube(o: [f32; 3], s: f32) -> (Vec<[f32; 3]>, Vec<Vec<u32>>) {
    let corners = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 0.0, 1.0],
        [0.0, 0.0, 1.0],
        [0.0, 1.0, 0.0],
        [1.0, 1.0, 0.0],
        [1.0, 1.0, 1.0],
        [0.0, 1.0, 1.0],
    ];
    let positions: Vec<[f32; 3]> = corners
        .iter()
        .map(|p| [o[0] + p[0] * s, o[1] + p[1] * s, o[2] + p[2] * s])
        .collect();
    let faces: Vec<Vec<u32>> = [
        [0, 1, 2],
        [0, 2, 3],
        [4, 6, 5],
        [4, 7, 6],
        [0, 4, 5],
        [0, 5, 1],
        [3, 2, 6],
        [3, 6, 7],
        [0, 3, 7],
        [0, 7, 4],
        [1, 5, 6],
        [1, 6, 2],
    ]
    .iter()
    .map(|f| f.to_vec())
    .collect();
    (positions, faces)
}

fn merge(
    base: (Vec<[f32; 3]>, Vec<Vec<u32>>),
    other: (Vec<[f32; 3]>, Vec<Vec<u32>>),
) -> (Vec<[f32; 3]>, Vec<Vec<u32>>) {
    let (mut pos, mut faces) = base;
    let off = pos.len() as u32;
    pos.extend(other.0);
    faces.extend(
        other
            .1
            .into_iter()
            .map(|f| f.into_iter().map(|i| i + off).collect::<Vec<u32>>()),
    );
    (pos, faces)
}

/// Flat quad at height `h` over [0.25, 0.75]^2 in XZ,
/// overlapping the unit cube's top-face interior.
fn patch(h: f32) -> (Vec<[f32; 3]>, Vec<Vec<u32>>) {
    (
        vec![
            [0.25, h, 0.25],
            [0.75, h, 0.25],
            [0.75, h, 0.75],
            [0.25, h, 0.75],
        ],
        vec![vec![0, 1, 2], vec![0, 2, 3]],
    )
}

#[test]
fn clean_cube_is_clean() {
    let (p, f) = cube([0.0, 0.0, 0.0], 1.0);
    let audit = audit_mesh(&doc(p, f), &AuditConfig::default()).expect("audit runs");
    assert!(audit.is_clean(), "clean cube flagged: {audit:?}");
}

#[test]
fn clean_flat_ground_is_clean() {
    // Coplanar neighbours sharing an edge only — the
    // everyday flat surface; must not flag.
    let positions = vec![
        [0.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [2.0, 0.0, 2.0],
        [0.0, 0.0, 2.0],
    ];
    let faces = vec![vec![0, 1, 2], vec![0, 2, 3]];
    let audit = audit_mesh(&doc(positions, faces), &AuditConfig::default()).expect("audit runs");
    assert!(audit.is_clean(), "flat ground flagged: {audit:?}");
}

#[test]
fn planted_coplanar_patch_is_caught() {
    let (p, f) = merge(cube([0.0, 0.0, 0.0], 1.0), patch(1.0));
    let planted = f.len() - 2;
    let audit = audit_mesh(&doc(p, f), &AuditConfig::default()).expect("audit runs");
    assert!(
        audit
            .coplanar_pairs
            .iter()
            .any(|pair| pair.face_a == planted || pair.face_b == planted),
        "planted coplanar patch not caught: {audit:?}"
    );
}

#[test]
fn planted_near_coplanar_patch_is_caught() {
    let (p, f) = merge(cube([0.0, 0.0, 0.0], 1.0), patch(1.0 + 5.0e-5));
    let audit = audit_mesh(&doc(p, f), &AuditConfig::default()).expect("audit runs");
    assert!(
        !audit.coplanar_pairs.is_empty(),
        "near-coplanar patch not caught: {audit:?}"
    );
}

#[test]
fn separated_patch_is_not_flagged() {
    let (p, f) = merge(cube([0.0, 0.0, 0.0], 1.0), patch(1.01));
    let audit = audit_mesh(&doc(p, f), &AuditConfig::default()).expect("audit runs");
    assert!(
        audit.coplanar_pairs.is_empty(),
        "separated patch flagged: {audit:?}"
    );
}

#[test]
fn planted_floating_island_is_caught() {
    let (p, f) = merge(cube([0.0, 0.0, 0.0], 1.0), cube([2.0, 3.0, 2.0], 0.2));
    let audit = audit_mesh(&doc(p, f), &AuditConfig::default()).expect("audit runs");
    assert_eq!(audit.floating_islands.len(), 1, "{audit:?}");
    let island = &audit.floating_islands[0];
    assert_eq!(island.face_count, 12);
    assert_eq!(island.vertex_count, 8);
    assert!((island.min_y - 3.0).abs() < 1.0e-6);
    assert!(audit.coplanar_pairs.is_empty(), "{audit:?}");
}

#[test]
fn grounded_second_body_is_not_an_island() {
    let (p, f) = merge(cube([0.0, 0.0, 0.0], 1.0), cube([2.0, 0.0, 0.0], 0.5));
    let audit = audit_mesh(&doc(p, f), &AuditConfig::default()).expect("audit runs");
    assert!(audit.is_clean(), "grounded body flagged: {audit:?}");
}

#[test]
fn audit_is_deterministic() {
    let (p, f) = merge(
        merge(cube([0.0, 0.0, 0.0], 1.0), patch(1.0)),
        cube([2.0, 3.0, 2.0], 0.2),
    );
    let d = doc(p, f);
    let a = audit_mesh(&d, &AuditConfig::default()).expect("audit runs");
    let b = audit_mesh(&d, &AuditConfig::default()).expect("audit runs");
    assert_eq!(a, b);
    assert!(!a.coplanar_pairs.is_empty() && !a.floating_islands.is_empty());
}
