//! Phase 2 measurement legs, as one JSON document:
//!  G-1 corpus-scale blend gate (cures F-1 + F-2): the frozen
//!    clip corpus of record — 64 blend-spec FILES under
//!    `fixtures/clip-corpus/` — is read from disk; every spec
//!    is double-compiled (byte-identical required) and its
//!    contact error against the dominant normal clip compiled
//!    alone is sampled at every blend boundary. The planted
//!    control (deliberately sliding contact) must read
//!    nonzero and is excluded from the gate statistics.
//!  G-4 continuity: the measured boundary_max_step_milli of
//!    corpus spec 0 (from its frozen file), reported as a
//!    value (asserted positive and within CONTINUITY bound).
//!  G-2 reference vector: lumen's subject-primary segmented
//!    cel census on the two-subject fixture, for torogao to
//!    reconcile against.
//!  Falsifier leg: editor command throughput on a
//!    factory-scale document (2,002 bones, 30,000 weights).
use std::time::Instant;

use lumen_cel::census::{SegmentSpec, census_frame_segmented};
use lumen_cel::render::CelFrame;
use lumen_cel::spec::{CelMaterial, CelSpec};
use lumen_phase1::blend::{BlendSpec, CONTINUITY_MAX_STEP_MILLI};
use lumen_phase2::corpus::{contact_error, control_spec};
use lumen_phase2::editor::{Editor, EditorCommand};

fn main() {
    // ---- G-1 corpus gate, over the frozen files (F-2)
    let corpus_dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures").join("clip-corpus");
    let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(&corpus_dir)
        .expect("frozen corpus dir reads")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name().map(|n| n.to_string_lossy().starts_with("spec-")).unwrap_or(false)
        })
        .collect();
    files.sort();
    assert_eq!(files.len(), 64, "the frozen corpus holds exactly 64 spec files");
    let mut max_boundary = 0i64;
    let mut max_contact_err = 0i64;
    let mut contact_sum = 0i64;
    let mut contact_samples = 0usize;
    let mut all_identical = true;
    let mut first_spec: Option<BlendSpec> = None;
    for path in &files {
        let text = std::fs::read_to_string(path).expect("corpus file reads");
        let spec = BlendSpec::parse(&text).expect("corpus file parses and validates");
        if first_spec.is_none() {
            first_spec = Some(spec.clone());
        }
        let f1 = spec.compile().expect("corpus spec compiles");
        let f2 = spec.compile().expect("corpus spec recompiles");
        if f1.canonical_bytes() != f2.canonical_bytes() {
            all_identical = false;
        }
        max_boundary = max_boundary.max(f1.boundary_max_step_milli);
        let (max, sum, n) = contact_error(&spec);
        max_contact_err = max_contact_err.max(max);
        contact_sum += sum;
        contact_samples += n;
    }
    let corpus_n = files.len() as i64;
    let mean_contact_err =
        if contact_samples > 0 { contact_sum as f64 / contact_samples as f64 } else { 0.0 };
    // Planted control (F-1): deliberately sliding contact must
    // read NONZERO; excluded from the gate statistics above.
    let (control_max, _, _) = contact_error(&control_spec());
    assert!(control_max > 0, "planted control must read nonzero contact error");

    // ---- G-4: corpus spec 0 (frozen file) IS the fixture
    // shape; report its measured boundary value.
    let g4 = first_spec.expect("corpus holds spec 0").compile().expect("fixture compiles");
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
            "g1_corpus_mode": "files",
            "g1_double_compile_byte_identical": all_identical,
            "g1_max_boundary_step_milli": max_boundary,
            "g1_max_contact_error_milli": max_contact_err,
            "g1_mean_contact_error_milli": mean_contact_err,
            "g1_contact_samples": contact_samples,
            "g1_contact_control_error_milli": control_max,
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
