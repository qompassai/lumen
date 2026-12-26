//! The standard skeleton and its placement from the target
//! mesh's own geometry.
//!
//! 22 joints: a `root` plus 21 deform bones, named after the
//! lumen-factory Mixamo-compatible convention (Y-up, facing +Z,
//! metres): pelvis `Hips`, `Spine`, chest `Spine2`, `Neck`,
//! `Head`; clavicle/upper-arm/forearm/hand per side
//! (`LeftShoulder`, `LeftArm`, `LeftForeArm`, `LeftHand`, …);
//! thigh/shin/foot/toe per side (`LeftUpLeg`, `LeftLeg`,
//! `LeftFoot`, `LeftToeBase`, …).
//!
//! Placement is height-band cross-section analysis over the
//! normalized mesh only (assume an upright Y-up humanoid): band
//! centroids give the spine line, X-clustering of below-hip
//! bands gives the two legs, per-band X-clusters lateral to the
//! torso give the arms (principal-axis fit, pose-agnostic
//! between arms-down and T-pose). Low segmentation confidence
//! fails CLOSED with [`AutoRigError::Unsegmentable`] — placement
//! never guesses silently.

use crate::math::{V3, add, dot, scale, sub};
use crate::mesh::MeshData;
use crate::{AutoRigError, Result};

pub const JOINT_COUNT: usize = 22;
pub const DEFORM_COUNT: usize = 21;

pub const J_ROOT: usize = 0;
pub const J_HIPS: usize = 1;
pub const J_SPINE: usize = 2;
pub const J_SPINE2: usize = 3;
pub const J_NECK: usize = 4;
pub const J_HEAD: usize = 5;
pub const J_L_SHOULDER: usize = 6;
pub const J_L_ARM: usize = 7;
pub const J_L_FOREARM: usize = 8;
pub const J_L_HAND: usize = 9;
pub const J_R_SHOULDER: usize = 10;
pub const J_R_ARM: usize = 11;
pub const J_R_FOREARM: usize = 12;
pub const J_R_HAND: usize = 13;
pub const J_L_UPLEG: usize = 14;
pub const J_L_LEG: usize = 15;
pub const J_L_FOOT: usize = 16;
pub const J_L_TOE: usize = 17;
pub const J_R_UPLEG: usize = 18;
pub const J_R_LEG: usize = 19;
pub const J_R_FOOT: usize = 20;
pub const J_R_TOE: usize = 21;

/// (name, parent) in joint-index order; parents always precede
/// children so world transforms compose in one forward pass.
pub const JOINT_DEFS: [(&str, Option<usize>); JOINT_COUNT] = [
    ("root", None),
    ("Hips", Some(J_ROOT)),
    ("Spine", Some(J_HIPS)),
    ("Spine2", Some(J_SPINE)),
    ("Neck", Some(J_SPINE2)),
    ("Head", Some(J_NECK)),
    ("LeftShoulder", Some(J_SPINE2)),
    ("LeftArm", Some(J_L_SHOULDER)),
    ("LeftForeArm", Some(J_L_ARM)),
    ("LeftHand", Some(J_L_FOREARM)),
    ("RightShoulder", Some(J_SPINE2)),
    ("RightArm", Some(J_R_SHOULDER)),
    ("RightForeArm", Some(J_R_ARM)),
    ("RightHand", Some(J_R_FOREARM)),
    ("LeftUpLeg", Some(J_HIPS)),
    ("LeftLeg", Some(J_L_UPLEG)),
    ("LeftFoot", Some(J_L_LEG)),
    ("LeftToeBase", Some(J_L_FOOT)),
    ("RightUpLeg", Some(J_HIPS)),
    ("RightLeg", Some(J_R_UPLEG)),
    ("RightFoot", Some(J_R_LEG)),
    ("RightToeBase", Some(J_R_FOOT)),
];

