//! Gates for the auto-rig front end (GRILL §5, SFW leg).
//! Specimens are synthetic, programmatically generated layer
//! stacks with construction-known values. Stated tolerance:
//! anchors ±2 px, strand tips ±4 px (k=41 smoothing), strand
//! counts exact. Half validation / half adversarial.

use lumen_live2d::eval::{ParamState, evaluate};
use lumen_live2d::moc3::parse_moc3;
use lumen_live2d::spec::Spec;
use lumen_live2d::write::build_moc3;
use lumen_live2d_autorig::*;

const W: u32 = 200;
const H: u32 = 160;

fn layer(name: &str, paint: impl Fn(u32, u32) -> bool) -> LayerInput {
    let mut rgba = vec![0u8; (W * H * 4) as usize];
    for y in 0..H {
        for x in 0..W {
            if paint(x, y) {
                let i = ((y * W + x) * 4) as usize;
                rgba[i] = 200;
                rgba[i + 1] = 180;
                rgba[i + 2] = 160;
                rgba[i + 3] = 255;
            }
        }
    }
    LayerInput::new(name, W, H, rgba).unwrap()
}

fn rect(x0: u32, y0: u32, x1: u32, y1: u32) -> impl Fn(u32, u32) -> bool {
    move |x, y| x >= x0 && x <= x1 && y >= y0 && y <= y1
}

/// Specimen A: full stack. Face carries a 9-px dust speck at
/// (10..12, 10..12) that hygiene must remove. No eye_close and
/// no mouth_close: closed-line fallback is not taken (eye_close
/// absent -> fallback IS taken for closed line; see gate 2).
fn specimen_a() -> Vec<LayerInput> {
    let hair_bottom = |x: u32| -> i32 {
        // Three downward tips at x = 65, 100, 135.
        let mut b = 52i32;
        for c in [65i32, 100, 135] {
            let d = (x as i32 - c).abs();
            if d < 18 {
                b = b.max(52 + (36 - 2 * d));
            }
        }
        b
    };
    vec![
        layer("back hair", rect(50, 5, 150, 140)),
        layer("face", |x, y| {
            rect(60, 50, 140, 130)(x, y) || rect(10, 10, 12, 12)(x, y)
        }),
        layer("eyewhite", |x, y| {
            rect(75, 80, 95, 92)(x, y) || rect(105, 80, 125, 92)(x, y)
        }),
        layer("irides", |x, y| {
            rect(82, 82, 90, 90)(x, y) || rect(112, 82, 120, 90)(x, y)
        }),
        layer("mouth", rect(92, 112, 108, 120)), // bare mouth -> mouth_open
        layer("neck", rect(92, 130, 108, 145)),
        layer("body", rect(50, 145, 150, 159)),
        layer("front hair", move |x, y| {
            (40..=160).contains(&x) && y >= 10 && (y as i32) <= hair_bottom(x)
        }),
        layer("sparkle", rect(98, 60, 102, 64)), // unknown, inside the face box
        layer("hair", rect(155, 20, 165, 60)),   // bare hair, listed after face -> back hair
    ]
}

// ---- Validation gates ----

#[test]
fn gate1_classification_matches_hand_table() {
    let layers = specimen_a();
    let classes = classify(&layers);
    let get = |name: &str| classes.iter().find(|c| c.layer == name).unwrap().clone();
    // (slot, group, depth, split)
    let face = get("face");
    assert_eq!(face.slot.as_deref(), Some("face"));
    assert_eq!(face.group, Group::Head);
    assert_eq!(face.depth, 1.00);
    assert!(!face.split);
    let white = get("eyewhite");
    assert_eq!(white.slot.as_deref(), Some("eyewhite"));
    assert!(white.split);
    assert_eq!(white.fade, Some(FadeClass::EyeOpen));
    let mouth = get("mouth");
    assert_eq!(
        mouth.slot.as_deref(),
        Some("mouth_open"),
        "bare mouth -> mouth_open"
    );
    assert_eq!(mouth.fade, Some(FadeClass::MouthOpen));
    let hair = get("hair");
    assert_eq!(
        hair.slot.as_deref(),
        Some("back hair"),
        "bare hair after face -> back hair"
    );
    let front = get("front hair");
    assert_eq!(front.depth, 1.20);
    assert_eq!(front.physics, Some(PhysicsClass::Hair));
    // Unknown layer: reported, never silently placed.
    let sparkle = get("sparkle");
    assert_eq!(sparkle.slot, None);
    assert!(sparkle.warning.is_some());
    assert!(sparkle.group_guessed);
    assert_eq!(
        sparkle.group,
        Group::Head,
        "centroid inside face box -> head guess"
    );
    // Table shape: exactly 29 slots, record endpoints.
    assert_eq!(slot_table().len(), 29);
    assert_eq!(
        slot_table()
            .iter()
            .find(|s| s.name == "wings")
            .unwrap()
            .depth,
        0.48
    );
    assert_eq!(
        slot_table()
            .iter()
            .find(|s| s.name == "ahoge")
            .unwrap()
            .depth,
        1.30
    );
}

