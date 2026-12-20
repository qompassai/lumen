//! Optical-flow battery for `sprite-motion-intake`.
//!
//! Half validation (the verified mechanism of RE-2 §6 does what it
//! claims on planted data), half adversarial (flat patches, oversized
//! motion, degenerate inputs, and fallback paths are refused or
//! bounded, never hallucinated).

use sprite_motion_core::geom::Point;
use sprite_motion_intake::flow::{
    Delta, GrayFrame, RgbFrame, fuse_joint, match_point, pyramid, rotate_correction, snap_point,
    to_gray, warp_points,
};

/// A 96×96 frame with a high-contrast 30×30 textured block at
/// `(bx, by)` — large enough that a radius-7 template patch around
/// the block's centre lies inside the texture in both frames.
fn block_frame(bx: usize, by: usize) -> GrayFrame {
    let (w, h) = (96, 96);
    let mut px = vec![16u8; w * h];
    for y in by..by + 30 {
        for x in bx..bx + 30 {
            // 4px features, defined relative to the block origin so
            // the texture moves with the block; survives the
            // pyramid's 2x2 box averaging.
            px[y * w + x] = (30 + (((x - bx) >> 2) % 4) * 55 + (((y - by) >> 2) % 2) * 25) as u8;
        }
    }
    GrayFrame {
        width: w,
        height: h,
        px,
    }
}

fn rgb_of(gray: &GrayFrame) -> RgbFrame {
    let mut px = Vec::with_capacity(gray.px.len() * 3);
    for &g in &gray.px {
        px.extend_from_slice(&[g, g, g]);
    }
    RgbFrame {
        width: gray.width,
        height: gray.height,
        px,
    }
}

// ---------- validation ----------

#[test]
fn gray_conversion_is_the_verified_weighted_mean() {
    let rgb = RgbFrame {
        width: 2,
        height: 1,
        px: vec![255, 0, 0, 0, 0, 255],
    };
    let gray = to_gray(&rgb).expect("valid frame");
    assert_eq!(gray.px[0], 95); // (3*255)/8 truncated
    assert_eq!(gray.px[1], 31); // 255/8 truncated
}

#[test]
fn pyramid_halves_and_stops_at_the_size_floor() {
    let frame = block_frame(10, 10);
    let levels = pyramid(&frame).expect("valid frame");
    // 96 -> 48 -> (24 would be < 23? no: 48/2 = 24 >= 23, so) 24 -> stop (12 < 23)
    let sizes: Vec<usize> = levels.iter().map(|l| l.width).collect();
    assert_eq!(sizes, vec![96, 48, 24]);
}

#[test]
fn match_recovers_a_planted_integer_shift() {
    let a = block_frame(30, 30);
    let b = block_frame(33, 28);
    let pa = pyramid(&a).expect("pyramid a");
    let pb = pyramid(&b).expect("pyramid b");
    let d = match_point(
        &pa,
        &pb,
        Point::new(45.0, 45.0),
        Delta {
            dx: 0.0,
            dy: 0.0,
            score: 0.55,
        },
    )
    .expect("match");
    assert!((d.dx - 3.0).abs() < 1e-9, "dx = {}", d.dx);
    assert!((d.dy + 2.0).abs() < 1e-9, "dy = {}", d.dy);
    assert!(d.score > 0.9, "score = {}", d.score);
}

#[test]
fn warp_places_the_child_at_the_reference_length() {
    let a = block_frame(30, 30);
    let b = block_frame(33, 28);
    let points = vec![Point::new(45.0, 40.0), Point::new(45.0, 58.0)];
    let out = warp_points(&a, &b, &points, &[0, 0], &[0.0, 18.0]).expect("warp");
    assert!((out[0].0.x - 48.0).abs() < 1e-9, "root at {:?}", out[0].0);
    let dist = ((out[1].0.x - out[0].0.x).powi(2) + (out[1].0.y - out[0].0.y).powi(2)).sqrt();
    assert!((dist - 18.0).abs() < 1e-6, "child distance = {dist}");
}

