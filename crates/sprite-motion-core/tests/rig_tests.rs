//! L2 planted-control battery for rig construction (design §8, L2):
//! a synthetic character whose geometry is planted by construction
//! must recover its joints at the values the spec's formulas give;
//! segmentation must relabel a planted disconnected fragment (and
//! leave a neighbourless accessory alone); twin renders of a
//! constructed rig must be byte-identical; and clips posed for both
//! rig topologies must freeze/thaw through the L1 discipline.

use sprite_motion_core::animal::{
    ANIMAL_JOINTS, ANIMAL_PARENTS, TAIL_LINK, animal_points, animal_pose,
};
use sprite_motion_core::frozen::{RigKind, freeze_clip, thaw_to_candidate};
use sprite_motion_core::geom::{Point, distance};
use sprite_motion_core::image::{Image, encode_png};
use sprite_motion_core::pose::{JOINTS, make_clip, rest, solve};
use sprite_motion_core::render::render_frame;
use sprite_motion_core::rig::{LayerImage, RigData, infer, reconnect};

fn fill(img: &mut Image, x0: usize, x1: usize, y0: usize, y1: usize, rgba: [u8; 4]) {
    for y in y0..y1 {
        for x in x0..x1 {
            let o = (y * img.width + x) * 4;
            img.data[o..o + 4].copy_from_slice(&rgba);
        }
    }
}

/// The planted character (canvas 480x320, alpha box l=20 r=459 t=10
/// b=309, so w=440, h=300, centre x=239.5): head block, torso block, a
/// full-span T-pose arm bar, two separated legs, feet. Every expected
/// joint below is derived from SPEC-RE §1.3's formulas applied to this
/// geometry by hand, and the probe run of 2026-12-18 reproduced the
/// derivation exactly (see the L2 record entry).
fn planted_character() -> Image {
    let mut img = Image::new(480, 320);
    fill(&mut img, 220, 260, 10, 70, [220, 180, 150, 255]); // head
    fill(&mut img, 215, 265, 70, 190, [60, 90, 200, 255]); // torso
    fill(&mut img, 20, 460, 84, 100, [200, 80, 60, 255]); // T bar (arms)
    fill(&mut img, 218, 238, 190, 300, [40, 40, 90, 255]); // left leg
    fill(&mut img, 242, 262, 190, 300, [40, 40, 90, 255]); // right leg
    fill(&mut img, 210, 238, 300, 310, [40, 40, 90, 255]); // left foot
    fill(&mut img, 242, 270, 300, 310, [40, 40, 90, 255]); // right foot
    img
}

/// Spec-derived expected joints for the planted character, in
/// [`JOINTS`] order. Derivation (SPEC-RE §1.3): neck row 0.13 (the
/// head block is the narrowest centre run), tee 0.29 (the bar is wider
/// than 0.7*h), split 0.61 (first row with a centre gap), hip 0.553,
/// shoulder row 0.27, body width 50 (the torso run, clamped).
const EXPECTED: [[f64; 2]; 19] = [
    [239.5, 175.0], // Pelvis
    [239.5, 49.0],  // Neck
    [239.5, 29.0],  // Head
    [215.0, 91.0],  // Left shoulder
    [126.3, 88.5],  // Left elbow
    [62.44, 86.7],  // Left wrist
    [37.6, 86.0],   // Left hand
    [264.0, 91.0],  // Right shoulder
    [352.7, 88.5],  // Right elbow
    [416.56, 86.7], // Right wrist
    [441.4, 86.0],  // Right hand
    [226.5, 175.0], // Left hip
    [227.5, 241.0], // Left knee
    [227.5, 284.0], // Left ankle
    [216.9, 300.0], // Left foot
    [252.5, 175.0], // Right hip
    [251.5, 241.0], // Right knee
    [251.5, 284.0], // Right ankle
    [262.1, 300.0], // Right foot
];

