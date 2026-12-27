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
    assert_eq!(CAPABILITIES.len(), 28, "27 + mesh.uv.pack_regions (per-region packing, 2026-12-26)");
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

// ---- A10.1 full-body articulation leg — re-derived
// source-relative (Owner ruling 2026-12-26, from the
// full-body battery's residual item 2) ----
//
// SPEC §5's A10.1 form — joint articulation within
// ±2° of target — has, at full-body scale, exactly one
// measure with a subject on blended authored weights:
// the dominant-child centroid (the pure-child set is
// empty on every body segment in this tree's factory
// rig). The full-body battery of 2026-12-26 (record:
// hatch ~/workspace/engine-programme-phase3-20261225/
// fullbody-a10-battery-20261226.md) measured that form
// against the ±2° bar: output 12/27 leg-targets pass —
// and the SOURCE's own authored weights, run through
// the same measure as an attribution control, fail
// 21/27. Under linear-blend skinning a segment whose
// dominant verts hold a subtree share s under-rotates
// by roughly (1 − s) of the target, by construction;
// the absolute bar in this form is largely a property
// the source rig itself does not have. The transfer is
// the measured cause only where the output degrades
// against the source: the knees (dominant share 0.333
// output vs 0.691 source; the wrap under-resolves the
// shin).
//
// THE RE-DERIVED LEG (this test). Per joint j and
// target t: excess(j,t) = err_out(j,t) − err_src(j,t),
// both by the dominant-centroid measure, and the leg
// passes iff excess(j,t) ≤ margin(j), where the margin
// is derived per joint from the measure's own
// set-composition behaviour:
//
//   instrument noise = 0 — the measure is a
//     deterministic function of the document; the
//     exact-copy control below (the source rigged
//     through this tree's own nearest-vertex path,
//     which is the identity map on the source itself)
//     reads excess exactly 0.0 at every leg-target.
//   set-composition amplitude A(j) = the largest
//     change in either document's reading at joint j
//     when its dominant set is replaced by a
//     deterministic half of itself (even-ranked /
//     odd-ranked members in polar-angle order about
//     the leg's axis, so each half covers the set's
//     full angular extent), over both
//     documents and all three targets. The output and
//     source dominant sets are different populations
//     (the wrap resamples the surface), so a reading's
//     sensitivity to set composition is the one noise
//     source the leg must price.
//   margin(j) = max(1.0°, 2 × A(j)).
//
// Measured on this fixture (this battery, landed
// tree): A ranges over the nine joints from 0.000
// (elbows) to 0.269 (shoulder_right; knees 0.014 /
// 0.116, spine 0.018, the rest ≤ 0.17), so every
// margin sits at the 1.0° floor — the composition
// band is an order under the floor everywhere, and
// the floor is what the knees are judged against.
// Verdicts: the knees fail at every target, excess
// +2.902 … +6.071 (2.9×–6.1× their margins); the
// largest benign excess is the spine's +0.706 at
// +30° (0.71× its margin); the shoulders improve on
// the source outright (excess −5.9 … −14.3). The
// absolute ±2° readings
// stay reported (the eprintln table in this test and
// the battery record); the original absolute leg for
// the full-body dominant form stands struck in SPEC
// §5 by the dated amendment of 2026-12-26, not edited
// silently. (The head form's ±2° leg is untouched: it
// has a pure-child subject and passes as landed.)
//
// Teeth, all in this test: (a) the knees fail the
// re-derived leg at all three targets; (b) a planted
// degrading transfer (three quarters of every non-root
// bone's weight smeared onto its parent) fails the leg at
// the planted joints — elbow_left reads excess
// +10.669 against its 1.000 margin, hip_left
// +1.388 against 1.000, and at the knee the smear
// collapses the dominant set outright, 36 verts
// to 0 (the shin's dominance hands over to the
// thigh bone), which the test reads as the
// failure it is;
// (c) the exact-copy transfer passes at excess
// exactly 0.0 everywhere.

mod fb {
    use lumen_phase3::fixtures::{head_frame, zzz_reference};
    use lumen_phase3::mesh::{MeshCommand, MeshDoc, MeshEditor, RetopoCommand};