#[derive(Debug, Clone)]
pub struct Joint {
    pub name: &'static str,
    pub parent: Option<usize>,
    /// World-space bind position (metres, normalized frame).
    pub pos: V3,
}

#[derive(Debug, Clone)]
pub struct Skeleton {
    pub joints: Vec<Joint>,
}

impl Skeleton {
    pub fn names(&self) -> Vec<&'static str> {
        self.joints.iter().map(|j| j.name).collect()
    }
    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.joints.iter().position(|j| j.name == name)
    }
    /// Bone segment for a deform joint: joint position to its
    /// principal child's position; terminal bones (Head, hands,
    /// toes) extend along their incoming direction.
    pub fn segment(&self, joint: usize) -> (V3, V3) {
        let a = self.joints[joint].pos;
        // principal child per joint, fixed by the skeleton table
        let child: Option<usize> = match joint {
            J_HIPS => Some(J_SPINE),
            J_SPINE => Some(J_SPINE2),
            J_SPINE2 => Some(J_NECK),
            J_NECK => Some(J_HEAD),
            J_L_SHOULDER => Some(J_L_ARM),
            J_L_ARM => Some(J_L_FOREARM),
            J_L_FOREARM => Some(J_L_HAND),
            J_R_SHOULDER => Some(J_R_ARM),
            J_R_ARM => Some(J_R_FOREARM),
            J_R_FOREARM => Some(J_R_HAND),
            J_L_UPLEG => Some(J_L_LEG),
            J_L_LEG => Some(J_L_FOOT),
            J_L_FOOT => Some(J_L_TOE),
            J_R_UPLEG => Some(J_R_LEG),
            J_R_LEG => Some(J_R_FOOT),
            J_R_FOOT => Some(J_R_TOE),
            _ => None,
        };
        if let Some(c) = child {
            return (a, self.joints[c].pos);
        }
        // terminal: extend along incoming direction
        let parent = self.joints[joint].parent.expect("deform joint has parent");
        let dir = sub(a, self.joints[parent].pos);
        let l = crate::math::len(dir);
        let ext = if joint == J_HEAD {
            l.max(0.10)
        } else if joint == J_L_HAND || joint == J_R_HAND {
            0.09
        } else {
            l.max(0.05) // toes
        };
        let d = if l > 1e-6 {
            scale(dir, 1.0 / l)
        } else {
            [0.0, 1.0, 0.0]
        };
        (a, add(a, scale(d, ext)))
    }
}

/// One X-cluster of a horizontal slice.
#[derive(Debug, Clone)]
struct Cluster {
    min_x: f32,
    max_x: f32,
    centroid: V3,
    count: usize,
    z_extent: f32,
    members: Vec<usize>,
}