#[test]
fn planted_inference_recovers_joints() {
    let joints = infer(&planted_character(), &[]).unwrap();
    assert_eq!(joints.len(), 19);
    // Tolerance: 1 px on a 300-px figure — the js_round grain of the
    // row arithmetic, nothing more.
    for (i, (got, want)) in joints.iter().zip(EXPECTED.iter()).enumerate() {
        assert!(
            (got.x - want[0]).abs() <= 1.0 && (got.y - want[1]).abs() <= 1.0,
            "{}: got ({}, {}), planted expectation ({}, {})",
            JOINTS[i],
            got.x,
            got.y,
            want[0],
            want[1]
        );
    }
    // Planted ordering sanity: head above neck above pelvis; hands
    // beyond shoulders; feet below ankles.
    assert!(joints[2].y < joints[1].y && joints[1].y < joints[0].y);
    assert!(joints[6].x < joints[3].x && joints[10].x > joints[7].x);
    assert!(joints[14].y > joints[13].y && joints[18].y > joints[17].y);
}

#[test]
fn planted_rig_binds_with_exact_fk_identity() {
    let art = planted_character();
    let layers = vec![LayerImage {
        part: 0,
        image: art.clone(),
    }];
    let rig = RigData::from_art(&art, &layers, Vec::new(), None, &[]).unwrap();
    assert_eq!(rig.joints.len(), 19);
    assert!(!rig.meshes.is_empty(), "bind must build skinning meshes");
    assert_eq!(rig.labels.len(), 480 * 320);
    // The rest pose is an exact identity on any bind rig: solving the
    // bind joints under zero rotation reproduces them bit-for-bit in
    // angle terms (distance < 1e-9).
    let solved = solve(&rig.joints, &rest(), rig.height);
    for (i, (got, want)) in solved.iter().zip(rig.joints.iter()).enumerate() {
        assert!(
            distance(*got, *want) < 1e-9,
            "{}: rest identity off by {}",
            JOINTS[i],
            distance(*got, *want)
        );
    }
    // A03, the actual mechanism: bind offsets make a canonical-authored
    // pose retarget across proportions. Solve a non-trivial pose on
    // the canonical stance (whose offsets are zero by construction)
    // and on the planted rig with its offsets added the way the
    // renderer adds them; every bone's absolute direction must agree
    // exactly, even though the two rigs' proportions differ.
    let kai = sprite_motion_core::pose::stance();
    let mut pose = rest();
    for (i, v) in [
        (2usize, 0.11),
        (4, -0.35),
        (5, 0.2),
        (8, 0.3),
        (12, -0.25),
        (13, 0.45),
        (16, 0.15),
        (19, 0.07),
        (20, 1.3),
    ] {
        pose[i] = v;
    }
    let on_kai = solve(&kai, &pose, 1200.0);
    let adjusted: Vec<f64> = pose
        .iter()
        .enumerate()
        .map(|(i, v)| v + if i < 19 { rig.offsets[i] } else { 0.0 })
        .collect();
    let on_planted = solve(&rig.joints, &adjusted, rig.height);
    // Exactness holds for exactly the offset joints' bones — the set
    // the reference computes bind offsets for. (An earlier draft of
    // this gate asserted all 19 bones and failed on the neck by
    // 0.047 rad, the planted rig's bind tilt vs the canonical
    // stance's: spine/head/ankle/foot bones keep the target rig's
    // bind orientation by design.)
    for i in sprite_motion_core::rig::OFFSET_JOINTS {
        let parent = sprite_motion_core::pose::PARENTS[i];
        let a = sprite_motion_core::geom::angle(on_kai[parent], on_kai[i]);
        let b = sprite_motion_core::geom::angle(on_planted[parent], on_planted[i]);
        assert!(
            (a - b).abs() < 1e-9,
            "{}: retargeted bone direction off by {} rad",
            JOINTS[i],
            (a - b).abs()
        );
    }
    // Distinguishing control: the neck bone (not an offset joint)
    // genuinely differs between the two rigs under the same pose, so
    // the exactness above is the offsets working, not a coincidence
    // of similar rigs.
    let neck_a = sprite_motion_core::geom::angle(on_kai[0], on_kai[1]);
    let neck_b = sprite_motion_core::geom::angle(on_planted[0], on_planted[1]);
    assert!(
        (neck_a - neck_b).abs() > 0.01,
        "neck control should differ across rigs, got {}",
        (neck_a - neck_b).abs()
    );
}

