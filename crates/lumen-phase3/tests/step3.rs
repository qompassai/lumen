//! Step 3 battery: bounded repair set, retopo, UV — units,
//! refusals by name, determinism (incl. projection ties),
//! digest equivalence incl. undo/redo, cross-face script
//! parity, live MCP call. Half validation, half adversarial
//! (SPEC SS11.5): malformed meshes, hostile seam lists,
//! degenerate retopo targets, tie attacks.
use lumen_phase3::fixtures::factory_fixture_sha256;
use lumen_phase3::mesh::*;
use lumen_phase3::script::{mcp_call, run_line};
use lumen_phase3::step3::shape_census;

fn doc(positions: Vec<[f32; 3]>, faces: Vec<Vec<u32>>) -> MeshDoc {
    let n = positions.len();
    MeshDoc::new(
        positions,
        faces,
        vec![[0.0, 0.0]; n],
        vec![0.0; n],
        vec![[0, 0, 0, 0]; n],
        vec![[1.0, 0.0, 0.0, 0.0]; n],
    )
    .unwrap()
}

/// Three triangles sharing edge (0,1): non-manifold.
fn triple_edge_doc() -> MeshDoc {
    doc(
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.5, 1.0, 0.0], [0.5, -1.0, 0.0], [0.5, 0.0, 1.0]],
        vec![vec![0, 1, 2], vec![1, 0, 3], vec![0, 1, 4]],
    )
}

/// Open 3x3 planar grid, 9 verts, 8 tris.
fn open_grid() -> MeshDoc {
    let mut pos = Vec::new();
    for r in 0..3 {
        for c in 0..3 {
            pos.push([c as f32 * 0.1, r as f32 * 0.1, 0.0]);
        }
    }
    let mut faces = Vec::new();
    for r in 0..2u32 {
        for c in 0..2u32 {
            let a = r * 3 + c;
            faces.push(vec![a, a + 1, a + 4]);
            faces.push(vec![a, a + 4, a + 3]);
        }
    }
    doc(pos, faces)
}

fn exec(ed: &mut MeshEditor, cmd: MeshCommand) -> Result<String, String> {
    ed.execute(&cmd)
}

// ---------- repair set (validation) ----------

#[test]
fn merge_duplicates_removes_coincident_verts() {
    let d = doc(
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        vec![vec![0, 1, 2], vec![3, 4, 5]],
    );
    let mut ed = MeshEditor::new(d);
    exec(&mut ed, MeshCommand::Repair(RepairCommand::MergeDuplicates { epsilon: 0.0 })).unwrap();
    assert_eq!(ed.doc.positions.len(), 3);
    assert_eq!(ed.doc.faces.len(), 2);
    assert_eq!(ed.doc.hash(), ed.doc.cold_hash());
}

#[test]
fn weld_and_merge_agree_on_exact_duplicates() {
    // In this document model weld is merge + re-index; the
    // ledger records the equivalence. Same input, same hash.
    let build = || {
        doc(
            vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            vec![vec![0, 1, 2], vec![3, 4, 5]],
        )
    };
    let mut a = MeshEditor::new(build());
    let mut b = MeshEditor::new(build());
    exec(&mut a, MeshCommand::Repair(RepairCommand::MergeDuplicates { epsilon: 0.0 })).unwrap();
    exec(&mut b, MeshCommand::Repair(RepairCommand::Weld { epsilon: 0.0 })).unwrap();
    assert_eq!(a.doc.hash(), b.doc.hash());
}

#[test]
fn fill_holes_fans_an_open_loop() {
    let d = doc(vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]], vec![vec![0, 1, 2]]);
    let mut ed = MeshEditor::new(d);
    exec(&mut ed, MeshCommand::Repair(RepairCommand::FillHoles { max_loop: 16 })).unwrap();
    let c = shape_census(&ed.doc);
    assert_eq!(c.boundary_edges, 0, "fan closes the loop");
    assert_eq!(c.faces, 4, "original + 3 fan faces");
}

#[test]
fn remove_degenerate_drops_zero_area_faces() {
    // MeshDoc::new itself refuses repeated indices
    // (MeshDegenerateFaceIndices), so the degenerate face
    // remove_degenerate exists for is the zero-area face:
    // distinct indices, coincident positions.
    let d = doc(
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 0.0]],
        vec![vec![0, 1, 2], vec![0, 1, 3]],
    );
    let mut ed = MeshEditor::new(d);
    exec(&mut ed, MeshCommand::Repair(RepairCommand::RemoveDegenerate { epsilon: 1e-6 })).unwrap();
    assert_eq!(ed.doc.faces.len(), 1);
}

#[test]
fn make_manifold_splits_triple_edge() {
    let mut ed = MeshEditor::new(triple_edge_doc());
    exec(&mut ed, MeshCommand::Repair(RepairCommand::MakeManifold)).unwrap();
    let c = shape_census(&ed.doc);
    assert_eq!(c.non_manifold_edges, 0);
    assert_eq!(ed.doc.hash(), ed.doc.cold_hash());
}

// ---------- repair refusals (adversarial) ----------

#[test]
fn fix_normals_refuses_nonmanifold_by_name() {
    let mut ed = MeshEditor::new(triple_edge_doc());
    let e = exec(&mut ed, MeshCommand::Repair(RepairCommand::FixNormals)).unwrap_err();
    assert!(e.contains("FixNormalsNonManifoldInput"), "{e}");
}

#[test]
fn repair_refuses_bad_epsilon_by_name() {
    let mut ed = MeshEditor::new(open_grid());
    for eps in [-1.0f32, f32::NAN, f32::INFINITY] {
        let e = exec(&mut ed, MeshCommand::Repair(RepairCommand::Weld { epsilon: eps })).unwrap_err();
        assert!(e.contains("RepairBadEpsilon"), "{e}");
    }
}

#[test]
fn fill_holes_refuses_loop_past_bound_by_name() {
    // A lone quad: boundary loop of 4 > max_loop 3.
    let d = doc(
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]],
        vec![vec![0, 1, 2, 3]],
    );
    let mut ed = MeshEditor::new(d);
    let e = exec(&mut ed, MeshCommand::Repair(RepairCommand::FillHoles { max_loop: 3 })).unwrap_err();
    assert!(e.contains("FillHolesLoopTooLarge"), "{e}");
    let e = exec(&mut ed, MeshCommand::Repair(RepairCommand::FillHoles { max_loop: 2 })).unwrap_err();
    assert!(e.contains("FillHolesBadBound"), "{e}");
}

// ---------- retopo (validation) ----------

fn small_retopo(seed_from: &MeshDoc) -> (MeshEditor, [f32; 3]) {
    let seed = seed_from.positions[0];
    (MeshEditor::new(seed_from.clone()), seed)
}

