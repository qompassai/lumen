//! Linear-blend skinning over the crate's own rig — the
//! evaluation surface for the pose battery and the clip ground
//! certification. Pure functions of (mesh, skeleton, weights,
//! pose); no state.

use crate::math::{Mat4, Quat, V3, mat_mul, mat_tr, mat_transform_point};
use crate::mesh::MeshData;
use crate::skeleton::{JOINT_COUNT, Skeleton};
use crate::weights::SkinWeights;

/// A pose: per-joint local rotations plus a vertical offset
/// applied to the Hips translation (bob / ground clamp).
#[derive(Debug, Clone)]
pub struct Pose {
    pub rotations: [Quat; JOINT_COUNT],
    pub hips_dy: f32,
}

impl Default for Pose {
    fn default() -> Self {
        Self {
            rotations: [crate::math::IDENTITY_Q; JOINT_COUNT],
            hips_dy: 0.0,
        }
    }
}

/// World matrix per joint under `pose`.
pub fn world_matrices(skel: &Skeleton, pose: &Pose) -> Vec<Mat4> {
    let mut world: Vec<Mat4> = Vec::with_capacity(JOINT_COUNT);
    for (i, j) in skel.joints.iter().enumerate() {
        let local_t = match j.parent {
            Some(p) => {
                let mut t = crate::math::sub(j.pos, skel.joints[p].pos);
                if i == crate::skeleton::J_HIPS {
                    t[1] += pose.hips_dy;
                }
                t
            }
            None => j.pos,
        };
        let local = mat_tr(local_t, pose.rotations[i]);
        let w = match j.parent {
            Some(p) => mat_mul(world[p], local),
            None => local,
        };
        world.push(w);
    }
    world
}

/// Skin matrices: world * inverse-bind. Bind rotations are
/// identity by construction, so inverse-bind is T(-pos).
pub fn skin_matrices(skel: &Skeleton, pose: &Pose) -> Vec<Mat4> {
    let world = world_matrices(skel, pose);
    (0..JOINT_COUNT)
        .map(|i| {
            let ibm = crate::math::mat_translation(crate::math::scale(skel.joints[i].pos, -1.0));
            mat_mul(world[i], ibm)
        })
        .collect()
}

pub fn skin_positions(
    mesh: &MeshData,
    skel: &Skeleton,
    weights: &SkinWeights,
    pose: &Pose,
) -> Vec<V3> {
    let mats = skin_matrices(skel, pose);
    mesh.positions
        .iter()
        .enumerate()
        .map(|(vi, p)| {
            let mut acc = [0.0f32; 3];
            for k in 0..crate::weights::MAX_INFLUENCES {
                let w = weights.weights[vi][k];
                if w == 0.0 {
                    continue;
                }
                let m = mats[weights.joints[vi][k] as usize];
                let tp = mat_transform_point(m, *p);
                acc = crate::math::add(acc, crate::math::scale(tp, w));
            }
            acc
        })
        .collect()
}
