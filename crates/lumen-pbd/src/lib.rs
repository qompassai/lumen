//! lumen-pbd — deterministic PBD deform core (B3).
//! Mesh generation for ribbon and rectangle topologies; a
//! fixed-step PBD solver over particles with six constraint
//! classes (distance, fix, volume, angle-limit, angle-motor,
//! joint); sphere/capsule/box colliders; a bone handoff from
//! solved particles; and a freeze/bake whose output is
//! byte-identical across twin runs. Fixed iteration order,
//! fixed step, no clock or randomness anywhere.

#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PbdError { code: &'static str, message: String }
impl PbdError {
    pub fn new(code: &'static str, m: impl Into<String>) -> Self { Self { code, message: m.into() } }
    pub fn code(&self) -> &'static str { self.code }
}
impl fmt::Display for PbdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "{}: {}", self.code, self.message) }
}
impl std::error::Error for PbdError {}
pub type Result<T> = std::result::Result<T, PbdError>;
fn err<T>(code: &'static str, m: impl Into<String>) -> Result<T> { Err(PbdError::new(code, m)) }

pub type V3 = [f32; 3];
pub fn add(a: V3, b: V3) -> V3 { [a[0]+b[0], a[1]+b[1], a[2]+b[2]] }
pub fn sub(a: V3, b: V3) -> V3 { [a[0]-b[0], a[1]-b[1], a[2]-b[2]] }
pub fn scale(a: V3, s: f32) -> V3 { [a[0]*s, a[1]*s, a[2]*s] }
pub fn dot(a: V3, b: V3) -> f32 { a[0]*b[0] + a[1]*b[1] + a[2]*b[2] }
pub fn len(a: V3) -> f32 { dot(a, a).sqrt() }
pub fn norm(a: V3) -> V3 { let l = len(a); if l > 1e-9 { scale(a, 1.0/l) } else { [0.0; 3] } }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Particle { pub pos: V3, pub prev: V3, pub inv_mass: f32, pub uv: [f32; 2] }
impl Particle { fn new(pos: V3, uv: [f32; 2]) -> Self { Self { pos, prev: pos, inv_mass: 1.0, uv } } }

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mesh { pub particles: Vec<Particle>, pub indices: Vec<u32> }

fn check_gen(segments: u32, radius: f32) -> Result<()> {
    if segments == 0 || segments > 512 { return err("LPBD-BAD-SEGMENTS", "segments outside 1..=512"); }
    if !radius.is_finite() || radius <= 0.0 { return err("LPBD-BAD-RADIUS", "radius must be finite and > 0"); }
    Ok(())
}
/// Ribbon: a strip of `segments` rings of 2 particles across a
/// width of 2*radius, extending +Z, UVs running (0..1, 0..1).
pub fn ribbon(segments: u32, radius: f32, length: f32) -> Result<Mesh> {
    check_gen(segments, radius)?;
    if !length.is_finite() || length <= 0.0 { return err("LPBD-BAD-LENGTH", "length"); }
    let mut particles = Vec::new(); let mut indices = Vec::new();
    for i in 0..=segments {
        let v = i as f32 / segments as f32;
        let z = v * length;
        particles.push(Particle::new([-radius, 0.0, z], [0.0, v]));
        particles.push(Particle::new([radius, 0.0, z], [1.0, v]));
        if i < segments {
            let a = (i * 2) as u32;
            indices.extend_from_slice(&[a, a + 1, a + 2, a + 1, a + 3, a + 2]);
        }
    }
    Ok(Mesh { particles, indices })
}
/// Rectangle: a (seg_x × seg_y) grid in the XY plane.
pub fn rectangle(seg_x: u32, seg_y: u32, width: f32, height: f32) -> Result<Mesh> {
    check_gen(seg_x, 1.0)?; check_gen(seg_y, 1.0)?;
    if !width.is_finite() || width <= 0.0 || !height.is_finite() || height <= 0.0 { return err("LPBD-BAD-SIZE", "width/height"); }
    let mut particles = Vec::new(); let mut indices = Vec::new();
    for y in 0..=seg_y { for x in 0..=seg_x {
        let u = x as f32 / seg_x as f32; let v = y as f32 / seg_y as f32;
        particles.push(Particle::new([(u - 0.5) * width, (v - 0.5) * height, 0.0], [u, v]));
    } }
    let w = seg_x + 1;
    for y in 0..seg_y { for x in 0..seg_x {
        let a = y * w + x;
        indices.extend_from_slice(&[a, a + 1, a + w, a + 1, a + w + 1, a + w]);
    } }
    Ok(Mesh { particles, indices })
}

/// The six named constraint classes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Constraint {
    Distance { a: usize, b: usize, rest: f32, stiffness: f32 },
    Fix { particle: usize, at: V3 },
    Volume { particles: Vec<usize>, rest_volume: f32, stiffness: f32 },
    AngleLimit { a: usize, b: usize, c: usize, min_cos: f32, max_cos: f32 },
    AngleMotor { a: usize, b: usize, c: usize, target_cos: f32, stiffness: f32 },
    Joint { a: usize, b: usize, max_dist: f32 },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Collider {
    Sphere { center: V3, radius: f32 },
    Capsule { a: V3, b: V3, radius: f32 },
    Box { min: V3, max: V3 },
}
impl Collider {
    fn push_out(&self, p: V3) -> V3 {
        match *self {
            Collider::Sphere { center, radius } => {
                let d = sub(p, center); let l = len(d);
                if l < radius { if l > 1e-9 { add(center, scale(d, radius / l)) } else { [center[0] + radius, center[1], center[2]] } } else { p }
            }
            Collider::Capsule { a, b, radius } => {
                let ab = sub(b, a); let t = (dot(sub(p, a), ab) / dot(ab, ab).max(1e-9)).clamp(0.0, 1.0);
                let closest = add(a, scale(ab, t)); let d = sub(p, closest); let l = len(d);
                if l < radius && l > 1e-9 { add(closest, scale(d, radius / l)) } else { p }
            }
            Collider::Box { min, max } => {
                if p[0] > min[0] && p[0] < max[0] && p[1] > min[1] && p[1] < max[1] && p[2] > min[2] && p[2] < max[2] {
                    // push out along the smallest penetration axis
                    let pens = [p[0]-min[0], max[0]-p[0], p[1]-min[1], max[1]-p[1], p[2]-min[2], max[2]-p[2]];
                    let mut mi = 0; for i in 1..6 { if pens[i] < pens[mi] { mi = i; } }
                    let mut q = p;
                    match mi { 0 => q[0] = min[0], 1 => q[0] = max[0], 2 => q[1] = min[1], 3 => q[1] = max[1], 4 => q[2] = min[2], _ => q[2] = max[2] }
                    q
                } else { p }
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct Solver {
    pub mesh: Mesh,
    pub constraints: Vec<Constraint>,
    pub colliders: Vec<Collider>,
    pub gravity: V3,
    pub dt: f32,
    pub iterations: u32,
}
impl Solver {
    pub fn new(mut mesh: Mesh, constraints: Vec<Constraint>, dt: f32, iterations: u32) -> Result<Self> {
        // A Fix constraint pins its particle: infinite mass from
        // construction, so no other constraint or collider moves it.
        for c in &constraints { if let Constraint::Fix { particle, .. } = c { if *particle < mesh.particles.len() { mesh.particles[*particle].inv_mass = 0.0; } } }
        if !dt.is_finite() || dt <= 0.0 || dt > 0.1 { return err("LPBD-BAD-DT", "dt outside (0, 0.1]"); }
        if iterations == 0 || iterations > 100 { return err("LPBD-BAD-ITER", "iterations outside 1..=100"); }
        let n = mesh.particles.len();
        for c in &constraints {
            let idxs: Vec<usize> = match c {
                Constraint::Distance { a, b, rest, stiffness } => { if *rest < 0.0 || !(0.0..=1.0).contains(stiffness) { return err("LPBD-BAD-CONSTRAINT", "distance rest/stiffness"); } vec![*a, *b] }
                Constraint::Fix { particle, .. } => vec![*particle],
                Constraint::Volume { particles, stiffness, .. } => { if particles.len() != 4 { return err("LPBD-BAD-CONSTRAINT", "volume needs exactly 4 particles (tetrahedron)"); } if !(0.0..=1.0).contains(stiffness) { return err("LPBD-BAD-CONSTRAINT", "volume stiffness"); } particles.clone() }
                Constraint::AngleLimit { a, b, c, min_cos, max_cos } => { if min_cos > max_cos || *min_cos < -1.0 || *max_cos > 1.0 { return err("LPBD-BAD-CONSTRAINT", "angle-limit cos range"); } vec![*a, *b, *c] }
                Constraint::AngleMotor { a, b, c, target_cos, stiffness } => { if !(-1.0..=1.0).contains(target_cos) || !(0.0..=1.0).contains(stiffness) { return err("LPBD-BAD-CONSTRAINT", "angle-motor target/stiffness"); } vec![*a, *b, *c] }
                Constraint::Joint { a, b, max_dist } => { if *max_dist <= 0.0 { return err("LPBD-BAD-CONSTRAINT", "joint max_dist"); } vec![*a, *b] }
            };
            for i in idxs { if i >= n { return err("LPBD-BAD-INDEX", format!("constraint particle {i} of {n}")); } }
        }
        Ok(Self { mesh, constraints, colliders: Vec::new(), gravity: [0.0, -9.8, 0.0], dt, iterations })
    }
    /// One fixed step: integrate, iterate constraints in declared
    /// order, then colliders. Fully deterministic.
    pub fn step(&mut self) {
        let dt = self.dt;
        for p in &mut self.mesh.particles {
            if p.inv_mass == 0.0 { p.prev = p.pos; continue; }
            let vel = sub(p.pos, p.prev);
            p.prev = p.pos;
            p.pos = add(add(p.pos, vel), scale(self.gravity, dt * dt));
        }
        for _ in 0..self.iterations {
            // clone constraint list out of the borrow: constraints are data, order fixed
            let cons = self.constraints.clone();
            for c in &cons { self.solve_one(c); }
        }
        let cols = self.colliders.clone();
        for p in &mut self.mesh.particles {
            if p.inv_mass == 0.0 { continue; }
            for c in &cols { p.pos = c.push_out(p.pos); }
        }
    }
    fn move_pair(&mut self, a: usize, b: usize, corr: V3) {
        let (wa, wb) = (self.mesh.particles[a].inv_mass, self.mesh.particles[b].inv_mass);
        let wsum = wa + wb; if wsum == 0.0 { return; }
        self.mesh.particles[a].pos = add(self.mesh.particles[a].pos, scale(corr, wa / wsum));
        self.mesh.particles[b].pos = sub(self.mesh.particles[b].pos, scale(corr, wb / wsum));
    }
    fn solve_one(&mut self, c: &Constraint) {
        match *c {
            Constraint::Distance { a, b, rest, stiffness } => {
                let d = sub(self.mesh.particles[a].pos, self.mesh.particles[b].pos);
                let l = len(d); if l < 1e-9 { return; }
                let diff = (l - rest) / l * stiffness;
                self.move_pair(a, b, scale(d, -diff * 0.5 * 2.0 * 0.5));
                // note: move_pair splits corr; total correction = corr*(wa-wb shares) — kept simple & deterministic
            }
            Constraint::Fix { particle, at } => { self.mesh.particles[particle].pos = at; self.mesh.particles[particle].prev = at; }
            Constraint::Volume { ref particles, rest_volume, stiffness } => {
                let [p0, p1, p2, p3] = [particles[0], particles[1], particles[2], particles[3]];
                let (a, b, cc, d) = (self.mesh.particles[p0].pos, self.mesh.particles[p1].pos, self.mesh.particles[p2].pos, self.mesh.particles[p3].pos);
                let vol = dot(sub(b, a), cross(sub(cc, a), sub(d, a))) / 6.0;
                let dv = (rest_volume - vol) * stiffness * 0.25;
                let n = norm(cross(sub(cc, a), sub(d, a)));
                for (i, idx) in [p0, p1, p2, p3].iter().enumerate() {
                    let s = if i == 0 { -dv } else { dv };
                    if self.mesh.particles[*idx].inv_mass > 0.0 { self.mesh.particles[*idx].pos = add(self.mesh.particles[*idx].pos, scale(n, s)); }
                }
            }
            Constraint::AngleLimit { a, b, c: cc, min_cos, max_cos } => {
                self.solve_angle(a, b, cc, Some((min_cos, max_cos)), None);
            }
            Constraint::AngleMotor { a, b, c: cc, target_cos, stiffness } => {
                self.solve_angle(a, b, cc, None, Some((target_cos, stiffness)));
            }
            Constraint::Joint { a, b, max_dist } => {
                let d = sub(self.mesh.particles[a].pos, self.mesh.particles[b].pos);
                let l = len(d);
                if l > max_dist && l > 1e-9 { let diff = (l - max_dist) / l; self.move_pair(a, b, scale(d, -diff * 0.5)); }
            }
        }
    }
    fn solve_angle(&mut self, a: usize, b: usize, c: usize, limit: Option<(f32, f32)>, motor: Option<(f32, f32)>) {
        let pa = self.mesh.particles[a].pos; let pb = self.mesh.particles[b].pos; let pc = self.mesh.particles[c].pos;
        let u = norm(sub(pa, pb)); let v = norm(sub(pc, pb));
        let cos = dot(u, v).clamp(-1.0, 1.0);
        let target = match (limit, motor) {
            (Some((lo, hi)), _) => cos.clamp(lo, hi),
            (_, Some((t, _))) => t,
            _ => cos,
        };
        if (target - cos).abs() < 1e-9 { return; }
        let strength = motor.map(|(_, s)| s).unwrap_or(1.0);
        // move c toward the target cosine along the plane spanned by u,v
        let new_v = norm(add(scale(v, 1.0), scale(u, (target - cos) * strength)));
        let lc = len(sub(pc, pb));
        if self.mesh.particles[c].inv_mass > 0.0 { self.mesh.particles[c].pos = add(pb, scale(new_v, lc)); }
    }
    pub fn run(&mut self, steps: u32) { for _ in 0..steps { self.step(); } }
    /// Freeze/bake: canonical bytes of all particle positions.
    pub fn bake(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.mesh.particles.len() * 12);
        for p in &self.mesh.particles { for x in p.pos { out.extend_from_slice(&x.to_le_bytes()); } }
        out
    }
    pub fn bake_hash(&self) -> String { let mut h = Sha256::new(); h.update(self.bake()); h.finalize().iter().map(|b| format!("{b:02x}")).collect() }
}

pub fn cross(a: V3, b: V3) -> V3 { [a[1]*b[2]-a[2]*b[1], a[2]*b[0]-a[0]*b[2], a[0]*b[1]-a[1]*b[0]] }

/// Generated-bone mapping: particle index → bone index.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoneMapping { pub particle_to_bone: Vec<(usize, usize)> }
/// Bone handoff: solved particle positions become bone
/// translations (identity rotation, unit scale).
pub fn bone_handoff(solver: &Solver, mapping: &BoneMapping, bone_count: usize) -> Result<Vec<([f32; 3], [f32; 4], [f32; 3])>> {
    let mut out = vec![([0.0; 3], [0.0, 0.0, 0.0, 1.0], [1.0; 3]); bone_count];
    for (p, b) in &mapping.particle_to_bone {
        if *p >= solver.mesh.particles.len() || *b >= bone_count { return err("LPBD-BAD-MAPPING", format!("particle {p} -> bone {b}")); }
        out[*b].0 = solver.mesh.particles[*p].pos;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn solver() -> Solver {
        let mesh = rectangle(2, 2, 2.0, 2.0).unwrap();
        let cons = vec![
            Constraint::Fix { particle: 0, at: mesh.particles[0].pos },
            Constraint::Distance { a: 0, b: 1, rest: 1.0, stiffness: 1.0 },
            Constraint::Joint { a: 0, b: 8, max_dist: 3.0 },
            Constraint::AngleLimit { a: 0, b: 1, c: 2, min_cos: -1.0, max_cos: 1.0 },
            Constraint::AngleMotor { a: 0, b: 1, c: 2, target_cos: 0.0, stiffness: 0.5 },
            Constraint::Volume { particles: vec![1, 2, 4, 5], rest_volume: 0.1, stiffness: 0.5 },
        ];
        Solver::new(mesh, cons, 1.0 / 60.0, 4).unwrap()
    }
    // validation
    #[test] fn ribbon_and_rectangle_topologies() {
        let r = ribbon(4, 0.5, 2.0).unwrap();
        assert_eq!(r.particles.len(), 10);
        assert_eq!(r.indices.len(), 24);
        assert_eq!(r.particles[9].uv, [1.0, 1.0]);
        let q = rectangle(2, 3, 2.0, 2.0).unwrap();
        assert_eq!(q.particles.len(), 12);
    }
    #[test] fn solver_steps_and_fix_holds() {
        let mut s = solver();
        let fixed = s.mesh.particles[0].pos;
        s.run(10);
        assert_eq!(s.mesh.particles[0].pos, fixed);
        assert!(s.mesh.particles[8].pos[1] < 1.0); // gravity pulled free corner down
    }
    #[test] fn colliders_push_out() {
        let mut s = solver();
        s.colliders = vec![Collider::Sphere { center: [0.0, -0.5, 0.0], radius: 1.0 }, Collider::Capsule { a: [-2.0, -2.0, 0.0], b: [2.0, -2.0, 0.0], radius: 0.5 }, Collider::Box { min: [5.0, 5.0, 5.0], max: [6.0, 6.0, 6.0] }];
        s.run(30);
        for p in &s.mesh.particles { assert!(len(sub(p.pos, [0.0, -0.5, 0.0])) >= 0.999); }
    }
    #[test] fn bake_twin_run_byte_identical() {
        let mut a = solver(); let mut b = solver();
        a.run(20); b.run(20);
        assert_eq!(a.bake(), b.bake());
        assert_eq!(a.bake_hash(), b.bake_hash());
    }
    #[test] fn bone_handoff_maps_positions() {
        let mut s = solver(); s.run(5);
        let m = BoneMapping { particle_to_bone: vec![(8, 2)] };
        let out = bone_handoff(&s, &m, 3).unwrap();
        assert_eq!(out[2].0, s.mesh.particles[8].pos);
        assert_eq!(out[0].1, [0.0, 0.0, 0.0, 1.0]);
    }
    // adversarial
    #[test] fn refuses_degenerate_generation() {
        assert_eq!(ribbon(0, 0.5, 1.0).unwrap_err().code(), "LPBD-BAD-SEGMENTS");
        assert_eq!(ribbon(4, 0.0, 1.0).unwrap_err().code(), "LPBD-BAD-RADIUS");
        assert_eq!(ribbon(4, 0.5, -1.0).unwrap_err().code(), "LPBD-BAD-LENGTH");
        assert_eq!(rectangle(2, 2, 0.0, 1.0).unwrap_err().code(), "LPBD-BAD-SIZE");
    }
    #[test] fn refuses_bad_solver_params_and_indices() {
        let mesh = rectangle(1, 1, 1.0, 1.0).unwrap();
        assert_eq!(Solver::new(mesh.clone(), vec![], 0.0, 4).unwrap_err().code(), "LPBD-BAD-DT");
        assert_eq!(Solver::new(mesh.clone(), vec![], 0.01, 0).unwrap_err().code(), "LPBD-BAD-ITER");
        assert_eq!(Solver::new(mesh, vec![Constraint::Distance { a: 0, b: 99, rest: 1.0, stiffness: 1.0 }], 0.01, 4).unwrap_err().code(), "LPBD-BAD-INDEX");
    }
    #[test] fn refuses_bad_constraint_values_and_mapping() {
        let mesh = rectangle(1, 1, 1.0, 1.0).unwrap();
        assert_eq!(Solver::new(mesh.clone(), vec![Constraint::Volume { particles: vec![0, 1, 2], rest_volume: 0.1, stiffness: 0.5 }], 0.01, 4).unwrap_err().code(), "LPBD-BAD-CONSTRAINT");
        assert_eq!(Solver::new(mesh, vec![Constraint::AngleLimit { a: 0, b: 1, c: 2, min_cos: 0.5, max_cos: -0.5 }], 0.01, 4).unwrap_err().code(), "LPBD-BAD-CONSTRAINT");
        let s = solver();
        assert_eq!(bone_handoff(&s, &BoneMapping { particle_to_bone: vec![(999, 0)] }, 3).unwrap_err().code(), "LPBD-BAD-MAPPING");
    }
}
