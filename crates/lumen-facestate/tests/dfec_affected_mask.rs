//! Affected-mask gates for lumen's DFEC equivalent
//! (SPEC.md Part B). Hand-derived expectations; half
//! validation, half adversarial. Equivalents of the
//! torogao-side lane's 9-test battery, run against lumen's
//! own implementation of the same spec; refusals assert the
//! facestate surface's code and message.

use lumen_facestate::affected_mask::*;

fn tri_input<'a>(
    positions: &'a [[f32; 3]],
    triangles: &'a [u32],
    deltas: &'a [[f32; 3]],
    viewport: &'a [[f32; 3]],
    width: usize,
    height: usize,
) -> MaskInput<'a> {
    MaskInput {
        positions,
        triangles,
        deltas,
        viewport,
        width,
        height,
    }
}

#[test]
fn weights_hit_full_at_twenty_percent_and_die_in_the_dead_zone() {
    // Peak magnitude 2.0 -> scale 0.4.
    let deltas = [
        [2.0, 0.0, 0.0],   // u = 5 -> clamped to 1
        [0.4, 0.0, 0.0],   // u = 1 -> exactly full weight
        [0.2, 0.0, 0.0],   // u = 0.5
        [0.003, 0.0, 0.0], // u = 0.0075 -> dead zone
        [0.005, 0.0, 0.0], // u = 0.0125 -> survives
        [0.0, 0.0, 0.0],   // no movement
    ];
    let weights = vertex_weights(&deltas).unwrap().expect("peak > 0");
    assert_eq!(weights[0], 1.0);
    assert!((weights[1] - 1.0).abs() < 1e-6);
    assert!((weights[2] - 0.5).abs() < 1e-6);
    assert_eq!(weights[3], 0.0);
    assert!((weights[4] - 0.0125).abs() < 1e-6);
    assert_eq!(weights[5], 0.0);
}

#[test]
fn zero_peak_means_no_mask_and_no_rect() {
    let deltas = [[0.0, 0.0, 0.0], [0.0, 0.0, 0.0]];
    assert!(vertex_weights(&deltas).unwrap().is_none());
    let viewport = [[0.5, 0.5, 1.0], [0.6, 0.6, 1.0]];
    assert!(affected_rect(&deltas, &viewport).unwrap().is_none());
    let positions = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]];
    let input = tri_input(&positions, &[], &deltas, &viewport, 8, 8);
    assert!(compute_mask(&input).unwrap().is_none());
}

#[test]
fn single_triangle_barycentric_value_is_exact() {
    // 8x8 thumbnail; pixel-space triangle (0.5,0.5), (6.5,0.5),
    // (0.5,6.5) via viewport coords / 7. Weights (1, 0, 0).
    // Pixel (1,1) centre (1.5,1.5): barycentric (2/3, 1/6, 1/6)
    // by hand -> mask value 2/3.
    let positions = [[0.0, 0.0, 0.0]; 3];
    let triangles = [0, 1, 2];
    let deltas = [[1.0, 0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0, 0.0]];
    let viewport = [
        [0.5 / 7.0, 0.5 / 7.0, 1.0],
        [6.5 / 7.0, 0.5 / 7.0, 1.0],
        [0.5 / 7.0, 6.5 / 7.0, 1.0],
    ];
    let input = tri_input(&positions, &triangles, &deltas, &viewport, 8, 8);
    let field = compute_mask(&input).unwrap().expect("mask exists");
    assert!(
        (field.get(1, 1) - 2.0 / 3.0).abs() < 1e-6,
        "got {}",
        field.get(1, 1)
    );
    // Pixel (6,6) centre (6.5,6.5) is outside (lambda_a = -1).
    assert_eq!(field.get(6, 6), 0.0);
    // Pixel (0,0) centre (0.5,0.5) is vertex a itself -> 1.
    assert!((field.get(0, 0) - 1.0).abs() < 1e-6);
}