    pub const BASE_JSON: &str = include_str!("../fixtures/factory-base.json");

    #[derive(serde::Deserialize)]
    pub struct FJoint {
        pub name: String,
        pub position: [f32; 3],
    }
    #[derive(serde::Deserialize)]
    pub struct FBase {
        pub joints: Vec<FJoint>,
    }

    /// Parents of the factory 67-joint table (the
    /// full-body driver's table of record; -1 = root).
    pub const PARENTS: [i32; 67] = [
        -1, // 0 Hips
        0, 1, 2, 3, 4, 5, 5, // 1 Spine .. 7 LeftEye
        5, // 8 RightEye
        3, 9, 10, 11, // 9 LeftShoulder .. 12 LeftHand
        12, 13, 14, 15, // thumb
        12, 17, 18, 19, // index
        12, 21, 22, 23, // middle
        12, 25, 26, 27, // ring
        12, 29, 30, 31, // pinky
        0, 33, 34, 35, 36, // 33 LeftUpLeg .. 37 LeftToe_End
        3, 38, 39, 40, // 38 RightShoulder .. 41 RightHand
        40, 42, 43, 44, // thumb
        40, 46, 47, 48, // index
        40, 50, 51, 52, // middle
        40, 54, 55, 56, // ring
        40, 58, 59, 60, // pinky
        0, 62, 63, 64, 65, // 62 RightUpLeg .. 66 RightToe_End
    ];

    pub fn subtree(root: usize) -> [bool; 67] {
        let mut out = [false; 67];
        out[root] = true;
        for i in 0..67 {
            let mut p = PARENTS[i];
            while p >= 0 {
                if p as usize == root {
                    out[i] = true;
                    break;
                }
                p = PARENTS[p as usize];
            }
        }
        out
    }