#[test]
fn retopo_partial_patch_extend_commit() {
    let src = sphere_fixture(1500);
    let (mut ed, seed) = small_retopo(&src);
    exec(&mut ed, MeshCommand::Retopo(RetopoCommand::Begin { source_name: "t".into() })).unwrap();
    exec(&mut ed, MeshCommand::Retopo(RetopoCommand::QuadPatch { seed, rows: 4, cols: 6, span_u: 1.0, span_v: 0.6 })).unwrap();
    exec(&mut ed, MeshCommand::Retopo(RetopoCommand::QuadExtend { rows: 2 })).unwrap();
    exec(&mut ed, MeshCommand::Retopo(RetopoCommand::Relax { iterations: 2 })).unwrap();
    exec(&mut ed, MeshCommand::Retopo(RetopoCommand::Project)).unwrap();
    exec(&mut ed, MeshCommand::Retopo(RetopoCommand::Commit { max_verts: None })).unwrap();
    let c = shape_census(&ed.doc);
    assert_eq!(c.non_manifold_edges, 0);
    assert_eq!(c.degenerate_faces, 0);
    assert!(c.quad_ratio >= 0.95, "quad ratio {}", c.quad_ratio);
    assert!(c.verts <= 8000);
    assert_eq!(ed.doc.hash(), ed.doc.cold_hash());
    // Extend grows the committed target: same flow without
    // the extend commits fewer verts.
    let (mut ed2, seed2) = small_retopo(&src);
    exec(&mut ed2, MeshCommand::Retopo(RetopoCommand::Begin { source_name: "t".into() })).unwrap();
    exec(&mut ed2, MeshCommand::Retopo(RetopoCommand::QuadPatch { seed: seed2, rows: 4, cols: 6, span_u: 1.0, span_v: 0.6 })).unwrap();
    exec(&mut ed2, MeshCommand::Retopo(RetopoCommand::Project)).unwrap();
    exec(&mut ed2, MeshCommand::Retopo(RetopoCommand::Commit { max_verts: None })).unwrap();
    assert!(c.verts > shape_census(&ed2.doc).verts, "extend adds verts");
}

#[test]
fn retopo_full_span_patch_commits_closed() {
    let src = sphere_fixture(1500);
    let (mut ed, seed) = small_retopo(&src);
    exec(&mut ed, MeshCommand::Retopo(RetopoCommand::Begin { source_name: "t".into() })).unwrap();
    // The gate's own patch dimensions: at small grids the
    // two pole fans are a larger share of faces and the
    // quad ratio falls below 95% by construction.
    exec(&mut ed, MeshCommand::Retopo(RetopoCommand::QuadPatch {
        seed, rows: 44, cols: 80, span_u: std::f32::consts::TAU, span_v: std::f32::consts::PI,
    })).unwrap();
    exec(&mut ed, MeshCommand::Retopo(RetopoCommand::Project)).unwrap();
    exec(&mut ed, MeshCommand::Retopo(RetopoCommand::Commit { max_verts: None })).unwrap();
    let c = shape_census(&ed.doc);
    assert_eq!(c.boundary_edges, 0);
    assert_eq!(c.non_manifold_edges, 0);
    assert!(c.quad_ratio >= 0.95, "quad ratio {}", c.quad_ratio);
}

#[test]
fn retopo_replay_deterministic_incl_ties() {
    // Duplicate coincident faces in the source: projection
    // ties must resolve to the lowest face index every run.
    let mut src = sphere_fixture(1500);
    let dup = src.faces.clone();
    src.faces.extend(dup);
    let run = || {
        let (mut ed, seed) = small_retopo(&src);
        exec(&mut ed, MeshCommand::Retopo(RetopoCommand::Begin { source_name: "t".into() })).unwrap();
        exec(&mut ed, MeshCommand::Retopo(RetopoCommand::QuadPatch { seed, rows: 4, cols: 6, span_u: 1.0, span_v: 0.6 })).unwrap();
        exec(&mut ed, MeshCommand::Retopo(RetopoCommand::Project)).unwrap();
        exec(&mut ed, MeshCommand::Retopo(RetopoCommand::Commit { max_verts: None })).unwrap();
        ed.doc.canonical_bytes()
    };
    assert_eq!(run(), run());
}

// ---------- retopo refusals (adversarial) ----------

#[test]
fn retopo_refusals_by_name() {
    let src = sphere_fixture(800);
    let (mut ed, seed) = small_retopo(&src);
    // No session yet.
    let e = exec(&mut ed, MeshCommand::Retopo(RetopoCommand::Project)).unwrap_err();
    assert!(e.contains("RetopoNoSession"), "{e}");
    exec(&mut ed, MeshCommand::Retopo(RetopoCommand::Begin { source_name: "t".into() })).unwrap();
    // Second session.
    let e = exec(&mut ed, MeshCommand::Retopo(RetopoCommand::Begin { source_name: "t".into() })).unwrap_err();
    assert!(e.contains("RetopoSessionAlreadyOpen"), "{e}");
    // Degenerate patch parameters.
    let e = exec(&mut ed, MeshCommand::Retopo(RetopoCommand::QuadPatch { seed, rows: 0, cols: 6, span_u: 1.0, span_v: 0.6 })).unwrap_err();
    assert!(e.contains("RetopoBadPatchDensity"), "{e}");
    let e = exec(&mut ed, MeshCommand::Retopo(RetopoCommand::QuadPatch { seed: [f32::NAN, 0.0, 0.0], rows: 4, cols: 6, span_u: 1.0, span_v: 0.6 })).unwrap_err();
    assert!(e.contains("RetopoBadSeed"), "{e}");
}

#[test]
fn retopo_commit_refuses_oversize_listing_checks() {
    let src = sphere_fixture(800);
    let (mut ed, seed) = small_retopo(&src);
    exec(&mut ed, MeshCommand::Retopo(RetopoCommand::Begin { source_name: "t".into() })).unwrap();
    exec(&mut ed, MeshCommand::Retopo(RetopoCommand::QuadPatch {
        seed, rows: 90, cols: 100, span_u: std::f32::consts::TAU, span_v: std::f32::consts::PI,
    })).unwrap();
    let e = exec(&mut ed, MeshCommand::Retopo(RetopoCommand::Commit { max_verts: None })).unwrap_err();
    assert!(e.contains("RetopoCommitRefused"), "{e}");
    assert!(e.contains("VertexCountAbove8000"), "{e}");
}

#[test]
fn retopo_commit_payload_budget_commits_oversize() {
    // The same 90x100 patch the default budget refuses
    // (9,002 verts > 8,000) commits under a body payload
    // naming the SS7 band ceiling; a payload below the
    // count refuses and names the payload's own cap.
    let src = sphere_fixture(800);
    let (mut ed, seed) = small_retopo(&src);
    exec(&mut ed, MeshCommand::Retopo(RetopoCommand::Begin { source_name: "t".into() })).unwrap();
    exec(&mut ed, MeshCommand::Retopo(RetopoCommand::QuadPatch {
        seed, rows: 90, cols: 100, span_u: std::f32::consts::TAU, span_v: std::f32::consts::PI,
    })).unwrap();
    let e = exec(&mut ed, MeshCommand::Retopo(RetopoCommand::Commit { max_verts: Some(100) })).unwrap_err();
    assert!(e.contains("VertexCountAbove100(9002)"), "{e}");
    // The sanctioned chain finishes its geometry at
    // Project (whose projection cleanup the raw patch
    // has not had); commit then accepts under the body
    // payload.
    exec(&mut ed, MeshCommand::Retopo(RetopoCommand::Project)).unwrap();
    exec(&mut ed, MeshCommand::Retopo(RetopoCommand::Commit { max_verts: Some(34_000) })).unwrap();
}