#[test]
fn gate1_split_parts_lr_by_face_centre() {
    let out = build_rig(&specimen_a(), "SpecimenA").unwrap();
    let ids: Vec<&str> = out.report.parts.iter().map(|p| p.id.as_str()).collect();
    assert!(
        ids.contains(&"eyewhite_L") && ids.contains(&"eyewhite_R"),
        "{ids:?}"
    );
    assert!(
        ids.contains(&"irides_L") && ids.contains(&"irides_R"),
        "{ids:?}"
    );
    // Dust removed: the face part's bbox is the true face box
    // (+2 pad), not the dust speck at (10,10).
    let face = out.report.parts.iter().find(|p| p.id == "face").unwrap();
    assert_eq!(face.slot, "face");
    assert_eq!(out.report.anchors.face_box, [60, 50, 140, 130]);
    let _ = face;
}

#[test]
fn gate2_anchors_within_tolerance_and_fallbacks_named() {
    let out = build_rig(&specimen_a(), "SpecimenA").unwrap();
    let a = &out.report.anchors;
    assert_eq!(a.face_box, [60, 50, 140, 130]);
    assert!(
        (a.face_centroid[0] - 100.0).abs() <= 2.0,
        "{:?}",
        a.face_centroid
    );
    assert!((a.face_centroid[1] - 90.0).abs() <= 2.0);
    assert!((a.face_scale - 81.0 / 333.0).abs() < 0.01);
    assert_eq!(a.eyes.len(), 2);
    let left = &a.eyes[0];
    assert_eq!(left.box_px, [75, 80, 95, 92]);
    assert!((left.iris_centroid[0] - 86.0).abs() <= 2.0);
    assert!((left.iris_centroid[1] - 86.0).abs() <= 2.0);
    // No eye_close layers: closed line = 62% down the eye box =
    // 80 + 0.62*12 = 87.44, and the fallback is named.
    assert!(
        (left.closed_line_y - 87.44).abs() <= 2.0,
        "{}",
        left.closed_line_y
    );
    assert!(
        a.fallbacks
            .iter()
            .any(|f| f == "closed_line_from_eye_box_62_L"),
        "{:?}",
        a.fallbacks
    );
    assert!(
        a.fallbacks
            .iter()
            .any(|f| f == "closed_line_from_eye_box_62_R")
    );
    assert_eq!(a.mouth_box, Some([92, 112, 108, 120]));
    // Neck pivot: centroid x 100, 85% down the neck box 130..145.
    let neck = a.neck_pivot.unwrap();
    assert!(
        (neck[0] - 100.0).abs() <= 2.0 && (neck[1] - (130.0 + 0.85 * 15.0)).abs() <= 2.0,
        "{neck:?}"
    );
    // Body pivot at the canvas bottom.
    assert_eq!(a.body_pivot[1], 160.0);
}

#[test]
fn gate2_strands_on_front_hair() {
    let out = build_rig(&specimen_a(), "SpecimenA").unwrap();
    let strands: Vec<_> = out
        .report
        .strands
        .iter()
        .filter(|s| s.part == "front_hair")
        .collect();
    assert_eq!(
        strands.len(),
        3,
        "three constructed tips -> three strands: {:?}",
        strands.len()
    );
    for (s, want_x) in strands.iter().zip([65.0f32, 100.0, 135.0]) {
        assert!(
            (s.tip[0] - want_x).abs() <= 4.0,
            "tip x {} vs {want_x}",
            s.tip[0]
        );
        assert!(
            s.tip[1] > 55.0,
            "tip is the deep point of the smoothed profile, got y={}",
            s.tip[1]
        );
        assert!(s.path.len() >= 2 && s.path.len() <= 16);
        assert_eq!(
            s.path.first().unwrap()[2],
            0.0,
            "along-parameter starts at root u=0"
        );
        assert_eq!(
            s.path.last().unwrap()[2],
            1.0,
            "along-parameter ends at tip u=1"
        );
        assert!(s.root[1] < s.tip[1], "root above tip");
        assert!(s.length_px > 20.0);
    }
}

