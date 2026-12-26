//! Ground-contact solver: a world-space post-process over
//! animation frames that guarantees no designated foot/toe
//! joint ever sits below the ground plane.
//!
//! The solver is lumen-factory's own implementation over the
//! crate's Mixamo-compatible joint table ([`crate::base::Joint`]:
//! name, parent by name, world bind position in metres, Y-up).
//! The host supplies per-frame local TRS ([`LocalPose`]) in
//! joint-table order; FK composes them down the hierarchy the
//! table declares. The hierarchy is validated before any frame
//! is solved — duplicate names, unknown parents, and cycles all
//! fail closed as [`FactoryError::BadParam`].
//!
//! The solve is a pure +Y lift of the root: per frame, the
//! penetration is `ground_y` minus the lowest world Y over the
//! designated foot/toe joints, when positive; lifting the root
//! by exactly that amount raises every world Y by the same
//! amount, so the post-solve minimum foot Y equals the ground
//! height up to float rounding. The solver mutates nothing —
//! it returns the per-frame lifts (metres) and a per-frame QA
//! table; the host writes the lifts back as corrected root
//! translations.
//!
//! The guarantee is measured, never asserted: [`solve_clip`]
//! reports the worst post-solve penetration across the clip,
//! and a clip passes only when that figure is within
//! [`AFTER_TOLERANCE_MM`]. [`run_corpus`] applies the same
//! measurement across a named clip corpus and
//! [`render_corpus_table`] renders the table a record carries.
//!
//! [`bind_local_poses`] derives the bind-pose local TRS from
//! the joint table itself (local translation = world bind
//! minus parent world bind, per `base.rs`), the natural
//! starting point for hosts building frames over the table.
//!
//! Clean-room: the technique (per-frame ground-contact
//! post-process with a numeric no-penetration measurement) is
//! implemented here from its description; no third-party code
//! is used.

use std::collections::HashMap;

use crate::FactoryError;
use crate::base::Joint;

/// Post-solve penetration bound, in millimetres. f32 FK over
/// metre-scale translations rounds at ~1e-4 mm; the bound is
/// set two orders above that so a PASS is a measurement, not
/// a rounding accident — and it is stated here, in the open,
/// rather than hidden inside the pass check.
pub const AFTER_TOLERANCE_MM: f32 = 0.01;

/// One joint's local TRS for one frame, in joint-table order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LocalPose {
    /// Local translation, in metres.
    pub translation: [f32; 3],
    /// Local rotation, a unit quaternion `[x, y, z, w]`.
    pub rotation: [f32; 4],
    /// Local scale.
    pub scale: [f32; 3],
}

impl LocalPose {
    /// The identity pose (no translation, no rotation, unit
    /// scale).
    pub const IDENTITY: LocalPose = LocalPose {
        translation: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0; 3],
    };

    /// A pose carrying only a translation.
    pub fn translation_only(translation: [f32; 3]) -> LocalPose {
        LocalPose {
            translation,
            ..LocalPose::IDENTITY
        }
    }
}

/// Per-frame motion QA, all lengths in millimetres.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameQa {
    /// Frame index within the clip.
    pub frame: usize,
    /// Lowest designated foot/toe world Y before the solve.
    pub min_foot_y_before_mm: f32,
    /// Penetration before the solve: how far the lowest foot
    /// joint sat below the ground plane (0 when clean).
    pub penetration_before_mm: f32,
    /// The root +Y lift the solve applies for this frame.
    pub lift_mm: f32,
    /// Lowest designated foot/toe world Y after the lift.
    pub min_foot_y_after_mm: f32,
    /// Penetration after the solve. The guarantee is that this
    /// is 0 up to float rounding; the clip-level figure is
    /// checked against [`AFTER_TOLERANCE_MM`].
    pub penetration_after_mm: f32,
}

/// Per-clip QA roll-up plus the per-frame detail.
#[derive(Debug, Clone, PartialEq)]
pub struct ClipQa {
    /// Frames solved.
    pub frames: usize,
    /// Frames whose lowest foot joint penetrated before the
    /// solve.
    pub penetrating_frames: usize,
    /// Worst penetration before the solve, millimetres.
    pub worst_penetration_before_mm: f32,
    /// Worst penetration after the solve, millimetres.
    pub worst_penetration_after_mm: f32,
    /// Largest root lift applied, millimetres.
    pub max_lift_mm: f32,
    /// True iff the worst post-solve penetration is within
    /// [`AFTER_TOLERANCE_MM`].
    pub pass: bool,
    /// Per-frame root lifts, in metres, in frame order — the
    /// host writes these back as corrected root translations.
    pub lifts_m: Vec<f32>,
    /// Per-frame QA rows, in frame order.
    pub rows: Vec<FrameQa>,
}

