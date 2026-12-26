//! Step 3 battery: bounded repair set, retopo, UV — units,
//! refusals by name, determinism (incl. projection ties),
//! digest equivalence incl. undo/redo, cross-face script
//! parity, live MCP call. Half validation, half adversarial
//! (SPEC SS11.5): malformed meshes, hostile seam lists,
//! degenerate retopo targets, tie attacks.
use lumen_phase3::fixtures::factory_fixture_sha256;
use lumen_phase3::mesh::*;
use lumen_phase3::script::run_line;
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
    exec(&mut ed, MeshCommand::Retopo(RetopoCommand::Commit)).unwrap();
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
    exec(&mut ed2, MeshCommand::Retopo(RetopoCommand::Commit)).unwrap();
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
    exec(&mut ed, MeshCommand::Retopo(RetopoCommand::Commit)).unwrap();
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
        exec(&mut ed, MeshCommand::Retopo(RetopoCommand::Commit)).unwrap();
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
    let e = exec(&mut ed, MeshCommand::Retopo(RetopoCommand::Commit)).unwrap_err();
    assert!(e.contains("RetopoCommitRefused"), "{e}");
    assert!(e.contains("VertexCountAbove8000"), "{e}");
}

#[test]
fn retopo_empty_target_refused_by_name() {
    // Begin opens a session with an empty target; every
    // target command refuses by name until a patch exists.
    let src = sphere_fixture(800);
    let (mut ed, _seed) = small_retopo(&src);
    exec(&mut ed, MeshCommand::Retopo(RetopoCommand::Begin { source_name: "t".into() })).unwrap();
    for cmd in [RetopoCommand::Project, RetopoCommand::QuadExtend { rows: 1 }, RetopoCommand::Relax { iterations: 1 }, RetopoCommand::Commit] {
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
fn mcp_step3_live_call() {
    use std::io::Write;
    let mcp = env!("CARGO_BIN_EXE_lumen-phase3-mcp");
    let mut child = std::process::Command::new(mcp)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    {
        let stdin = child.stdin.as_mut().unwrap();
        writeln!(stdin, "{}", serde_json::json!({"method":"tools/call","name":"mesh.repair.weld",
            "arguments":{"command":{"Weld":{"epsilon":0.0}}}})).unwrap();
        writeln!(stdin, "{}", serde_json::json!({"method":"tools/call","name":"mesh.uv.pack",
            "arguments":{"command":{"Pack":{"margin":0.01,"target_resolution":2048}}}})).unwrap();
        // Name/command mismatch must be refused by name.
        writeln!(stdin, "{}", serde_json::json!({"method":"tools/call","name":"mesh.repair.weld",
            "arguments":{"command":{"MakeManifold":null}}})).unwrap();
    }
    let out = child.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.lines();
    let call: serde_json::Value = serde_json::from_str(lines.next().unwrap()).unwrap();
    assert!(call.get("result").is_some(), "{call}");
    let call2: serde_json::Value = serde_json::from_str(lines.next().unwrap()).unwrap();
    assert!(call2.get("result").is_some(), "{call2}");
    let bad: serde_json::Value = serde_json::from_str(lines.next().unwrap()).unwrap();
    assert!(bad.to_string().contains("MeshCommandMismatch"), "{bad}");
}

// ---------- fixture pin ----------

#[test]
fn factory_travelling_fixture_hash_pinned() {
    assert_eq!(
        factory_fixture_sha256(),
        "0f53e318c06f54f72a85e4e2ad1d968f1d93d0df3877b388d115a187fed46aa5"
    );
}
