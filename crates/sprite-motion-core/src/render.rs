//! Mesh skinning renderer: two-bone linear-blend skinning over the
//! rig's grid meshes, rasterised with inverse affine coordinates. The
//! same renderer serves preview and export, so what is previewed is
//! what ships. (SPEC-RE §1.4.)
//!
//! Not ported, by design: the starter-cel renderer and its group-7
//! cloth-wave deformation, the starter boot profile artwork, the
//! isolated-texel cleanup (starter art only), and the procedural prop
//! painting for channel 21. Those are tied to the reference's built-in
//! artwork; estate characters bring their own art, and channel 21 is
//! carried in pose data for the consuming game to draw.

use crate::geom::{Point, angle};
use crate::image::Image;
use crate::pose::{PARENTS, Pose, solve, stride_view};
use crate::rig::RigData;

/// A rigid 2D transform in the renderer's matrix form:
/// `(x, y) -> (c*x - s*y + tx, s*x + c*y + ty)`.
#[derive(Debug, Clone, Copy)]
struct Transform {
    c: f64,
    s: f64,
    tx: f64,
    ty: f64,
}

impl Transform {
    fn apply(&self, u: f64, v: f64) -> (f64, f64) {
        (
            self.c * u - self.s * v + self.tx,
            self.s * u + self.c * v + self.ty,
        )
    }
}

/// A mesh node after skinning: screen position plus bind texture
/// coordinates.
#[derive(Debug, Clone, Copy)]
struct SkinnedNode {
    x: f64,
    y: f64,
    u: f64,
    v: f64,
}

/// Solve the world-space joint points for a pose, mapped into a target
/// space where the bind root sits at `(cx, cy)` under `scale`. This is
/// the point set `render_frame` returns.
pub fn solved_points(rig: &RigData, pose: &Pose, scale: f64, cx: f64, cy: f64) -> Vec<Point> {
    let p = effective_pose(pose);
    if rig.animal {
        let q = crate::animal::animal_points(&rig.joints, &p);
        let origin = rig.joints[0];
        return q
            .iter()
            .map(|a| Point::new(cx + (a.x - origin.x) * scale, cy + (a.y - origin.y) * scale))
            .collect();
    }
    let r = &rig.joints;
    let with_offsets: Pose = p
        .iter()
        .enumerate()
        .map(|(i, v)| v + if i < 19 { rig.offsets[i] } else { 0.0 })
        .collect();
    let points = solve(r, &with_offsets, rig.height);
    points
        .iter()
        .map(|q| Point::new(cx + (q.x - r[0].x) * scale, cy + (q.y - r[0].y) * scale))
        .collect()
}

/// The pose the mesh path consumes: 24-channel poses are cut to 23
/// channels when channel 22 is set, else to 21 (the cel id channel is
/// dropped; cel rendering is starter-content machinery).
fn effective_pose(pose: &Pose) -> Pose {
    if pose.len() == 24 {
        let keep = if pose[22] != 0.0 { 23 } else { 21 };
        return pose[..keep].to_vec();
    }
    pose.clone()
}