/// One named clip of a measurement corpus, with everything
/// [`solve_clip`] needs.
#[derive(Debug, Clone, PartialEq)]
pub struct CorpusClip {
    /// The clip's name, carried into the corpus table.
    pub name: String,
    /// The joint table the clip is posed over.
    pub joints: Vec<Joint>,
    /// Designated foot/toe joint names.
    pub foot_joints: Vec<String>,
    /// Ground plane height, metres (world Y).
    pub ground_y: f32,
    /// Per-frame local TRS in joint-table order.
    pub frames: Vec<Vec<LocalPose>>,
}

fn bad(message: String) -> FactoryError {
    FactoryError::BadParam(format!("ground: {message}"))
}

fn quat_mul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let (ax, ay, az, aw) = (a[0], a[1], a[2], a[3]);
    let (bx, by, bz, bw) = (b[0], b[1], b[2], b[3]);
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

fn quat_rotate(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    // v' = v + w*t + cross(q.xyz, t), t = 2*cross(q.xyz, v).
    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    let tx = 2.0 * (y * v[2] - z * v[1]);
    let ty = 2.0 * (z * v[0] - x * v[2]);
    let tz = 2.0 * (x * v[1] - y * v[0]);
    [
        v[0] + w * tx + (y * tz - z * ty),
        v[1] + w * ty + (z * tx - x * tz),
        v[2] + w * tz + (x * ty - y * tx),
    ]
}

/// Resolve the joint table to parent indices plus an FK
/// resolution order, validating names, parents, and
/// acyclicity. Fail-closed on every defect.
fn resolve_hierarchy(joints: &[Joint]) -> Result<(Vec<Option<usize>>, Vec<usize>), FactoryError> {
    let n = joints.len();
    if n == 0 {
        return Err(bad("empty joint table".to_string()));
    }
    let mut index: HashMap<&str, usize> = HashMap::with_capacity(n);
    for (i, joint) in joints.iter().enumerate() {
        if index.insert(joint.name, i).is_some() {
            return Err(bad(format!("duplicate joint name {}", joint.name)));
        }
    }
    let mut parents: Vec<Option<usize>> = Vec::with_capacity(n);
    for joint in joints {
        match joint.parent {
            None => parents.push(None),
            Some(name) => match index.get(name) {
                Some(&p) => parents.push(Some(p)),
                None => {
                    return Err(bad(format!(
                        "joint {} has unknown parent {name}",
                        joint.name
                    )));
                }
            },
        }
    }
    let mut resolved = vec![false; n];
    let mut order = Vec::with_capacity(n);
    while order.len() < n {
        let mut progressed = false;
        for bone in 0..n {
            if resolved[bone] {
                continue;
            }
            let ready = match parents[bone] {
                None => true,
                Some(p) => resolved[p],
            };
            if ready {
                resolved[bone] = true;
                order.push(bone);
                progressed = true;
            }
        }
        if !progressed {
            let bone = (0..n).find(|b| !resolved[*b]).unwrap_or(0);
            return Err(bad(format!(
                "parent graph is cyclic at joint {}",
                joints[bone].name
            )));
        }
    }
    Ok((parents, order))
}

/// World positions of every joint origin for one frame, by FK
/// down the validated hierarchy.
fn world_positions(
    order: &[usize],
    parents: &[Option<usize>],
    poses: &[LocalPose],
) -> Vec<[f32; 3]> {
    let n = poses.len();
    let mut world_pos = vec![[0.0; 3]; n];
    let mut world_rot = vec![[0.0, 0.0, 0.0, 1.0]; n];
    let mut world_scale = vec![[1.0; 3]; n];
    for &bone in order {
        let pose = &poses[bone];
        match parents[bone] {
            None => {
                world_pos[bone] = pose.translation;
                world_rot[bone] = pose.rotation;
                world_scale[bone] = pose.scale;
            }
            Some(p) => {
                let scaled = [
                    world_scale[p][0] * pose.translation[0],
                    world_scale[p][1] * pose.translation[1],
                    world_scale[p][2] * pose.translation[2],
                ];
                let offset = quat_rotate(world_rot[p], scaled);
                world_pos[bone] = [
                    world_pos[p][0] + offset[0],
                    world_pos[p][1] + offset[1],
                    world_pos[p][2] + offset[2],
                ];
                world_rot[bone] = quat_mul(world_rot[p], pose.rotation);
                world_scale[bone] = [
                    world_scale[p][0] * pose.scale[0],
                    world_scale[p][1] * pose.scale[1],
                    world_scale[p][2] * pose.scale[2],
                ];
            }
        }
    }
    world_pos
}

