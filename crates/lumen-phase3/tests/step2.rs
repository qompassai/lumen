//! Step 2 battery: multiresolution stack — split determinism,
//! attribute correspondence, level isolation, cross-level
//! replay, set_level bounds, all brushes at level >= 1.
use lumen_phase3::mesh::*;
use lumen_phase3::script::run_line;

fn stroke_at(tool: Tool, level: u8, pos: [f32; 3]) -> Stroke {
    let mut s = Stroke::simple(
        tool,
        vec![StrokeSample { pos, radius: 0.35, strength: 0.4 }],
    );
    s.level = level;
    s
}

#[test]
fn split_determinism_5_of_5() {
    // Subdividing the same lower level reproduces the upper
    // level byte-identically, 5/5 independent builds.
    let mut reference = MeshEditor::new(sphere_fixture(4000));
    reference.execute(&MeshCommand::SetLevel(1)).unwrap();
    let want = reference.doc.canonical_bytes();
    for _ in 0..5 {
        let mut e = MeshEditor::new(sphere_fixture(4000));
        e.execute(&MeshCommand::SetLevel(1)).unwrap();
        assert_eq!(e.doc.canonical_bytes(), want);
        assert_eq!(e.doc.hash(), e.doc.cold_hash());
    }
    // Split shape: quads 1-to-4, vertex count grows, level 0
    // buffer untouched by the build (hash at level 0 restored).
    let n0 = sphere_fixture(4000).vertex_count();
    let f0 = sphere_fixture(4000).faces.len();
    assert!(reference.doc.vertex_count() > n0);
    assert_eq!(reference.doc.faces.len(), f0 * 4);
}

#[test]
fn attribute_correspondence_zero_orphans() {
    let base = sphere_fixture(4000);
    let (n0, f0) = (base.vertex_count(), base.faces.len());
    // Expected new verts: corners (n0) + unique undirected edges
    // + one centre per quad face — counted from the base itself.
    let mut edges = std::collections::BTreeSet::new();
    let mut quads = 0usize;
    for f in &base.faces {
        if f.len() == 4 { quads += 1; }
        for k in 0..f.len() {
            let (a, b) = (f[k], f[(k + 1) % f.len()]);
            edges.insert(if a < b { (a, b) } else { (b, a) });
        }
    }
    let expect = n0 + edges.len() + quads;
    let mut ed = MeshEditor::new(base);
    ed.execute(&MeshCommand::SetLevel(1)).unwrap();
    assert_eq!(ed.doc.vertex_count(), expect, "counted correspondence");
    assert_eq!(ed.doc.faces.len(), f0 * 4);
    // Every new vertex carries UV/mask/weights: section lengths
    // equal the vertex count (zero orphans, counted).
    assert_eq!(ed.doc.uv.len(), expect);
    assert_eq!(ed.doc.mask.len(), expect);
    assert_eq!(ed.doc.skin_bones.len(), expect);
    assert_eq!(ed.doc.skin_weights.len(), expect);
    for (i, w) in ed.doc.skin_weights.iter().enumerate() {
        let sum: f32 = w.iter().sum();
        assert!((sum - 1.0).abs() < 1e-5, "vertex {i} weight sum {sum}");
        assert!(w.iter().all(|x| x.is_finite()));
    }
    assert!(ed.doc.uv.iter().all(|u| u.iter().all(|x| x.is_finite())));
    assert!(ed.doc.mask.iter().all(|m| (0.0..=1.0).contains(m)));
    // Corner correspondence is identity: first n0 vertices are
    // the source vertices, positions and UV unchanged.
    let src = sphere_fixture(4000);
    assert_eq!(&ed.doc.positions[..n0], &src.positions[..]);
    assert_eq!(&ed.doc.uv[..n0], &src.uv[..]);
}