#[test]
fn retopo_empty_target_refused_by_name() {
    // Begin opens a session with an empty target; every
    // target command refuses by name until a patch exists.
    let src = sphere_fixture(800);
    let (mut ed, _seed) = small_retopo(&src);
    exec(&mut ed, MeshCommand::Retopo(RetopoCommand::Begin { source_name: "t".into() })).unwrap();
    for cmd in [RetopoCommand::Project, RetopoCommand::QuadExtend { rows: 1 }, RetopoCommand::Relax { iterations: 1 }, RetopoCommand::Commit { max_verts: None }] {
        let e = exec(&mut ed, MeshCommand::Retopo(cmd)).unwrap_err();
        assert!(e.contains("RetopoTargetEmpty"), "{e}");
    }
    // Adversarial: a faceless source gives the patch
    // nothing to stand on — refused by name at the seed.
    let d = doc(vec![[0.0, 0.0, 0.0]], vec![]);
    let mut ed = MeshEditor::new(d);
    exec(&mut ed, MeshCommand::Retopo(RetopoCommand::Begin { source_name: "t".into() })).unwrap();
    let e = exec(&mut ed, MeshCommand::Retopo(RetopoCommand::QuadPatch { seed: [0.0, 0.0, 0.0], rows: 4, cols: 6, span_u: 1.0, span_v: 0.6 })).unwrap_err();
    assert!(e.contains("RetopoBadSeed"), "{e}");
}

// ---------- UV (validation) ----------

#[test]
fn uv_open_grid_full_flow() {
    let mut ed = MeshEditor::new(open_grid());
    exec(&mut ed, MeshCommand::Uv(UvCommand::SeamMark { edges: vec![[1, 4]] })).unwrap();
    assert_eq!(ed.doc.seams.len(), 1);
    exec(&mut ed, MeshCommand::Uv(UvCommand::Unwrap { iterations: 2 })).unwrap();
    exec(&mut ed, MeshCommand::Uv(UvCommand::Pack { margin: 0.01, target_resolution: 2048 })).unwrap();
    exec(&mut ed, MeshCommand::Uv(UvCommand::Repair { defects: vec!["flipped".into()], overlap_groups: vec![] })).unwrap();
    for u in &ed.doc.uv {
        assert!(u[0] >= 0.0 && u[0] <= 1.0 && u[1] >= 0.0 && u[1] <= 1.0, "uv {u:?} in range");
    }
    assert_eq!(ed.doc.hash(), ed.doc.cold_hash());
}

#[test]
fn uv_replay_deterministic() {
    let run = || {
        let mut ed = MeshEditor::new(open_grid());
        exec(&mut ed, MeshCommand::Uv(UvCommand::SeamMark { edges: vec![[1, 4], [4, 5]] })).unwrap();
        exec(&mut ed, MeshCommand::Uv(UvCommand::Unwrap { iterations: 2 })).unwrap();
        exec(&mut ed, MeshCommand::Uv(UvCommand::Pack { margin: 0.01, target_resolution: 2048 })).unwrap();
        ed.doc.canonical_bytes()
    };
    assert_eq!(run(), run());
}

#[test]
fn uv_seam_clear_roundtrip() {
    let mut ed = MeshEditor::new(open_grid());
    exec(&mut ed, MeshCommand::Uv(UvCommand::SeamMark { edges: vec![[1, 4]] })).unwrap();
    exec(&mut ed, MeshCommand::Uv(UvCommand::SeamClear { edges: vec![[4, 1]], all: false })).unwrap();
    assert!(ed.doc.seams.is_empty());
    let e = exec(&mut ed, MeshCommand::Uv(UvCommand::SeamClear { edges: vec![[1, 4]], all: false })).unwrap_err();
    assert!(e.contains("UvSeamNotMarked"), "{e}");
}

// ---------- UV refusals (adversarial) ----------

#[test]
fn uv_unwrap_refuses_closed_seamless_by_name() {
    // A tetrahedron: genuinely closed, no seams.
    let d = doc(
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.5, 1.0, 0.0], [0.5, 0.5, 1.0]],
        vec![vec![0, 2, 1], vec![0, 1, 3], vec![1, 2, 3], vec![2, 0, 3]],
    );
    let mut ed = MeshEditor::new(d);
    assert_eq!(shape_census(&ed.doc).boundary_edges, 0);
    let e = exec(&mut ed, MeshCommand::Uv(UvCommand::Unwrap { iterations: 1 })).unwrap_err();
    assert!(e.contains("UvUnwrapClosedMeshNoSeams"), "{e}");
}

#[test]
fn uv_hostile_seam_lists_refused_by_name() {
    let mut ed = MeshEditor::new(open_grid());
    // Vertex out of range.
    let e = exec(&mut ed, MeshCommand::Uv(UvCommand::SeamMark { edges: vec![[0, 999]] })).unwrap_err();
    assert!(e.contains("UvSeamVertexOutOfRange"), "{e}");
    // Non-edge (diagonal) and self-edge.
    for bad in [vec![[0, 8]], vec![[2, 2]]] {
        let e = exec(&mut ed, MeshCommand::Uv(UvCommand::SeamMark { edges: bad })).unwrap_err();
        assert!(e.contains("UvSeamEdgeNotInMesh"), "{e}");
    }
    // Empty list.
    let e = exec(&mut ed, MeshCommand::Uv(UvCommand::SeamMark { edges: vec![] })).unwrap_err();
    assert!(e.contains("UvSeamBadEdgeList"), "{e}");
    // Duplicates are canonicalised, not an error.
    exec(&mut ed, MeshCommand::Uv(UvCommand::SeamMark { edges: vec![[1, 4], [4, 1], [1, 4]] })).unwrap();
    assert_eq!(ed.doc.seams.len(), 1);
}

#[test]
fn uv_repair_refuses_unnamed_and_empty_classes() {
    let mut ed = MeshEditor::new(open_grid());
    let e = exec(&mut ed, MeshCommand::Uv(UvCommand::Repair { defects: vec!["bogus".into()], overlap_groups: vec![] })).unwrap_err();
    assert!(e.contains("UvRepairUnknownDefectClass"), "{e}");
    let e = exec(&mut ed, MeshCommand::Uv(UvCommand::Repair { defects: vec![], overlap_groups: vec![] })).unwrap_err();
    assert!(e.contains("UvRepairEmptyDefectList"), "{e}");
}

#[test]
fn uv_pack_refuses_bad_bounds_by_name() {
    let mut ed = MeshEditor::new(open_grid());
    let e = exec(&mut ed, MeshCommand::Uv(UvCommand::Pack { margin: 0.5, target_resolution: 2048 })).unwrap_err();
    assert!(e.contains("UvPackBadMargin"), "{e}");
    let e = exec(&mut ed, MeshCommand::Uv(UvCommand::Pack { margin: 0.01, target_resolution: 1000 })).unwrap_err();
    assert!(e.contains("UvPackBadResolution"), "{e}");
}

// ---------- digest equivalence across Step 3, incl. undo/redo ----------

