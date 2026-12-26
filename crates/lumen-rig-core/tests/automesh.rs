//! Property tests for the alpha-grid auto-mesher and the
//! image-space deformers (crate `automesh` module).
//!
//! The properties under test are the commission's proof
//! contract, stated as checks over synthetic alpha planes:
//! the vertex budget holds by construction (with bounded
//! coarsening), neither closed-form deformer can fold a mesh
//! (signed triangle area keeps its sign over the full
//! parameter ranges), deformation in image space survives
//! re-layout (placement applied afterwards, in any form, does
//! not change the image-space result), and the builder is
//! deterministic (same alpha in, identical mesh out).

use lumen_rig_core::Mesh;
use lumen_rig_core::automesh::{
    MAX_AUTO_VERTICES, PartClass, Placement, auto_mesh, ellipse_squash, place, sphere_turn, unplace,
};

/// A filled disc of radius `r` centred in a `w` x `h` plane.
fn disc_alpha(w: u32, h: u32, r: f32) -> Vec<u8> {
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    let mut alpha = vec![0u8; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            let (dx, dy) = (x as f32 - cx, y as f32 - cy);
            if dx * dx + dy * dy <= r * r {
                alpha[(y * w + x) as usize] = 255;
            }
        }
    }
    alpha
}

fn signed_area(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f32 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// Every triangle's signed area keeps the sign it had in
/// `before` (and none collapses to zero), after `deform`.
fn assert_no_fold(before: &[[f32; 2]], after: &[[f32; 2]], indices: &[u32]) {
    for tri in indices.chunks_exact(3) {
        let (i, j, k) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        let a0 = signed_area(before[i], before[j], before[k]);
        let a1 = signed_area(after[i], after[j], after[k]);
        assert!(a0 != 0.0, "rest mesh has a degenerate triangle");
        assert!(
            a1 * a0 > 0.0,
            "triangle folded: rest area {a0}, deformed area {a1}"
        );
    }
}

#[test]
fn empty_and_mismatched_planes_are_refused() {
    assert!(auto_mesh(&[], 0, 0, PartClass::Default).is_none());
    assert!(auto_mesh(&[0u8; 16], 4, 4, PartClass::Default).is_none());
    assert!(auto_mesh(&[0u8; 15], 4, 4, PartClass::Default).is_none());
    assert!(auto_mesh(&[0u8; 17], 4, 4, PartClass::Default).is_none());
}

#[test]
fn mesh_shape_invariants_hold() {
    let alpha = disc_alpha(200, 160, 60.0);
    let mesh = auto_mesh(&alpha, 200, 160, PartClass::Default).expect("disc meshes");
    assert!(mesh.vertices.len() <= MAX_AUTO_VERTICES);
    assert_eq!(mesh.vertices.len(), mesh.uvs.len());
    assert_eq!(mesh.indices.len() % 3, 0);
    assert!(
        mesh.indices
            .iter()
            .all(|&i| (i as usize) < mesh.vertices.len())
    );
    // UVs are the vertex positions normalized over the image.
    for (v, uv) in mesh.vertices.iter().zip(mesh.uvs.iter()) {
        assert_eq!(uv[0], v[0] / 200.0);
        assert_eq!(uv[1], v[1] / 160.0);
    }
    // The bounding box is the disc's, within one pixel.
    assert!(mesh.bbox[2] >= 119 && mesh.bbox[2] <= 121);
    assert!(mesh.bbox[3] >= 119 && mesh.bbox[3] <= 121);
}

#[test]
fn vertex_budget_coarsens_boundedly() {
    // A fully opaque 4096x4096 plane at the default 10 px
    // spacing would need ~410x410 grid vertices; the builder
    // must double the spacing until it fits, and say so.
    let alpha = vec![255u8; 4096 * 4096];
    let mesh = auto_mesh(&alpha, 4096, 4096, PartClass::Default).expect("plane meshes");
    assert!(mesh.vertices.len() <= MAX_AUTO_VERTICES);
    assert!(
        mesh.spacing > PartClass::Default.spacing(),
        "coarsening must be reported, spacing {}",
        mesh.spacing
    );
}

#[test]
fn class_spacing_table_is_the_census_table() {
    assert_eq!(PartClass::Face.spacing(), 6);
    assert_eq!(PartClass::Torso.spacing(), 8);
    assert_eq!(PartClass::Hair.spacing(), 8);
    assert_eq!(PartClass::Default.spacing(), 10);
    // A finer class makes at least as many vertices.
    let alpha = disc_alpha(240, 240, 100.0);
    let face = auto_mesh(&alpha, 240, 240, PartClass::Face).unwrap();
    let plain = auto_mesh(&alpha, 240, 240, PartClass::Default).unwrap();
    assert!(face.vertices.len() >= plain.vertices.len());
}

#[test]
fn deterministic_same_alpha_same_mesh() {
    let alpha = disc_alpha(180, 140, 55.0);
    let a = auto_mesh(&alpha, 180, 140, PartClass::Hair).unwrap();
    let b = auto_mesh(&alpha, 180, 140, PartClass::Hair).unwrap();
    assert_eq!(a, b);
}

#[test]
fn sphere_turn_never_folds() {
    let alpha = disc_alpha(240, 240, 110.0);
    let mesh = auto_mesh(&alpha, 240, 240, PartClass::Face).unwrap();
    let centre = [120.0, 120.0];
    let mut angle = -30.0f32;
    while angle <= 30.0 {
        let mut verts = mesh.vertices.clone();
        sphere_turn(&mut verts, centre, 115.0, angle);
        assert_no_fold(&mesh.vertices, &verts, &mesh.indices);
        angle += 5.0;
    }
}

#[test]
fn ellipse_squash_never_folds_and_preserves_vertical_order() {
    let alpha = disc_alpha(240, 240, 110.0);
    let mesh = auto_mesh(&alpha, 240, 240, PartClass::Face).unwrap();
    for residual in [0.10f32, 0.12, 0.5, 1.0] {
        let mut verts = mesh.vertices.clone();
        ellipse_squash(&mut verts, [120.0, 120.0], [80.0, 40.0], residual);
        assert_no_fold(&mesh.vertices, &verts, &mesh.indices);
        // Vertical order: sorting by rest y, deformed y is
        // non-decreasing down every column of equal rest x.
        let mut pairs: Vec<([f32; 2], [f32; 2])> = mesh
            .vertices
            .iter()
            .copied()
            .zip(verts.iter().copied())
            .collect();
        pairs.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]).then(a.0[1].total_cmp(&b.0[1])));
        for w in pairs.windows(2) {
            if w[0].0[0] == w[1].0[0] {
                assert!(w[0].1[1] <= w[1].1[1], "vertical order broke");
            }
        }
    }
}