#[test]
fn max_compositing_keeps_the_stronger_triangle() {
    // Two triangles sharing the viewport area; the second has
    // all weights 0.25, the first peaks at 1 near vertex a.
    // The field must keep the max, not the sum or the last.
    let positions = [[0.0, 0.0, 0.0]; 4];
    let triangles = [0, 1, 2, 0, 2, 3];
    let deltas = [
        [1.0, 0.0, 0.0],
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 0.0],
        [0.05, 0.0, 0.0], // u = 0.25 against peak 1.0 (scale 0.2)
    ];
    let viewport = [
        [0.5 / 7.0, 0.5 / 7.0, 1.0],
        [6.5 / 7.0, 0.5 / 7.0, 1.0],
        [0.5 / 7.0, 6.5 / 7.0, 1.0],
        [6.5 / 7.0, 6.5 / 7.0, 1.0],
    ];
    let input = tri_input(&positions, &triangles, &deltas, &viewport, 8, 8);
    let field = compute_mask(&input).unwrap().expect("mask exists");
    assert!((field.get(0, 0) - 1.0).abs() < 1e-6);
    // Vertex d's corner: only the second triangle reaches it,
    // with weight 0.25 at d itself.
    assert!(
        (field.get(6, 6) - 0.25).abs() < 1e-6,
        "got {}",
        field.get(6, 6)
    );
}

#[test]
fn behind_camera_and_degenerate_triangles_are_skipped() {
    let positions = [[0.0, 0.0, 0.0]; 3];
    let triangles = [0, 1, 2];
    let deltas = [[1.0, 0.0, 0.0]; 3];
    // One vertex behind the camera -> whole triangle skipped.
    let viewport = [[0.1, 0.1, 1.0], [0.9, 0.1, -0.5], [0.1, 0.9, 1.0]];
    let input = tri_input(&positions, &triangles, &deltas, &viewport, 8, 8);
    let field = compute_mask(&input).unwrap().expect("mask exists");
    assert!(field.values.iter().all(|&v| v == 0.0));
    // Collinear projected points -> zero area -> skipped.
    let viewport = [[0.1, 0.1, 1.0], [0.5, 0.5, 1.0], [0.9, 0.9, 1.0]];
    let input = tri_input(&positions, &triangles, &deltas, &viewport, 8, 8);
    let field = compute_mask(&input).unwrap().expect("mask exists");
    assert!(field.values.iter().all(|&v| v == 0.0));
}

#[test]
fn composite_darkens_unaffected_and_keeps_affected() {
    let field = MaskField {
        width: 2,
        height: 1,
        values: vec![0.0, 1.0],
    };
    let mut pixels = vec![200u8, 100, 40, 200, 100, 40];
    composite_in_place(&mut pixels, &field).unwrap();
    // factor 0.25: 200 -> 50, 100 -> 25, 40 -> 10.
    assert_eq!(&pixels[0..3], &[50, 25, 10]);
    // factor 1.0: unchanged.
    assert_eq!(&pixels[3..6], &[200, 100, 40]);
    // Mask 0.5 -> smoothstep(0.5) = 0.5 -> factor 0.625.
    assert!((darken_factor(0.5) - 0.625).abs() < 1e-7);
    assert!((darken_factor(0.0) - 0.25).abs() < 1e-7);
    assert!((darken_factor(1.0) - 1.0).abs() < 1e-7);
}

#[test]
fn affected_rect_uses_one_percent_threshold_and_front_only() {
    // Peak 1.0 at (0.2, 0.3); 2% vertex at (0.6, 0.7) counts;
    // 0.5% vertex at (0.9, 0.9) does not; a peak vertex behind
    // the camera does not.
    let deltas = [
        [1.0, 0.0, 0.0],
        [0.02, 0.0, 0.0],
        [0.005, 0.0, 0.0],
        [1.0, 0.0, 0.0],
    ];
    let viewport = [
        [0.2, 0.3, 1.0],
        [0.6, 0.7, 1.0],
        [0.9, 0.9, 1.0],
        [0.0, 0.0, -1.0],
    ];
    let rect = affected_rect(&deltas, &viewport)
        .unwrap()
        .expect("rect exists");
    assert!((rect.min_x - 0.2).abs() < 1e-7);
    assert!((rect.min_y - 0.3).abs() < 1e-7);
    assert!((rect.max_x - 0.6).abs() < 1e-7);
    assert!((rect.max_y - 0.7).abs() < 1e-7);
    // A single qualifying point spans no extent -> no rect.
    let deltas = [[1.0, 0.0, 0.0]];
    let viewport = [[0.5, 0.5, 1.0]];
    assert!(affected_rect(&deltas, &viewport).unwrap().is_none());
}