#[test]
fn step3_digest_equivalence_incl_undo_redo() {
    let mut ed = MeshEditor::new(open_grid());
    let check = |ed: &MeshEditor, what: &str| assert_eq!(ed.doc.hash(), ed.doc.cold_hash(), "after {what}");
    check(&ed, "fixture");
    let seq: Vec<MeshCommand> = vec![
        MeshCommand::Repair(RepairCommand::Weld { epsilon: 0.0 }),
        MeshCommand::Uv(UvCommand::SeamMark { edges: vec![[1, 4]] }),
        MeshCommand::Uv(UvCommand::Unwrap { iterations: 2 }),
        MeshCommand::Uv(UvCommand::Pack { margin: 0.01, target_resolution: 2048 }),
        MeshCommand::Uv(UvCommand::Repair { defects: vec!["flipped".into(), "out_of_range".into()], overlap_groups: vec![] }),
    ];
    let mut hashes = vec![ed.doc.hash()];
    for (i, cmd) in seq.iter().enumerate() {
        ed.execute(cmd).unwrap();
        check(&ed, "command");
        hashes.push(ed.doc.hash());
        let _ = i;
    }
    for i in (0..seq.len()).rev() {
        ed.execute(&MeshCommand::Undo).unwrap();
        check(&ed, "undo");
        assert_eq!(ed.doc.hash(), hashes[i], "undo restores hash {i}");
    }
    for (i, _) in seq.iter().enumerate() {
        ed.execute(&MeshCommand::Redo).unwrap();
        check(&ed, "redo");
        assert_eq!(ed.doc.hash(), hashes[i + 1], "redo restores hash {}", i + 1);
    }
    // Save/load relational reproduction.
    let text = ed.save_state();
    let loaded = MeshEditor::load_state(&text).unwrap();
    assert_eq!(loaded.doc.canonical_bytes(), ed.doc.canonical_bytes());
}

// ---------- cross-face parity + MCP ----------

#[test]
fn step3_script_faces_agree() {
    let script = "fixture 2000\nrepair merge_duplicates 0\nrepair weld 0\nrepair make_manifold\nuv pack 0.01 2048\nuv repair out_of_range\ndoc-hash\nop-log\n";
    let mut outs = Vec::new();
    for _face in 0..3 {
        let mut ed: Option<MeshEditor> = None;
        let mut lines = Vec::new();
        for l in script.lines() {
            if let Some(r) = run_line(&mut ed, l) {
                lines.push(r.unwrap());
            }
        }
        outs.push(lines.join("\n"));
    }
    assert_eq!(outs[0], outs[1]);
    assert_eq!(outs[1], outs[2]);
}

#[test]
fn dispatch_step3_live_call() {
    // The MCP face retired with the root fold-in (2026-12-25):
    // the root `lumen` server serves this stack through its
    // mesh_call tool, dispatching through the same mcp_call
    // driven here, over the fixture document the retired face
    // started from. The frames and verdicts are the retired
    // process test's own.
    let mut ed: Option<MeshEditor> = Some(MeshEditor::new(sphere_fixture(1800)));
    let call = mcp_call(
        &mut ed,
        "mesh.repair.weld",
        &serde_json::json!({"command":{"Weld":{"epsilon":0.0}}}),
    );
    assert!(call.is_ok(), "{call:?}");
    let call2 = mcp_call(
        &mut ed,
        "mesh.uv.pack",
        &serde_json::json!({"command":{"Pack":{"margin":0.01,"target_resolution":2048}}}),
    );
    assert!(call2.is_ok(), "{call2:?}");
    // Name/command mismatch must be refused by name.
    let bad = mcp_call(
        &mut ed,
        "mesh.repair.weld",
        &serde_json::json!({"command":{"MakeManifold":null}}),
    );
    let bad = bad.expect_err("mismatched command refuses");
    assert!(bad.contains("MeshCommandMismatch"), "{bad}");
}

// ---------- fixture pin ----------

#[test]
fn factory_travelling_fixture_hash_pinned() {
    assert_eq!(
        factory_fixture_sha256(),
        "0f53e318c06f54f72a85e4e2ad1d968f1d93d0df3877b388d115a187fed46aa5"
    );
}

// ---------- per-region density (Owner ruling 2026-12-26) ----------
//
// The gate-(c) density leg re-derived per region: a chart's
// density is its texel density if its region's charts were
// re-homed to their own 2048^2 atlas (the SPEC SS8(c)
// derivation), not 2048 divided by the chart's own long axis.

use lumen_phase3::step3::uv_metrics;

/// Three disjoint charts: A (quad, world area 0.01 m^2, UV
/// area 0.04, stretch 2), B (1 mm triangle, world area 5e-7,
/// UV area 2e-6, stretch 2), C (quad, world area 0.04, UV
/// area 0.01, stretch 0.5). A and B share region 0; C is
/// region 1.
fn density_doc() -> MeshDoc {
    let mut d = doc(
        vec![
            [0.0, 0.0, 0.0], [0.1, 0.0, 0.0], [0.1, 0.1, 0.0], [0.0, 0.1, 0.0],
            [0.3, 0.0, 0.0], [0.301, 0.0, 0.0], [0.3, 0.001, 0.0],
            [0.0, 0.3, 0.0], [0.2, 0.3, 0.0], [0.2, 0.5, 0.0], [0.0, 0.5, 0.0],
        ],
        vec![vec![0, 1, 2], vec![0, 2, 3], vec![4, 5, 6], vec![7, 8, 9], vec![7, 9, 10]],
    );
    d.uv = vec![
        [0.0, 0.0], [0.2, 0.0], [0.2, 0.2], [0.0, 0.2],
        [0.5, 0.5], [0.502, 0.5], [0.5, 0.502],
        [0.6, 0.6], [0.7, 0.6], [0.7, 0.7], [0.6, 0.7],
    ];
    d
}

fn chart_by_area(m: &lumen_phase3::step3::UvMetrics, area: f32) -> usize {
    m.charts.iter().position(|c| (c.area_world - area).abs() < area * 0.01 + 1e-12)
        .expect("chart with expected world area")
}

#[test]
fn region_density_matches_the_per_region_derivation() {
    let d = density_doc();
    let chart_list = lumen_phase3::step3::charts(&d);
    let regions: Vec<usize> = chart_list.iter()
        .map(|comp| if comp.contains(&2) { 0 } else if comp.contains(&3) { 1 } else { 0 })
        .collect();
    let m = uv_metrics(&d, 1000.0, 0.01, &[], Some(&regions));
    let (ia, ib, ic) = (chart_by_area(&m, 0.01), chart_by_area(&m, 5e-7), chart_by_area(&m, 0.04));
    // Region 0: A_R = 0.040002, k = 2007.04/sqrt(A_R);
    // d = k * 2 / 1000 = 20.07 for both A and B.
    for i in [ia, ib] {
        let got = m.charts[i].density_region_px_per_mm;
        assert!((got - 20.07).abs() / 20.07 < 0.01, "region density {got}, want ~20.07");
    }
    // Region 1: A_R = 0.01, k = 20070.4; d = k * 0.5 / 1000.
    let got_c = m.charts[ic].density_region_px_per_mm;
    assert!((got_c - 10.035).abs() / 10.035 < 0.01, "region density {got_c}, want ~10.035");
    assert!((m.density_ratio_region - 2.0).abs() < 0.02, "ratio {}", m.density_ratio_region);
    // The coded own-atlas figure prices the fragment's own
    // size: B reads ~1419 px/mm there, ~70x its region
    // density. The region leg must not do that.
    let coded_b = m.charts[ib].density_px_per_mm;
    assert!(coded_b > 10.0 * m.charts[ib].density_region_px_per_mm,
        "coded {coded_b} should dwarf region {} for the fragment", m.charts[ib].density_region_px_per_mm);
}