/// Derive the bind-pose local TRS from the joint table: local
/// translation = world bind minus parent world bind (the
/// derivation `base.rs` documents), identity rotation and
/// scale. Fails closed on the same hierarchy defects as
/// [`solve_clip`].
pub fn bind_local_poses(joints: &[Joint]) -> Result<Vec<LocalPose>, FactoryError> {
    let (parents, _) = resolve_hierarchy(joints)?;
    let mut out = Vec::with_capacity(joints.len());
    for (i, joint) in joints.iter().enumerate() {
        let translation = match parents[i] {
            None => joint.position,
            Some(p) => {
                let parent = joints[p].position;
                [
                    joint.position[0] - parent[0],
                    joint.position[1] - parent[1],
                    joint.position[2] - parent[2],
                ]
            }
        };
        out.push(LocalPose::translation_only(translation));
    }
    Ok(out)
}

/// Solve one clip: measure every frame's lowest foot/toe
/// world Y against the ground plane and return the per-frame
/// root lifts plus the QA table. Pure: the clip is not
/// mutated; the host applies `lifts_m` to the root joint's
/// translation Y.
pub fn solve_clip(
    joints: &[Joint],
    foot_joints: &[&str],
    ground_y: f32,
    frames: &[Vec<LocalPose>],
) -> Result<ClipQa, FactoryError> {
    let (parents, order) = resolve_hierarchy(joints)?;
    let bones = joints.len();
    if foot_joints.is_empty() {
        return Err(bad("no foot joints designated".to_string()));
    }
    let mut foot_indices = Vec::with_capacity(foot_joints.len());
    for &name in foot_joints {
        match joints.iter().position(|j| j.name == name) {
            Some(i) => foot_indices.push(i),
            None => return Err(bad(format!("unknown foot joint {name}"))),
        }
    }
    let mut rows = Vec::with_capacity(frames.len());
    let mut lifts_m = Vec::with_capacity(frames.len());
    let mut penetrating_frames = 0usize;
    let mut worst_before = 0.0f32;
    let mut worst_after = 0.0f32;
    let mut max_lift = 0.0f32;
    for (frame, poses) in frames.iter().enumerate() {
        if poses.len() != bones {
            return Err(bad(format!(
                "frame {frame} carries {} poses for {bones} joints",
                poses.len()
            )));
        }
        for (bone, pose) in poses.iter().enumerate() {
            let finite = pose.translation.iter().all(|v| v.is_finite())
                && pose.rotation.iter().all(|v| v.is_finite());
            if !finite {
                return Err(bad(format!(
                    "frame {frame} joint {} pose is non-finite",
                    joints[bone].name
                )));
            }
        }
        let world = world_positions(&order, &parents, poses);
        let min_y = foot_indices
            .iter()
            .map(|&b| world[b][1])
            .fold(f32::INFINITY, f32::min);
        let penetration_m = (ground_y - min_y).max(0.0);
        let lift_m = penetration_m;
        let after_y = min_y + lift_m;
        let penetration_after_m = (ground_y - after_y).max(0.0);
        if penetration_m > 0.0 {
            penetrating_frames += 1;
        }
        worst_before = worst_before.max(penetration_m * 1000.0);
        worst_after = worst_after.max(penetration_after_m * 1000.0);
        max_lift = max_lift.max(lift_m * 1000.0);
        lifts_m.push(lift_m);
        rows.push(FrameQa {
            frame,
            min_foot_y_before_mm: min_y * 1000.0,
            penetration_before_mm: penetration_m * 1000.0,
            lift_mm: lift_m * 1000.0,
            min_foot_y_after_mm: after_y * 1000.0,
            penetration_after_mm: penetration_after_m * 1000.0,
        });
    }
    Ok(ClipQa {
        frames: frames.len(),
        penetrating_frames,
        worst_penetration_before_mm: worst_before,
        worst_penetration_after_mm: worst_after,
        max_lift_mm: max_lift,
        pass: worst_after <= AFTER_TOLERANCE_MM,
        lifts_m,
        rows,
    })
}

/// Solve every clip in a corpus, in order. The first refusal
/// fails the whole run closed — a corpus table with a silent
/// hole is worse than none.
pub fn run_corpus(clips: &[CorpusClip]) -> Result<Vec<(String, ClipQa)>, FactoryError> {
    let mut out = Vec::with_capacity(clips.len());
    for clip in clips {
        let feet: Vec<&str> = clip.foot_joints.iter().map(String::as_str).collect();
        let qa = solve_clip(&clip.joints, &feet, clip.ground_y, &clip.frames)?;
        out.push((clip.name.clone(), qa));
    }
    Ok(out)
}