#[test]
fn gate2_outlines_for_eyewhites_and_mouth() {
    let out = build_rig(&specimen_a(), "SpecimenA").unwrap();
    let white = out
        .report
        .outlines
        .iter()
        .find(|o| o.part == "eyewhite_L")
        .expect("eyewhite outline");
    assert!(!white.columns.is_empty());
    // Outline coordinates are part-local: eyewhite_L's crop
    // origin is (73, 78), so the painted rows 80..92 are local
    // 2..14 with centre 8.
    for c in &white.columns {
        assert!(
            (c[1] - 2.0).abs() <= 2.0 && (c[2] - 14.0).abs() <= 2.0,
            "column {c:?}"
        );
        assert!((c[3] - 8.0).abs() <= 2.0);
    }
    let mouth = out
        .report
        .outlines
        .iter()
        .find(|o| o.part == "mouth_open")
        .expect("mouth outline");
    // mouth_open crop origin is (90, 110): rows 112..120 -> local 2..10.
    assert!(
        mouth
            .columns
            .iter()
            .all(|c| (c[1] - 2.0).abs() <= 2.0 && (c[2] - 10.0).abs() <= 2.0)
    );
}

#[test]
fn gate3_mesh_coverage_cap_and_twin_identical() {
    let a = build_rig(&specimen_a(), "SpecimenA").unwrap();
    for p in &a.report.parts {
        assert_eq!(
            p.kept_cells, p.painted_cells,
            "part {} dropped a painted cell",
            p.id
        );
        assert!(p.vertices > 0);
    }
    assert!(
        a.report.total_vertices <= 65_000,
        "cap: {}",
        a.report.total_vertices
    );
    let b = build_rig(&specimen_a(), "SpecimenA").unwrap();
    assert_eq!(
        serde_json::to_string(&a.spec_document).unwrap(),
        serde_json::to_string(&b.spec_document).unwrap(),
        "twin emission byte-identical"
    );
    assert_eq!(a.report.spec_sha256, b.report.spec_sha256);
}

#[test]
fn gate4_round_trip_through_lumen_live2d_reader_and_evaluator() {
    let out = build_rig(&specimen_a(), "SpecimenA").unwrap();
    // The reader: lumen-live2d's own Spec::parse + validate.
    let parsed = Spec::parse(&out.spec_document).unwrap();
    parsed.validate().unwrap();
    assert_eq!(parsed, out.spec);
    // Through the moc3 writer and binary reader, then evaluate.
    let bytes = build_moc3(&parsed).unwrap();
    let model = parse_moc3(&bytes).unwrap();
    let rest = evaluate(&model, &ParamState::defaults(&model));
    let mut swept_state = ParamState::defaults(&model);
    swept_state.set(&model, "ParamAngleX", 30.0).unwrap();
    let swept = evaluate(&model, &swept_state);
    let moved = rest
        .iter()
        .zip(&swept)
        .any(|(r, s)| r.positions != s.positions);
    assert!(moved, "parameter sweep must move the rigged parts");
    // Twin evaluation byte-identical.
    let again = evaluate(&model, &swept_state);
    assert!(
        swept
            .iter()
            .zip(&again)
            .all(|(a, b)| a.positions == b.positions && a.opacity == b.opacity)
    );
}

