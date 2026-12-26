//! Step 1 battery: replay identity, cross-face parity,
//! symmetry, manifold/topology invariance, mask interaction,
//! delta bound, undo/redo relational reproduction.
use lumen_phase3::mesh::*;
use lumen_phase3::script::{mcp_call, run_line};

fn run_script_faces(script: &str) -> Vec<String> {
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
    outs
}

#[test]
fn replay_byte_identical_at_working_sizes() {
    for target in [18_000usize, 34_000] {
        let base = sphere_fixture(target);
        let mut ed = MeshEditor::new(base.clone());
        for s in stroke_script(42) {
            ed.execute(&MeshCommand::Sculpt(s)).unwrap();
        }
        for _ in 0..5 {
            let mut r = MeshEditor::new(base.clone());
            for s in stroke_script(42) {
                r.execute(&MeshCommand::Sculpt(s)).unwrap();
            }
            assert_eq!(
                r.doc.canonical_bytes(),
                ed.doc.canonical_bytes(),
                "replay at {target}"
            );
            assert_eq!(r.doc.hash(), ed.doc.hash());
        }
    }
}

#[test]
fn cross_face_script_byte_identical_and_census() {
    let script = "capabilities\nfixture 4000\nstroke draw 1 0.3 0 0.35 0.4\nstroke smooth 0 1 0 0.4 0.5\nstroke mask -1 0 0 0.3 0.5\nstroke inflate 0 0 1 0.35 0.3\nundo\nredo\ndoc-hash\nop-log\nviewport\n";
    let outs = run_script_faces(script);
    assert_eq!(outs[0], outs[1]);
    assert_eq!(outs[1], outs[2]);
    assert!(outs[0].lines().next().unwrap().contains("mesh.sculpt.draw"));
    assert_eq!(CAPABILITIES.len(), 27);
}