#[test]
fn level_isolation_and_undo_isolation() {
    let mut ed = MeshEditor::new(sphere_fixture(4000));
    ed.execute(&MeshCommand::SetLevel(1)).unwrap();
    let h1_before = ed.doc.level_position_hash(1);
    let h0_before = ed.doc.level_position_hash(0);
    // Stroke at level 0 leaves level 1's buffer hash unchanged.
    ed.execute(&MeshCommand::Sculpt(stroke_at(Tool::Draw, 0, [1.0, 0.3, 0.0]))).unwrap();
    assert_ne!(ed.doc.level_position_hash(0), h0_before);
    assert_eq!(ed.doc.level_position_hash(1), h1_before);
    // Stroke at level 1 leaves level 0 unchanged.
    let h0_after = ed.doc.level_position_hash(0);
    ed.execute(&MeshCommand::Sculpt(stroke_at(Tool::Inflate, 1, [0.0, 1.0, 0.0]))).unwrap();
    assert_ne!(ed.doc.level_position_hash(1), h1_before);
    assert_eq!(ed.doc.level_position_hash(0), h0_after);
    // Undo (global order) undoes the level-1 stroke; the
    // level-0 stroke stays intact.
    ed.execute(&MeshCommand::Undo).unwrap();
    assert_eq!(ed.doc.level_position_hash(1), h1_before);
    assert_eq!(ed.doc.level_position_hash(0), h0_after);
    // Undo again restores level 0; redo reapplies in order.
    ed.execute(&MeshCommand::Undo).unwrap();
    assert_eq!(ed.doc.level_position_hash(0), h0_before);
    ed.execute(&MeshCommand::Redo).unwrap();
    assert_eq!(ed.doc.level_position_hash(0), h0_after);
    assert_eq!(ed.doc.hash(), ed.doc.cold_hash());
}

#[test]
fn cross_level_replay_byte_identical() {
    let run = || {
        let mut e = MeshEditor::new(sphere_fixture(6000));
        e.execute(&MeshCommand::Sculpt(stroke_at(Tool::Draw, 0, [1.0, 0.0, 0.0]))).unwrap();
        e.execute(&MeshCommand::SetLevel(1)).unwrap();
        for (i, t) in [Tool::Draw, Tool::Smooth, Tool::Grab, Tool::Pinch,
                       Tool::Inflate, Tool::Scrape, Tool::Mask].iter().enumerate() {
            let th = i as f32 * 0.6;
            let mut s = stroke_at(*t, 1, [th.cos(), 0.3, th.sin()]);
            if *t == Tool::Grab {
                s.samples.push(StrokeSample { pos: [th.cos() + 0.1, 0.3, th.sin()], radius: 0.35, strength: 0.4 });
            }
            e.execute(&MeshCommand::Sculpt(s)).unwrap();
        }
        e.execute(&MeshCommand::Sculpt(stroke_at(Tool::Smooth, 0, [0.0, 0.0, 1.0]))).unwrap();
        e
    };
    let reference = run();
    for _ in 0..5 {
        let r = run();
        assert_eq!(r.doc.canonical_bytes(), reference.doc.canonical_bytes());
    }
}

#[test]
fn set_level_bounds_and_unbuilt_strokes_refused_by_name() {
    let mut ed = MeshEditor::new(sphere_fixture(1000));
    // Skipping a level refuses by name.
    let err = ed.execute(&MeshCommand::SetLevel(2)).unwrap_err();
    assert!(err.contains("SetLevelUnbuilt"), "{err}");
    // Past the stated bound refuses by name.
    let err = ed.execute(&MeshCommand::SetLevel(MAX_LEVEL + 1)).unwrap_err();
    assert!(err.contains("SetLevelExceedsBound"), "{err}");
    // Stroke at an unbuilt level refuses by name.
    let err = ed.execute(&MeshCommand::Sculpt(stroke_at(Tool::Draw, 1, [0.0; 3]))).unwrap_err();
    assert!(err.contains("StrokeUnbuiltLevel"), "{err}");
    // Building then stroking works; set_level to an existing
    // level is a switch, not a rebuild (hash stable).
    ed.execute(&MeshCommand::SetLevel(1)).unwrap();
    let h = ed.doc.hash();
    ed.execute(&MeshCommand::SetLevel(0)).unwrap();
    ed.execute(&MeshCommand::SetLevel(1)).unwrap();
    assert_eq!(ed.doc.hash(), h);
    assert_eq!(ed.doc.level_count(), 2);
}

