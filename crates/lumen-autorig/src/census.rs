//! The census gate — L-157/L-160 verification by count.
//!
//! A rig is certified from the constructed numbers, never from
//! an operation's success return (L-157 mode 1), and per-bone
//! mass is part of the certificate because full coverage with
//! wrong distribution is exactly L-157 mode 2's signature (hand
//! mass 0.0 while coverage read full). Per L-160, the census
//! runs on the in-memory weights AND on the exported GLB's
//! joint set + weights read back; the two must agree, joint
//! count included — an exporter that hides unskinned vertices
//! behind an extra neutral joint changes the joint count and
//! trips the comparison.

use crate::skeleton::{DEFORM_COUNT, JOINT_COUNT};
use crate::weights::{MAX_INFLUENCES, SkinWeights};

#[derive(Debug, Clone, PartialEq)]
pub struct Census {
    pub vertices: usize,
    /// Vertices whose weights sum to zero.
    pub zero_weight_vertices: usize,
    /// Vertices whose weight sum deviates from 1 by > 1e-3.
    pub bad_sum_vertices: usize,
    /// Vertices using more than MAX_INFLUENCES influences.
    pub over_influence_vertices: usize,
    /// Total weight mass per skeleton joint (index-aligned).
    pub bone_mass: [f32; JOINT_COUNT],
    /// Deform bones carrying zero mass.
    pub massless_deform_bones: Vec<usize>,
}

impl Census {
    /// The gate: full coverage, normalized sums, influence cap,
    /// and mass on every deform bone — both hand bones included
    /// (the exact L-157 tell).
    pub fn passes(&self) -> bool {
        self.zero_weight_vertices == 0
            && self.bad_sum_vertices == 0
            && self.over_influence_vertices == 0
            && self.massless_deform_bones.is_empty()
    }

    pub fn hand_mass(&self) -> (f32, f32) {
        (
            self.bone_mass[crate::skeleton::J_L_HAND],
            self.bone_mass[crate::skeleton::J_R_HAND],
        )
    }
}

pub fn census_weights(weights: &SkinWeights) -> Census {
    let mut c = Census {
        vertices: weights.weights.len(),
        zero_weight_vertices: 0,
        bad_sum_vertices: 0,
        over_influence_vertices: 0,
        bone_mass: [0.0; JOINT_COUNT],
        massless_deform_bones: Vec::new(),
    };
    for (vi, w) in weights.weights.iter().enumerate() {
        let sum: f32 = w.iter().sum();
        if sum == 0.0 {
            c.zero_weight_vertices += 1;
        }
        if (sum - 1.0).abs() > 1e-3 {
            c.bad_sum_vertices += 1;
        }
        let nz = w.iter().filter(|x| **x > 0.0).count();
        if nz > MAX_INFLUENCES {
            c.over_influence_vertices += 1;
        }
        for k in 0..MAX_INFLUENCES {
            if w[k] > 0.0 {
                c.bone_mass[weights.joints[vi][k] as usize] += w[k];
            }
        }
    }
    for j in 1..JOINT_COUNT {
        if c.bone_mass[j] <= 0.0 {
            c.massless_deform_bones.push(j);
        }
    }
    debug_assert!(c.massless_deform_bones.len() <= DEFORM_COUNT);
    c
}
