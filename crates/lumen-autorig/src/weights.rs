//! Weight construction — the L-157 answers, as mechanism.
//!
//! Ledger L-157 names two silent weight-transfer failure modes:
//! (1) a transfer operator that reports success while weighting
//! nothing, and (2) nearest-surface correspondence across
//! rest-pose divergence assigning foreign-part weights (hand
//! vertices took thigh weights) while coverage read full.
//!
//! This crate has no transfer operator and no source body, so
//! neither mode can occur:
//! - Weights are CONSTRUCTED directly by this code from the
//!   target mesh's own geometry: joints are placed from the
//!   mesh itself (see [`crate::skeleton`]), and each vertex's
//!   weights are a deterministic function of capsule distance
//!   to the bone segments of its own region.
//! - Region scoping: a vertex's candidate bones are the chain
//!   containing its NEAREST bone segment, plus that chain's
//!   parent bone. A hand vertex beside a thigh is in the arm
//!   region because the hand/forearm capsules are its nearest
//!   segments; thigh bones are not in its candidate set at all,
//!   so the L-157 hand→thigh assignment is impossible by
//!   construction, not tuned away.
//! - Within the region: inverse-square falloff over capsule
//!   distance, top-[`MAX_INFLUENCES`] influences, normalized to
//!   sum 1. Verification is by census over the constructed
//!   numbers (see [`crate::census`]), never by an operation's
//!   success return.

use crate::Result;
use crate::math::point_segment;
use crate::mesh::MeshData;
use crate::skeleton::*;

pub const MAX_INFLUENCES: usize = 4;
/// Falloff epsilon: (0.02 m)^2 — keeps on-segment weights large
/// but finite.
const EPS: f32 = 0.0004;

/// Chains over deform joints. Region = the chain of the
/// vertex's nearest bone.
const CHAINS: [&[usize]; 5] = [
    &[J_HIPS, J_SPINE, J_SPINE2, J_NECK, J_HEAD],
    &[J_L_SHOULDER, J_L_ARM, J_L_FOREARM, J_L_HAND],
    &[J_R_SHOULDER, J_R_ARM, J_R_FOREARM, J_R_HAND],
    &[J_L_UPLEG, J_L_LEG, J_L_FOOT, J_L_TOE],
    &[J_R_UPLEG, J_R_LEG, J_R_FOOT, J_R_TOE],
];
/// Parent bone admitted alongside each chain (spine chain has
/// none; arms blend to the chest, legs to the pelvis).
const CHAIN_PARENT: [Option<usize>; 5] = [
    None,
    Some(J_SPINE2),
    Some(J_SPINE2),
    Some(J_HIPS),
    Some(J_HIPS),
];

fn chain_of(joint: usize) -> usize {
    for (i, ch) in CHAINS.iter().enumerate() {
        if ch.contains(&joint) {
            return i;
        }
    }
    0
}

#[derive(Debug, Clone)]
pub struct SkinWeights {
    /// Skeleton joint indices, zero-padded to 4.
    pub joints: Vec<[u16; MAX_INFLUENCES]>,
    pub weights: Vec<[f32; MAX_INFLUENCES]>,
}

/// Construct skin weights for every vertex. Deterministic:
/// fixed iteration order, no hashing, no RNG.
pub fn build_weights(mesh: &MeshData, skel: &Skeleton) -> Result<SkinWeights> {
    let segments: Vec<(crate::math::V3, crate::math::V3)> =
        (1..JOINT_COUNT).map(|j| skel.segment(j)).collect();
    let n = mesh.vertex_count();
    let mut joints = Vec::with_capacity(n);
    let mut weights = Vec::with_capacity(n);
    for p in &mesh.positions {
        // capsule distances to every deform bone segment
        let mut dist = [0.0f32; JOINT_COUNT];
        let mut nearest = J_HIPS;
        let mut best = f32::INFINITY;
        for (k, j) in (1..JOINT_COUNT).enumerate() {
            let (d, _) = point_segment(*p, segments[k].0, segments[k].1);
            dist[j] = d;
            if d < best {
                best = d;
                nearest = j;
            }
        }
        let chain = chain_of(nearest);
        let mut cand: Vec<usize> = CHAINS[chain].to_vec();
        if let Some(parent) = CHAIN_PARENT[chain] {
            cand.push(parent);
        }
        // inverse-square falloff
        let mut scored: Vec<(usize, f32)> = cand
            .iter()
            .map(|&j| (j, 1.0 / (dist[j] * dist[j] + EPS)))
            .collect();
        // deterministic order: weight desc, joint index asc
        scored.sort_by(|a, b| {
            b.1.partial_cmp(&a.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.0.cmp(&b.0))
        });
        scored.truncate(MAX_INFLUENCES);
        let sum: f32 = scored.iter().map(|s| s.1).sum();
        let mut jj = [0u16; MAX_INFLUENCES];
        let mut ww = [0.0f32; MAX_INFLUENCES];
        if sum > 0.0 && sum.is_finite() {
            for (i, (j, w)) in scored.iter().enumerate() {
                jj[i] = *j as u16;
                ww[i] = w / sum;
            }
        } else {
            // unreachable for finite meshes (distances finite),
            // but fail closed onto the nearest bone rather than
            // emitting a zero-weight vertex
            jj[0] = nearest as u16;
            ww[0] = 1.0;
        }
        joints.push(jj);
        weights.push(ww);
    }
    Ok(SkinWeights { joints, weights })
}