#[test]
fn gate_png_stack_loader_round_trip() {
    let dir = std::env::temp_dir().join(format!("autorig-png-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for l in specimen_a() {
        write_png(
            &dir.join(format!("{}.png", l.name)),
            l.width,
            l.height,
            &l.rgba,
        )
        .unwrap();
    }
    let loaded = load_png_stack(&dir).unwrap();
    assert_eq!(loaded.len(), specimen_a().len());
    let out = build_rig(&loaded, "SpecimenA").unwrap();
    assert_eq!(out.report.anchors.face_box, [60, 50, 140, 130]);
    let _ = std::fs::remove_dir_all(&dir);
}

// ---- Adversarial gates ----

#[test]
fn adv_empty_and_mismatched_stacks_refused() {
    assert!(build_rig(&[], "X").is_err());
    let mut bad = specimen_a();
    bad.push(LayerInput::new("extra", 10, 10, vec![0; 400]).unwrap());
    assert!(build_rig(&bad, "X").is_err(), "mismatched canvas refused");
    assert!(
        LayerInput::new("bad", 4, 4, vec![0; 10]).is_err(),
        "short buffer refused"
    );
}

#[test]
fn adv_no_face_no_rig() {
    let layers = vec![layer("body", rect(50, 100, 150, 159))];
    assert!(
        build_rig(&layers, "X").is_err(),
        "anchors need a face; refusal is named"
    );
}

#[test]
fn adv_dust_only_layer_vanishes() {
    // A layer whose only paint is a <40px component is cleaned
    // to nothing and builds no part.
    let mut layers = specimen_a();
    layers.push(layer("ahoge", rect(20, 20, 22, 22)));
    let out = build_rig(&layers, "SpecimenA").unwrap();
    assert!(
        out.report.parts.iter().all(|p| p.slot != "ahoge"),
        "dust-only ahoge must not become a part"
    );
}

#[test]
fn adv_name_normalisation_attacks() {
    assert_eq!(normalize_name("Front Hair_2").0, "fronthair");
    assert_eq!(normalize_name("Front Hair_2").1, Some(2));
    assert_eq!(normalize_name("前髪のコピー").0, "前髪");
    assert_eq!(normalize_name("face copy 3").0, "face");
    assert_eq!(
        normalize_name("Ｆａｃｅ").0,
        "face",
        "fullwidth folds to ASCII"
    );
    assert_eq!(normalize_name("eye-white").0, "eyewhite");
    // A copy-suffixed, numbered front hair still classifies.
    let layers = vec![
        layer("face", rect(60, 50, 140, 130)),
        layer("Front Hair_2 copy", rect(40, 10, 160, 50)),
    ];
    let classes = classify(&layers);
    let fh = classes
        .iter()
        .find(|c| c.layer.starts_with("Front"))
        .unwrap();
    assert_eq!(fh.slot.as_deref(), Some("front hair"));
    assert_eq!(fh.variant, Some(2));
}

#[test]
fn adv_flat_hair_has_no_strands() {
    // A flat-bottomed hair layer has no prominence peaks: zero
    // strands, reported as an empty list, not invented ones.
    let layers = vec![
        layer("face", rect(60, 50, 140, 130)),
        layer("front hair", rect(40, 10, 160, 50)),
    ];
    let out = build_rig(&layers, "Flat").unwrap();
    assert!(out.report.strands.iter().all(|s| s.part != "front_hair"));
}

#[test]
fn adv_fallback_specimen_b_iris_and_mouth() {
    // Specimen B: eye_close present (no closed-line fallback),
    // irides absent (iris falls back to the eyewhite centroid),
    // mouth_close only (mouth falls back to the close layer).
    let layers = vec![
        layer("face", rect(60, 50, 140, 130)),
        layer("eyewhite", |x, y| {
            rect(75, 80, 95, 92)(x, y) || rect(105, 80, 125, 92)(x, y)
        }),
        layer("eye_close", |x, y| {
            rect(75, 88, 95, 89)(x, y) || rect(105, 88, 125, 89)(x, y)
        }),
        layer("mouth_close", rect(92, 112, 108, 116)),
        layer("body", rect(50, 145, 150, 159)),
    ];
    let out = build_rig(&layers, "SpecimenB").unwrap();
    let a = &out.report.anchors;
    assert!(
        a.fallbacks
            .iter()
            .any(|f| f == "iris_from_eyewhite_centroid_L"),
        "{:?}",
        a.fallbacks
    );
    assert!(
        a.fallbacks.iter().any(|f| f == "mouth_from_mouth_close"),
        "{:?}",
        a.fallbacks
    );
    assert!(
        !a.fallbacks.iter().any(|f| f.starts_with("closed_line")),
        "closed line measured, not fallback: {:?}",
        a.fallbacks
    );
    let left = &a.eyes[0];
    assert!(
        (left.closed_line_y - 88.5).abs() <= 2.0,
        "measured closed line {}",
        left.closed_line_y
    );
    assert!(
        (left.iris_centroid[0] - 85.0).abs() <= 2.0,
        "eyewhite centroid fallback"
    );
    assert_eq!(a.mouth_box, Some([92, 112, 108, 116]));
}