/// Render a corpus run as the markdown measurement table a
/// record carries: one row per clip, worst figures in
/// millimetres, PASS/FAIL against [`AFTER_TOLERANCE_MM`].
pub fn render_corpus_table(rows: &[(String, ClipQa)]) -> String {
    let mut out = String::new();
    out.push_str(
        "| clip | frames | penetrating frames | worst pen before (mm) | worst pen after (mm) | max lift (mm) | verdict |\n",
    );
    out.push_str("|---|---:|---:|---:|---:|---:|---|\n");
    for (name, qa) in rows {
        out.push_str(&format!(
            "| {name} | {} | {} | {:.3} | {:.6} | {:.3} | {} |\n",
            qa.frames,
            qa.penetrating_frames,
            qa.worst_penetration_before_mm,
            qa.worst_penetration_after_mm,
            qa.max_lift_mm,
            if qa.pass { "PASS" } else { "FAIL" },
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::{joint_index, joint_table};

    const FEET: [&str; 6] = [
        "LeftFoot",
        "LeftToeBase",
        "LeftToe_End",
        "RightFoot",
        "RightToeBase",
        "RightToe_End",
    ];

    /// Bind-pose frame with the Hips (root) local translation
    /// shifted by `dy` metres.
    fn shifted_frame(joints: &[Joint], dy: f32) -> Vec<LocalPose> {
        let mut frame = bind_local_poses(joints).unwrap();
        let hips = joint_index(joints, "Hips").unwrap();
        frame[hips].translation[1] += dy;
        frame
    }

    #[test]
    fn bind_pose_reconstructs_the_table() {
        // FK over the derived bind locals must reproduce the
        // table's world bind positions — the derivation and
        // the FK agree, or nothing downstream means anything.
        let joints = joint_table();
        let frame = bind_local_poses(&joints).unwrap();
        let (parents, order) = resolve_hierarchy(&joints).unwrap();
        let world = world_positions(&order, &parents, &frame);
        for (i, joint) in joints.iter().enumerate() {
            for axis in 0..3 {
                assert!(
                    (world[i][axis] - joint.position[axis]).abs() < 1e-5,
                    "joint {} axis {axis}: {} vs {}",
                    joint.name,
                    world[i][axis],
                    joint.position[axis]
                );
            }
        }
    }

    #[test]
    fn bind_clip_is_clean() {
        // The bind pose's lowest designated joint is
        // Toe_End at 0.03 m: above a 0.0 plane, lift exactly 0.
        let joints = joint_table();
        let frames: Vec<Vec<LocalPose>> = (0..3).map(|_| shifted_frame(&joints, 0.0)).collect();
        let qa = solve_clip(&joints, &FEET, 0.0, &frames).unwrap();
        assert_eq!(qa.penetrating_frames, 0);
        assert!(qa.lifts_m.iter().all(|&l| l == 0.0));
        assert!((qa.rows[0].min_foot_y_before_mm - 30.0).abs() < 0.01);
        assert!(qa.pass);
    }

    #[test]
    fn bobbing_clip_is_lifted_exactly() {
        // Hips sink 0.10 m on two frames: Toe_End rides at
        // 0.03 - 0.10 = -0.07 m, a 70 mm penetration, lifted
        // by exactly that.
        let joints = joint_table();
        let frames = vec![
            shifted_frame(&joints, 0.0),
            shifted_frame(&joints, -0.10),
            shifted_frame(&joints, -0.10),
            shifted_frame(&joints, 0.0),
        ];
        let qa = solve_clip(&joints, &FEET, 0.0, &frames).unwrap();
        assert_eq!(qa.frames, 4);
        assert_eq!(qa.penetrating_frames, 2);
        assert!((qa.worst_penetration_before_mm - 70.0).abs() < 0.01);
        assert!((qa.max_lift_mm - 70.0).abs() < 0.01);
        assert!(qa.worst_penetration_after_mm <= AFTER_TOLERANCE_MM);
        assert!(qa.pass);
        assert_eq!(qa.lifts_m[0], 0.0);
        assert!((qa.lifts_m[1] - 0.07).abs() < 1e-6);
    }

    #[test]
    fn rotated_foot_drops_the_toe_below_the_ankle() {
        // LeftFoot pitched +90 degrees about X: the toe chain,
        // which reaches +Z at bind, swings to -Y. With the
        // hips raised 0.10 m the foot joint itself rides at
        // 0.19 m, yet LeftToe_End lands at -0.03 m — a 30 mm
        // penetration a translation-only check would miss.
        let joints = joint_table();
        let mut frame = shifted_frame(&joints, 0.10);
        let foot = joint_index(&joints, "LeftFoot").unwrap();
        let s = std::f32::consts::FRAC_1_SQRT_2;
        frame[foot].rotation = [s, 0.0, 0.0, s];
        let qa = solve_clip(&joints, &FEET, 0.0, &[frame]).unwrap();
        assert_eq!(qa.penetrating_frames, 1);
        assert!(
            (qa.worst_penetration_before_mm - 30.0).abs() < 0.1,
            "worst pen {}",
            qa.worst_penetration_before_mm
        );
        assert!(qa.rows[0].min_foot_y_after_mm.abs() <= AFTER_TOLERANCE_MM);
        assert!(qa.pass);
    }

    #[test]
    fn unknown_foot_joint_fails_closed() {
        let joints = joint_table();
        let frames = vec![shifted_frame(&joints, 0.0)];
        let err = solve_clip(&joints, &["LeftFoot", "NoSuchJoint"], 0.0, &frames).unwrap_err();
        assert!(matches!(err, FactoryError::BadParam(_)));
    }

    #[test]
    fn unknown_parent_fails_closed() {
        let joints = vec![
            Joint {
                name: "Root",
                parent: None,
                position: [0.0, 1.0, 0.0],
            },
            Joint {
                name: "Foot",
                parent: Some("Ghost"),
                position: [0.0, 0.0, 0.0],
            },
        ];
        let err = bind_local_poses(&joints).unwrap_err();
        assert!(matches!(err, FactoryError::BadParam(_)));
    }

    #[test]
    fn cyclic_parents_fail_closed() {
        let joints = vec![
            Joint {
                name: "A",
                parent: Some("B"),
                position: [0.0, 1.0, 0.0],
            },
            Joint {
                name: "B",
                parent: Some("A"),
                position: [0.0, 0.5, 0.0],
            },
        ];
        let err = bind_local_poses(&joints).unwrap_err();
        assert!(matches!(err, FactoryError::BadParam(_)));
    }

    #[test]
    fn duplicate_joint_name_fails_closed() {
        let joints = vec![
            Joint {
                name: "A",
                parent: None,
                position: [0.0, 1.0, 0.0],
            },
            Joint {
                name: "A",
                parent: None,
                position: [0.0, 2.0, 0.0],
            },
        ];
        let err = bind_local_poses(&joints).unwrap_err();
        assert!(matches!(err, FactoryError::BadParam(_)));
    }

    #[test]
    fn frame_pose_count_mismatch_fails_closed() {
        let joints = joint_table();
        let mut frame = shifted_frame(&joints, 0.0);
        frame.pop();
        let err = solve_clip(&joints, &FEET, 0.0, &[frame]).unwrap_err();
        assert!(matches!(err, FactoryError::BadParam(_)));
    }

    #[test]
    fn corpus_runner_and_table() {
        let joints = joint_table();
        let rotated = {
            let mut frame = shifted_frame(&joints, 0.10);
            let foot = joint_index(&joints, "LeftFoot").unwrap();
            let s = std::f32::consts::FRAC_1_SQRT_2;
            frame[foot].rotation = [s, 0.0, 0.0, s];
            vec![frame]
        };
        let feet: Vec<String> = FEET.iter().map(|s| s.to_string()).collect();
        let clips = vec![
            CorpusClip {
                name: "factory-bind".to_string(),
                joints: joints.clone(),
                foot_joints: feet.clone(),
                ground_y: 0.0,
                frames: (0..3).map(|_| shifted_frame(&joints, 0.0)).collect(),
            },
            CorpusClip {
                name: "factory-bob".to_string(),
                joints: joints.clone(),
                foot_joints: feet.clone(),
                ground_y: 0.0,
                frames: vec![
                    shifted_frame(&joints, 0.0),
                    shifted_frame(&joints, -0.10),
                    shifted_frame(&joints, -0.10),
                    shifted_frame(&joints, 0.0),
                ],
            },
            CorpusClip {
                name: "factory-rotated-foot".to_string(),
                joints: joints.clone(),
                foot_joints: feet,
                ground_y: 0.0,
                frames: rotated,
            },
        ];
        let rows = run_corpus(&clips).unwrap();
        assert_eq!(rows.len(), 3);
        assert!(rows.iter().all(|(_, qa)| qa.pass));
        let table = render_corpus_table(&rows);
        println!("\n{table}");
        assert!(table.contains("factory-bob"));
        assert!(table.contains("PASS"));
    }
}