#[test]
fn reconnect_relabels_planted_fragment_only() {
    // 20x20 label map: left half group 5 (the group's largest
    // component), right half group 3. Planted inside the group-3
    // half: a 2x2 group-5 island (not the largest, far under 0.42x,
    // longest border with group 3) and a 2x2 group-6 island inside a
    // label-free hole (no labelled neighbour at all).
    let w = 20usize;
    let mut labels = vec![0u8; w * w];
    for y in 0..w {
        for x in 0..w {
            labels[y * w + x] = if x < 10 { 5 } else { 3 };
        }
    }
    for y in 8..10 {
        for x in 14..16 {
            labels[y * w + x] = 5; // the disconnected fragment
        }
    }
    for y in 13..17 {
        for x in 13..17 {
            labels[y * w + x] = 0; // the hole
        }
    }
    for y in 14..16 {
        for x in 14..16 {
            labels[y * w + x] = 6; // the neighbourless accessory
        }
    }
    reconnect(&mut labels, w);
    for y in 8..10 {
        for x in 14..16 {
            assert_eq!(labels[y * w + x], 3, "fragment must relabel to group 3");
        }
    }
    for y in 14..16 {
        for x in 14..16 {
            assert_eq!(labels[y * w + x], 6, "accessory must keep its label");
        }
    }
    // The main fields are untouched.
    assert_eq!(labels[0], 5);
    assert_eq!(labels[19], 3);
}

#[test]
fn twin_renders_of_constructed_rig_are_byte_identical() {
    let art = planted_character();
    let layers = vec![LayerImage {
        part: 0,
        image: art.clone(),
    }];
    let rig = RigData::from_art(&art, &layers, Vec::new(), None, &[]).unwrap();
    let (a, _) = render_frame(&rig, &rest(), 240, 160, 0.45, 120.0, 20.0);
    let (b, _) = render_frame(&rig, &rest(), 240, 160, 0.45, 120.0, 20.0);
    assert_eq!(a.data, b.data, "twin renders must be byte-identical");
    assert_eq!(encode_png(&a), encode_png(&b));
    // Must-differ control: a bent pose renders different pixels, so
    // the equality above is the renderer's determinism, not a
    // constant output.
    let mut bent = rest();
    bent[4] = 0.6;
    bent[12] = -0.4;
    let (c, _) = render_frame(&rig, &bent, 240, 160, 0.45, 120.0, 20.0);
    assert_ne!(a.data, c.data);
}