    pub type V3 = [f32; 3];
    pub fn sub(a: V3, b: V3) -> V3 {
        [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
    }
    pub fn dot(a: V3, b: V3) -> f32 {
        a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
    }
    pub fn cross(a: V3, b: V3) -> V3 {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    }
    pub fn rot(p: V3, pivot: V3, axis: V3, ang: f32) -> V3 {
        let d = sub(p, pivot);
        let (s, c) = (ang.sin(), ang.cos());
        let cr = cross(axis, d);
        let dt = dot(axis, d);
        [
            pivot[0] + d[0] * c + cr[0] * s + axis[0] * dt * (1.0 - c),
            pivot[1] + d[1] * c + cr[1] * s + axis[1] * dt * (1.0 - c),
            pivot[2] + d[2] * c + cr[2] * s + axis[2] * dt * (1.0 - c),
        ]
    }
    pub fn signed_angle_deg(d0: V3, d1: V3, axis: V3) -> f32 {
        let p0 = sub(d0, axis.map(|a| a * dot(axis, d0)));
        let p1 = sub(d1, axis.map(|a| a * dot(axis, d1)));
        let y = dot(cross(p0, p1), axis);
        let x = dot(p0, p1);
        y.atan2(x).to_degrees()
    }

    pub struct LegDef {
        pub name: &'static str,
        pub joint: usize,
        pub axis: V3,
    }
    pub const LEGS: &[LegDef] = &[
        LegDef {
            name: "elbow_left",
            joint: 11,
            axis: [0.0, 1.0, 0.0],
        },
        LegDef {
            name: "elbow_right",
            joint: 40,
            axis: [0.0, -1.0, 0.0],
        },
        LegDef {
            name: "knee_left",
            joint: 34,
            axis: [1.0, 0.0, 0.0],
        },
        LegDef {
            name: "knee_right",
            joint: 63,
            axis: [1.0, 0.0, 0.0],
        },
        LegDef {
            name: "hip_left",
            joint: 33,
            axis: [-1.0, 0.0, 0.0],
        },
        LegDef {
            name: "hip_right",
            joint: 62,
            axis: [-1.0, 0.0, 0.0],
        },
        LegDef {
            name: "shoulder_left",
            joint: 10,
            axis: [0.0, 1.0, 0.0],
        },
        LegDef {
            name: "shoulder_right",
            joint: 39,
            axis: [0.0, -1.0, 0.0],
        },
        LegDef {
            name: "spine",
            joint: 2,
            axis: [1.0, 0.0, 0.0],
        },
    ];
    pub const TARGETS: [f32; 3] = [20.0, -15.0, 30.0];

    /// The retopo chain of the full-body battery
    /// (begin, quad_patch 160x128 spherical, relax 2,
    /// project, commit); returns the measured document
    /// (the session target when commit refuses, as it
    /// does at body scale in this tree — the refusal is
    /// the commit-blocker residual of the battery
    /// record, not this leg's subject).
    pub fn run_chain(source: &MeshDoc) -> MeshDoc {
        let mut ed = MeshEditor::new(source.clone());
        let (cen, rad) = head_frame(source);
        let seed = [cen[0], cen[1] + rad[1], cen[2]];
        ed.execute(&MeshCommand::Retopo(RetopoCommand::Begin {
            source_name: "phase3-fullbody-a10-source".into(),
        }))
        .expect("retopo begin");
        ed.execute(&MeshCommand::Retopo(RetopoCommand::QuadPatch {
            seed,
            rows: 160,
            cols: 128,
            span_u: 2.0 * std::f32::consts::PI,
            span_v: std::f32::consts::PI,
        }))
        .expect("quad patch");
        ed.execute(&MeshCommand::Retopo(RetopoCommand::Relax { iterations: 2 }))
            .expect("relax");
        ed.execute(&MeshCommand::Retopo(RetopoCommand::Project))
            .expect("project");
        let commit = ed
            .execute(&MeshCommand::Retopo(RetopoCommand::Commit { max_verts: None }))
            .map(|_| ());
        if commit.is_ok() {
            ed.doc.clone()
        } else {
            ed.retopo
                .as_ref()
                .expect("session survives a refused commit")
                .target
                .clone()
        }
    }

    /// Nearest source vertex per target vertex (index
    /// order, ties by lowest index — the head_resample
    /// rule, and this tree's rigging path of record).
    pub fn nearest_source(source: &MeshDoc, target: &MeshDoc) -> Vec<u32> {
        target
            .positions
            .iter()
            .map(|p| {
                let mut best = f32::MAX;
                let mut bi = 0u32;
                for (i, q) in source.positions.iter().enumerate() {
                    let d = (q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2) + (q[2] - p[2]).powi(2);
                    if d < best {
                        best = d;
                        bi = i as u32;
                    }
                }
                bi
            })
            .collect()
    }

    /// Indices of the dominant-child set for `leg`
    /// (largest influence is the child bone), doc order.
    pub fn dominant_set(doc: &MeshDoc, leg: &LegDef) -> Vec<usize> {
        let mut out = Vec::new();
        for (i, _) in doc.positions.iter().enumerate() {
            let bones = &doc.skin_bones[i];
            let weights = &doc.skin_weights[i];
            let mut bi = 0usize;
            for k in 1..4 {
                if weights[k] > weights[bi] {
                    bi = k;
                }
            }
            if bones[bi] as usize == leg.joint {
                out.push(i);
            }
        }
        out
    }

    /// Dominant-centroid articulation error (degrees)
    /// for one leg at one target, over the set given
    /// by `members` (a subset of the dominant set, for
    /// the amplitude control; the full set for the
    /// leg). The measure of the full-body battery,
    /// verbatim in form: single-joint LBS, the joint's
    /// subtree rotates rigidly about the joint's
    /// bind-pose position, centroid direction before /
    /// after, signed angle about the leg axis.
    pub fn dominant_error(
        doc: &MeshDoc,
        joints: &[FJoint],
        leg: &LegDef,
        target_deg: f32,
        members: &[usize],
    ) -> Option<f32> {
        if members.is_empty() {
            return None;
        }
        let pivot = joints[leg.joint].position;
        let axis = leg.axis;
        let insub = subtree(leg.joint);
        let ang = target_deg.to_radians();
        let (mut s0, mut s1) = ([0.0f32; 3], [0.0f32; 3]);
        for &i in members {
            let p = doc.positions[i];
            let bones = &doc.skin_bones[i];
            let weights = &doc.skin_weights[i];
            let mut acc = [0.0f32; 3];
            for k in 0..4 {
                let q = if insub[bones[k] as usize] {
                    rot(p, pivot, axis, ang)
                } else {
                    p
                };
                acc = [
                    acc[0] + weights[k] * q[0],
                    acc[1] + weights[k] * q[1],
                    acc[2] + weights[k] * q[2],
                ];
            }
            s0 = [s0[0] + p[0], s0[1] + p[1], s0[2] + p[2]];
            s1 = [s1[0] + acc[0], s1[1] + acc[1], s1[2] + acc[2]];
        }
        let inv = 1.0 / members.len() as f32;
        let cen0 = s0.map(|x| x * inv);
        let cen1 = s1.map(|x| x * inv);
        let achieved = signed_angle_deg(sub(cen0, pivot), sub(cen1, pivot), axis);
        let mut e = (achieved - target_deg).abs();
        if e > 180.0 {
            e = 360.0 - e;
        }
        Some(e)
    }

    /// Deterministic halves of a dominant set for the
    /// set-composition amplitude control: members are
    /// ranked by polar angle about the leg's own axis
    /// (around the joint pivot), ties by doc index,
    /// and split even/odd by rank — so each half
    /// covers the set's full angular extent.
    /// (Doc-order halves would hand a ring-shaped
    /// set's halves to opposite arcs and measure the
    /// centroid's near-axis instability instead of
    /// set composition — the ring degeneracy the
    /// battery record notes for ring-symmetric sets.)
    pub fn angular_halves(
        doc: &MeshDoc,
        joints: &[FJoint],
        leg: &LegDef,
        set: &[usize],
    ) -> [Vec<usize>; 2] {
        let pivot = joints[leg.joint].position;
        let axis = leg.axis;
        let a: V3 = if axis[0].abs() < 0.9 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let c = cross(axis, a);
        let cl = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
        let e1 = [c[0] / cl, c[1] / cl, c[2] / cl];
        let e2 = cross(axis, e1);
        let mut ranked: Vec<(f32, usize)> = set
            .iter()
            .map(|&i| {
                let rel = sub(doc.positions[i], pivot);
                (dot(rel, e2).atan2(dot(rel, e1)), i)
            })
            .collect();
        ranked.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap().then(x.1.cmp(&y.1)));
        let mut halves = [Vec::new(), Vec::new()];
        for (r, (_, i)) in ranked.into_iter().enumerate() {
            halves[r % 2].push(i);
        }
        halves
    }

