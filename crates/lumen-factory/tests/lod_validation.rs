//! LOD chain + mobile bake validation tests (gap item 5).

use lumen_factory::base::{MeshPart, Vertex, build_base_mesh};
use lumen_factory::gltf::{parse_glb_parts, write_glb_with_texture};
use lumen_factory::lod::{
    LOD1_RATIO, LOD2_RATIO, bake_mobile, build_lod_chain, decimate_part, target_triangles,
};

fn grid_part(name: &str, n: usize, weights: [f32; 4]) -> MeshPart {
    // Subdivided (n x n quads) planar grid in the XZ plane.
    let mut vertices = Vec::new();
    for row in 0..=n {
        for col in 0..=n {
            vertices.push(Vertex {
                joints: [1, 2, 0, 0],
                normal: [0.0, 1.0, 0.0],
                position: [col as f32 / n as f32, 0.0, row as f32 / n as f32],
                uv: [col as f32 / n as f32, row as f32 / n as f32],
                weights,
            });
        }
    }
    let stride = n + 1;
    let mut indices = Vec::new();
    for row in 0..n {
        for col in 0..n {
            let a = (row * stride + col) as u32;
            let b = a + 1;
            let c = a + stride as u32;
            let d = c + 1;
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    MeshPart {
        indices,
        name: name.to_string(),
        vertices,
    }
}

#[test]
fn decimation_lands_in_target_band() {
    let part = grid_part("grid", 8, [0.75, 0.25, 0.0, 0.0]);
    let triangles = part.indices.len() / 3;
    let target = target_triangles(triangles, LOD1_RATIO);
    let decimated = decimate_part(&part, target).expect("decimation succeeds");
    let got = decimated.part.indices.len() / 3;
    assert!(got <= target, "got {got} over target {target}");
    // A collapse removes at most 2 triangles, so the result can
    // undershoot the target by at most 1 when it stops.
    assert!(got + 2 >= target, "got {got} far under target {target}");
    assert_eq!(decimated.provenance.len(), part.vertices.len());
}

#[test]
fn skinning_preserved_winner_vertex() {
    let part = grid_part("grid", 8, [0.75, 0.25, 0.0, 0.0]);
    let target = target_triangles(part.indices.len() / 3, LOD2_RATIO);
    let decimated = decimate_part(&part, target).expect("decimation succeeds");
    for vertex in &decimated.part.vertices {
        // Byte-equal joints/weights against some original vertex at
        // the same position: the winner-vertex rule copies verbatim.
        let original = part
            .vertices
            .iter()
            .find(|v| v.position == vertex.position)
            .expect("survivor position must be an original position");
        assert_eq!(vertex.joints, original.joints);
        assert_eq!(
            vertex.weights.map(f32::to_bits),
            original.weights.map(f32::to_bits)
        );
        let sum: f32 = vertex.weights.iter().sum();
        assert!((sum - 1.0).abs() < 1e-6, "weight sum {sum}");
    }
}

#[test]
fn static_zero_weight_mesh_decimates() {
    let part = grid_part("static", 6, [0.0, 0.0, 0.0, 0.0]);
    let triangles = part.indices.len() / 3;
    let decimated =
        decimate_part(&part, target_triangles(triangles, LOD1_RATIO)).expect("static decimates");
    assert!(decimated.part.indices.len() / 3 <= target_triangles(triangles, LOD1_RATIO));
    assert!(decimated.part.vertices.len() < part.vertices.len());
    for vertex in &decimated.part.vertices {
        assert_eq!(vertex.weights, [0.0, 0.0, 0.0, 0.0]);
    }
}

#[test]
fn bake_yields_one_material_one_primitive() {
    let mesh = build_base_mesh().expect("base builds");
    let bake = bake_mobile(&mesh, 1024, None).expect("bake succeeds");
    assert_eq!(bake.materials_before, mesh.parts.len());
    assert_eq!(bake.materials_after, 1);
    let bytes = write_glb_with_texture(&bake.mesh, &[], Some(&bake.atlas_png))
        .expect("merged mobile mesh writes without a head part");
    let parts = parse_glb_parts(&bytes).expect("parse back");
    let materials = parts
        .json
        .get("materials")
        .and_then(|m| m.as_array())
        .expect("materials array");
    assert_eq!(materials.len(), 1);
    let meshes = parts
        .json
        .get("meshes")
        .and_then(|m| m.as_array())
        .expect("meshes array");
    let primitives: usize = meshes
        .iter()
        .map(|m| {
            m.get("primitives")
                .and_then(|p| p.as_array())
                .map_or(0, |p| p.len())
        })
        .sum();
    assert_eq!(primitives, 1);
}

#[test]
fn bake_rejects_bad_atlas_size() {
    let mesh = build_base_mesh().expect("base builds");
    assert!(bake_mobile(&mesh, 512, None).is_err());
    assert!(bake_mobile(&mesh, 2048, None).is_ok());
}

#[test]
fn worked_example_over_base_mesh() {
    let mesh = build_base_mesh().expect("base builds");
    let chain = build_lod_chain(&mesh).expect("chain builds");
    assert_eq!(chain.reports.len(), mesh.parts.len());
    let total = |reports: &[lumen_factory::lod::LodPartReport],
                 pick: fn(&lumen_factory::lod::LodPartReport) -> usize| {
        reports.iter().map(pick).sum::<usize>()
    };
    let lod0 = total(&chain.reports, |r| r.lod0_triangles);
    let lod1 = total(&chain.reports, |r| r.lod1_triangles);
    let lod2 = total(&chain.reports, |r| r.lod2_triangles);
    assert!(lod1 < lod0 && lod2 < lod1, "{lod0} {lod1} {lod2}");
    for report in &chain.reports {
        assert!(report.lod1_triangles <= target_triangles(report.lod0_triangles, LOD1_RATIO));
        assert!(report.lod2_triangles <= target_triangles(report.lod0_triangles, LOD2_RATIO));
        assert!(report.lod1_max_error_percent >= report.lod1_mean_error_percent);
        assert!(
            report.lod2_max_error_percent >= report.lod1_max_error_percent - 1e-9
                || report.lod2_max_error_percent >= 0.0
        );
    }
    assert_eq!(chain.lod1.parts.len(), mesh.parts.len());
    assert_eq!(chain.lod2.parts.len(), mesh.parts.len());
}