#[test]
fn deformation_survives_relayout() {
    let alpha = disc_alpha(240, 240, 110.0);
    let mesh = auto_mesh(&alpha, 240, 240, PartClass::Default).unwrap();
    // Deform once, in image space.
    let mut deformed = mesh.vertices.clone();
    sphere_turn(&mut deformed, [120.0, 120.0], 115.0, 25.0);
    ellipse_squash(&mut deformed, [120.0, 110.0], [70.0, 30.0], 0.10);
    // Two different placements of the same part (a re-layout):
    // placing the deformed image-space result and then removing
    // the placement returns the identical image-space points,
    // for both placements — the rig coordinates never had to
    // change.
    for placement in [
        Placement {
            scale: 1.0,
            rotation_degrees: 0.0,
            translation: [0.0, 0.0],
        },
        Placement {
            scale: 1.7,
            rotation_degrees: -20.0,
            translation: [300.0, 45.0],
        },
        Placement {
            scale: 0.5,
            rotation_degrees: 90.0,
            translation: [-80.0, 512.0],
        },
    ] {
        let placed = place(&deformed, placement);
        let back = unplace(&placed, placement);
        for (want, got) in deformed.iter().zip(back.iter()) {
            assert!(
                (want[0] - got[0]).abs() < 1e-3,
                "x drift: {want:?} vs {got:?}"
            );
            assert!(
                (want[1] - got[1]).abs() < 1e-3,
                "y drift: {want:?} vs {got:?}"
            );
        }
    }
}

#[test]
fn mesh_auto_default_fill() {
    let alpha = disc_alpha(120, 120, 40.0);
    let mesh =
        Mesh::auto("m", "p", "t", &alpha, 120, 120, PartClass::Default).expect("disc fills a mesh");
    assert!(!mesh.vertices.is_empty());
    assert_eq!(mesh.opacity, 1.0);
    assert!(mesh.rendered);
    assert!(mesh.deformer.is_none());
    assert!(Mesh::auto("m", "p", "t", &[0u8; 4], 2, 2, PartClass::Default).is_none());
}