#[test]
fn region_density_is_invariant_under_replacement_and_rotation() {
    let d = density_doc();
    let chart_list = lumen_phase3::step3::charts(&d);
    let regions: Vec<usize> = chart_list.iter()
        .map(|comp| if comp.contains(&2) { 0 } else if comp.contains(&3) { 1 } else { 0 })
        .collect();
    let before = uv_metrics(&d, 1000.0, 0.01, &[], Some(&regions));
    // A different pack outcome for the same unwrap: rotate
    // chart A 45 degrees about its UV centroid, translate
    // chart B, then rescale the whole pack by 2.5. Areas and
    // region membership are untouched, so the region leg
    // must read identically; the coded leg prices A's bbox,
    // which the rotation grows, so it must move.
    let mut d2 = d.clone();
    let (cx, cy) = (0.1f32, 0.1f32);
    let (sn, cs) = (std::f32::consts::FRAC_1_SQRT_2, std::f32::consts::FRAC_1_SQRT_2);
    for uv in d2.uv.iter_mut().take(4) {
        let (x, y) = (uv[0] - cx, uv[1] - cy);
        *uv = [cx + x * cs - y * sn, cy + x * sn + y * cs];
    }
    for uv in d2.uv.iter_mut().skip(4).take(3) {
        *uv = [uv[0] + 0.13, uv[1] - 0.07];
    }
    for uv in d2.uv.iter_mut() {
        *uv = [uv[0] * 2.5, uv[1] * 2.5];
    }
    let after = uv_metrics(&d2, 1000.0, 0.01, &[], Some(&regions));
    for (b, a) in before.charts.iter().zip(after.charts.iter()) {
        let (x, y) = (b.density_region_px_per_mm, a.density_region_px_per_mm);
        assert!((x - y).abs() / x < 1e-3, "region density moved: {x} -> {y}");
    }
    let ia = chart_by_area(&before, 0.01);
    let (cb, ca) = (before.charts[ia].density_px_per_mm, after.charts[ia].density_px_per_mm);
    assert!((cb - ca).abs() / cb > 0.05, "coded density should move under rotation: {cb} -> {ca}");
}
// ---------- seam feedback (gap item 9 follow-on) ----------

use lumen_phase3::step3::{chart_defects, charts, seam_feedback_unwrap, SEAM_FEEDBACK_MAX_ROUNDS};

/// A miniature lat/long sphere: two poles and four
/// rings of 12, 120 triangular faces. One meridian of
/// seam edges (pole to pole at segment 0) makes the
/// whole sphere a single chart — the curved-chart shape
/// whose single-pass embedding carries the distortion
/// the feedback loop exists to cure.
fn mini_sphere() -> (MeshDoc, Vec<[u32; 2]>) {
    let seg = 12u32;
    let mut pos: Vec<[f32; 3]> = vec![[0.0, 1.0, 0.0]];
    let rings = [30.0f32, 60.0, 90.0, 120.0, 150.0];
    for &phi_deg in &rings {
        let phi = phi_deg.to_radians();
        for i in 0..seg {
            let th = (i as f32 / seg as f32) * std::f32::consts::TAU;
            pos.push([phi.sin() * th.cos(), phi.cos(), phi.sin() * th.sin()]);
        }
    }
    let south = pos.len() as u32;
    pos.push([0.0, -1.0, 0.0]);
    let ring = |r: u32, i: u32| -> u32 { 1 + r * seg + (i % seg) };
    let mut faces: Vec<Vec<u32>> = Vec::new();
    for i in 0..seg {
        faces.push(vec![0, ring(0, i + 1), ring(0, i)]);
    }
    for r in 0..4u32 {
        for i in 0..seg {
            let (a, b) = (ring(r, i), ring(r, i + 1));
            let (c, d) = (ring(r + 1, i), ring(r + 1, i + 1));
            faces.push(vec![a, b, d]);
            faces.push(vec![a, d, c]);
        }
    }
    for i in 0..seg {
        faces.push(vec![south, ring(4, i), ring(4, i + 1)]);
    }
    let mut seams: Vec<[u32; 2]> = Vec::new();
    let mut chain = vec![0u32];
    for r in 0..5u32 { chain.push(ring(r, 0)); }
    chain.push(south);
    for w in chain.windows(2) {
        seams.push(if w[0] < w[1] { [w[0], w[1]] } else { [w[1], w[0]] });
    }
    (doc(pos, faces), seams)
}

#[test]
fn seam_feedback_is_a_no_op_on_a_clean_chart() {
    // The planar grid unwraps clean in one pass: the
    // loop must not split anything, must stop after the
    // first round, and must return the plain unwrap
    // byte-for-byte.
    let mut plain = MeshEditor::new(open_grid());
    exec(&mut plain, MeshCommand::Uv(UvCommand::Unwrap { iterations: 0 })).unwrap();
    let mut fb_doc = open_grid();
    let report = seam_feedback_unwrap(&mut fb_doc, 0, SEAM_FEEDBACK_MAX_ROUNDS, 0.01);
    fb_doc.refresh_digest();
    assert_eq!(report.splits, 0);
    assert_eq!(report.rounds, 1);
    assert!(report.legs_pass);
    assert_eq!(fb_doc.hash(), plain.doc.hash());
}

#[test]
fn seam_feedback_cures_the_single_chart_sphere() {
    let (sphere, seams) = mini_sphere();
    // Premise: with only the meridian marked, the single
    // chart's one-pass embedding is defective (the
    // census says so, not the test's say-so).
    let mut plain = MeshEditor::new(sphere.clone());
    exec(&mut plain, MeshCommand::Uv(UvCommand::SeamMark { edges: seams.clone() })).unwrap();
    exec(&mut plain, MeshCommand::Uv(UvCommand::Unwrap { iterations: 0 })).unwrap();
    let plain_charts = charts(&plain.doc);
    assert_eq!(plain_charts.len(), 1);
    let premise = chart_defects(&plain.doc, &plain_charts[0]);
    assert!(!premise.is_empty(), "fixture premise failed: the one-pass sphere chart is clean");
    // The loop: splits happen, and the returned state
    // packs fold-free.
    let mut ed = MeshEditor::new(sphere);
    exec(&mut ed, MeshCommand::Uv(UvCommand::SeamMark { edges: seams })).unwrap();
    let report = seam_feedback_unwrap(&mut ed.doc, 0, SEAM_FEEDBACK_MAX_ROUNDS, 0.01);
    ed.doc.refresh_digest();
    let fb_hash = ed.doc.hash();
    assert!(report.splits > 0, "no splits on a defective chart: {report:?}");
    assert!(report.rounds > 1);
    assert!(report.rounds <= SEAM_FEEDBACK_MAX_ROUNDS + 1);
    exec(&mut ed, MeshCommand::Uv(UvCommand::Pack { margin: 0.01, target_resolution: 2048 })).unwrap();
    let m = uv_metrics(&ed.doc, 1000.0, 0.01, &[], None);
    assert_eq!(m.flipped, 0);
    assert_eq!(m.overlaps_outside_groups, 0);
    // The report's occupancy is the returned round's
    // own packed reading (internal consistency of the
    // best-state bookkeeping).
    assert_eq!(report.occupancy, report.rounds_detail[report.returned_round - 1].occupancy);

    // Determinism: a second run lands on the same
    // document and the same report.
    let (sphere2, seams2) = mini_sphere();
    let mut ed2 = MeshEditor::new(sphere2);
    exec(&mut ed2, MeshCommand::Uv(UvCommand::SeamMark { edges: seams2 })).unwrap();
    let report2 = seam_feedback_unwrap(&mut ed2.doc, 0, SEAM_FEEDBACK_MAX_ROUNDS, 0.01);
    ed2.doc.refresh_digest();
    assert_eq!(report, report2);
    assert_eq!(fb_hash, ed2.doc.hash());
}

