//! Step 1 gate measurement legs as one JSON document:
//! replay 5/5 at 18k/34k/249,836-class, interactive rate at
//! 34k, delta-bound evidence. Artefact of record for the
//! parity-ledger entry.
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
    println!(
        "{{\"replay\":[{}],\"interactive_34k\":{{\"verts\":{verts},\"commands\":{cmds},\"mean_us\":{mean_us:.1},\"commands_per_s\":{rate:.1},\"bar_us\":16667,\"pass\":{}}},\"delta\":[{}]}}",
        replay_rows.join(","),
        mean_us <= 16_667.0,
        deltas.join(",")
    );
}