#[test]
fn cross_process_continuity_via_binaries() {
    let dir = std::env::temp_dir().join(format!("lumen-p3-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let state = dir.join("state.json");
    let s1 = dir.join("s1.txt");
    let s2 = dir.join("s2.txt");
    std::fs::write(
        &s1,
        "fixture 3000\nstroke draw 1 0.3 0 0.35 0.4\ndoc-hash\n",
    )
    .unwrap();
    std::fs::write(&s2, "undo\ndoc-hash\n").unwrap();
    let cli = env!("CARGO_BIN_EXE_lumen-phase3-cli");
    let tui = env!("CARGO_BIN_EXE_lumen-phase3-tui");
    let o1 = std::process::Command::new(cli)
        .args([
            "--script",
            s1.to_str().unwrap(),
            "--state",
            state.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        o1.status.success(),
        "{}",
        String::from_utf8_lossy(&o1.stdout)
    );
    // Pre-stroke hash: fixture-only run.
    let s0 = dir.join("s0.txt");
    std::fs::write(&s0, "fixture 3000\ndoc-hash\n").unwrap();
    let o0 = std::process::Command::new(cli)
        .args(["--script", s0.to_str().unwrap()])
        .output()
        .unwrap();
    let pre = String::from_utf8_lossy(&o0.stdout)
        .lines()
        .last()
        .unwrap()
        .to_string();
    let o2 = std::process::Command::new(tui)
        .args([
            "--script",
            s2.to_str().unwrap(),
            "--state",
            state.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        o2.status.success(),
        "{}",
        String::from_utf8_lossy(&o2.stdout)
    );
    let undone = String::from_utf8_lossy(&o2.stdout)
        .lines()
        .last()
        .unwrap()
        .to_string();
    assert_eq!(
        undone, pre,
        "separate TUI process undo restores pre-stroke hash"
    );
}

#[test]
fn dispatch_census_matches_command_census() {
    // The MCP face retired with the root fold-in (2026-12-25):
    // the root `lumen` server now serves this stack through its
    // mesh_call tool, dispatching through the same mcp_call
    // driven here, over a document seeded with the same fixture
    // the retired face started from. The census contract is
    // unchanged: every census name routes to a command (never
    // MeshUnknownTool), an unknown name refuses by name, and a
    // live call returns the doc hash.
    let mut ed: Option<MeshEditor> = Some(MeshEditor::new(sphere_fixture(1800)));
    for name in CAPABILITIES {
        let routed = mcp_call(&mut ed, name, &serde_json::json!({}));
        assert!(
            !matches!(&routed, Err(e) if e.starts_with("MeshUnknownTool")),
            "{name} must route through the dispatch: {routed:?}"
        );
    }
    let unknown = mcp_call(&mut ed, "mesh.bogus", &serde_json::json!({}));
    assert!(
        matches!(&unknown, Err(e) if e.starts_with("MeshUnknownTool")),
        "unknown name refuses by name: {unknown:?}"
    );
    let stroke = serde_json::json!({"tool":"Draw","samples":[{"pos":[1.0,0.3,0.0],"radius":0.35,"strength":0.4}],
        "radius_curve":[[0.0,1.0],[1.0,1.0]],"strength_curve":[[0.0,1.0],[1.0,1.0]],"falloff":"Smooth",
        "seed":7,"symmetry":"None","level":0,"sign":1.0,"mask_target":1.0});
    let call = mcp_call(
        &mut ed,
        "mesh.sculpt.draw",
        &serde_json::json!({"stroke": stroke}),
    );
    assert!(call.is_ok(), "dispatch call returns the doc hash: {call:?}");
}

#[test]
fn fixed_topology_and_weights_never_invalidated() {
    let base = sphere_fixture(4000);
    let (nv, nf) = (base.vertex_count(), base.faces.clone());
    let weights = base.skin_weights.clone();
    let mut ed = MeshEditor::new(base);
    for s in stroke_script(9) {
        ed.execute(&MeshCommand::Sculpt(s)).unwrap();
    }
    assert_eq!(ed.doc.vertex_count(), nv);
    assert_eq!(ed.doc.faces, nf);
    assert_eq!(
        ed.doc.skin_weights, weights,
        "sculpt never touches skin weights"
    );
}

#[test]
fn symmetry_mirrorx_on_symmetric_mesh() {
    // Two-vertex-pair symmetric quad mesh along the YZ plane.
    let pos = vec![
        [0.5, 0.0, 0.0],
        [-0.5, 0.0, 0.0],
        [0.5, 1.0, 0.0],
        [-0.5, 1.0, 0.0],
    ];
    let doc = MeshDoc::new(
        pos,
        vec![vec![0, 2, 3, 1]],
        vec![[0.0, 0.0]; 4],
        vec![0.0; 4],
        vec![[0, 0, 0, 0]; 4],
        vec![[1.0, 0.0, 0.0, 0.0]; 4],
    )
    .unwrap();
    let mut ed = MeshEditor::new(doc);
    let mut s = Stroke::simple(
        Tool::Draw,
        vec![StrokeSample {
            pos: [0.5, 0.0, 0.0],
            radius: 0.4,
            strength: 0.5,
        }],
    );
    s.symmetry = Symmetry::MirrorX;
    ed.execute(&MeshCommand::Sculpt(s)).unwrap();
    let d0 = ed.doc.positions[0][2].abs();
    let d1 = ed.doc.positions[1][2].abs();
    assert!(
        d0 > 0.0 && (d0 - d1).abs() <= 0.001 * 1.0,
        "mirrored displacement {d0} vs {d1}"
    );
}

#[test]
fn mask_blocks_deformation() {
    let base = sphere_fixture(2000);
    let mut ed = MeshEditor::new(base);
    // Fully mask vertex region near +X, then Draw there.
    let mut m = Stroke::simple(
        Tool::Mask,
        vec![StrokeSample {
            pos: [1.0, 0.0, 0.0],
            radius: 0.5,
            strength: 1.0,
        }],
    );
    m.mask_target = 1.0;
    ed.execute(&MeshCommand::Sculpt(m)).unwrap();
    let before = ed.doc.positions.clone();
    let d = Stroke::simple(
        Tool::Draw,
        vec![StrokeSample {
            pos: [1.0, 0.0, 0.0],
            radius: 0.2,
            strength: 1.0,
        }],
    );
    ed.execute(&MeshCommand::Sculpt(d)).unwrap();
    // The vertex exactly at the mask centre is fully masked: unmoved.
    let centre = before
        .iter()
        .enumerate()
        .max_by(|a, b| a.1[0].partial_cmp(&b.1[0]).unwrap())
        .unwrap()
        .0;
    if ed.doc.mask[centre] >= 0.99 {
        assert_eq!(ed.doc.positions[centre], before[centre]);
    }
}

#[test]
fn delta_bytes_scale_with_touched_not_document() {
    let mut small = MeshEditor::new(sphere_fixture(18_000));
    let mut big = MeshEditor::new(sphere_fixture(34_000));
    let s = || {
        Stroke::simple(
            Tool::Draw,
            vec![StrokeSample {
                pos: [1.0, 0.3, 0.0],
                radius: 0.35,
                strength: 0.3,
            }],
        )
    };
    small.execute(&MeshCommand::Sculpt(s())).unwrap();
    big.execute(&MeshCommand::Sculpt(s())).unwrap();
    assert!(small.last_delta_bytes > 0);
    // The bound: delta bytes track the TOUCHED set, not the
    // document — each delta is a small fraction of its own
    // document's canonical size, at both sizes, even though
    // the denser mesh's touched set is legitimately larger.
    for e in [&small, &big] {
        let doc_bytes = e.doc.canonical_bytes().len();
        assert!(
            e.last_delta_bytes * 10 < doc_bytes,
            "delta {} vs document {doc_bytes}",
            e.last_delta_bytes
        );
        assert!(e.last_touched < e.doc.vertex_count() / 4);
    }
}

#[test]
fn undo_redo_relational_reproduction() {
    let mut ed = MeshEditor::new(sphere_fixture(3000));
    let h0 = ed.doc.hash();
    for s in stroke_script(3) {
        ed.execute(&MeshCommand::Sculpt(s)).unwrap();
    }
    let h1 = ed.doc.hash();
    for _ in 0..7 {
        ed.execute(&MeshCommand::Undo).unwrap();
    }
    assert_eq!(ed.doc.hash(), h0);
    assert_eq!(
        ed.doc.canonical_bytes(),
        MeshEditor::new(sphere_fixture(3000)).doc.canonical_bytes()
    );
    for _ in 0..7 {
        ed.execute(&MeshCommand::Redo).unwrap();
    }
    assert_eq!(ed.doc.hash(), h1);
}

// ---- Item-10 cure: MirrorX path brushes are per-path (SS3.1) ----
// Regression tests for the defect behind the SS8(a) symmetry
// figure 0.457: apply_stroke concatenated the mirrored samples
// into one list, so Grab read its drag across the mirror join and
// Pinch built a polyline across it.

fn yz_quad_doc() -> MeshDoc {
    // Two-vertex-pair symmetric quad mesh along the YZ plane
    // (same fixture as symmetry_mirrorx_on_symmetric_mesh).
    MeshDoc::new(
        vec![
            [0.5, 0.0, 0.0],
            [-0.5, 0.0, 0.0],
            [0.5, 1.0, 0.0],
            [-0.5, 1.0, 0.0],
        ],
        vec![vec![0, 2, 3, 1]],
        vec![[0.0, 0.0]; 4],
        vec![0.0; 4],
        vec![[0, 0, 0, 0]; 4],
        vec![[1.0, 0.0, 0.0, 0.0]; 4],
    )
    .unwrap()
}

#[test]
fn symmetry_mirrorx_grab_drags_both_sides_by_the_recorded_drag() {
    let mut ed = MeshEditor::new(yz_quad_doc());
    let mut s = Stroke::simple(
        Tool::Grab,
        vec![
            StrokeSample {
                pos: [0.5, 0.0, 0.0],
                radius: 0.4,
                strength: 0.5,
            },
            StrokeSample {
                pos: [0.5, -0.3, 0.0],
                radius: 0.4,
                strength: 0.5,
            },
        ],
    );
    s.symmetry = Symmetry::MirrorX;
    ed.execute(&MeshCommand::Sculpt(s)).unwrap();
    // Anchor vertex (falloff 1 at d=0) moves by the recorded drag
    // (0, -0.3, 0) exactly; the mirror vertex moves by the
    // mirrored drag — the same vector here, the drag having no X.
    // The pre-cure code dragged vertex 0 by mirror(last) - first
    // = (-1.0, -0.3, 0) and never touched vertex 1.
    assert_eq!(ed.doc.positions[0], [0.5, -0.3, 0.0]);
    assert_eq!(ed.doc.positions[1], [-0.5, -0.3, 0.0]);
}

#[test]
fn symmetry_mirrorx_grab_single_sample_is_zero_drag() {
    let mut ed = MeshEditor::new(yz_quad_doc());
    let before = ed.doc.positions.clone();
    let mut s = Stroke::simple(
        Tool::Grab,
        vec![StrokeSample {
            pos: [0.5, 0.0, 0.0],
            radius: 0.4,
            strength: 0.5,
        }],
    );
    s.symmetry = Symmetry::MirrorX;
    ed.execute(&MeshCommand::Sculpt(s)).unwrap();
    // One sample per path: cumulative delta is zero on each path.
    // Pre-cure, the drag read mirror(a) - a = (-1, 0, 0).
    assert_eq!(ed.doc.positions, before);
}

#[test]
fn symmetry_mirrorx_pinch_pulls_toward_own_side_path() {
    // Six verts: two columns plus a mid pair. The Pinch path runs
    // up the +X column; each mid vertex must be pulled toward ITS
    // OWN side's path, so the pair's displacements mirror exactly.
    let pos = vec![
        [0.5, 0.0, 0.0],
        [-0.5, 0.0, 0.0],
        [0.5, 1.0, 0.0],
        [-0.5, 1.0, 0.0],
        [0.25, 0.5, 0.0],
        [-0.25, 0.5, 0.0],
    ];
    let doc = MeshDoc::new(
        pos,
        vec![vec![0, 4, 5, 1], vec![4, 2, 3, 5]],
        vec![[0.0, 0.0]; 6],
        vec![0.0; 6],
        vec![[0, 0, 0, 0]; 6],
        vec![[1.0, 0.0, 0.0, 0.0]; 6],
    )
    .unwrap();
    let mut ed = MeshEditor::new(doc);
    let mut s = Stroke::simple(
        Tool::Pinch,
        vec![
            StrokeSample {
                pos: [0.5, 0.0, 0.0],
                radius: 0.8,
                strength: 1.0,
            },
            StrokeSample {
                pos: [0.5, 1.0, 0.0],
                radius: 0.8,
                strength: 1.0,
            },
        ],
    );
    s.symmetry = Symmetry::MirrorX;
    ed.execute(&MeshCommand::Sculpt(s)).unwrap();
    let d_plus = [
        ed.doc.positions[4][0] - 0.25,
        ed.doc.positions[4][1] - 0.5,
        ed.doc.positions[4][2],
    ];
    let d_minus = [
        ed.doc.positions[5][0] + 0.25,
        ed.doc.positions[5][1] - 0.5,
        ed.doc.positions[5][2],
    ];
    assert!(
        d_plus[0] > 0.01,
        "+X mid pulled toward its path: {d_plus:?}"
    );
    assert!(
        (d_minus[0] + d_plus[0]).abs() <= 1e-6
            && (d_minus[1] - d_plus[1]).abs() <= 1e-6
            && (d_minus[2] - d_plus[2]).abs() <= 1e-6,
        "mirrored pinch displacements diverge: {d_plus:?} vs {d_minus:?}"
    );
}

// ---- §8(a) real-head leg — re-derived budget (closing-grill
// item 3, option 3B; Owner ruling 2026-12-26) ----
//
// SPEC §8(a)'s leg as written — max mirrored-pair displacement
// divergence ≤ 0.1% of head width — is unachievable on this
// real-head fixture by any spec-conformant implementation
// (item-10 record: hatch
// ~/workspace/gap-commissions-20261225/item10-symmetry.md): the
// fixture's own normal field is mirror-asymmetric (max mismatch
// 0.909008, mean 0.001583 over the 28,578 measured pairs), and
// the §3.4/§3.5 Draw/Inflate brushes read that field. The 0.1%
// leg stands for mirror-true fixtures; this test pins the
// second, stated budget for the real-head fixture, derived
// 2026-12-26 (full derivation in the item-10 record):
//
//   measured (cured machinery, this battery, this fixture)
//       0.085696481 — reproduces exactly, replay-stable
//   machinery bound ε ≤ 0.000036 — symmetric-input controls
//       are mirror-exact (sphere: Grab/Pinch/Smooth 0.000001,
//       Scrape 0.000007); on this fixture with the read
//       normals mirror-symmetrised, the Draw strokes hold
//       divergence ≤ 0.000036
//   fixture floor = measured − ε ≥ 0.085660, stated 0.0857
//       (dose-response vs retained normal asymmetry λ:
//       1.00→0.085696, 0.75→0.065175, 0.50→0.056906,
//       0.25→0.040481, 0.00→0.024350; the λ=0 remainder is
//       itself fixture-carried: ≤ 0.004368 of mask/pairing
//       terms through the shared Draw/Inflate arm, plus the
//       Smooth pass's neighbour averaging over the fixture's
//       non-mirrored triangulation, which §3 defines over
//       the mesh's own neighbours)
//   margin = 25% of floor = 0.0214 (≈600× ε; the pre-cure
//       defect this leg guards against signed at 0.457026,
//       4.3× this budget)
//   BUDGET = floor + margin = 0.107
//
// The per-path MirrorX semantics are pinned exactly by the
// three item-10 regression tests above; this leg is the
// battery-level guard on the real-head fixture.
#[test]
fn symmetry_real_head_fixture_within_rederived_budget() {
    use lumen_phase3::fixtures::{base_head_fixture, head_frame, run_sculpt_script};
    use std::collections::HashMap;
    let (base_ed, _level) = base_head_fixture();
    let (sculpted, _slevel) = run_sculpt_script();
    let base = &base_ed.doc;
    let sculpted = &sculpted.doc;
    // The measure-step3 bin's pairing and formula, verbatim:
    // quantised mirror lookup about x = cen[0], max over pairs
    // of |disp_i − mirror(disp_partner)| / head width.
    let (cen, rad) = head_frame(base);
    let key = |p: [f32; 3]| -> (i64, i64, i64) {
        (
            (p[0] * 20000.0).round() as i64,
            (p[1] * 20000.0).round() as i64,
            (p[2] * 20000.0).round() as i64,
        )
    };
    let mut index: HashMap<(i64, i64, i64), usize> = HashMap::new();
    for (i, p) in base.positions.iter().enumerate() {
        index.insert(key(*p), i);
    }
    let mut max_div = 0.0f32;
    let mut paired = 0usize;
    for (i, p) in base.positions.iter().enumerate() {
        let mirror = [2.0 * cen[0] - p[0], p[1], p[2]];
        if let Some(&j) = index.get(&key(mirror)) {
            paired += 1;
            let di = [
                sculpted.positions[i][0] - p[0],
                sculpted.positions[i][1] - p[1],
                sculpted.positions[i][2] - p[2],
            ];
            let pj = base.positions[j];
            let dj = [
                sculpted.positions[j][0] - pj[0],
                sculpted.positions[j][1] - pj[1],
                sculpted.positions[j][2] - pj[2],
            ];
            let mdj = [-dj[0], dj[1], dj[2]];
            let div =
                ((di[0] - mdj[0]).powi(2) + (di[1] - mdj[1]).powi(2) + (di[2] - mdj[2]).powi(2))
                    .sqrt();
            if div > max_div {
                max_div = div;
            }
        }
    }
    assert_eq!(paired, 28578, "fixture pairing of record");
    let frac = max_div / (2.0 * rad[0]);
    assert!(
        frac <= 0.107,
        "§8(a) real-head divergence {frac} exceeds the re-derived \
         budget 0.107 (floor 0.0857 + margin 0.0214)"
    );
}
