//! Phase 2 measurement legs, as one JSON document:
//!  G-1 corpus-scale blend gate: a deterministic corpus of
//!    blend specs over the frozen clip set; every spec is
//!    double-compiled (byte-identical required) and its
//!    boundary contact error is measured against the per-clip
//!    single-track baseline.
//!  G-4 continuity: the measured boundary_max_step_milli of
//!    the Phase 1 multi-clip fixture shape, reported as a
//!    value (asserted positive and within CONTINUITY bound).
//!  G-2 reference vector: lumen's subject-primary segmented
//!    cel census on the two-subject fixture, for torogao to
//!    reconcile against.
//!  Falsifier leg: editor command throughput on a
//!    factory-scale document (2,000 bones, 20,000 weights).
use std::collections::BTreeMap;
use std::time::Instant;

use lumen_cel::census::{SegmentSpec, census_frame_segmented};
use lumen_cel::render::CelFrame;
use lumen_cel::spec::{CelMaterial, CelSpec};
use lumen_phase1::blend::{BlendMode, BlendSpec, Clip, Key, Track, CONTINUITY_MAX_STEP_MILLI};
use lumen_phase2::editor::{Editor, EditorCommand};

fn key(t: i64, v: i64) -> Key { Key { t_us: t, v_milli: v } }

fn corpus_spec(i: i64) -> BlendSpec {
    let mut a = BTreeMap::new();
    a.insert("arm.l".into(), vec![key(0, i % 500), key(100_000, 300 + i % 200)]);
    a.insert("foot.contact".into(), vec![key(0, 1000), key(100_000, 1000)]);
    let mut b = BTreeMap::new();
    b.insert("arm.l".into(), vec![key(0, 0), key(50_000, 400)]);
    b.insert("foot.contact".into(), vec![key(0, 0), key(50_000, 0)]);
    BlendSpec {
        format: "lumen-blend-spec/1".into(),
        duration_us: 200_000,
        clips: vec![
            Clip { name: "walk".into(), channels: a },
            Clip { name: "wave".into(), channels: b },
        ],
        tracks: vec![
            Track { clip: "walk".into(), start_us: 0, weight: vec![key(0, 1000)], mode: BlendMode::Normal, transition: None },
            Track {
                clip: "wave".into(),
                start_us: 50_000,
                weight: vec![key(0, 800)],
                mode: BlendMode::Additive,
                transition: Some(lumen_phase1::blend::Transition {
                    window_us: 50_000,
                    curve: vec![key(0, 0), key(50_000, 1000)],
                }),
            },
        ],
        ik: vec![],
    }
}

