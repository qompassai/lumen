//! The census: independent measurement of a frozen clip's
//! world-space outcome, used by the known-motion controls.
//!
//! Two snapshot paths exist on purpose:
//!
//! - [`evaluator_snapshots`] runs the engine's own
//!   `Evaluator` — the production path a game would use.
//! - [`fk_snapshots`] re-derives world transforms from the
//!   typed clip with matrix forward kinematics written for
//!   this crate — an independent derivation in the D17
//!   sense (the A10.1 lesson: a convention claim is only
//!   verified when two derivations of it agree).
//!
//! The controls assert the two paths agree with each other
//! AND with the authored intent; any one of the three
//! disagreeing is a caught defect, not a number to average.

use lumen_engine::clip::Clip;
use lumen_engine::eval::Evaluator;
use lumen_engine::rig::Rig;

use crate::math::{Quat, Vec3, q_angle_between_deg, q_norm, q_slerp, v_len, v_sub};

/// One node's world transform at one frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NodeSnapshot {
    /// World position, metres.
    pub position: Vec3,
    /// World rotation (unit quaternion).
    pub rotation: Quat,
}

fn widen3(v: [f32; 3]) -> Vec3 {
    [f64::from(v[0]), f64::from(v[1]), f64::from(v[2])]
}

fn widen4(q: [f32; 4]) -> Quat {
    [
        f64::from(q[0]),
        f64::from(q[1]),
        f64::from(q[2]),
        f64::from(q[3]),
    ]
}

/// World snapshots for every frame of the clip, via the
/// engine evaluator (production path). Takes the clip's
/// bytes because that is the evaluator's load interface.
pub fn evaluator_snapshots(rig: &Rig, clip_bytes: &[u8]) -> Result<Vec<Vec<NodeSnapshot>>, String> {
    let clip = lumen_engine::clip::parse_clip(clip_bytes).map_err(|e| e.to_string())?;
    let mut eval = Evaluator::new(rig.clone());
    eval.load_clip(clip_bytes).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for frame in clip.range_start..=clip.range_end {
        let pose = eval.evaluate(frame);
        out.push(
            pose.nodes
                .iter()
                .map(|n| NodeSnapshot {
                    position: widen3(n.translation),
                    rotation: q_norm(widen4(n.rotation)),
                })
                .collect(),
        );
    }
    Ok(out)
}

/// World snapshots for every frame of the clip, via this
/// crate's own matrix FK over the typed clip (independent
/// path). Handles the interpolation kinds the ingest core
/// emits (`linear`, `step`); ingest-produced clips contain
/// no other kind.
pub fn fk_snapshots(rig: &Rig, clip: &Clip) -> Vec<Vec<NodeSnapshot>> {
    let mut out = Vec::new();
    for frame in clip.range_start..=clip.range_end {
        out.push(fk_frame(rig, Some(clip), frame));
    }
    out
}

/// The rig's rest world snapshots (no clip applied).
pub fn rest_snapshots(rig: &Rig) -> Vec<NodeSnapshot> {
    fk_frame(rig, None, 0)
}

type Mat4 = [[f64; 4]; 4];

fn mat_mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [[0.0; 4]; 4];
    for (r, row) in out.iter_mut().enumerate() {
        for (c, cell) in row.iter_mut().enumerate() {
            *cell = (0..4).map(|k| a[r][k] * b[k][c]).sum();
        }
    }
    out
}