#[test]
fn fusion_blends_with_the_verified_weight() {
    // score 0.85, threshold 0.5 -> w = clamp(0.35*2.6, .45, 1) = 0.91
    let fused = fuse_joint(
        Some(Point::new(0.0, 0.0)),
        Some(Point::new(100.0, 0.0)),
        Point::new(0.0, 0.0),
        0.85,
        0.5,
    );
    assert!((fused.x - 91.0).abs() < 1e-9, "fused = {}", fused.x);
}

#[test]
fn correction_rotates_with_the_segment() {
    // Reference segment points +x; detected segment points +y (rotated
    // +90 deg in screen coords, y down): a correction of (1, 0) in the
    // reference frame becomes (0, 1)... rotation by +90deg maps
    // (x, y) -> (-y, x), so (1,0) -> (0,1).
    let c = rotate_correction(
        Point::new(1.0, 0.0),
        Point::new(0.0, 0.0),
        Point::new(1.0, 0.0),
        Point::new(0.0, 0.0),
        Point::new(0.0, 1.0),
    );
    assert!(
        (c.x - 0.0).abs() < 1e-12 && (c.y - 1.0).abs() < 1e-12,
        "got {c:?}"
    );
}

#[test]
fn snap_prefers_a_landmark_within_tolerance() {
    let frame = rgb_of(&block_frame(30, 30));
    let snapped = snap_point(
        &frame,
        Point::new(50.0, 50.0),
        &[Point::new(52.0, 49.0)],
        0.1,
    )
    .expect("snap");
    assert_eq!(snapped, Point::new(52.0, 49.0));
}

// ---------- adversarial ----------

#[test]
fn flat_patch_reports_no_motion_and_zero_score() {
    let flat = GrayFrame {
        width: 96,
        height: 96,
        px: vec![128u8; 96 * 96],
    };
    let pa = pyramid(&flat).expect("pyramid");
    let d = match_point(
        &pa,
        &pa,
        Point::new(40.0, 40.0),
        Delta {
            dx: 0.0,
            dy: 0.0,
            score: 0.55,
        },
    )
    .expect("match");
    assert_eq!((d.dx, d.dy, d.score), (0.0, 0.0, 0.0));
}

#[test]
fn fusion_below_the_gate_uses_flow_alone() {
    let fused = fuse_joint(
        Some(Point::new(0.0, 0.0)),
        Some(Point::new(100.0, 100.0)),
        Point::new(7.0, 8.0),
        0.30, // below the 0.35 gate
        0.5,
    );
    assert_eq!(fused, Point::new(7.0, 8.0));
}

#[test]
fn warp_clamps_an_overstretched_child_to_the_length_band() {
    // Child template sits far away: wherever the match lands, the
    // placed child must end within [0.68, 1.25] x 20 of the parent.
    let a = block_frame(10, 10);
    let b = block_frame(60, 60);
    let points = vec![Point::new(25.0, 25.0), Point::new(25.0, 43.0)];
    let out = warp_points(&a, &b, &points, &[0, 0], &[0.0, 18.0]).expect("warp");
    let dist = ((out[1].0.x - out[0].0.x).powi(2) + (out[1].0.y - out[0].0.y).powi(2)).sqrt();
    assert!(
        (0.68 * 18.0 - 1e-9..=1.25 * 18.0 + 1e-9).contains(&dist),
        "child distance {dist} outside the clamp band"
    );
}

#[test]
fn malformed_inputs_are_refused_by_name() {
    let bad = GrayFrame {
        width: 4,
        height: 4,
        px: vec![0u8; 3],
    };
    assert!(pyramid(&bad).is_err());
    let frame = block_frame(10, 10);
    let nan_points = vec![Point::new(f64::NAN, 0.0)];
    assert!(warp_points(&frame, &frame, &nan_points, &[0], &[0.0]).is_err());
    // A child listed before its parent is refused, not mis-warped.
    let points = vec![Point::new(0.0, 0.0), Point::new(1.0, 1.0)];
    assert!(warp_points(&frame, &frame, &points, &[1, 1], &[0.0, 1.0]).is_err());
}

#[test]
fn snap_without_landmark_or_gradient_returns_the_point() {
    let flat = RgbFrame {
        width: 32,
        height: 32,
        px: vec![200u8; 32 * 32 * 3],
    };
    let p = Point::new(10.0, 11.0);
    assert_eq!(snap_point(&flat, p, &[], 0.1).expect("snap"), p);
}