fn main() {
    // ---- G-1 corpus gate
    let corpus_n = 64i64;
    let mut max_boundary = 0i64;
    let mut max_contact_err = 0i64;
    let mut all_identical = true;
    for i in 0..corpus_n {
        let spec = corpus_spec(i);
        let f1 = spec.compile().expect("corpus spec compiles");
        let f2 = spec.compile().expect("corpus spec recompiles");
        if f1.canonical_bytes() != f2.canonical_bytes() { all_identical = false; }
        max_boundary = max_boundary.max(f1.boundary_max_step_milli);
        // Per-clip baseline: walk alone; contact error at the
        // boundary = blended contact step minus baseline step.
        let mut base = corpus_spec(i);
        base.tracks.truncate(1);
        let fb = base.compile().expect("baseline compiles");
        let blended = f1.channels.get("foot.contact").expect("contact channel");
        let basec = fb.channels.get("foot.contact").expect("baseline contact");
        let idx = 5usize; // 50_000 us / 10_000 sample step
        let err = ((blended[idx] - blended[idx - 1]) - (basec[idx] - basec[idx - 1])).abs();
        max_contact_err = max_contact_err.max(err);
    }
    // ---- G-4: the same corpus spec 0 IS the fixture shape;
    // report its measured boundary value.
    let g4 = corpus_spec(0).compile().expect("fixture compiles");
    let g4_value = g4.boundary_max_step_milli;
    assert!(g4_value > 0, "continuity value must be positive");
    assert!(g4_value <= CONTINUITY_MAX_STEP_MILLI);

    // ---- G-2 reference vector (subject-primary segments)
    let spec = CelSpec::law_default(
        3,
        0.99,
        vec![
            CelMaterial { name: "cloth".into(), base: [0.30, 0.42, 0.80] },
            CelMaterial { name: "skin".into(), base: [0.92, 0.72, 0.58] },
            CelMaterial { name: "hair".into(), base: [0.16, 0.12, 0.28] },
            CelMaterial { name: "torso".into(), base: [0.55, 0.20, 0.20] },
        ],
    );
    let bg = [0.93f32, 0.94, 0.96];
    let bgl = lumen_cel::law::colour_bytes(bg);
    let b = |m: usize, band: usize| lumen_cel::law::colour_bytes(spec.band_colour(m, band));
    let mut rgba: Vec<u8> = Vec::new();
    let push = |rgb: [u8; 3], n: usize, rgba: &mut Vec<u8>| {
        for _ in 0..n { rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]); }
    };
    // Subject A: cloth+skin bands; subject B: hair+torso bands.
    push(b(0, 2), 2000, &mut rgba); push(b(0, 1), 1000, &mut rgba); push(b(0, 0), 500, &mut rgba);
    push(b(1, 2), 1500, &mut rgba); push(b(1, 1), 700, &mut rgba); push(b(1, 0), 300, &mut rgba);
    push(b(2, 2), 1200, &mut rgba); push(b(2, 1), 600, &mut rgba); push(b(2, 0), 300, &mut rgba);
    push(b(3, 2), 1800, &mut rgba); push(b(3, 1), 900, &mut rgba); push(b(3, 0), 400, &mut rgba);
    while rgba.len() < 100 * 100 * 4 { rgba.extend_from_slice(&[bgl[0], bgl[1], bgl[2], 255]); }
    let frame = CelFrame { width: 100, height: 100, rgba };
    let segs = vec![
        SegmentSpec { name: "A".into(), materials: vec!["cloth".into(), "skin".into()] },
        SegmentSpec { name: "B".into(), materials: vec!["hair".into(), "torso".into()] },
    ];
    let rep = census_frame_segmented(&frame, &spec, bg, &segs);
    let seg_vec: Vec<String> = rep
        .segments
        .iter()
        .map(|s| format!("{}:{}:{}:{:.6}", s.name, s.pixels, s.distinct_values, s.top8_share))
        .collect();

    // ---- Falsifier leg: factory-scale editor throughput
    let mut ed = Editor::new();
    for i in 0..2000 {
        ed.execute(&EditorCommand::RigVariant { bone: format!("bone.{i}"), parent: Some("root".into()) })
            .expect("rig build");
    }
    for v in 0..20_000u32 {
        ed.execute(&EditorCommand::WeightPaint {
            vertex: v,
            bone: "shoulder.L".into(),
            weight_milli: 500,
        })
        .expect("weight build");
    }
    let t0 = Instant::now();
    let ops = 10_000u32;
    for v in 0..ops {
        ed.execute(&EditorCommand::WeightPaint {
            vertex: 100_000 + v,
            bone: "shoulder.L".into(),
            weight_milli: 600,
        })
        .expect("paint op");
    }
    let elapsed = t0.elapsed();
    let ops_per_sec = ops as f64 / elapsed.as_secs_f64();
    // Interactive-rate bar: a 60 fps frame budget is 16.6 ms;
    // the editor must sustain >= 10,000 simple command ops/s
    // (i.e. a full battery-scale edit burst inside one frame
    // budget many times over) on this hardware class.
    let interactive = ops_per_sec >= 10_000.0;

    println!(
        "{}",
        serde_json::json!({
            "g1_corpus_specs": corpus_n,
            "g1_double_compile_byte_identical": all_identical,
            "g1_max_boundary_step_milli": max_boundary,
            "g1_max_contact_error_milli": max_contact_err,
            "continuity_bound_milli": CONTINUITY_MAX_STEP_MILLI,
            "g4_boundary_max_step_milli": g4_value,
            "g2_two_subject_pass": rep.pass,
            "g2_segments": seg_vec,
            "g2_subject_pixels": rep.subject_pixels,
            "falsifier_doc_bones": ed.doc.bones.len(),
            "falsifier_doc_weights": ed.doc.weights.len(),
            "falsifier_ops": ops,
            "falsifier_elapsed_ms": elapsed.as_millis(),
            "falsifier_ops_per_sec": (ops_per_sec as i64),
            "falsifier_interactive_bar_ops_per_sec": 10000,
            "falsifier_interactive_reached": interactive,
        })
    );
}