fn mat_from_trs(t: Vec3, q: Quat, s: Vec3) -> Mat4 {
    let [x, y, z, w] = q_norm(q);
    let (xx, yy, zz) = (x * x, y * y, z * z);
    let (xy, xz, yz) = (x * y, x * z, y * z);
    let (wx, wy, wz) = (w * x, w * y, w * z);
    let r = [
        [1.0 - 2.0 * (yy + zz), 2.0 * (xy - wz), 2.0 * (xz + wy)],
        [2.0 * (xy + wz), 1.0 - 2.0 * (xx + zz), 2.0 * (yz - wx)],
        [2.0 * (xz - wy), 2.0 * (yz + wx), 1.0 - 2.0 * (xx + yy)],
    ];
    [
        [r[0][0] * s[0], r[0][1] * s[1], r[0][2] * s[2], t[0]],
        [r[1][0] * s[0], r[1][1] * s[1], r[1][2] * s[2], t[1]],
        [r[2][0] * s[0], r[2][1] * s[1], r[2][2] * s[2], t[2]],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

fn quat_from_mat(m: &Mat4) -> Quat {
    // Normalise the basis columns first (any uniform scale
    // rides out; ingest rigs carry unit rest scale).
    let mut cols = [[0.0; 3]; 3];
    for (c, col) in cols.iter_mut().enumerate() {
        let v = [m[0][c], m[1][c], m[2][c]];
        let l = v_len(v).max(1e-12);
        *col = [v[0] / l, v[1] / l, v[2] / l];
    }
    let r = [
        [cols[0][0], cols[1][0], cols[2][0]],
        [cols[0][1], cols[1][1], cols[2][1]],
        [cols[0][2], cols[1][2], cols[2][2]],
    ];
    let trace = r[0][0] + r[1][1] + r[2][2];
    let q = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        [
            (r[2][1] - r[1][2]) / s,
            (r[0][2] - r[2][0]) / s,
            (r[1][0] - r[0][1]) / s,
            0.25 * s,
        ]
    } else if r[0][0] > r[1][1] && r[0][0] > r[2][2] {
        let s = (1.0 + r[0][0] - r[1][1] - r[2][2]).sqrt() * 2.0;
        [
            0.25 * s,
            (r[0][1] + r[1][0]) / s,
            (r[0][2] + r[2][0]) / s,
            (r[2][1] - r[1][2]) / s,
        ]
    } else if r[1][1] > r[2][2] {
        let s = (1.0 + r[1][1] - r[0][0] - r[2][2]).sqrt() * 2.0;
        [
            (r[0][1] + r[1][0]) / s,
            0.25 * s,
            (r[1][2] + r[2][1]) / s,
            (r[0][2] - r[2][0]) / s,
        ]
    } else {
        let s = (1.0 + r[2][2] - r[0][0] - r[1][1]).sqrt() * 2.0;
        [
            (r[0][2] + r[2][0]) / s,
            (r[1][2] + r[2][1]) / s,
            0.25 * s,
            (r[1][0] - r[0][1]) / s,
        ]
    };
    q_norm(q)
}

/// Samples one typed channel at an integer frame, in f64.
fn sample_keys(channel: &lumen_engine::clip::Channel, frame: i64) -> Vec<f64> {
    let widen = |v: &[f32]| v.iter().map(|x| f64::from(*x)).collect::<Vec<f64>>();
    let keys = &channel.keys;
    if keys.is_empty() {
        return Vec::new();
    }
    if frame <= keys[0].frame {
        return widen(&keys[0].value);
    }
    if frame >= keys[keys.len() - 1].frame {
        return widen(&keys[keys.len() - 1].value);
    }
    for pair in keys.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if frame >= a.frame && frame <= b.frame {
            if a.interp == "step" || b.frame == a.frame {
                return widen(&a.value);
            }
            let f = (frame - a.frame) as f64 / (b.frame - a.frame) as f64;
            if a.value.len() == 4 && b.value.len() == 4 {
                let qa = [
                    f64::from(a.value[0]),
                    f64::from(a.value[1]),
                    f64::from(a.value[2]),
                    f64::from(a.value[3]),
                ];
                let qb = [
                    f64::from(b.value[0]),
                    f64::from(b.value[1]),
                    f64::from(b.value[2]),
                    f64::from(b.value[3]),
                ];
                return q_slerp(qa, qb, f).to_vec();
            }
            return a
                .value
                .iter()
                .zip(b.value.iter())
                .map(|(x, y)| f64::from(*x) + f * (f64::from(*y) - f64::from(*x)))
                .collect();
        }
    }
    widen(&keys[keys.len() - 1].value)
}