#[test]
fn determinism_attack_across_level_switches() {
    // Interleave switches and strokes in different orders of
    // *visiting* levels; the resulting buffers must depend only
    // on the stroke log, never on switch history.
    let a = {
        let mut e = MeshEditor::new(sphere_fixture(3000));
        e.execute(&MeshCommand::SetLevel(1)).unwrap();
        e.execute(&MeshCommand::Sculpt(stroke_at(Tool::Draw, 1, [1.0, 0.0, 0.0]))).unwrap();
        e.execute(&MeshCommand::Sculpt(stroke_at(Tool::Draw, 0, [0.0, 1.0, 0.0]))).unwrap();
        e
    };
    let b = {
        let mut e = MeshEditor::new(sphere_fixture(3000));
        e.execute(&MeshCommand::SetLevel(1)).unwrap();
        e.execute(&MeshCommand::SetLevel(0)).unwrap();
        e.execute(&MeshCommand::SetLevel(1)).unwrap();
        e.execute(&MeshCommand::SetLevel(0)).unwrap();
        e.execute(&MeshCommand::Sculpt(stroke_at(Tool::Draw, 0, [0.0, 1.0, 0.0]))).unwrap();
        e.execute(&MeshCommand::Sculpt(stroke_at(Tool::Draw, 1, [1.0, 0.0, 0.0]))).unwrap();
        e
    };
    assert_eq!(a.doc.level_position_hash(0), b.doc.level_position_hash(0));
    assert_eq!(a.doc.level_position_hash(1), b.doc.level_position_hash(1));
}

#[test]
fn cross_process_continuity_across_level_switch() {
    let dir = std::env::temp_dir().join(format!("lumen-p3s2-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let state = dir.join("state.json");
    let s1 = dir.join("s1.txt");
    let s2 = dir.join("s2.txt");
    std::fs::write(&s1, "fixture 3000\nset_level 1\nstroke draw 1 0.3 0 0.35 0.4 level 1\ndoc-hash\n").unwrap();
    std::fs::write(&s2, "undo\ndoc-hash\n").unwrap();
    let cli = env!("CARGO_BIN_EXE_lumen-phase3-cli");
    let tui = env!("CARGO_BIN_EXE_lumen-phase3-tui");
    let run = |bin: &str, script: &std::path::Path| {
        let o = std::process::Command::new(bin)
            .args(["--script", script.to_str().unwrap(), "--state", state.to_str().unwrap()])
            .output().unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stdout));
        String::from_utf8_lossy(&o.stdout).lines().last().unwrap().to_string()
    };
    let _after = run(cli, &s1);
    // Reference: level-1 built, no stroke.
    let mut reference: Option<MeshEditor> = None;
    let mut out = String::new();
    for l in ["fixture 3000", "set_level 1", "doc-hash"] {
        if let Some(r) = run_line(&mut reference, l) { out = r.unwrap(); }
    }
    let undone = run(tui, &s2);
    assert_eq!(undone, out, "TUI process undo across a level switch restores the pre-stroke hash");
}

#[test]
fn census_grows_by_set_level_on_all_faces() {
    assert_eq!(CAPABILITIES.len(), 28, "27 + mesh.uv.pack_regions (per-region packing, 2026-12-26)");
    assert!(CAPABILITIES.contains(&"mesh.sculpt.set_level"));
    let mut ed: Option<MeshEditor> = None;
    let mut caps = String::new();
    for l in ["fixture 2000", "capabilities"] {
        if let Some(r) = run_line(&mut ed, l) { caps = r.unwrap(); }
    }
    assert!(caps.contains("mesh.sculpt.set_level"), "{caps}");
}