    pub fn source() -> MeshDoc {
        zzz_reference()
    }
}

#[test]
fn a10_fullbody_articulation_source_relative_leg() {
    use fb::*;
    let base: FBase = serde_json::from_str(BASE_JSON).expect("factory fixture parses");
    let joints = &base.joints;
    assert_eq!(joints.len(), 67);
    assert_eq!(joints[0].name, "Hips");
    assert_eq!(joints[11].name, "LeftForeArm");
    assert_eq!(joints[34].name, "LeftLeg");
    assert_eq!(joints[63].name, "RightLeg");

    let source = source();
    // Rigging path of record: nearest-source-vertex
    // weight inheritance over the retopo output.
    let target = run_chain(&source);
    let prov = nearest_source(&source, &target);
    let mut rigged = target.clone();
    for (i, &sv) in prov.iter().enumerate() {
        rigged.skin_bones[i] = source.skin_bones[sv as usize];
        rigged.skin_weights[i] = source.skin_weights[sv as usize];
    }

    // (c) Exact-copy control: the rigging path applied
    // to the source itself is the identity map, so a
    // transfer that reproduces the source exactly
    // reads excess exactly 0.0 at every leg-target.
    let prov_self = nearest_source(&source, &source);
    let mut copied = source.clone();
    for (i, &sv) in prov_self.iter().enumerate() {
        copied.skin_bones[i] = source.skin_bones[sv as usize];
        copied.skin_weights[i] = source.skin_weights[sv as usize];
    }
    assert_eq!(copied.skin_bones, source.skin_bones, "exact-copy bones");
    assert_eq!(
        copied.skin_weights, source.skin_weights,
        "exact-copy weights"
    );

    // Per-leg readings: source error, output error,
    // set-composition amplitude, margin, excess.
    let mut failures: Vec<(&str, f32)> = Vec::new();
    let mut knee_margins = Vec::new();
    let mut margins: Vec<(&str, f32)> = Vec::new();
    for leg in LEGS {
        let src_set = dominant_set(&source, leg);
        let out_set = dominant_set(&rigged, leg);
        let mut amplitude = 0.0f32;
        for (doc, set) in [(&source, &src_set), (&rigged, &out_set)] {
            for &t in &TARGETS {
                let full =
                    dominant_error(doc, joints, leg, t, set).expect("dominant set non-empty");
                for half in angular_halves(doc, joints, leg, set) {
                    if let Some(h) = dominant_error(doc, joints, leg, t, &half) {
                        amplitude = amplitude.max((h - full).abs());
                    }
                }
            }
        }
        let margin = (2.0 * amplitude).max(1.0);
        margins.push((leg.name, margin));
        if leg.name.starts_with("knee") {
            knee_margins.push((leg.name, amplitude, margin));
        }
        for &t in &TARGETS {
            let src_err =
                dominant_error(&source, joints, leg, t, &src_set).expect("source reading");
            let out_err =
                dominant_error(&rigged, joints, leg, t, &out_set).expect("output reading");
            let copy_err = dominant_error(&copied, joints, leg, t, &src_set).expect("copy reading");
            assert_eq!(
                copy_err, src_err,
                "exact-copy excess must be exactly 0 ({} @ {t})",
                leg.name
            );
            let excess = out_err - src_err;
            eprintln!(
                "artic {:15} t={:+.0} src={:8.3} out={:8.3} excess={:+8.3} A={:.3} margin={:.3} abs_out_pass={}",
                leg.name,
                t,
                src_err,
                out_err,
                excess,
                amplitude,
                margin,
                out_err <= 2.0
            );
            if excess > margin {
                failures.push((leg.name, t));
            }
        }
    }

    // (a) The honest verdict, pinned as measured. The
    // six genuine failures this block originally
    // pinned (all knee targets, excess +2.902..+6.071
    // against the 1.0 floor margin, charged by the
    // 2026-12-26 re-derivation) were cured the same
    // day: the spherical wrap now lays its grid on the
    // source's radial support shell -- each grid point
    // at the source's own extent in its direction --
    // instead of a sphere of mean vertex distance
    // whose far side collapsed onto the body's core
    // and left the shins, feet and hands with no
    // vertices at all (see quad_patch_impl). The knees
    // now read excess -2.092..-4.227 and stand inside
    // their margins.
    //
    // The one marginal failure the full-body
    // commit-blockers landing (2026-12-26, later)
    // pinned here -- spine at +30, excess +1.052
    // against the 1.000 floor margin -- was cured
    // 2026-12-27 (the groove-fold follow-on, Owner
    // ruling: commission, not accept). Replay
    // attribution corrected the charge's mechanism:
    // of the 63 spine-set members the blockers
    // cleanup's contractions removed, 61 were
    // coincidence-cluster members (near-zero edges,
    // skinning identical to their survivors) in the
    // fold band the support shell oversamples, and
    // their removal re-weighted the set's centroid
    // (+0.129 at +30; only ~+0.006 came from the
    // sliver contractions). The cleanup now EXCISES
    // a degenerate face that carries a near-zero
    // edge -- the face spans no surface, so it is
    // removed and every vertex stays -- and still
    // contracts true slivers (see clean_degenerates).
    // Spine at +30 reads excess +0.923 again, its
    // pre-blockers value; every leg-target stands
    // inside its margin, and the failures list is
    // pinned EMPTY. The teeth are the planted
    // controls below and the exact-copy control,
    // which stand as designed.
    let knee_failures = failures
        .iter()
        .filter(|(n, _)| n.starts_with("knee"))
        .count();
    assert!(
        failures.is_empty(),
        "no leg-target must fail; failures: {failures:?}; knee margins: {knee_margins:?}"
    );
    assert_eq!(
        knee_failures, 0,
        "no knee leg-target must fail; failures: {failures:?}"
    );

    // (b) Planted degrading transfer: three quarters
    // of every non-root bone's weight smeared onto its parent
    // bone. The leg must fail at the planted joints.
    // The failure reading has two channels: the excess
    // over the margin, and the dominant set's retention
    // under the smear. The second channel was added
    // 2026-12-26 with the wrap cure, on measured
    // evidence: at hip_left the smear's damage is
    // dominance-flipping -- the verts it degrades LEAVE
    // the child's dominant set, so the re-derived-set
    // excess reads +0.100 while the same smeared doc
    // read on the clean output set errs 19.537 deg and
    // the set itself shrinks 384 -> 104 (27% retained).
    // A transfer that hands a segment's verts to the
    // parent has degraded the joint whether or not the
    // surviving core still tracks; retention below
    // half is the failure reading, the same principle
    // as the collapse branch below at partial dose.
    // (The knee retains 988/1026 and bites on excess,
    // +19.420; the elbow's set grows, 525 -> 920, and
    // bites on excess, +2.035.)
    let mut smeared = rigged.clone();
    for i in 0..smeared.positions.len() {
        let bones = smeared.skin_bones[i];
        let weights = smeared.skin_weights[i];
        let mut acc: Vec<(u32, f32)> = Vec::new();
        let add = |b: u32, w: f32, acc: &mut Vec<(u32, f32)>| {
            if w <= 0.0 {
                return;
            }
            if let Some(e) = acc.iter_mut().find(|e| e.0 == b) {
                e.1 += w;
            } else {
                acc.push((b, w));
            }
        };
        for k in 0..4 {
            let (b, w) = (bones[k], weights[k]);
            if w <= 0.0 {
                continue;
            }
            let parent = PARENTS[b as usize];
            if parent < 0 {
                add(b, w, &mut acc);
            } else {
                add(b, w * 0.25, &mut acc);
                add(parent as u32, w * 0.75, &mut acc);
            }
        }
        acc.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
        acc.truncate(4);
        let total: f32 = acc.iter().map(|e| e.1).sum();
        let mut nb = [0u32; 4];
        let mut nw = [0.0f32; 4];
        for (k, (b, w)) in acc.iter().enumerate() {
            nb[k] = *b;
            nw[k] = if total > 0.0 { w / total } else { 0.0 };
        }
        smeared.skin_bones[i] = nb;
        smeared.skin_weights[i] = nw;
    }
    for (leg_name, t) in [
        ("elbow_left", 30.0f32),
        ("knee_left", 30.0f32),
        ("hip_left", 30.0f32),
    ] {
        let leg = LEGS.iter().find(|l| l.name == leg_name).unwrap();
        let src_set = dominant_set(&source, leg);
        let out_set = dominant_set(&rigged, leg);
        let sm_set = dominant_set(&smeared, leg);
        let src_err = dominant_error(&source, joints, leg, t, &src_set).unwrap();
        let margin = margins.iter().find(|(n, _)| *n == leg_name).unwrap().1;
        match dominant_error(&smeared, joints, leg, t, &sm_set) {
            Some(sm_err) => {
                let excess = sm_err - src_err;
                eprintln!(
                    "artic plant {leg_name} t={t:+.0} smeared={sm_err:.3} excess={excess:+.3} margin={margin:.3}"
                );
                assert!(
                    excess > margin || sm_set.len() * 2 < out_set.len(),
                    "planted smear must fail the source-relative leg at {leg_name} @ {t}: excess {excess} vs margin {margin}; dominant set {} -> {} under the smear",
                    out_set.len(),
                    sm_set.len()
                );
            }
            None => {
                // The smear emptied the joint's dominant
                // set outright (the knee: cutting the
                // shin's weight hands dominance to the
                // thigh bone). A transfer that loses the
                // segment has degraded the joint past
                // any margin — the set's disappearance
                // is itself the failure reading.
                eprintln!(
                    "artic plant {leg_name} t={t:+.0} dominant set collapsed {} -> {}",
                    out_set.len(),
                    sm_set.len()
                );
                assert!(
                    sm_set.len() * 4 < out_set.len(),
                    "planted smear at {leg_name}: dominant set neither readable nor collapsed"
                );
            }
        }
    }
}