fn fk_frame(rig: &Rig, clip: Option<&Clip>, frame: i64) -> Vec<NodeSnapshot> {
    let mut translations: Vec<Option<Vec3>> = vec![None; rig.nodes.len()];
    let mut rotations: Vec<Option<Quat>> = vec![None; rig.nodes.len()];
    if let Some(clip) = clip {
        for channel in &clip.channels {
            if channel.kind != "joint" {
                continue;
            }
            let Some(node) = rig.node_index(&channel.name) else {
                continue;
            };
            let value = sample_keys(channel, frame);
            match channel.property.as_str() {
                "translation" if value.len() == 3 => {
                    translations[node] = Some([value[0], value[1], value[2]]);
                }
                "rotation" if value.len() == 4 => {
                    rotations[node] = Some([value[0], value[1], value[2], value[3]]);
                }
                _ => {}
            }
        }
    }
    let mut world: Vec<Mat4> = Vec::with_capacity(rig.nodes.len());
    let mut out: Vec<NodeSnapshot> = Vec::with_capacity(rig.nodes.len());
    for (i, node) in rig.nodes.iter().enumerate() {
        let t = translations[i].unwrap_or_else(|| widen3(node.translation));
        let q = rotations[i].unwrap_or_else(|| widen4(node.rotation));
        let s = widen3(node.scale);
        let local = mat_from_trs(t, q, s);
        let w = match node.parent {
            None => local,
            Some(p) => mat_mul(&world[p], &local),
        };
        world.push(w);
        out.push(NodeSnapshot {
            position: [w[0][3], w[1][3], w[2][3]],
            rotation: quat_from_mat(&w),
        });
    }
    out
}

/// A summary over a snapshot series.
#[derive(Debug, Clone, PartialEq)]
pub struct CensusSummary {
    /// Frames censused.
    pub frames: usize,
    /// Rig root node index.
    pub root: usize,
    /// Root displacement between the first and last frame,
    /// metres.
    pub root_displacement: f64,
    /// Per-node max angle from rest, degrees, by node id.
    pub max_angle_from_rest_deg: Vec<(String, f64)>,
    /// Per-node world position range (min, max), by node id.
    pub world_range: Vec<(String, Vec3, Vec3)>,
}

/// Summarises a snapshot series against the rig's rest pose.
pub fn summarize(rig: &Rig, snapshots: &[Vec<NodeSnapshot>]) -> CensusSummary {
    let root = rig
        .nodes
        .iter()
        .position(|n| n.parent.is_none())
        .unwrap_or(0);
    let rest = rest_snapshots(rig);
    let mut max_angle: Vec<f64> = vec![0.0; rig.nodes.len()];
    let mut lo: Vec<Vec3> = rest.iter().map(|s| s.position).collect();
    let mut hi: Vec<Vec3> = lo.clone();
    for frame in snapshots {
        for (i, snap) in frame.iter().enumerate() {
            max_angle[i] = max_angle[i].max(q_angle_between_deg(snap.rotation, rest[i].rotation));
            for axis in 0..3 {
                lo[i][axis] = lo[i][axis].min(snap.position[axis]);
                hi[i][axis] = hi[i][axis].max(snap.position[axis]);
            }
        }
    }
    let root_displacement = match (snapshots.first(), snapshots.last()) {
        (Some(first), Some(last)) => v_len(v_sub(last[root].position, first[root].position)),
        _ => 0.0,
    };
    CensusSummary {
        frames: snapshots.len(),
        root,
        root_displacement,
        max_angle_from_rest_deg: rig
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id.clone(), max_angle[i]))
            .collect(),
        world_range: rig
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id.clone(), lo[i], hi[i]))
            .collect(),
    }
}

/// The interior angle at `joint` between the bones to
/// `parent_side` and `child_side`, degrees. A straight limb
/// reads 180; flexion is `180 - angle`.
pub fn bone_angle_deg(
    frame: &[NodeSnapshot],
    parent_side: usize,
    joint: usize,
    child_side: usize,
) -> f64 {
    let a = v_sub(frame[parent_side].position, frame[joint].position);
    let b = v_sub(frame[child_side].position, frame[joint].position);
    let (la, lb) = (v_len(a), v_len(b));
    if la < 1e-12 || lb < 1e-12 {
        return 180.0;
    }
    let cos = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]) / (la * lb);
    cos.clamp(-1.0, 1.0).acos().to_degrees()
}