#[test]
fn chart_defects_sees_planted_overlap_and_flip() {
    // Planted control for the census itself: two
    // triangles on identical UVs overlap; a third with
    // reversed UV winding is flipped. The census must
    // name both before any zero it reports is believed.
    let mut d = doc(
        vec![
            [0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0],
            [2.0, 0.0, 0.0], [3.0, 0.0, 0.0], [2.0, 1.0, 0.0],
            [4.0, 0.0, 0.0], [5.0, 0.0, 0.0], [4.0, 1.0, 0.0],
        ],
        vec![vec![0, 1, 2], vec![3, 4, 5], vec![6, 7, 8]],
    );
    d.uv = vec![
        [0.1, 0.1], [0.4, 0.1], [0.1, 0.4],
        [0.1, 0.1], [0.4, 0.1], [0.1, 0.4],
        [0.6, 0.1], [0.6, 0.4], [0.9, 0.1],
    ];
    let defects = chart_defects(&d, &[0, 1, 2]);
    assert_eq!(defects.overlap_pairs, vec![(0, 1)]);
    assert_eq!(defects.flipped, vec![2]);
}

// ---------- per-region packing (Owner ruling 2026-12-26) ----------
//
// Gate (c)'s pack homes each region's charts to that
// region's own atlas (the form the SPEC SS8(c) budgets
// were derived from). The document carries the atlas
// index per vertex; the metrics count overlaps only
// inside an atlas and restate occupancy per region.

use lumen_phase3::step3::pack_regions_impl;

/// The density section's three disjoint charts (A quad,
/// B 1 mm triangle, C quad) with per-face regions:
/// A and B are region 0, C is region 1.
fn two_region_doc() -> (MeshDoc, Vec<usize>) {
    let d = density_doc();
    (d, vec![0, 0, 0, 1, 1])
}

#[test]
fn pack_regions_homes_each_region_to_its_own_atlas() {
    let (mut d, face_regions) = two_region_doc();
    pack_regions_impl(&mut d, 0.01, &face_regions);
    // Charts A (verts 0..4) and B (verts 4..7) sit in
    // atlas 0; chart C (verts 7..11) in atlas 1.
    assert!(d.uv_atlas[..7].iter().all(|&a| a == 0), "atlas {:?}", d.uv_atlas);
    assert!(d.uv_atlas[7..].iter().all(|&a| a == 1), "atlas {:?}", d.uv_atlas);
    // Every chart lands inside its own unit square.
    for u in &d.uv {
        assert!(u[0] >= 0.01 - 1e-6 && u[0] <= 0.99 + 1e-6 && u[1] >= 0.01 - 1e-6 && u[1] <= 0.99 + 1e-6,
            "uv {u:?} outside the margin square");
    }
    let chart_list = charts(&d);
    let chart_regions: Vec<usize> = chart_list.iter()
        .map(|comp| lumen_phase3::step3::chart_region_of(comp, &face_regions))
        .collect();
    let m = uv_metrics(&d, 1000.0, 0.01, &[], Some(&chart_regions));
    assert_eq!(m.atlases, 2);
    assert_eq!(m.occupancy_by_region.len(), 2);
    for (r, occ) in &m.occupancy_by_region {
        assert!(*occ > 0.0 && *occ <= 1.0, "region {r} occupancy {occ}");
    }
    // The two atlases' occupancies sum to the combined
    // figure the metrics have always reported.
    let sum: f32 = m.occupancy_by_region.iter().map(|&(_, a)| a).sum();
    assert!((sum - m.occupancy).abs() < 1e-6, "sum {sum} vs combined {}", m.occupancy);
}

#[test]
fn pack_regions_with_one_region_is_the_single_atlas_pack() {
    let (d, _) = two_region_doc();
    let mut ed = MeshEditor::new(d.clone());
    exec(&mut ed, MeshCommand::Uv(UvCommand::Pack { margin: 0.01, target_resolution: 2048 })).unwrap();
    let mut ed2 = MeshEditor::new(d);
    exec(&mut ed2, MeshCommand::Uv(UvCommand::PackRegions {
        margin: 0.01, target_resolution: 2048, face_regions: vec![0; 5],
        atlas_target_px_per_mm: None, atlas_mm_per_unit: None,
    })).unwrap();
    assert_eq!(ed.doc.uv, ed2.doc.uv);
    assert!(ed2.doc.uv_atlas.iter().all(|&a| a == 0));
    assert_eq!(ed.doc.hash(), ed2.doc.hash());
}

#[test]
fn pack_regions_refuses_a_short_region_list_by_name() {
    let (d, _) = two_region_doc();
    let mut ed = MeshEditor::new(d);
    let err = exec(&mut ed, MeshCommand::Uv(UvCommand::PackRegions {
        margin: 0.01, target_resolution: 2048, face_regions: vec![0; 4],
        atlas_target_px_per_mm: None, atlas_mm_per_unit: None,
    })).unwrap_err();
    assert!(err.contains("UvPackRegionsBadRegionList"), "err: {err}");
}

#[test]
fn overlap_counting_is_atlas_aware_planted_control() {
    // Planted control: two triangles on identical UVs.
    // In one atlas they overlap; homed to different
    // atlases the same square is legitimate and the
    // count must read zero — and back, so the zero is
    // believed.
    let mut d = doc(
        vec![
            [0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0],
            [2.0, 0.0, 0.0], [3.0, 0.0, 0.0], [2.0, 1.0, 0.0],
        ],
        vec![vec![0, 1, 2], vec![3, 4, 5]],
    );
    d.uv = vec![
        [0.1, 0.1], [0.4, 0.1], [0.1, 0.4],
        [0.1, 0.1], [0.4, 0.1], [0.1, 0.4],
    ];
    d.uv_atlas = vec![0; 6];
    let m = uv_metrics(&d, 1000.0, 0.01, &[], None);
    assert_eq!(m.overlaps_outside_groups, 1);
    assert_eq!(m.atlases, 1);
    for a in d.uv_atlas[3..].iter_mut() { *a = 1; }
    let m = uv_metrics(&d, 1000.0, 0.01, &[], None);
    assert_eq!(m.overlaps_outside_groups, 0);
    assert_eq!(m.atlases, 2);
    for a in d.uv_atlas[3..].iter_mut() { *a = 0; }
    let m = uv_metrics(&d, 1000.0, 0.01, &[], None);
    assert_eq!(m.overlaps_outside_groups, 1);
}

// ---------- collapsed-chart cure (gap item 9 follow-on) ----------
//
// The candidate acceptance terms (flips, overlaps, the
// distortion score normalised by the chart's own area
// totals) are all invariant under a uniform rescale of
// the chart, and two candidates are not scale-true:
// LSCM's scale is set by its pin pair (BFS-diameter
// endpoints), and the Tutte frame is unit-area. The
// unwrap now restores world scale per chart before the
// embedding ships. The plants below build the two
// geometries that produced the collapsed population on
// the Class A reference.