#[test]
fn zoom_rect_interpolates_and_clamps() {
    let rect = ViewportRect {
        min_x: 0.2,
        min_y: 0.3,
        max_x: 0.6,
        max_y: 0.7,
    };
    assert_eq!(zoom_rect(Some(rect), 0.0), ViewportRect::FULL);
    assert_eq!(zoom_rect(None, 0.8), ViewportRect::FULL);
    // t = 1: side = max(0.4, 0.4) + 0.06 = 0.46, centre (0.4, 0.5).
    let z = zoom_rect(Some(rect), 1.0);
    assert!((z.width() - 0.46).abs() < 1e-6);
    assert!((z.min_x - 0.17).abs() < 1e-6);
    assert!((z.min_y - 0.27).abs() < 1e-6);
    // t = 0.5: side = lerp(1, 0.46) = 0.73, centre (0.45, 0.5).
    let z = zoom_rect(Some(rect), 0.5);
    assert!((z.width() - 0.73).abs() < 1e-6);
    assert!((z.min_x - 0.085).abs() < 1e-6);
    assert!((z.min_y - 0.135).abs() < 1e-6);
    // A rect in the corner: the zoom square stays in frame.
    let corner = ViewportRect {
        min_x: 0.0,
        min_y: 0.0,
        max_x: 0.1,
        max_y: 0.1,
    };
    let z = zoom_rect(Some(corner), 1.0);
    assert!(z.min_x >= 0.0 && z.min_y >= 0.0 && z.max_x <= 1.0 && z.max_y <= 1.0);
}

#[test]
fn shape_violations_refuse() {
    let positions = [[0.0, 0.0, 0.0]; 3];
    let deltas = [[1.0, 0.0, 0.0]; 2]; // wrong count
    let viewport = [[0.5, 0.5, 1.0]; 3];
    let input = tri_input(&positions, &[0, 1, 2], &deltas, &viewport, 8, 8);
    let err = compute_mask(&input).unwrap_err();
    assert_eq!(err.code(), "TG-FACESTATE-MALFORMED");
    assert_eq!(
        err.message(),
        "vertex count mismatch: positions 3, deltas 2, viewport 3"
    );
    // Index out of range.
    let deltas = [[1.0, 0.0, 0.0]; 3];
    let input = tri_input(&positions, &[0, 1, 7], &deltas, &viewport, 8, 8);
    let err = compute_mask(&input).unwrap_err();
    assert_eq!(err.code(), "TG-FACESTATE-MALFORMED");
    assert_eq!(
        err.message(),
        "triangle index 7 out of range for 3 vertices"
    );
    // Non-finite input.
    let mut viewport_bad = viewport;
    viewport_bad[1] = [f32::NAN, 0.5, 1.0];
    let input = tri_input(&positions, &[0, 1, 2], &deltas, &viewport_bad, 8, 8);
    let err = compute_mask(&input).unwrap_err();
    assert_eq!(err.code(), "TG-FACESTATE-MALFORMED");
    assert_eq!(err.message(), "non-finite value in viewport at vertex 1");
    // Zero-size thumbnail.
    let input = tri_input(&positions, &[0, 1, 2], &deltas, &viewport, 0, 8);
    let err = compute_mask(&input).unwrap_err();
    assert_eq!(err.code(), "TG-FACESTATE-MALFORMED");
    assert_eq!(err.message(), "thumbnail width or height is zero");
    // Pixel buffer mismatch.
    let field = MaskField {
        width: 2,
        height: 2,
        values: vec![0.0; 4],
    };
    let mut pixels = vec![0u8; 11];
    let err = composite_in_place(&mut pixels, &field).unwrap_err();
    assert_eq!(err.code(), "TG-FACESTATE-MALFORMED");
    assert_eq!(err.message(), "pixel buffer length 11, expected 12");
}
