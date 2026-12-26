//! Gate suite for lumen-autorig.
//!
//! - placement on a synthetic proportioned humanoid built in
//!   code (no estate factory involved);
//! - the L-157 census gates: full coverage by count, per-bone
//!   mass (hand bones named), plus a planted zero-weight
//!   control proving the census catches what it claims to;
//! - the pose battery: every joint rotated ±30° one at a time,
//!   skinned output finite, displacement bounded, and no vertex
//!   moves with a bone outside its influence subtree;
//! - clip ground certification: foot-region min y >= -1e-4 on
//!   every frame of every clip;
//! - determinism: twin-run byte-identical GLB;
//! - L-160: in-memory census and exported-GLB census agree,
//!   joint set included.

use lumen_autorig::census::census_weights;
use lumen_autorig::clips::clip_foot_min_y;
use lumen_autorig::math::{V3, add, quat_axis_angle, scale};
use lumen_autorig::mesh::MeshData;
use lumen_autorig::skeleton::*;
use lumen_autorig::skin::{Pose, skin_positions};
use lumen_autorig::{AutoRigError, rig_mesh, rig_to_glb};

// ---------- synthetic humanoid, built from ring lofts ----------

fn loft(
    mesh: &mut MeshData,
    rings_in: &[(V3, f32, f32)], // (centre, rx, rz) rings in order
    sides: usize,
) {
    // densify: interpolate so ring spacing stays <= 0.03 m
    let mut rings: Vec<(V3, f32, f32)> = Vec::new();
    for w in rings_in.windows(2) {
        let (a, b) = (w[0], w[1]);
        let d = lumen_autorig::math::len(lumen_autorig::math::sub(b.0, a.0));
        let n = ((d / 0.03).ceil() as usize).max(1);
        for i in 0..n {
            let t = i as f32 / n as f32;
            rings.push((
                [
                    a.0[0] + (b.0[0] - a.0[0]) * t,
                    a.0[1] + (b.0[1] - a.0[1]) * t,
                    a.0[2] + (b.0[2] - a.0[2]) * t,
                ],
                a.1 + (b.1 - a.1) * t,
                a.2 + (b.2 - a.2) * t,
            ));
        }
    }
    rings.push(*rings_in.last().unwrap());
    let rings = &rings[..];
    let base = mesh.positions.len() as u32;
    for (c, rx, rz) in rings {
        for k in 0..sides {
            let a = std::f32::consts::TAU * k as f32 / sides as f32;
            mesh.positions
                .push([c[0] + rx * a.cos(), c[1], c[2] + rz * a.sin()]);
        }
    }
    for r in 0..rings.len() - 1 {
        for k in 0..sides {
            let (a, b) = (
                base + (r * sides + k) as u32,
                base + (r * sides + (k + 1) % sides) as u32,
            );
            let (c, d) = (
                base + ((r + 1) * sides + k) as u32,
                base + ((r + 1) * sides + (k + 1) % sides) as u32,
            );
            mesh.indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    // cap ends with centre fans
    for &(first, flip) in &[(0usize, false), (rings.len() - 1, true)] {
        let c = rings[first].0;
        let ci = mesh.positions.len() as u32;
        mesh.positions.push(c);
        for k in 0..sides {
            let a = base + (first * sides + k) as u32;
            let b = base + (first * sides + (k + 1) % sides) as u32;
            if flip {
                mesh.indices.extend_from_slice(&[ci, a, b]);
            } else {
                mesh.indices.extend_from_slice(&[ci, b, a]);
            }
        }
    }
}

/// Loft along an arbitrary axis (for arms and feet).
fn loft_along(
    mesh: &mut MeshData,
    start: V3,
    dir: V3,
    rings: &[(f32, f32)], // (distance along dir, radius)
    sides: usize,
) {
    let mut dense: Vec<(f32, f32)> = Vec::new();
    for w in rings.windows(2) {
        let (a, b) = (w[0], w[1]);
        let n = (((b.0 - a.0) / 0.03).ceil() as usize).max(1);
        for i in 0..n {
            let t = i as f32 / n as f32;
            dense.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
        }
    }
    dense.push(*rings.last().unwrap());
    let rings = &dense[..];
    let d = scale(dir, 1.0 / lumen_autorig::math::len(dir));
    let helper: V3 = if d[1].abs() < 0.9 {
        [0.0, 1.0, 0.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let u = lumen_autorig::math::normalize(lumen_autorig::math::cross(helper, d));
    let v = lumen_autorig::math::cross(d, u);
    let base = mesh.positions.len() as u32;
    for (dist, r) in rings {
        let c = add(start, scale(d, *dist));
        for k in 0..sides {
            let a = std::f32::consts::TAU * k as f32 / sides as f32;
            let off = add(scale(u, r * a.cos()), scale(v, r * a.sin()));
            mesh.positions.push(add(c, off));
        }
    }
    for r in 0..rings.len() - 1 {
        for k in 0..sides {
            let (a, b) = (
                base + (r * sides + k) as u32,
                base + (r * sides + (k + 1) % sides) as u32,
            );
            let (c, dd) = (
                base + ((r + 1) * sides + k) as u32,
                base + ((r + 1) * sides + (k + 1) % sides) as u32,
            );
            mesh.indices.extend_from_slice(&[a, c, b, b, c, dd]);
        }
    }
}

fn synthetic_humanoid() -> MeshData {
    let mut m = MeshData::default();
    // legs (centres x = ±0.105): shin narrow, thigh wider
    for s in [-1.0f32, 1.0] {
        let x = 0.105 * s;
        loft(
            &mut m,
            &[
                ([x, 0.10, 0.0], 0.055, 0.055),
                ([x, 0.30, 0.0], 0.053, 0.053),
                ([x, 0.46, 0.0], 0.050, 0.050),
                ([x, 0.54, 0.0], 0.072, 0.072),
                ([x, 0.75, 0.0], 0.078, 0.078),
                ([x, 0.95, 0.0], 0.080, 0.080),
            ],
            16,
        );
        // foot: loft forward from the ankle
        loft_along(
            &mut m,
            [x, 0.05, -0.04],
            [0.0, 0.0, 1.0],
            &[(0.0, 0.042), (0.10, 0.045), (0.20, 0.038), (0.24, 0.028)],
            12,
        );
    }
    // torso loft
    loft(
        &mut m,
        &[
            ([0.0, 0.88, 0.0], 0.150, 0.100),
            ([0.0, 1.05, 0.0], 0.160, 0.105),
            ([0.0, 1.25, 0.0], 0.165, 0.108),
            ([0.0, 1.42, 0.0], 0.170, 0.110),
            ([0.0, 1.50, 0.0], 0.150, 0.100),
            ([0.0, 1.54, 0.0], 0.090, 0.080),
        ],
        36,
    );
    // neck + head (sphere-ish loft)
    loft(
        &mut m,
        &[
            ([0.0, 1.54, 0.0], 0.050, 0.050),
            ([0.0, 1.60, 0.0], 0.052, 0.052),
            ([0.0, 1.63, 0.0], 0.085, 0.088),
            ([0.0, 1.70, 0.0], 0.105, 0.108),
            ([0.0, 1.77, 0.0], 0.088, 0.090),
            ([0.0, 1.815, 0.0], 0.045, 0.046),
            ([0.0, 1.83, 0.0], 0.001, 0.001),
        ],
        20,
    );
    // arms: slanted down-out lofts + hands
    for s in [-1.0f32, 1.0] {
        let shoulder = [0.26 * s, 1.465, 0.0];
        let dir = [0.16 * s, -1.0, 0.02];
        loft_along(
            &mut m,
            shoulder,
            dir,
            &[
                (0.0, 0.052),
                (0.15, 0.050),
                (0.29, 0.046),
                (0.33, 0.042),
                (0.46, 0.040),
                (0.56, 0.038),
            ],
            14,
        );
        // hand: short flattened continuation
        let wrist = add(
            shoulder,
            scale(scale(dir, 1.0 / lumen_autorig::math::len(dir)), 0.56),
        );
        loft_along(
            &mut m,
            wrist,
            dir,
            &[(0.0, 0.036), (0.07, 0.034), (0.13, 0.026)],
            12,
        );
    }
    m
}

// ---------- gates ----------

#[test]
fn placement_on_synthetic_humanoid() {
    let src = synthetic_humanoid();
    let rigged = rig_mesh(&src).expect("synthetic humanoid must segment");
    let sk = &rigged.skeleton;
    let hips = sk.joints[J_HIPS].pos;
    assert!(
        (0.80..=1.00).contains(&hips[1]),
        "hips y {} outside expected band",
        hips[1]
    );
    let head = sk.joints[J_HEAD].pos;
    assert!((1.42..=1.62).contains(&head[1]), "head y {}", head[1]);
    let lh = sk.joints[J_L_HAND].pos;
    let rh = sk.joints[J_R_HAND].pos;
    assert!(
        lh[0] < -0.15 && rh[0] > 0.15,
        "hands lateral: {lh:?} {rh:?}"
    );
    assert!(lh[1] < 1.1 && rh[1] < 1.1, "hands hang low: {lh:?} {rh:?}");
    let lt = sk.joints[J_L_TOE].pos;
    assert!(lt[2] > 0.05, "left toe forward: {lt:?}");
    // normalized height is the estate convention
    assert!((rigged.mesh.height() - 1.68).abs() < 1e-3);
    let (lo, _) = rigged.mesh.bounds();
    assert!(lo[1].abs() < 1e-4, "grounded: min y {}", lo[1]);
}

#[test]
fn weight_census_passes_with_hand_mass() {
    let rigged = rig_mesh(&synthetic_humanoid()).unwrap();
    let c = census_weights(&rigged.weights);
    assert_eq!(c.zero_weight_vertices, 0);
    assert_eq!(c.bad_sum_vertices, 0);
    assert!(c.passes(), "census: {c:?}");
    let (hl, hr) = c.hand_mass();
    assert!(hl > 0.0 && hr > 0.0, "L-157 tell: hand mass {hl} {hr}");
}

#[test]
fn census_catches_planted_zero_weight() {
    let mut rigged = rig_mesh(&synthetic_humanoid()).unwrap();
    // plant the L-157 mode-1 defect: 25 zeroed vertices
    for wv in rigged.weights.weights.iter_mut().take(25) {
        *wv = [0.0; 4];
    }
    let c = census_weights(&rigged.weights);
    assert_eq!(c.zero_weight_vertices, 25, "planted control must be caught");
    assert!(!c.passes());
}

#[test]
fn pose_battery_bounded_and_local() {
    let rigged = rig_mesh(&synthetic_humanoid()).unwrap();
    let (mesh, skel, w) = (&rigged.mesh, &rigged.skeleton, &rigged.weights);
    let rest = skin_positions(mesh, skel, w, &Pose::default());
    // subtree sets from the parent table
    let subtree = |root: usize| -> Vec<bool> {
        let mut set = vec![false; JOINT_COUNT];
        set[root] = true;
        for j in 0..JOINT_COUNT {
            if let Some(p) = skel.joints[j].parent
                && set[p]
            {
                set[j] = true;
            }
        }
        set
    };
    for joint in 1..JOINT_COUNT {
        let in_sub = subtree(joint);
        for axis in [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0]] {
            for ang in [30.0f32, -30.0] {
                let mut pose = Pose::default();
                pose.rotations[joint] = quat_axis_angle(axis, ang.to_radians());
                let posed = skin_positions(mesh, skel, w, &pose);
                for (vi, p) in posed.iter().enumerate() {
                    assert!(p.iter().all(|x| x.is_finite()), "finite skinning");
                    let disp = lumen_autorig::math::len(lumen_autorig::math::sub(*p, rest[vi]));
                    assert!(disp < 0.95, "bounded displacement {disp} at joint {joint}");
                    let influenced =
                        (0..4).any(|k| w.weights[vi][k] > 0.0 && in_sub[w.joints[vi][k] as usize]);
                    if !influenced {
                        assert!(
                            disp < 1e-5,
                            "vertex {vi} moved {disp} with joint {joint} outside its influence set"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn clips_certified_non_penetrating() {
    let rigged = rig_mesh(&synthetic_humanoid()).unwrap();
    assert_eq!(rigged.clips.len(), 3);
    for clip in &rigged.clips {
        let min_y = clip_foot_min_y(&rigged.mesh, &rigged.skeleton, &rigged.weights, clip);
        assert!(min_y >= -1e-4, "clip {} foot min y {min_y}", clip.name);
        // and no vertex at all penetrates (the clamp's stronger claim)
        for frame in &clip.frames {
            let skinned = skin_positions(&rigged.mesh, &rigged.skeleton, &rigged.weights, frame);
            let m = skinned.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
            assert!(m >= -1e-6, "clip {} frame min y {m}", clip.name);
        }
    }
}

#[test]
fn determinism_twin_run_byte_identical() {
    let src = synthetic_humanoid();
    let (_, a) = rig_to_glb(&src).unwrap();
    let (_, b) = rig_to_glb(&src).unwrap();
    assert_eq!(a, b, "twin-run GLB bytes must be identical");
    assert_eq!(&a[0..4], b"glTF");
}

#[test]
fn exported_census_agrees_with_in_memory() {
    // L-160: never certify from the GLB alone — the two censuses
    // must agree, joint set included.
    let src = synthetic_humanoid();
    let (rigged, bytes) = rig_to_glb(&src).unwrap();
    let read = lumen_autorig::glb::read_rigged(&bytes).unwrap();
    let expected: Vec<String> = JOINT_DEFS.iter().map(|(n, _)| n.to_string()).collect();
    assert_eq!(read.joint_names, expected, "exported joint set");
    let a = census_weights(&rigged.weights);
    let b = census_weights(&read.weights);
    assert_eq!(a.zero_weight_vertices, b.zero_weight_vertices);
    assert_eq!(a.bad_sum_vertices, b.bad_sum_vertices);
    for j in 0..JOINT_COUNT {
        assert!(
            (a.bone_mass[j] - b.bone_mass[j]).abs() < 1e-2,
            "bone {j} mass {} vs {}",
            a.bone_mass[j],
            b.bone_mass[j]
        );
    }
    assert_eq!(read.animation_names, vec!["idle", "walk", "run"]);
    assert!(b.passes());
}

#[test]
fn unsegmentable_mesh_fails_closed() {
    // a lone sphere: no legs, no arms — must refuse by name
    let mut m = MeshData::default();
    let rings: Vec<(V3, f32, f32)> = (0..=12)
        .map(|i| {
            let t = i as f32 / 12.0;
            let y = -0.5 + t;
            let r = (std::f32::consts::PI * t).sin() * 0.5 + 0.001;
            ([0.0, y, 0.0], r, r)
        })
        .collect();
    loft(&mut m, &rings, 16);
    match rig_mesh(&m) {
        Err(AutoRigError::Unsegmentable { .. }) => {}
        other => panic!("expected Unsegmentable, got {:?}", other.map(|_| "ok")),
    }
}

#[test]
fn obj_input_rigs() {
    let src = synthetic_humanoid();
    let mut text = String::new();
    for p in &src.positions {
        text.push_str(&format!("v {} {} {}\n", p[0], p[1], p[2]));
    }
    for t in src.indices.as_chunks::<3>().0 {
        text.push_str(&format!("f {} {} {}\n", t[0] + 1, t[1] + 1, t[2] + 1));
    }
    let loaded = lumen_autorig::mesh::load_obj_mesh(&text).unwrap();
    let rigged = rig_mesh(&loaded).unwrap();
    assert!(census_weights(&rigged.weights).passes());
}