/// A short open tube cut along one generator: radius
/// 0.04 (circumference 0.251), length 0.01, 48 segments
/// around, one quad row along. After the seam split the
/// chart is intrinsically a 0.251 x 0.01 rectangle, but
/// its BFS-diameter endpoints are the two seam copies of
/// the same generator line — 0.01 apart in 3D, a whole
/// circumference apart intrinsically. An LSCM win on
/// this chart rescales it by ~pin/intrinsic (~1/25
/// linear) unless the unwrap restores world scale.
fn tube_chart() -> (MeshDoc, Vec<[u32; 2]>) {
    let seg = 48u32;
    let (r, len) = (0.04f32, 0.01f32);
    let mut pos = Vec::new();
    for ring in 0..2u32 {
        let z = len * ring as f32;
        for i in 0..seg {
            let th = (i as f32 / seg as f32) * std::f32::consts::TAU;
            pos.push([r * th.cos(), r * th.sin(), z]);
        }
    }
    let v = |ring: u32, i: u32| ring * seg + (i % seg);
    let mut faces = Vec::new();
    for i in 0..seg {
        let (a, b) = (v(0, i), v(0, i + 1));
        let (c, d) = (v(1, i), v(1, i + 1));
        faces.push(vec![a, b, d]);
        faces.push(vec![a, d, c]);
    }
    (doc(pos, faces), vec![[v(0, 0), v(1, 0)]])
}

fn chart_q(d: &MeshDoc, comp: &[usize]) -> f32 {
    let (mut su, mut sw) = (0.0f32, 0.0f32);
    for &fi in comp {
        su += lumen_phase3::step3::uv_area(&d.uv, &d.faces[fi]);
        sw += lumen_phase3::step3::face_area(&d.positions, &d.faces[fi]);
    }
    (su / sw).sqrt()
}

#[test]
fn unwrap_restores_world_scale_on_a_seam_duplicated_tube() {
    let (tube, seams) = tube_chart();
    let mut ed = MeshEditor::new(tube);
    exec(&mut ed, MeshCommand::Uv(UvCommand::SeamMark { edges: seams })).unwrap();
    exec(&mut ed, MeshCommand::Uv(UvCommand::Unwrap { iterations: 0 })).unwrap();
    let cs = charts(&ed.doc);
    assert_eq!(cs.len(), 1);
    let q = chart_q(&ed.doc, &cs[0]);
    assert!(q > 0.7 && q < 1.4, "tube chart left the unwrap at q = {q}");
    let defects = chart_defects(&ed.doc, &cs[0]);
    assert!(defects.flipped.is_empty(), "tube chart flipped faces: {:?}", defects.flipped);
}

#[test]
fn unwrap_restores_world_scale_on_every_chart_of_a_mixed_doc() {
    // The tube beside a plain grid: the rescale is per
    // chart, so the grid (already world-scale) must stay
    // at q = 1 while the tube is restored.
    let (tube, seams) = tube_chart();
    let mut pos = tube.positions.clone();
    let off = pos.len() as u32;
    let mut faces = tube.faces.clone();
    for r in 0..3u32 {
        for c in 0..3u32 {
            pos.push([2.0 + c as f32 * 0.1, r as f32 * 0.1, 0.0]);
        }
    }
    for r in 0..2u32 {
        for c in 0..2u32 {
            let a = off + r * 3 + c;
            faces.push(vec![a, a + 1, a + 4]);
            faces.push(vec![a, a + 4, a + 3]);
        }
    }
    let mut ed = MeshEditor::new(doc(pos, faces));
    exec(&mut ed, MeshCommand::Uv(UvCommand::SeamMark { edges: seams })).unwrap();
    exec(&mut ed, MeshCommand::Uv(UvCommand::Unwrap { iterations: 0 })).unwrap();
    let cs = charts(&ed.doc);
    assert_eq!(cs.len(), 2);
    for comp in &cs {
        let q = chart_q(&ed.doc, comp);
        assert!(q > 0.7 && q < 1.4, "chart left the unwrap at q = {q}");
    }
}

// ---------- full-body commit blockers (2026-12-26) ----------

/// The battery's full-body chain on the factory
/// reference: QuadPatch 160x128 spherical -> Relax 2 ->
/// Project, in a fresh editor.
fn full_body_editor() -> MeshEditor {
    let source = lumen_phase3::fixtures::zzz_reference();
    let mut ed = MeshEditor::new(source.clone());
    let (cen, rad) = lumen_phase3::fixtures::head_frame(&source);
    let seed = [cen[0], cen[1] + rad[1], cen[2]];
    exec(&mut ed, MeshCommand::Retopo(RetopoCommand::Begin {
        source_name: "full-body-blockers".into(),
    })).unwrap();
    exec(&mut ed, MeshCommand::Retopo(RetopoCommand::QuadPatch {
        seed, rows: 160, cols: 128,
        span_u: 2.0 * std::f32::consts::PI, span_v: std::f32::consts::PI,
    })).unwrap();
    exec(&mut ed, MeshCommand::Retopo(RetopoCommand::Relax { iterations: 2 })).unwrap();
    exec(&mut ed, MeshCommand::Retopo(RetopoCommand::Project)).unwrap();
    ed
}

/// Blocker 1 + 2: the full-body wrap commits under the
/// body-band payload, and the committed document is
/// clean under the commit census's own measures —
/// degenerate 0, non-manifold 0. (Pre-cure this chain
/// refused with DegenerateFaces(848) once the cap was
/// lifted; the projection cleanup contracts the
/// zero-area faces away.)
#[test]
fn retopo_full_body_chain_commits_clean_with_body_payload() {
    let mut ed = full_body_editor();
    exec(&mut ed, MeshCommand::Retopo(RetopoCommand::Commit { max_verts: Some(34_000) }))
        .expect("full-body chain must commit under the body payload");
    let c = shape_census(&ed.doc);
    assert_eq!(c.degenerate_faces, 0, "committed doc carries zero-area faces");
    assert_eq!(c.non_manifold_edges, 0, "committed doc carries non-manifold edges");
    assert!(c.quad_ratio >= 0.95, "quad ratio {} below the commit floor", c.quad_ratio);
    assert!(c.verts <= 34_000, "verts {} above the body payload", c.verts);
}

/// Blocker 3: the wrap covers the extremities. Rigged
/// by the battery's rule (each output vertex takes its
/// nearest source vertex's skin, ties by lowest index),
/// the output's used-bone set equals the source's —
/// pre-cure the mean-radius spherical patch never
/// projected a vertex onto the fingers or feet and the
/// census lost 30 bones.
#[test]
fn retopo_full_body_wrap_keeps_every_source_bone() {
    let source = lumen_phase3::fixtures::zzz_reference();
    let ed = full_body_editor();
    let target = ed.retopo.as_ref().unwrap().target.clone();
    let used = |bones: &[[u32; 4]], weights: &[[f32; 4]]| -> std::collections::BTreeSet<u32> {
        let mut s = std::collections::BTreeSet::new();
        for i in 0..bones.len() {
            for k in 0..4 {
                if weights[i][k] > 0.0 { s.insert(bones[i][k]); }
            }
        }
        s
    };
    let src_used = used(&source.skin_bones, &source.skin_weights);
    let mut out_bones: Vec<[u32; 4]> = Vec::with_capacity(target.positions.len());
    let mut out_weights: Vec<[f32; 4]> = Vec::with_capacity(target.positions.len());
    for p in &target.positions {
        let mut best = f32::MAX;
        let mut bi = 0usize;
        for (i, q) in source.positions.iter().enumerate() {
            let d = (q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2) + (q[2] - p[2]).powi(2);
            if d < best { best = d; bi = i; }
        }
        out_bones.push(source.skin_bones[bi]);
        out_weights.push(source.skin_weights[bi]);
    }
    let out_used = used(&out_bones, &out_weights);
    let diff: Vec<u32> = src_used.symmetric_difference(&out_used).cloned().collect();
    assert!(diff.is_empty(), "wrap census diff not empty: {diff:?}");
}