/// Render one frame of a humanoid rig into a fresh transparent image
/// of `width`×`height`, returning the image and the solved joint
/// points (in canvas space). Panics on animal rigs — route those
/// through [`solved_points`]; animal characters are drawn from their
/// own art by the consuming workflow.
pub fn render_frame(
    rig: &RigData,
    pose: &Pose,
    width: usize,
    height: usize,
    scale: f64,
    cx: f64,
    cy: f64,
) -> (Image, Vec<Point>) {
    assert!(!rig.animal, "animal rigs have no mesh render path");
    let p = effective_pose(pose);
    let r = &rig.joints;
    let with_offsets: Pose = p
        .iter()
        .enumerate()
        .map(|(i, v)| v + if i < 19 { rig.offsets[i] } else { 0.0 })
        .collect();
    let points = solve(r, &with_offsets, rig.height);
    let profile = stride_view(&p);
    let mut m: Vec<Transform> = (0..19)
        .map(|i| {
            let j = PARENTS[i];
            if profile != 0.0 && [3, 7, 11, 15].contains(&i) {
                // Keep artwork at the shoulder seam and pelvis attached
                // to the torso while the limb axes turn side-on.
                let a = p[19] + p[i];
                let (c, s) = (a.cos() * scale, a.sin() * scale);
                let q = r[j];
                Transform {
                    c,
                    s,
                    tx: cx + (points[j].x - r[0].x) * scale - c * q.x + s * q.y,
                    ty: cy + (points[j].y - r[0].y) * scale - s * q.x - c * q.y,
                }
            } else {
                let a = angle(points[j], points[i]) - angle(r[j], r[i]);
                let (c, s) = (a.cos() * scale, a.sin() * scale);
                Transform {
                    c,
                    s,
                    tx: cx + (points[i].x - r[0].x) * scale - c * r[i].x + s * r[i].y,
                    ty: cy + (points[i].y - r[0].y) * scale - s * r[i].x - c * r[i].y,
                }
            }
        })
        .collect();
    // Reuse the exact transform for unrolled joints, including old clips.
    for i in [3, 7, 11, 15] {
        if p[i] == 0.0 {
            m[i] = m[1];
        }
    }
    let mut out = Image::new(width, height);
    for mesh in &rig.meshes {
        let skinned: Vec<SkinnedNode> = mesh
            .nodes
            .iter()
            .map(|n| {
                let (ax, ay) = m[n.i].apply(n.u, n.v);
                let (bx, by) = m[n.j].apply(n.u, n.v);
                SkinnedNode {
                    x: ax * (1.0 - n.t) + bx * n.t,
                    y: ay * (1.0 - n.t) + by * n.t,
                    u: n.u,
                    v: n.v,
                }
            })
            .collect();
        for tri in &mesh.tris {
            raster(
                skinned[tri[0]],
                skinned[tri[1]],
                skinned[tri[2]],
                &mesh.data,
                &mut out,
            );
        }
    }
    let mapped = points
        .iter()
        .map(|q| Point::new(cx + (q.x - r[0].x) * scale, cy + (q.y - r[0].y) * scale))
        .collect();
    (out, mapped)
}

/// Rasterise one textured triangle by inverse affine coordinates
/// (pixel-centre sampling; a zero source pixel never writes).
fn raster(a: SkinnedNode, b: SkinnedNode, c: SkinnedNode, src: &Image, out: &mut Image) {
    let (w, h) = (out.width as i64, out.height as i64);
    let lx = ((a.x.min(b.x).min(c.x)).floor() as i64).max(0);
    let hx = ((a.x.max(b.x).max(c.x)).ceil() as i64).min(w);
    let ly = ((a.y.min(b.y).min(c.y)).floor() as i64).max(0);
    let hy = ((a.y.max(b.y).max(c.y)).ceil() as i64).min(h);
    let x1 = b.x - a.x;
    let y1 = b.y - a.y;
    let x2 = c.x - a.x;
    let y2 = c.y - a.y;
    let det = x1 * y2 - x2 * y1;
    if det.abs() < 0.00001 {
        return;
    }
    let ux = y2 / det;
    let uy = -x2 / det;
    let vx = -y1 / det;
    let vy = x1 / det;
    for y in ly..hy {
        let mut u = (lx as f64 + 0.5 - a.x) * ux + (y as f64 + 0.5 - a.y) * uy;
        let mut v = (lx as f64 + 0.5 - a.x) * vx + (y as f64 + 0.5 - a.y) * vy;
        for x in lx..hx {
            if u >= -0.00001 && v >= -0.00001 && v + u <= 1.00001 {
                let sx = (a.u + u * (b.u - a.u) + v * (c.u - a.u)).floor();
                let sy = (a.v + u * (b.v - a.v) + v * (c.v - a.v)).floor();
                if sx >= 0.0 && sy >= 0.0 && (sx as usize) < src.width && (sy as usize) < src.height
                {
                    let color = src.pixel_u32(sy as usize * src.width + sx as usize);
                    if color != 0 {
                        out.set_pixel_u32(y as usize * out.width + x as usize, color);
                    }
                }
            }
            u += ux;
            v += vx;
        }
    }
}