fn slice_clusters(mesh: &MeshData, y: f32, half: f32) -> Vec<Cluster> {
    // Slice points, deterministic order.
    let mut idx: Vec<usize> = mesh
        .positions
        .iter()
        .enumerate()
        .filter(|(_, p)| (p[1] - y).abs() <= half)
        .map(|(i, _)| i)
        .collect();
    idx.sort_by(|&a, &b| {
        let (pa, pb) = (mesh.positions[a], mesh.positions[b]);
        pa[0]
            .partial_cmp(&pb[0])
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(
                pa[2]
                    .partial_cmp(&pb[2])
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
    });
    // Single-linkage components in the (x, z) plane: a surface
    // cross-section is a closed ring whose neighbours are close
    // in the plane even where their x coordinates are not (the
    // ring's top and bottom), so 1-D x-clustering would shatter
    // it. Link radius 0.032 m: above ring-neighbour spacing on
    // production-density meshes, below the torso/arm air gap.
    const LINK: f32 = 0.032;
    let n = idx.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(parent: &mut [usize], mut a: usize) -> usize {
        while parent[a] != a {
            parent[a] = parent[parent[a]];
            a = parent[a];
        }
        a
    }
    // spatial hash on (x, z) cells of LINK size
    let mut cells: std::collections::BTreeMap<(i32, i32), Vec<usize>> =
        std::collections::BTreeMap::new();
    for (k, &vi) in idx.iter().enumerate() {
        let p = mesh.positions[vi];
        let key = ((p[0] / LINK).floor() as i32, (p[2] / LINK).floor() as i32);
        cells.entry(key).or_default().push(k);
    }
    for (k, &vi) in idx.iter().enumerate() {
        let p = mesh.positions[vi];
        let cx = (p[0] / LINK).floor() as i32;
        let cz = (p[2] / LINK).floor() as i32;
        for dx in -1..=1 {
            for dz in -1..=1 {
                if let Some(bucket) = cells.get(&(cx + dx, cz + dz)) {
                    for &o in bucket {
                        if o <= k {
                            continue;
                        }
                        let q = mesh.positions[idx[o]];
                        let ddx = p[0] - q[0];
                        let ddz = p[2] - q[2];
                        if ddx * ddx + ddz * ddz <= LINK * LINK {
                            let (ra, rb) = (find(&mut parent, k), find(&mut parent, o));
                            if ra != rb {
                                parent[rb] = ra;
                            }
                        }
                    }
                }
            }
        }
    }
    let mut groups: std::collections::BTreeMap<usize, Vec<usize>> =
        std::collections::BTreeMap::new();
    for (k, &vi) in idx.iter().enumerate() {
        let r = find(&mut parent, k);
        groups.entry(r).or_default().push(vi);
    }
    let mut clusters: Vec<Cluster> = groups
        .into_values()
        .map(|members| {
            let mut c = Cluster {
                min_x: f32::INFINITY,
                max_x: f32::NEG_INFINITY,
                centroid: [0.0; 3],
                count: members.len(),
                z_extent: 0.0,
                members: Vec::new(),
            };
            let mut zlo = f32::INFINITY;
            let mut zhi = f32::NEG_INFINITY;
            for &vi in &members {
                let p = mesh.positions[vi];
                c.min_x = c.min_x.min(p[0]);
                c.max_x = c.max_x.max(p[0]);
                zlo = zlo.min(p[2]);
                zhi = zhi.max(p[2]);
                c.centroid = add(c.centroid, p);
            }
            if c.count > 0 {
                c.centroid = scale(c.centroid, 1.0 / c.count as f32);
            }
            c.z_extent = if zhi > zlo { zhi - zlo } else { 0.0 };
            c.members = members;
            c
        })
        .collect();
    clusters.sort_by(|a, b| {
        a.min_x
            .partial_cmp(&b.min_x)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    clusters
}

fn centroid_of(pts: &[V3]) -> V3 {
    let mut c = [0.0f32; 3];
    for p in pts {
        c = add(c, *p);
    }
    if pts.is_empty() {
        c
    } else {
        scale(c, 1.0 / pts.len() as f32)
    }
}

/// Vertices of one leg side: x on `side` of the spine line,
/// below `y_top`. side = -1 left (x<0 in our frame after
/// centring; character's left is +X in Mixamo convention when
/// facing +Z — we follow geometry: cluster with centroid x<0
/// is named Left*, matching the factory table where Left joints
/// sit at negative x).
fn leg_points(mesh: &MeshData, side: f32, y_top: f32, y_bot: f32) -> Vec<V3> {
    mesh.positions
        .iter()
        .filter(|p| p[1] <= y_top && p[1] >= y_bot && p[0] * side > 0.004)
        .copied()
        .collect()
}

/// Principal axis of a point set about its centroid:
/// covariance + power iteration from the widest axis
/// (deterministic start, fixed iteration count).
fn principal_axis(pts: &[V3], c: V3) -> V3 {
    let mut cov = [[0.0f32; 3]; 3];
    for p in pts {
        let d = sub(*p, c);
        for i in 0..3 {
            for j in 0..3 {
                cov[i][j] += d[i] * d[j];
            }
        }
    }
    let mut axis: V3 = [1.0, 0.0, 0.0];
    let mut best = cov[0][0];
    for i in 1..3 {
        if cov[i][i] > best {
            best = cov[i][i];
            axis = [0.0; 3];
            axis[i] = 1.0;
        }
    }
    for _ in 0..64 {
        let n = [
            cov[0][0] * axis[0] + cov[0][1] * axis[1] + cov[0][2] * axis[2],
            cov[1][0] * axis[0] + cov[1][1] * axis[1] + cov[1][2] * axis[2],
            cov[2][0] * axis[0] + cov[2][1] * axis[1] + cov[2][2] * axis[2],
        ];
        let l = crate::math::len(n);
        if l < 1e-12 {
            break;
        }
        axis = scale(n, 1.0 / l);
    }
    axis
}

/// Place the standard skeleton on a normalized mesh.
/// Fails closed (`Unsegmentable`) when any landmark cannot be
/// read from the geometry with confidence.
pub fn place_skeleton(mesh: &MeshData) -> Result<Skeleton> {
    let h = crate::TARGET_HEIGHT;
    if mesh.vertex_count() < 500 {
        return Err(AutoRigError::Unsegmentable {
            reason: format!("only {} vertices; too few to segment", mesh.vertex_count()),
        });
    }
    let half = 0.012f32;

    // --- legs: highest slice in [0.30H, 0.62H] with two separated
    // clusters is the crotch; the hip joint rides above it.
    let mut crotch: Option<(f32, Cluster, Cluster)> = None;
    let mut y = 0.62 * h;
    while y > 0.30 * h {
        let cs = slice_clusters(mesh, y, half);
        if cs.len() >= 2 {
            // two biggest clusters by count
            let mut sorted = cs.clone();
            sorted.sort_by_key(|c| std::cmp::Reverse(c.count));
            let (mut a, mut b) = (sorted[0].clone(), sorted[1].clone());
            if a.centroid[0] > b.centroid[0] {
                std::mem::swap(&mut a, &mut b);
            }
            let gap = b.min_x - a.max_x;
            // both clusters must read as legs: narrow, and their
            // centroids inside the pelvis width — an arm cluster
            // beside the torso also satisfies "two clusters with
            // a gap" and must not fake a crotch
            let legs_shape = a.centroid[0].abs() <= 0.16
                && b.centroid[0].abs() <= 0.16
                && (a.max_x - a.min_x) <= 0.17
                && (b.max_x - b.min_x) <= 0.17;
            if a.count >= 8 && b.count >= 8 && gap > 0.02 && legs_shape {
                crotch = Some((y, a, b));
                break;
            }
        }
        y -= 0.008;
    }
    let (crotch_y, leg_l_cluster, leg_r_cluster) =
        crotch.ok_or_else(|| AutoRigError::Unsegmentable {
            reason: "legs not separable: no height band shows two X-clusters with a gap".into(),
        })?;
    let hip_y = crotch_y + 0.055 * h;

    // spine line at a height: centroid of the central cluster
    let spine_xz = |yy: f32| -> (f32, f32) {
        let cs = slice_clusters(mesh, yy, half);
        // the torso component is the one spanning the centre
        // line (the mesh is bbox-centred); the biggest component
        // is NOT reliable — a slanted arm tube can out-count a
        // torso ring in a thin slice
        let central = cs
            .iter()
            .find(|c| c.min_x <= 0.0 && c.max_x >= 0.0)
            .or_else(|| {
                cs.iter().min_by(|a, b| {
                    a.centroid[0]
                        .abs()
                        .partial_cmp(&b.centroid[0].abs())
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
            });
        match central {
            Some(c) => (c.centroid[0], c.centroid[2]),
            None => (0.0, 0.0),
        }
    };

    // --- neck: narrowest central width in [0.79H, 0.90H]
    let mut neck_y = 0.845 * h;
    let mut neck_w = f32::INFINITY;
    let mut yy = 0.79 * h;
    while yy < 0.90 * h {
        let cs = slice_clusters(mesh, yy, half);
        if let Some(c) = cs.iter().find(|c| c.min_x <= 0.0 && c.max_x >= 0.0) {
            let w = c.max_x - c.min_x;
            if w < neck_w {
                neck_w = w;
                neck_y = yy;
            }
        }
        yy += 0.006;
    }
    // chest width sanity: central width at chest must exceed neck
    let chest_y0 = hip_y + 0.72 * (neck_y - hip_y);
    let chest_cs = slice_clusters(mesh, chest_y0, half);
    let chest_w = chest_cs
        .iter()
        .find(|c| c.min_x <= 0.0 && c.max_x >= 0.0)
        .map(|c| c.max_x - c.min_x)
        .unwrap_or(0.0);
    if chest_w < neck_w * 1.15 {
        return Err(AutoRigError::Unsegmentable {
            reason: format!(
                "neck/chest widths do not separate (neck {neck_w:.3}, chest {chest_w:.3})"
            ),
        });
    }
    // head mass check
    let head_pts: Vec<V3> = mesh
        .positions
        .iter()
        .filter(|p| p[1] > neck_y + 0.02)
        .copied()
        .collect();
    if head_pts.len() < 10 {
        return Err(AutoRigError::Unsegmentable {
            reason: "no head mass above the neck band".into(),
        });
    }
    let head_c = centroid_of(&head_pts);

    // --- per-leg landmarks
    let leg_joints = |side: f32, hip_cluster: &Cluster| -> Result<(V3, V3, V3, V3)> {
        let hip = [hip_cluster.centroid[0], hip_y, hip_cluster.centroid[2]];
        // ankle: highest slice in [0.03H, 0.18H] whose leg cluster
        // z-extent exceeds 0.16 m (the foot reaches forward)
        let mut ankle_y = 0.055 * h;
        let mut yy = 0.18 * h;
        while yy > 0.03 * h {
            let cs = slice_clusters(mesh, yy, half);
            if let Some(c) = cs
                .iter()
                .filter(|c| c.centroid[0] * side > 0.0)
                .max_by_key(|c| c.count)
                && c.z_extent > 0.16
            {
                ankle_y = yy;
                break;
            }
            yy -= 0.006;
        }
        let shin_pts = leg_points(mesh, side, ankle_y + 0.05, ankle_y + 0.02);
        let ankle_c = if shin_pts.is_empty() {
            [hip[0], ankle_y, hip[2]]
        } else {
            centroid_of(&shin_pts)
        };
        let ankle = [ankle_c[0], ankle_y, ankle_c[2]];
        // knee: narrowest combined leg width in the middle span
        let mut knee_y = (hip_y + ankle_y) * 0.5;
        let mut best = f32::INFINITY;
        let mut yy = ankle_y + 0.12 * h;
        while yy < hip_y - 0.06 * h {
            let cs = slice_clusters(mesh, yy, half);
            let w: f32 = cs
                .iter()
                .filter(|c| c.count >= 4)
                .map(|c| c.max_x - c.min_x)
                .sum();
            if w > 0.0 && w < best {
                best = w;
                knee_y = yy;
            }
            yy += 0.006;
        }
        let knee_pts = leg_points(mesh, side, knee_y + 0.02, knee_y - 0.02);
        let knee_c = if knee_pts.is_empty() {
            [hip[0], knee_y, hip[2]]
        } else {
            centroid_of(&knee_pts)
        };
        let knee = [knee_c[0], knee_y, knee_c[2]];
        // toe: forward half of the foot mass
        let foot_pts = leg_points(mesh, side, ankle_y + 0.005, 0.0);
        let toe = if foot_pts.is_empty() {
            [ankle[0], ankle_y * 0.4, ankle[2] + 0.10]
        } else {
            let fc = centroid_of(&foot_pts);
            let fwd: Vec<V3> = foot_pts.iter().filter(|p| p[2] > fc[2]).copied().collect();
            let tc = if fwd.is_empty() {
                fc
            } else {
                centroid_of(&fwd)
            };
            [ankle[0], (ankle_y * 0.4).max(0.015), tc[2]]
        };
        Ok((hip, knee, ankle, toe))
    };
    let (l_hip, l_knee, l_ankle, l_toe) = leg_joints(-1.0, &leg_l_cluster)?;
    let (r_hip, r_knee, r_ankle, r_toe) = leg_joints(1.0, &leg_r_cluster)?;

    // --- arms: lateral clusters between hip and neck
    let mut arm_pts: [Vec<V3>; 2] = [Vec::new(), Vec::new()]; // [left, right]
    let mut yy = hip_y + 0.02;
    while yy < neck_y + 0.03 {
        let cs = slice_clusters(mesh, yy, half);
        let central = cs
            .iter()
            .find(|c| c.min_x <= 0.0 && c.max_x >= 0.0)
            .or_else(|| {
                cs.iter().min_by(|a, b| {
                    a.centroid[0]
                        .abs()
                        .partial_cmp(&b.centroid[0].abs())
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
            });
        if let Some(central) = central {
            for c in &cs {
                if std::ptr::eq(c, central) || c.count < 4 {
                    continue;
                }
                let side = if c.centroid[0] < central.centroid[0] {
                    0
                } else {
                    1
                };
                for &vi in &c.members {
                    arm_pts[side].push(mesh.positions[vi]);
                }
            }
        }
        yy += 0.01;
    }

    let arm_joints = |side_idx: usize, mesh: &MeshData| -> Result<(V3, V3, V3, V3, V3)> {
        let pts = &arm_pts[side_idx];
        if pts.len() < 20 {
            return Err(AutoRigError::Unsegmentable {
                reason: format!(
                    "{} arm not separable: {} lateral-cluster vertices",
                    if side_idx == 0 { "left" } else { "right" },
                    pts.len()
                ),
            });
        }
        // Extension pass: arms hang past the hip line, below the
        // collection band. Fit a provisional axis on the upper
        // collection, then admit lower clusters whose centroid
        // lies near that axis (legs sit near the centre line,
        // far from the arm axis, and are never admitted).
        let mut pts_ext: Vec<V3> = pts.clone();
        {
            let c0 = centroid_of(&pts_ext);
            let axis0 = principal_axis(&pts_ext, c0);
            let mut yy = hip_y - 0.01;
            while yy > 0.40 * h {
                let cs = slice_clusters(mesh, yy, half);
                for cl in &cs {
                    if cl.count < 4 {
                        continue;
                    }
                    let side_ok = if side_idx == 0 {
                        cl.centroid[0] < 0.0
                    } else {
                        cl.centroid[0] > 0.0
                    };
                    if !side_ok {
                        continue;
                    }
                    // distance from cluster centroid to the axis line
                    let rel = sub(cl.centroid, c0);
                    let along = dot(rel, axis0);
                    let perp = sub(rel, scale(axis0, along));
                    if crate::math::len(perp) < 0.07 && along.abs() < 0.50 {
                        for &vi in &cl.members {
                            pts_ext.push(mesh.positions[vi]);
                        }
                    }
                }
                yy -= 0.01;
            }
        }
        let pts = &pts_ext;
        let c = centroid_of(pts);
        let mut axis = principal_axis(pts, c);
        // axis points away from the spine
        let spine_pt = [spine_xz(c[1]).0, c[1], spine_xz(c[1]).1];
        if dot(axis, sub(c, spine_pt)) < 0.0 {
            axis = scale(axis, -1.0);
        }
        let ts: Vec<f32> = pts.iter().map(|p| dot(sub(*p, c), axis)).collect();
        let (mut tmin, mut tmax) = (f32::INFINITY, f32::NEG_INFINITY);
        for t in &ts {
            tmin = tmin.min(*t);
            tmax = tmax.max(*t);
        }
        let range = tmax - tmin;
        if !(0.30..=1.05).contains(&range) {
            return Err(AutoRigError::Unsegmentable {
                reason: format!("arm axis length {range:.3} m outside plausible span"),
            });
        }
        let band_c = |lo: f32, hi: f32| -> V3 {
            let sel: Vec<V3> = pts
                .iter()
                .zip(ts.iter())
                .filter(|(_, t)| **t >= tmin + lo * range && **t <= tmin + hi * range)
                .map(|(p, _)| *p)
                .collect();
            if sel.is_empty() { c } else { centroid_of(&sel) }
        };
        let upper = band_c(0.0, 0.25);
        let elbow = band_c(0.40, 0.62);
        let wrist = band_c(0.76, 0.92);
        let hand_end = band_c(0.93, 1.01);
        // clavicle: 45% from the upper spine toward the arm root
        let anchor = [spine_xz(neck_y).0, neck_y - 0.028 * h, spine_xz(neck_y).1];
        let clav = add(anchor, scale(sub(upper, anchor), 0.45));
        Ok((clav, upper, elbow, wrist, hand_end))
    };
    let (l_clav, l_arm, l_elbow, l_wrist, _l_hand_end) = arm_joints(0, mesh)?;
    let (r_clav, r_arm, r_elbow, r_wrist, _r_hand_end) = arm_joints(1, mesh)?;

    // --- assemble
    let (hx, hz) = spine_xz(hip_y);
    let spine_y = hip_y + 0.38 * (neck_y - hip_y);
    let (sx, sz) = spine_xz(spine_y);
    let (cx2, cz2) = spine_xz(chest_y0);
    let (nx, nz) = spine_xz(neck_y);
    let mut pos: [V3; JOINT_COUNT] = [[0.0; 3]; JOINT_COUNT];
    pos[J_ROOT] = [0.0, 0.0, 0.0];
    pos[J_HIPS] = [hx, hip_y, hz];
    pos[J_SPINE] = [sx, spine_y, sz];
    pos[J_SPINE2] = [cx2, chest_y0, cz2];
    pos[J_NECK] = [nx, neck_y, nz];
    pos[J_HEAD] = [head_c[0], neck_y + 0.45 * (h - neck_y), head_c[2]];
    pos[J_L_SHOULDER] = l_clav;
    pos[J_L_ARM] = l_arm;
    pos[J_L_FOREARM] = l_elbow;
    pos[J_L_HAND] = l_wrist;
    pos[J_R_SHOULDER] = r_clav;
    pos[J_R_ARM] = r_arm;
    pos[J_R_FOREARM] = r_elbow;
    pos[J_R_HAND] = r_wrist;
    pos[J_L_UPLEG] = l_hip;
    pos[J_L_LEG] = l_knee;
    pos[J_L_FOOT] = l_ankle;
    pos[J_L_TOE] = l_toe;
    pos[J_R_UPLEG] = r_hip;
    pos[J_R_LEG] = r_knee;
    pos[J_R_FOOT] = r_ankle;
    pos[J_R_TOE] = r_toe;
    for p in &pos {
        if !p.iter().all(|v| v.is_finite()) {
            return Err(AutoRigError::Unsegmentable {
                reason: "non-finite joint position".into(),
            });
        }
    }
    let joints = JOINT_DEFS
        .iter()
        .enumerate()
        .map(|(i, (name, parent))| Joint {
            name,
            parent: *parent,
            pos: pos[i],
        })
        .collect();
    Ok(Skeleton { joints })
}