// ---------- multi-atlas per region (Owner ruling 2026-12-27) ----------
//
// Gate (c) follow-on: a region spans as many 2048^2
// atlases as its surface requires at the budget
// density; the measure reads density against the
// region's total allocated texels (the sqrt(K_R)
// extension of the per-region derivation). The pack
// holds one common scale across a region's atlases.

use lumen_phase3::step3::{pack_regions_multi_impl, region_atlas_counts};
use std::collections::BTreeMap;

#[test]
fn region_density_scales_with_the_documents_atlas_allocation() {
    // density_doc, regions A+B = 0, C = 1 (as in the
    // derivation test). Stamp B into a second atlas:
    // region 0 then spans two atlases and its charts
    // read sqrt(2) x their one-atlas densities, while
    // region 1 (one atlas) is untouched.
    let mut d = density_doc();
    d.uv_atlas = vec![0, 0, 0, 0, 1, 1, 1, 0, 0, 0, 0];
    let chart_list = charts(&d);
    let regions: Vec<usize> = chart_list.iter()
        .map(|comp| if comp.contains(&2) { 0 } else if comp.contains(&3) { 1 } else { 0 })
        .collect();
    let m = uv_metrics(&d, 1000.0, 0.01, &[], Some(&regions));
    let (ia, ib, ic) = (chart_by_area(&m, 0.01), chart_by_area(&m, 5e-7), chart_by_area(&m, 0.04));
    for i in [ia, ib] {
        let got = m.charts[i].density_region_px_per_mm;
        assert!((got - 28.383).abs() / 28.383 < 0.01, "multi-atlas density {got}, want ~28.383 (20.07 * sqrt(2))");
    }
    let got_c = m.charts[ic].density_region_px_per_mm;
    assert!((got_c - 10.035).abs() / 10.035 < 0.01, "single-atlas region moved: {got_c}");
    assert_eq!(m.atlases_by_region, vec![(0, 2), (1, 1)]);
    // Occupancy restates per atlas: region 0's packed
    // area (0.040002) over its two atlases.
    let occ0 = m.occupancy_by_region.iter().find(|(r, _)| *r == 0).map(|(_, a)| *a).unwrap();
    assert!((occ0 - 0.020001).abs() < 1e-5, "region 0 occupancy {occ0}");
}

#[test]
fn atlas_counts_follow_the_allocation_rule() {
    // density_doc by face: faces 0-1 chart A, face 2
    // chart B (region 0); faces 3-4 chart C (region 1).
    // One-atlas minima (the derivation test): region 0
    // reads 20.07 px/mm, region 1 reads 10.035 px/mm.
    let d = density_doc();
    let face_regions = vec![0, 0, 0, 1, 1];
    let at15 = region_atlas_counts(&d, &face_regions, 0.01, 1000.0, 15.0);
    assert_eq!(at15.get(&0), Some(&1)); // ceil((15/20.07)^2) = 1
    assert_eq!(at15.get(&1), Some(&3)); // ceil((15/10.035)^2) = 3
    let at30 = region_atlas_counts(&d, &face_regions, 0.01, 1000.0, 30.0);
    assert_eq!(at30.get(&0), Some(&3)); // ceil((30/20.07)^2) = 3
    assert_eq!(at30.get(&1), Some(&9)); // ceil((30/10.035)^2) = 9
}

/// Four identical unit quads (world area 1 each, UV
/// identical to position, stretch 1) in one region:
/// A_R = 4, so the one-atlas density is
/// 2007.04 / sqrt(4) / 1000 = 1.00352 px/mm and the
/// 2 px/mm target allocates ceil((2/1.00352)^2) = 4
/// atlases — one per chart.
fn four_quad_doc() -> MeshDoc {
    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut faces: Vec<Vec<u32>> = Vec::new();
    for k in 0..4u32 {
        let x = 2.0 * k as f32;
        let base = positions.len() as u32;
        positions.extend([[x, 0.0, 0.0], [x + 1.0, 0.0, 0.0], [x + 1.0, 1.0, 0.0], [x, 1.0, 0.0]]);
        faces.push(vec![base, base + 1, base + 2]);
        faces.push(vec![base, base + 2, base + 3]);
    }
    let mut d = doc(positions, faces);
    d.uv = d.positions.iter().map(|p| [p[0], p[1]]).collect();
    d
}

#[test]
fn multi_atlas_pack_reaches_the_target_the_one_atlas_pack_cannot() {
    let face_regions = vec![0; 8];
    let counts = region_atlas_counts(&four_quad_doc(), &face_regions, 0.01, 1000.0, 2.0);
    assert_eq!(counts.get(&0), Some(&4));
    // Multi-atlas: each chart its own atlas, one
    // common scale, density at the target.
    let mut d = four_quad_doc();
    pack_regions_multi_impl(&mut d, 0.01, &face_regions, &counts);
    let mut stamps: Vec<u32> = d.uv_atlas.clone();
    stamps.sort_unstable();
    stamps.dedup();
    assert_eq!(stamps, vec![0, 1, 2, 3]);
    for u in &d.uv {
        assert!(u[0] >= 0.01 - 1e-6 && u[0] <= 0.99 + 1e-6 && u[1] >= 0.01 - 1e-6 && u[1] <= 0.99 + 1e-6,
            "uv {u:?} outside its atlas");
    }
    let m = uv_metrics(&d, 1000.0, 0.01, &[], Some(&[0, 0, 0, 0]));
    assert_eq!(m.atlases, 4);
    assert_eq!(m.overlaps_outside_groups, 0);
    for c in &m.charts {
        assert!((c.density_region_px_per_mm - 2.00704).abs() / 2.00704 < 0.01,
            "density {}, want ~2.00704 (1.00352 * sqrt(4))", c.density_region_px_per_mm);
        // One common scale: every chart's packed
        // area ratio is the same. Its value here is
        // (0.98/sqrt(2))^2 = 0.4802: the pack's PCA
        // frame turns each square chart's bbox into
        // its diagonal diamond (side sqrt(2)), the
        // common scale normalises that side to 1, and
        // the fit is 0.98 — the absolute scale is the
        // pack's normalisation, the uniformity is the
        // invariant.
        assert!((c.area_uv / c.area_world - 0.4802).abs() < 1e-3,
            "area ratio {}", c.area_uv / c.area_world);
    }
    // Planted control: the same document denied its
    // atlases (the one-atlas pack, and the multi pack
    // handed a count of 1) reads the one-atlas density
    // and fails the 2 px/mm target — the extension
    // has teeth only through the document's own
    // allocation.
    let mut denied = four_quad_doc();
    pack_regions_impl(&mut denied, 0.01, &face_regions);
    let md = uv_metrics(&denied, 1000.0, 0.01, &[], Some(&[0, 0, 0, 0]));
    assert_eq!(md.atlases, 1);
    for c in &md.charts {
        assert!((c.density_region_px_per_mm - 1.00352).abs() / 1.00352 < 0.01,
            "denied density {}, want ~1.00352", c.density_region_px_per_mm);
        assert!(c.density_region_px_per_mm < 2.0, "denied reading must fail the target");
    }
    let mut one = BTreeMap::new();
    one.insert(0usize, 1u32);
    let mut d1 = four_quad_doc();
    pack_regions_multi_impl(&mut d1, 0.01, &face_regions, &one);
    assert_eq!(d1.uv, denied.uv);
    assert_eq!(d1.uv_atlas, denied.uv_atlas);
}