#[test]
fn animal_rig_topology_and_refusals() {
    assert_eq!(ANIMAL_JOINTS.len(), 23);
    assert_eq!(ANIMAL_PARENTS.len(), 23);
    // Rest stance: paws at y=91, pelvis at y=66, so the foot line is
    // 91 + 2 - 66 = 27 and the upright measure is twice that.
    let rig = RigData::animal(Vec::new()).unwrap();
    assert!(rig.animal);
    assert_eq!(rig.foot_line, 27.0);
    assert_eq!(rig.upright, 54.0);
    // The rest solve yields all 23 points; body bones keep their bind
    // lengths exactly and each tail link is exactly TAIL_LINK.
    let q = animal_points(&rig.joints, &animal_pose("Idle", 0.0));
    assert_eq!(q.len(), 23);
    let rest_q = animal_points(&rig.joints, &vec![0.0; 25]);
    for i in 1..19 {
        let parent = ANIMAL_PARENTS[i];
        let bind = distance(rig.joints[parent], rig.joints[i]);
        let solved = distance(rest_q[parent], rest_q[i]);
        assert!((bind - solved).abs() < 1e-9, "body bone {i} length drift");
    }
    for i in 19..23 {
        let parent = ANIMAL_PARENTS[i];
        assert!(
            (distance(rest_q[parent], rest_q[i]) - TAIL_LINK).abs() < 1e-9,
            "tail link {i} must be exactly TAIL_LINK"
        );
    }
    // Named refusals, never a panic or a silent clamp.
    let short = RigData::animal(vec![Point::new(0.0, 0.0); 17]);
    assert!(
        short.unwrap_err().to_string().contains("19 body joints"),
        "wrong-count refusal must name the expected count"
    );
    let mut nan = vec![Point::new(0.0, 0.0); 19];
    nan[3] = Point::new(f64::NAN, 0.0);
    assert!(
        RigData::animal(nan)
            .unwrap_err()
            .to_string()
            .contains("finite")
    );
}

#[test]
fn rig_construction_refusals_are_named() {
    // No visible character.
    let blank = Image::new(64, 64);
    let err = RigData::from_art(&blank, &[], Vec::new(), None, &[]).unwrap_err();
    assert!(
        err.to_string()
            .contains("Choose a visible character on a transparent background."),
        "{err}"
    );
    // A04: a layer on a different canvas refuses by name.
    let art = planted_character();
    let bad_layer = LayerImage {
        part: 1,
        image: Image::new(100, 100),
    };
    let err = RigData::from_art(&art, &[bad_layer], Vec::new(), None, &[]).unwrap_err();
    assert!(
        err.to_string()
            .contains("All layers must share the same canvas size and alignment."),
        "{err}"
    );
}

#[test]
fn clips_for_both_topologies_freeze_and_thaw() {
    // Human19: a hand-authored 21-channel clip freezes as human19
    // and thaws back within half a freeze quantum on every channel.
    let mut frame_a = rest();
    frame_a[4] = 0.5;
    frame_a[12] = -0.3;
    let mut frame_b = rest();
    frame_b[4] = 0.9;
    frame_b[20] = 2.1;
    let human = make_clip("Authored", 12.0, vec![frame_a, frame_b]);
    let spec = freeze_clip(&human).unwrap();
    assert_eq!(spec.kind, RigKind::Human19);
    let back = thaw_to_candidate(&spec);
    assert_eq!(back.frames.len(), human.frames.len());
    for (want, got) in human.frames.iter().zip(back.frames.iter()) {
        assert_eq!(got.len(), 21);
        for (w, g) in want.iter().zip(got.iter()) {
            // Angles live on the wrapped circle (frozen.rs quantises
            // wrapped), so drift is measured wrapped, as L1's own
            // round-trip assert does.
            let drift = sprite_motion_core::geom::wrap(g - w).abs();
            assert!(drift <= 0.000_6, "human channel drift {w} vs {g}");
        }
    }
    // Animal23: a gait clip freezes as animal23 with its tail
    // channels intact through the round trip.
    let walk = make_clip(
        "Walk",
        24.0,
        (0..4)
            .map(|k| animal_pose("Walk", f64::from(k) / 4.0))
            .collect(),
    );
    let spec = freeze_clip(&walk).unwrap();
    assert_eq!(spec.kind, RigKind::Animal23);
    let back = thaw_to_candidate(&spec);
    for (want, got) in walk.frames.iter().zip(back.frames.iter()) {
        assert_eq!(got.len(), 25);
        for (w, g) in want.iter().zip(got.iter()) {
            // Wrapped comparison: a gait tail channel at 3*pi/2
            // freezes to -pi/2, the same orientation on the circle.
            let drift = sprite_motion_core::geom::wrap(g - w).abs();
            assert!(drift <= 0.000_6, "animal channel drift {w} vs {g}");
        }
    }
}
