//! Step 1 + Step 2 gate measurement legs as one JSON document:
//! replay 5/5 at 18k/34k/249,836-class, interactive rate at 34k,
//! delta-bound evidence (Step 1); split determinism, cross-level
//! replay at 18k/34k and a subdivided stress case, interactive
//! rate at the highest level on the 34k fixture (Step 2).
use lumen_phase3::mesh::{MeshCommand, MeshEditor, Stroke, StrokeSample, Tool, sphere_fixture};
use std::time::Instant;

fn script() -> Vec<Stroke> {
    lumen_phase3::mesh::stroke_script(0x9e37_79b9_7f4a_7c15)
}
fn replay(target: usize) -> (usize, bool, String) {
    let base = sphere_fixture(target);
    let n = base.vertex_count();
    let mut ed = MeshEditor::new(base.clone());
    for s in script() {
        ed.execute(&MeshCommand::Sculpt(s)).unwrap();
    }
    let want = ed.doc.canonical_bytes();
    let mut ok = 0;
    for _ in 0..5 {
        let mut r = MeshEditor::new(base.clone());
        for s in script() {
            r.execute(&MeshCommand::Sculpt(s)).unwrap();
        }
        if r.doc.canonical_bytes() == want {
            ok += 1;
        }
    }
    (n, ok == 5, format!("{ok}/5"))
}
fn at(tool: Tool, level: u8, pos: [f32; 3]) -> Stroke {
    let mut s = Stroke::simple(tool, vec![StrokeSample { pos, radius: 0.35, strength: 0.4 }]);
    s.level = level;
    s
}
/// Cross-level log: strokes at level 0, set_level 1, all seven
/// brushes at level 1, one more stroke back at level 0.
fn cross_level_run(target: usize) -> MeshEditor {
    let mut ed = MeshEditor::new(sphere_fixture(target));
    ed.execute(&MeshCommand::Sculpt(at(Tool::Draw, 0, [1.0, 0.0, 0.0]))).unwrap();
    ed.execute(&MeshCommand::SetLevel(1)).unwrap();
    for (i, t) in [Tool::Draw, Tool::Smooth, Tool::Grab, Tool::Pinch, Tool::Inflate, Tool::Scrape, Tool::Mask]
        .iter().enumerate()
    {
        let th = i as f32 * 0.6;
        let mut s = at(*t, 1, [th.cos(), 0.3, th.sin()]);
        if *t == Tool::Grab {
            s.samples.push(StrokeSample { pos: [th.cos() + 0.1, 0.3, th.sin()], radius: 0.35, strength: 0.4 });
        }
        ed.execute(&MeshCommand::Sculpt(s)).unwrap();
    }
    ed.execute(&MeshCommand::Sculpt(at(Tool::Smooth, 0, [0.0, 0.0, 1.0]))).unwrap();
    ed
}
fn cross_level_replay(target: usize) -> (usize, usize, bool, String) {
    let reference = cross_level_run(target);
    let mut probe = MeshEditor::new(sphere_fixture(target));
    probe.execute(&MeshCommand::SetLevel(1)).unwrap();
    let (verts0, verts1) = (sphere_fixture(target).vertex_count(), probe.doc.vertex_count());
    let want = reference.doc.canonical_bytes();
    let mut ok = 0;
    for _ in 0..5 {
        if cross_level_run(target).doc.canonical_bytes() == want {
            ok += 1;
        }
    }
    (verts0, verts1, ok == 5, format!("{ok}/5"))
}
fn main() {
    let mut replay_rows = Vec::new();
    for target in [18_000usize, 34_000, 249_836] {
        let (n, ok, frac) = replay(target);
        replay_rows.push(format!(
            "{{\"target\":{target},\"verts\":{n},\"replay\":\"{frac}\",\"identical\":{ok}}}"
        ));
    }
    // Interactive rate: single-sample Draw strokes on 34k.
    let mut ed = MeshEditor::new(sphere_fixture(34_000));
    let verts = ed.doc.vertex_count();
    let cmds = 120usize;
    let t0 = Instant::now();
    for i in 0..cmds {
        let th = i as f32 * 0.05;
        let s = Stroke::simple(
            Tool::Draw,
            vec![StrokeSample {
                pos: [th.cos(), 0.3, th.sin()],
                radius: 0.35,
                strength: 0.3,
            }],
        );
        ed.execute(&MeshCommand::Sculpt(s)).unwrap();
    }
    let elapsed_us = t0.elapsed().as_micros() as f64;
    let mean_us = elapsed_us / cmds as f64;
    let rate = cmds as f64 / (elapsed_us / 1e6);
    // Delta bound: same stroke on 18k vs 249k — delta tracks touched.
    let mut deltas = Vec::new();
    for target in [18_000usize, 249_836] {
        let mut e = MeshEditor::new(sphere_fixture(target));
        let s = Stroke::simple(
            Tool::Draw,
            vec![StrokeSample {
                pos: [1.0, 0.3, 0.0],
                radius: 0.35,
                strength: 0.3,
            }],
        );
        e.execute(&MeshCommand::Sculpt(s)).unwrap();
        deltas.push(format!(
            "{{\"target\":{target},\"verts\":{},\"touched\":{},\"delta_bytes\":{}}}",
            e.doc.vertex_count(),
            e.last_touched,
            e.last_delta_bytes
        ));
    }
    // ---- Step 2 legs ----
    // Split determinism 5/5 on the 34k base.
    let mut split_ref = MeshEditor::new(sphere_fixture(34_000));
    split_ref.execute(&MeshCommand::SetLevel(1)).unwrap();
    let split_want = split_ref.doc.canonical_bytes();
    let split_verts = split_ref.doc.vertex_count();
    let mut split_ok = 0;
    for _ in 0..5 {
        let mut e = MeshEditor::new(sphere_fixture(34_000));
        e.execute(&MeshCommand::SetLevel(1)).unwrap();
        if e.doc.canonical_bytes() == split_want {
            split_ok += 1;
        }
    }
    // Cross-level replay at 18k and 34k.
    let mut xl_rows = Vec::new();
    for target in [18_000usize, 34_000] {
        let (v0, v1, ok, frac) = cross_level_replay(target);
        xl_rows.push(format!(
            "{{\"target\":{target},\"verts_l0\":{v0},\"verts_l1\":{v1},\"replay\":\"{frac}\",\"identical\":{ok}}}"
        ));
    }
    // Subdivided stress: a 62,000-target base subdivided to a
    // ~249,836-class level 1 (the stress class at the LEVEL,
    // stated as such), cross-level replay 5/5.
    let (sv0, sv1, sok, sfrac) = cross_level_replay(62_000);
    // Interactive bar at the highest gate level: Draw commands
    // at level 1 on the 34k-class fixture (level-1 mesh).
    let mut hi = MeshEditor::new(sphere_fixture(34_000));
    hi.execute(&MeshCommand::SetLevel(1)).unwrap();
    let hi_verts = hi.doc.vertex_count();
    let t1 = Instant::now();
    for i in 0..cmds {
        let th = i as f32 * 0.05;
        let s = at(Tool::Draw, 1, [th.cos(), 0.3, th.sin()]);
        let mut s = s;
        s.samples[0].strength = 0.3;
        hi.execute(&MeshCommand::Sculpt(s)).unwrap();
    }
    let hi_elapsed = t1.elapsed().as_micros() as f64;
    let hi_mean = hi_elapsed / cmds as f64;
    let hi_rate = cmds as f64 / (hi_elapsed / 1e6);
    println!(
        "{{\"replay\":[{}],\"interactive_34k\":{{\"verts\":{verts},\"commands\":{cmds},\"mean_us\":{mean_us:.1},\"commands_per_s\":{rate:.1},\"bar_us\":16667,\"pass\":{}}},\"delta\":[{}],\"step2\":{{\"split_determinism\":{{\"base_target\":34000,\"level1_verts\":{split_verts},\"replay\":\"{split_ok}/5\",\"identical\":{}}},\"cross_level_replay\":[{}],\"stress_subdivided\":{{\"base_target\":62000,\"verts_l0\":{sv0},\"verts_l1\":{sv1},\"replay\":\"{sfrac}\",\"identical\":{sok}}},\"interactive_level1_34k\":{{\"verts\":{hi_verts},\"commands\":{cmds},\"mean_us\":{hi_mean:.1},\"commands_per_s\":{hi_rate:.1},\"bar_us\":16667,\"pass\":{}}}}}}}",
        replay_rows.join(","),
        mean_us <= 16_667.0,
        deltas.join(","),
        split_ok == 5,
        xl_rows.join(","),
        hi_mean <= 16_667.0,
    );
}
