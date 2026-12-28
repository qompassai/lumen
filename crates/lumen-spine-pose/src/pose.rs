//! Pose evaluation: Spine timeline interpolation, world-transform
//! composition (all five inherit modes), IK + transform-constraint baking,
//! and deform interpolation. Semantics follow Esoteric's published format
//! documentation and user-guide behaviour descriptions (Register R1/R4),
//! verified against corpus data (VERDICT.md). Estate-authored math.

use crate::model::*;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mat {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub tx: f32,
    pub ty: f32,
}

impl Mat {
    pub fn identity() -> Self {
        Mat {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 1.0,
            tx: 0.0,
            ty: 0.0,
        }
    }
    /// self ∘ other (apply other first)
    pub fn mul(&self, o: &Mat) -> Mat {
        Mat {
            a: self.a * o.a + self.b * o.c,
            b: self.a * o.b + self.b * o.d,
            c: self.c * o.a + self.d * o.c,
            d: self.c * o.b + self.d * o.d,
            tx: self.a * o.tx + self.b * o.ty + self.tx,
            ty: self.c * o.tx + self.d * o.ty + self.ty,
        }
    }
    pub fn apply(&self, x: f32, y: f32) -> (f32, f32) {
        (
            self.a * x + self.b * y + self.tx,
            self.c * x + self.d * y + self.ty,
        )
    }
    pub fn det(&self) -> f32 {
        self.a * self.d - self.b * self.c
    }
    pub fn inverse(&self) -> Mat {
        let det = self.det();
        if det == 0.0 {
            return Mat::identity();
        }
        let inv = 1.0 / det;
        let a = self.d * inv;
        let b = -self.b * inv;
        let c = -self.c * inv;
        let d = self.a * inv;
        Mat {
            a,
            b,
            c,
            d,
            tx: -(a * self.tx + b * self.ty),
            ty: -(c * self.tx + d * self.ty),
        }
    }
    /// rotation of the x-axis image, degrees
    pub fn rotation(&self) -> f32 {
        self.c.atan2(self.a).to_degrees()
    }
    pub fn scale_x(&self) -> f32 {
        (self.a * self.a + self.c * self.c).sqrt()
    }
    pub fn scale_y(&self) -> f32 {
        (self.b * self.b + self.d * self.d).sqrt()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct LocalPose {
    pub x: f32,
    pub y: f32,
    pub rotation: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub shear_x: f32,
    pub shear_y: f32,
}

impl LocalPose {
    pub fn from_bone(b: &BoneData) -> Self {
        LocalPose {
            x: b.x,
            y: b.y,
            rotation: b.rotation,
            scale_x: b.scale_x,
            scale_y: b.scale_y,
            shear_x: b.shear_x,
            shear_y: b.shear_y,
        }
    }
    pub fn local_matrix(&self) -> Mat {
        let rx = (self.rotation + self.shear_x).to_radians();
        let ry = (self.rotation + 90.0 + self.shear_y).to_radians();
        Mat {
            a: rx.cos() * self.scale_x,
            b: ry.cos() * self.scale_y,
            c: rx.sin() * self.scale_x,
            d: ry.sin() * self.scale_y,
            tx: self.x,
            ty: self.y,
        }
    }
}

fn wrap_deg(a: f32) -> f32 {
    let mut a = a % 360.0;
    if a > 180.0 {
        a -= 360.0;
    } else if a < -180.0 {
        a += 360.0;
    }
    a
}

/// Evaluate a bezier curve in unit space: given percent x, return y.
fn bezier_y(curve: &[f32; 4], percent: f32) -> f32 {
    let (cx1, cy1, cx2, cy2) = (curve[0], curve[1], curve[2], curve[3]);
    // Solve x(u) = percent for u (Newton + bisection fallback), then y(u).
    let bx = |u: f32| -> f32 {
        let v = 1.0 - u;
        3.0 * v * v * u * cx1 + 3.0 * v * u * u * cx2 + u * u * u
    };
    let by = |u: f32| -> f32 {
        let v = 1.0 - u;
        3.0 * v * v * u * cy1 + 3.0 * v * u * u * cy2 + u * u * u
    };
    if percent <= 0.0 {
        return 0.0;
    }
    if percent >= 1.0 {
        return 1.0;
    }
    let mut lo = 0.0f32;
    let mut hi = 1.0f32;
    let mut u = percent;
    for _ in 0..24 {
        let x = bx(u);
        if (x - percent).abs() < 1e-6 {
            break;
        }
        if x < percent {
            lo = u;
        } else {
            hi = u;
        }
        u = (lo + hi) * 0.5;
    }
    by(u)
}

/// Interpolation alpha for one property of a key's curve at segment
/// percent. Per-property carriage (F-DEFORM-1): a BezierMulti curve
/// evaluates property `prop`'s own segment — never segment 0 for all.
fn curve_alpha(curve: &Curve, percent: f32, prop: usize) -> f32 {
    match curve {
        Curve::Linear => percent,
        Curve::Stepped => 0.0,
        Curve::Bezier(c) => bezier_y(c, percent),
        Curve::BezierMulti(_) => match curve.segment(prop) {
            Some(c) => bezier_y(&c, percent),
            None => percent,
        },
    }
}

fn interp<T: Copy>(keys: &[Key<T>], t: f32, setup: T, lerp: impl Fn(T, T, f32) -> T) -> T {
    interp_prop(keys, t, setup, 0, lerp)
}

fn interp_prop<T: Copy>(
    keys: &[Key<T>],
    t: f32,
    setup: T,
    prop: usize,
    lerp: impl Fn(T, T, f32) -> T,
) -> T {
    if keys.is_empty() || t < keys[0].time {
        return setup;
    }
    let last = keys.len() - 1;
    if t >= keys[last].time {
        return keys[last].value;
    }
    let mut i = 0;
    while i < last && keys[i + 1].time <= t {
        i += 1;
    }
    let k0 = &keys[i];
    let k1 = &keys[i + 1];
    let span = k1.time - k0.time;
    if span <= 0.0 {
        return k1.value;
    }
    let percent = (t - k0.time) / span;
    let alpha = curve_alpha(&k0.curve, percent, prop);
    lerp(k0.value, k1.value, alpha)
}

pub fn sample1(keys: &[Key1], t: f32, setup: f32) -> f32 {
    interp(keys, t, setup, |a, b, al| a + (b - a) * al)
}
pub fn sample1_angle(keys: &[Key1], t: f32, setup: f32) -> f32 {
    interp(keys, t, setup, |a, b, al| a + wrap_deg(b - a) * al)
}
pub fn sample2(keys: &[Key2], t: f32, setup: (f32, f32)) -> (f32, f32) {
    // Per-property alphas: component 0 uses curve segment 0, component
    // 1 uses segment 1 (F-DEFORM-1 P6 control pins this at midpoint).
    if keys.is_empty() || t < keys[0].time {
        return setup;
    }
    let last = keys.len() - 1;
    if t >= keys[last].time {
        return keys[last].value;
    }
    let mut i = 0;
    while i < last && keys[i + 1].time <= t {
        i += 1;
    }
    let (k0, k1) = (&keys[i], &keys[i + 1]);
    let span = k1.time - k0.time;
    if span <= 0.0 {
        return k1.value;
    }
    let percent = (t - k0.time) / span;
    let a0 = curve_alpha(&k0.curve, percent, 0);
    let a1 = curve_alpha(&k0.curve, percent, 1);
    (
        k0.value.0 + (k1.value.0 - k0.value.0) * a0,
        k0.value.1 + (k1.value.1 - k0.value.1) * a1,
    )
}
pub fn sample4(keys: &[Key4], t: f32, setup: [f32; 4]) -> [f32; 4] {
    if keys.is_empty() || t < keys[0].time {
        return setup;
    }
    let last = keys.len() - 1;
    if t >= keys[last].time {
        return keys[last].value;
    }
    let mut i = 0;
    while i < last && keys[i + 1].time <= t {
        i += 1;
    }
    let (k0, k1) = (&keys[i], &keys[i + 1]);
    let span = k1.time - k0.time;
    if span <= 0.0 {
        return k1.value;
    }
    let percent = (t - k0.time) / span;
    let mut out = [0.0f32; 4];
    for p in 0..4 {
        let al = curve_alpha(&k0.curve, percent, p);
        out[p] = k0.value[p] + (k1.value[p] - k0.value[p]) * al;
    }
    out
}

/// Sample a two-colour slot timeline: light and dark RGBA key sets
/// sharing the timeline's curve carriage (the model's single-curve
/// representation). Added for the compositor (consumer-coverage
/// flagship slice 4); the pose mechanism itself does not consume
/// slot colours.
pub fn sample_two_color(
    keys: &[Key<([f32; 4], [f32; 4])>],
    t: f32,
    setup: ([f32; 4], [f32; 4]),
) -> ([f32; 4], [f32; 4]) {
    let light_keys: Vec<Key4> = keys
        .iter()
        .map(|k| Key {
            time: k.time,
            value: k.value.0,
            curve: k.curve.clone(),
        })
        .collect();
    let dark_keys: Vec<Key4> = keys
        .iter()
        .map(|k| Key {
            time: k.time,
            value: k.value.1,
            curve: k.curve.clone(),
        })
        .collect();
    (
        sample4(&light_keys, t, setup.0),
        sample4(&dark_keys, t, setup.1),
    )
}

pub struct Evaluator<'a> {
    pub skel: &'a SkeletonData,
    pub setup_world: Vec<Mat>,
}

pub struct PoseFrame {
    pub local: Vec<LocalPose>,
    pub world: Vec<Mat>,
    /// per-bone max |dropped shear| when re-deriving local TRS (bake diagnostics)
    pub shear_residual: Vec<f32>,
}

impl<'a> Evaluator<'a> {
    pub fn new(skel: &'a SkeletonData) -> Self {
        let setup_local: Vec<LocalPose> = skel.bones.iter().map(LocalPose::from_bone).collect();
        let world = Self::compose(
            skel,
            &setup_local,
            &skel
                .bones
                .iter()
                .map(|b| b.transform_mode)
                .collect::<Vec<_>>(),
        );
        Evaluator {
            skel,
            setup_world: world,
        }
    }

    fn compose(skel: &SkeletonData, local: &[LocalPose], modes: &[u8]) -> Vec<Mat> {
        let mut world = vec![Mat::identity(); skel.bones.len()];
        for (i, b) in skel.bones.iter().enumerate() {
            let lm = local[i].local_matrix();
            world[i] = match b.parent {
                None => lm,
                Some(p) => {
                    let parent = world[p];
                    let basis = match modes[i] {
                        0 => parent,
                        1 => {
                            // onlyTranslation: own basis, parent translation path
                            Mat {
                                a: 1.0,
                                b: 0.0,
                                c: 0.0,
                                d: 1.0,
                                tx: parent.tx,
                                ty: parent.ty,
                            }
                        }
                        2 => {
                            // noRotationOrReflection: strip parent rotation
                            let theta = parent.c.atan2(parent.a);
                            let (s, c) = (-theta).sin_cos();
                            let rot = Mat {
                                a: c,
                                b: -s,
                                c: s,
                                d: c,
                                tx: 0.0,
                                ty: 0.0,
                            };
                            let mut m = rot.mul(&parent);
                            m.tx = parent.tx;
                            m.ty = parent.ty;
                            m
                        }
                        3 => {
                            // noScale: normalise parent basis columns
                            let sx = parent.scale_x();
                            let sy = parent.scale_y();
                            Mat {
                                a: if sx != 0.0 { parent.a / sx } else { parent.a },
                                b: if sy != 0.0 { parent.b / sy } else { parent.b },
                                c: if sx != 0.0 { parent.c / sx } else { parent.c },
                                d: if sy != 0.0 { parent.d / sy } else { parent.d },
                                tx: parent.tx,
                                ty: parent.ty,
                            }
                        }
                        4 => {
                            // noScaleOrReflection: as noScale, x column keeps det sign
                            let mut sx = parent.scale_x();
                            if parent.det() < 0.0 {
                                sx = -sx;
                            }
                            let sy = parent.scale_y();
                            Mat {
                                a: if sx != 0.0 { parent.a / sx } else { parent.a },
                                b: if sy != 0.0 { parent.b / sy } else { parent.b },
                                c: if sx != 0.0 { parent.c / sx } else { parent.c },
                                d: if sy != 0.0 { parent.d / sy } else { parent.d },
                                tx: parent.tx,
                                ty: parent.ty,
                            }
                        }
                        _ => parent,
                    };
                    if modes[i] == 1 {
                        // position through full parent, basis from local only
                        let (tx, ty) = parent.apply(local[i].x, local[i].y);
                        Mat {
                            a: lm.a,
                            b: lm.b,
                            c: lm.c,
                            d: lm.d,
                            tx,
                            ty,
                        }
                    } else {
                        basis.mul(&lm)
                    }
                }
            };
        }
        world
    }

    /// Plain-FK composition (all inherit modes treated as normal) — used by
    /// the verifier to check that baked local TRS reproduces world poses.
    pub fn compose_plain(skel: &SkeletonData, local: &[LocalPose]) -> Vec<Mat> {
        let modes = vec![0u8; skel.bones.len()];
        Self::compose(skel, local, &modes)
    }

    /// FK-only local poses at time t (no constraints).
    pub fn fk_local(&self, anim: &Animation, t: f32) -> (Vec<LocalPose>, Vec<u8>) {
        let skel = self.skel;
        let mut local: Vec<LocalPose> = skel.bones.iter().map(LocalPose::from_bone).collect();
        let mut modes: Vec<u8> = skel.bones.iter().map(|b| b.transform_mode).collect();
        for (bi, tls) in &anim.bones {
            let b = &skel.bones[*bi];
            let p = &mut local[*bi];
            for tl in tls {
                match tl {
                    BoneTimeline::Rotate(k) => {
                        p.rotation = b.rotation + sample1_angle(k, t, 0.0);
                    }
                    BoneTimeline::Translate(k) => {
                        let (x, y) = sample2(k, t, (0.0, 0.0));
                        p.x = b.x + x;
                        p.y = b.y + y;
                    }
                    BoneTimeline::Scale(k) => {
                        let (x, y) = sample2(k, t, (1.0, 1.0));
                        p.scale_x = b.scale_x * x;
                        p.scale_y = b.scale_y * y;
                    }
                    BoneTimeline::Shear(k) => {
                        let (x, y) = sample2(k, t, (0.0, 0.0));
                        p.shear_x = b.shear_x + x;
                        p.shear_y = b.shear_y + y;
                    }
                    BoneTimeline::TranslateX(k) => p.x = b.x + sample1(k, t, 0.0),
                    BoneTimeline::TranslateY(k) => p.y = b.y + sample1(k, t, 0.0),
                    BoneTimeline::ScaleX(k) => p.scale_x = b.scale_x * sample1(k, t, 1.0),
                    BoneTimeline::ScaleY(k) => p.scale_y = b.scale_y * sample1(k, t, 1.0),
                    BoneTimeline::ShearX(k) => p.shear_x = b.shear_x + sample1(k, t, 0.0),
                    BoneTimeline::ShearY(k) => p.shear_y = b.shear_y + sample1(k, t, 0.0),
                    BoneTimeline::Inherit(k) => {
                        if !k.is_empty() {
                            let mut v = modes[*bi];
                            for key in k {
                                if key.time <= t {
                                    v = key.value;
                                } else {
                                    break;
                                }
                            }
                            modes[*bi] = v;
                        }
                    }
                }
            }
        }
        (local, modes)
    }

    /// Full pose at time t: FK, then IK + transform + path constraints
    /// in constraint order. Physics is NOT applied here (this is the
    /// carried-only baseline); see `evaluate_physics`.
    pub fn evaluate(&self, anim: &Animation, t: f32) -> PoseFrame {
        let skel = self.skel;
        let (mut local, modes) = self.fk_local(anim, t);
        let mut world = Self::compose(skel, &local, &modes);
        // constraint application order: merge ik/transform/path by `order`
        let mut order: Vec<(u32, u8, usize)> = Vec::new();
        for (i, c) in skel.ik.iter().enumerate() {
            order.push((c.order, 0, i));
        }
        for (i, c) in skel.transform.iter().enumerate() {
            order.push((c.order, 1, i));
        }
        for (i, c) in skel.path.iter().enumerate() {
            order.push((c.order, 2, i));
        }
        order.sort();
        for (_, kind, idx) in order {
            let changed = match kind {
                0 => self.apply_ik(&mut local, &mut world, anim, idx, t),
                1 => self.apply_transform(&mut local, &mut world, anim, idx, t),
                _ => self.apply_path(&mut local, &mut world, anim, idx, t),
            };
            if changed {
                world = Self::compose(skel, &local, &modes);
            }
        }
        PoseFrame {
            local,
            world,
            shear_residual: vec![0.0; skel.bones.len()],
        }
    }

    /// Full pose at time t with physics constraints applied
    /// (B2, 2026-12-27). Deterministic by construction: the sim
    /// replays from t=0 at each constraint's fixed step, the
    /// same law as the Spine editor's Deterministic mode, so
    /// twin runs are bit-identical and no state is kept between
    /// calls. [`Evaluator::evaluate`] remains the carried-only
    /// baseline. Semantics follow Esoteric's published
    /// physics-constraint user guide; the integrator is the
    /// estate law documented on `physics_offsets`.
    pub fn evaluate_physics(&self, anim: &Animation, t: f32) -> PoseFrame {
        let mut frame = self.evaluate(anim, t);
        if self.skel.physics.is_empty() || t <= 0.0 {
            return frame;
        }
        let offsets = self.physics_offsets(anim, t);
        if offsets.is_empty() {
            return frame;
        }
        let skel = self.skel;
        for (idx, off) in &offsets {
            let c = &skel.physics[*idx];
            let gmix = c.mix.unwrap_or(1.0);
            if gmix == 0.0 {
                continue;
            }
            let ch = [
                c.x.unwrap_or(0.0),
                c.y.unwrap_or(0.0),
                c.rotate.unwrap_or(0.0),
                c.scale_x.unwrap_or(0.0),
                c.shear_x.unwrap_or(0.0),
            ];
            let p = &mut frame.local[c.bone];
            p.x += off[0] * ch[0] * gmix;
            p.y += off[1] * ch[1] * gmix;
            p.rotation += off[2] * ch[2] * gmix;
            p.scale_x += off[3] * ch[3] * gmix;
            p.shear_x += off[4] * ch[4] * gmix;
        }
        let (_, modes) = self.fk_local(anim, t);
        frame.world = Self::compose(skel, &frame.local, &modes);
        frame
    }

    /// Per-constraint physics offsets at time t, in channel order
    /// [x, y, rotate, scaleX, shearX], in the constrained bone's
    /// local units (degrees for rotate/shearX). Estate law:
    /// semi-implicit Euler at the constraint's fixed step
    /// (1/fps). Movement of the bone's unconstrained world pose
    /// transfers into the offset scaled by inertia (the bone
    /// lags behind the action); a spring of `strength` pulls
    /// the offset back to zero; `wind`/`gravity` add constant
    /// force on the X/Y channels; forces scale by mass-inverse
    /// (the model's `mass` field); velocity is damped by
    /// exp(-damping*dt) per step; translation speed is clamped
    /// to `limit`. Animation physics timelines override the
    /// setup values with their first carried key — the readers'
    /// carriage limit (see `model::PhysicsKey`); the `reset`
    /// timeline is not modelled. Scale/shear channels transfer
    /// from local deltas only (a named simplification of the
    /// guide's tip-position description).
    fn physics_offsets(&self, anim: &Animation, t: f32) -> Vec<(usize, [f32; 5])> {
        let skel = self.skel;
        let mut out = Vec::new();
        for (idx, c) in skel.physics.iter().enumerate() {
            let mut inertia = c.inertia.unwrap_or(1.0);
            let mut strength = c.strength.unwrap_or(100.0);
            let mut damping = c.damping.unwrap_or(1.0);
            let mut mass_inv = c.mass.unwrap_or(1.0);
            let mut wind = c.wind.unwrap_or(0.0);
            let mut gravity = c.gravity.unwrap_or(0.0);
            let mut gmix = c.mix.unwrap_or(1.0);
            for (ci, props) in &anim.physics {
                if *ci != idx {
                    continue;
                }
                for (_, name, value) in props {
                    match name.as_str() {
                        "inertia" => inertia = *value,
                        "strength" => strength = *value,
                        "damping" => damping = *value,
                        "mass" => mass_inv = *value,
                        "wind" => wind = *value,
                        "gravity" => gravity = *value,
                        "mix" => gmix = *value,
                        _ => {}
                    }
                }
            }
            let ch = [
                c.x.unwrap_or(0.0),
                c.y.unwrap_or(0.0),
                c.rotate.unwrap_or(0.0),
                c.scale_x.unwrap_or(0.0),
                c.shear_x.unwrap_or(0.0),
            ];
            if gmix == 0.0 || ch.iter().all(|m| *m == 0.0) {
                continue;
            }
            let fps = c.fps.filter(|f| *f > 0.0).unwrap_or(60.0);
            let dt = 1.0 / fps;
            let limit = c.limit.unwrap_or(5000.0);
            let bone = c.bone;
            let mut off = [0.0f32; 5];
            let mut vel = [0.0f32; 5];
            let start = self.evaluate(anim, 0.0);
            let (mut ptx, mut pty, mut prot) = (
                start.world[bone].tx,
                start.world[bone].ty,
                start.world[bone].rotation(),
            );
            let (mut psx, mut pshx) = (start.local[bone].scale_x, start.local[bone].shear_x);
            let steps = (t / dt).ceil() as u32;
            for k in 1..=steps {
                let tk = (k as f32 * dt).min(t);
                let f = self.evaluate(anim, tk);
                let w = f.world[bone];
                // World translation delta, expressed in the
                // parent's basis so the offset lives in local
                // channel units.
                let (dx, dy) = match skel.bones[bone].parent {
                    Some(p) => {
                        let pw = f.world[p];
                        let det = pw.det();
                        if det != 0.0 {
                            let (wx, wy) = (w.tx - ptx, w.ty - pty);
                            (
                                (pw.d * wx - pw.b * wy) / det,
                                (-pw.c * wx + pw.a * wy) / det,
                            )
                        } else {
                            (0.0, 0.0)
                        }
                    }
                    None => (w.tx - ptx, w.ty - pty),
                };
                off[0] -= dx * inertia;
                off[1] -= dy * inertia;
                off[2] -= wrap_deg(w.rotation() - prot) * inertia;
                off[3] -= (f.local[bone].scale_x - psx) * inertia;
                off[4] -= (f.local[bone].shear_x - pshx) * inertia;
                for (i, o) in off.iter().enumerate() {
                    let mut acc = -strength * o;
                    if i == 0 {
                        acc += wind;
                    }
                    if i == 1 {
                        acc += gravity;
                    }
                    vel[i] += acc * mass_inv * dt;
                }
                let damp = (-damping * dt).exp();
                for v in vel.iter_mut() {
                    *v *= damp;
                }
                let speed = (vel[0] * vel[0] + vel[1] * vel[1]).sqrt();
                if speed > limit && speed > 0.0 {
                    let s = limit / speed;
                    vel[0] *= s;
                    vel[1] *= s;
                }
                for i in 0..5 {
                    off[i] += vel[i] * dt;
                }
                ptx = w.tx;
                pty = w.ty;
                prot = w.rotation();
                psx = f.local[bone].scale_x;
                pshx = f.local[bone].shear_x;
            }
            out.push((idx, off));
        }
        out
    }

    fn path_params(
        &self,
        anim: &Animation,
        idx: usize,
        t: f32,
        c: &PathData,
    ) -> (f32, f32, f32, f32) {
        let mut position = c.position;
        let mut spacing = c.spacing;
        let mut rotate_mix = c.rotate_mix;
        let mut translate_mix = c.translate_mix;
        for (ci, kind, keys) in &anim.path {
            if *ci != idx {
                continue;
            }
            let ks: Vec<Key1> = keys
                .iter()
                .map(|(time, a, _, curve)| Key {
                    time: *time,
                    value: *a,
                    curve: curve.clone(),
                })
                .collect();
            match kind {
                0 => position = sample1(&ks, t, c.position),
                1 => spacing = sample1(&ks, t, c.spacing),
                2 => {
                    let kb: Vec<Key1> = keys
                        .iter()
                        .map(|(time, _, b, curve)| Key {
                            time: *time,
                            value: *b,
                            curve: curve.clone(),
                        })
                        .collect();
                    rotate_mix = sample1(&ks, t, c.rotate_mix);
                    translate_mix = sample1(&kb, t, c.translate_mix);
                }
                _ => {}
            }
        }
        (position, spacing, rotate_mix, translate_mix)
    }

    /// Path constraint (consumer-coverage slice 2): place each
    /// constrained bone on the target slot's path attachment.
    /// Semantics follow Esoteric's published path-constraint
    /// documentation: the path's world geometry is approximated by a
    /// fixed subdivision (16 per cubic segment, deterministic), bone
    /// distances advance by position + spacing under the position /
    /// spacing modes, and orientation follows the rotate mode
    /// (tangent / chain / chainScale). Mixes blend against the
    /// unconstrained pose, as with the other constraint kinds.
    fn apply_path(
        &self,
        local: &mut [LocalPose],
        world: &mut [Mat],
        anim: &Animation,
        idx: usize,
        t: f32,
    ) -> bool {
        let skel = self.skel;
        let c = &skel.path[idx];
        if c.bones.is_empty() {
            return false;
        }
        let (position, spacing, rotate_mix, translate_mix) = self.path_params(anim, idx, t, c);
        if rotate_mix == 0.0 && translate_mix == 0.0 {
            return false;
        }
        // Resolve the target slot's setup path attachment.
        let slot = &skel.slots[c.target_slot];
        let Some(att_name) = slot.attachment.clone() else {
            return false;
        };
        let mut path_att: Option<&Attachment> = None;
        for skin in &skel.skins {
            if let Some(a) = skin.find(c.target_slot, &att_name) {
                path_att = Some(a);
                break;
            }
        }
        let Some(att) = path_att else { return false };
        if !matches!(att, Attachment::Path { .. }) {
            return false;
        }
        // World geometry of the path under the current frame.
        let frame = PoseFrame {
            local: local.to_vec(),
            world: world.to_vec(),
            shear_residual: vec![0.0; skel.bones.len()],
        };
        let verts = world_vertices(skel, &frame, c.target_slot, att, None);
        if verts.len() < 4 {
            return false;
        }
        let curve = PathCurve::new(&verts);
        let total = curve.total;
        if total <= 0.0 {
            return false;
        }
        // Distances of each constrained bone along the path.
        let mut dists: Vec<f32> = Vec::with_capacity(c.bones.len());
        let mut d = if c.position_mode == 1 {
            position * total
        } else {
            position
        };
        for j in 0..c.bones.len() {
            if j > 0 {
                let step = match c.spacing_mode {
                    1 => spacing,
                    2 => spacing * total,
                    _ => {
                        // length mode: previous bone's world length + spacing
                        let prev = c.bones[j - 1];
                        skel.bones[prev].length * world[prev].scale_x() + spacing
                    }
                };
                d += step;
            }
            dists.push(d);
        }
        // Points (and tangents) at those distances.
        let pts: Vec<(f32, f32, f32)> = dists
            .iter()
            .map(|dd| {
                let (x, y, ang) = curve.sample(*dd);
                (x, y, ang)
            })
            .collect();
        let mut changed = false;
        for (j, bi) in c.bones.iter().enumerate() {
            let (px, py, tangent) = pts[j];
            let cur = world[*bi];
            // Desired world rotation per rotate mode.
            let desired_rot = match c.rotate_mode {
                1 | 2 => {
                    if j + 1 < pts.len() {
                        let (nx, ny, _) = pts[j + 1];
                        (ny - py).atan2(nx - px).to_degrees() + c.offset_rotation
                    } else {
                        tangent + c.offset_rotation
                    }
                }
                _ => tangent + c.offset_rotation,
            };
            let parent_world = skel.bones[*bi]
                .parent
                .map(|p| world[p])
                .unwrap_or_else(Mat::identity);
            let inv = parent_world.inverse();
            let p = &mut local[*bi];
            if translate_mix > 0.0 {
                let gx = cur.tx + (px - cur.tx) * translate_mix;
                let gy = cur.ty + (py - cur.ty) * translate_mix;
                let (lx, ly) = inv.apply(gx, gy);
                p.x = lx;
                p.y = ly;
            }
            if rotate_mix > 0.0 {
                let cur_rot = cur.rotation();
                let new_rot = cur_rot + wrap_deg(desired_rot - cur_rot) * rotate_mix;
                p.rotation = new_rot - parent_world.rotation();
            }
            if c.rotate_mode == 2 && j + 1 < pts.len() {
                // chainScale: stretch the bone so its tip reaches the
                // next bone's path point (desired world scale-x is
                // seg / bone length; rescale the local value by the
                // ratio against the current world scale-x).
                let (nx, ny, _) = pts[j + 1];
                let seg = ((nx - px) * (nx - px) + (ny - py) * (ny - py)).sqrt();
                let cur_sx = cur.scale_x();
                if cur_sx.abs() > 1e-6 && skel.bones[*bi].length > 1e-6 && seg > 0.0 {
                    p.scale_x *= (seg / skel.bones[*bi].length) / cur_sx;
                }
            }
            changed = true;
        }
        changed
    }

    fn ik_params(
        &self,
        anim: &Animation,
        idx: usize,
        t: f32,
        c: &IkData,
    ) -> (f32, f32, bool, bool, bool) {
        let mut mix = c.mix;
        let mut softness = c.softness;
        let mut bend = c.bend_positive;
        let mut compress = c.compress;
        let mut stretch = c.stretch;
        if let Some((_, keys)) = anim.ik.iter().find(|(i, _)| *i == idx) {
            // interpolate mix/softness with curve; bend/compress/stretch step at keys
            let k1: Vec<Key1> = keys
                .iter()
                .map(|k| Key {
                    time: k.time,
                    value: k.mix,
                    curve: k.curve.clone(),
                })
                .collect();
            mix = sample1(&k1, t, c.mix);
            let k2: Vec<Key1> = keys
                .iter()
                .map(|k| Key {
                    time: k.time,
                    value: k.softness,
                    curve: k.curve.clone(),
                })
                .collect();
            softness = sample1(&k2, t, c.softness);
            for k in keys {
                if k.time <= t {
                    bend = k.bend_positive;
                    compress = k.compress;
                    stretch = k.stretch;
                } else {
                    break;
                }
            }
        }
        (mix, softness, bend, compress, stretch)
    }

    fn apply_ik(
        &self,
        local: &mut [LocalPose],
        world: &mut [Mat],
        anim: &Animation,
        idx: usize,
        t: f32,
    ) -> bool {
        let skel = self.skel;
        let c = &skel.ik[idx];
        if !c.bones.is_empty()
            && c.bones.iter().any(|b| skel.bones[*b].skin_required)
            && c.skin_required
        {
            // skin-required handling is approximated: constraints apply (default skin assumption)
        }
        let (mix, _softness, bend, compress, stretch) = self.ik_params(anim, idx, t, c);
        if mix <= 0.0 {
            return false;
        }
        let target = world[c.target];
        let (tx, ty) = (target.tx, target.ty);
        match c.bones.len() {
            1 => {
                let bi = c.bones[0];
                let parent_world = skel.bones[bi]
                    .parent
                    .map(|p| world[p])
                    .unwrap_or_else(Mat::identity);
                let inv = parent_world.inverse();
                let (px, py) = inv.apply(tx, ty);
                let p = &mut local[bi];
                let dx = px - p.x;
                let dy = py - p.y;
                let desired = dy.atan2(dx).to_degrees();
                let delta = wrap_deg(desired - p.rotation);
                p.rotation += delta * mix;
                // compress / stretch along the bone axis (parent-space distance)
                let dist = (dx * dx + dy * dy).sqrt();
                let len = skel.bones[bi].length;
                if len > 0.0 && ((compress && dist < len) || (stretch && dist > len)) {
                    let f = (dist / len - 1.0) * mix + 1.0;
                    p.scale_x *= f;
                    if c.uniform {
                        p.scale_y *= f;
                    }
                }
                true
            }
            2 => {
                let pi = c.bones[0];
                let ci = c.bones[1];
                let a_pos = (world[pi].tx, world[pi].ty);
                let l1 = skel.bones[pi].length * world[pi].scale_x();
                let l2 = skel.bones[ci].length * world[ci].scale_x();
                if l1 <= 0.0 || l2 <= 0.0 {
                    return false;
                }
                let dx = tx - a_pos.0;
                let dy = ty - a_pos.1;
                let mut d = (dx * dx + dy * dy).sqrt();
                let total = l1 + l2;
                if d > total {
                    d = total;
                }
                if d < (l1 - l2).abs() {
                    d = (l1 - l2).abs();
                }
                let dir = dy.atan2(dx).to_degrees();
                let cos_a =
                    ((d * d + l1 * l1 - l2 * l2) / (2.0 * l1 * d.max(1e-6))).clamp(-1.0, 1.0);
                let ang_a = cos_a.acos().to_degrees();
                let bend_sign = if bend { 1.0 } else { -1.0 };
                let parent_world_rot = skel.bones[pi]
                    .parent
                    .map(|p| world[p].rotation())
                    .unwrap_or(0.0);
                // desired local rotation of parent bone: world dir of upper arm
                // minus the parent's world rotation, relative to current pose by delta.
                let upper_world_dir = dir + bend_sign * ang_a;
                let cur_world_rot_p = world[pi].rotation();
                let delta_p = wrap_deg(upper_world_dir - cur_world_rot_p);
                local[pi].rotation += delta_p * mix;
                // recompute world for parent+child to place the elbow
                let modes: Vec<u8> = skel.bones.iter().map(|b| b.transform_mode).collect();
                let w2 = Self::compose(skel, local, &modes);
                world[pi] = w2[pi];
                world[ci] = w2[ci];
                // child: aim from elbow (child origin) to target
                let elbow = (world[ci].tx, world[ci].ty);
                let child_dir = (ty - elbow.1).atan2(tx - elbow.0).to_degrees();
                let cur_world_rot_c = world[ci].rotation();
                let delta_c = wrap_deg(child_dir - cur_world_rot_c);
                local[ci].rotation += delta_c * mix;
                let _ = parent_world_rot;
                true
            }
            _ => false,
        }
    }

    fn apply_transform(
        &self,
        local: &mut [LocalPose],
        world: &mut [Mat],
        anim: &Animation,
        idx: usize,
        t: f32,
    ) -> bool {
        let skel = self.skel;
        let c = &skel.transform[idx];
        if c.local {
            return false; // recorded as loss by the emitter (LOCAL form not baked)
        }
        let mut rm = c.rotate_mix;
        let mut tm = c.translate_mix;
        let mut tm_y = c.translate_mix_y;
        let mut sm = c.scale_mix;
        let mut sm_y = c.scale_mix_y;
        let mut shm = c.shear_mix;
        if let Some((_, keys)) = anim.transform.iter().find(|(i, _)| *i == idx) {
            let mix_at = |get: &dyn Fn(&TransformKey) -> f32| -> f32 {
                let ks: Vec<Key1> = keys
                    .iter()
                    .map(|k| Key {
                        time: k.time,
                        value: get(k),
                        curve: k.curve.clone(),
                    })
                    .collect();
                sample1(&ks, t, get(&keys[0]))
            };
            if !keys.is_empty() {
                rm = mix_at(&|k: &TransformKey| k.rotate_mix);
                tm = mix_at(&|k: &TransformKey| k.translate_mix);
                tm_y = mix_at(&|k: &TransformKey| k.translate_mix_y);
                sm = mix_at(&|k: &TransformKey| k.scale_mix);
                sm_y = mix_at(&|k: &TransformKey| k.scale_mix_y);
                shm = mix_at(&|k: &TransformKey| k.shear_mix);
            }
        }
        if rm == 0.0 && tm == 0.0 && tm_y == 0.0 && sm == 0.0 && sm_y == 0.0 && shm == 0.0 {
            return false;
        }
        let tm_any = tm != 0.0 || tm_y != 0.0;
        let sm_any = sm != 0.0 || sm_y != 0.0;
        let bi = c.bone;
        let target = world[c.target];
        let cur = world[bi];
        // desired world state
        let mut des_rot = cur.rotation();
        if rm > 0.0 {
            let target_rot = if c.relative {
                self.setup_world[bi].rotation()
                    + (target.rotation() - self.setup_world[c.target].rotation())
                    + c.offset_rotation
            } else {
                target.rotation() + c.offset_rotation
            };
            des_rot = cur.rotation() + wrap_deg(target_rot - cur.rotation()) * rm;
        }
        let mut des_tx = cur.tx;
        let mut des_ty = cur.ty;
        if tm_any {
            let (ox, oy) = (
                target.a * c.offset_x + target.b * c.offset_y,
                target.c * c.offset_x + target.d * c.offset_y,
            );
            let (gx, gy) = if c.relative {
                (
                    self.setup_world[bi].tx + (target.tx - self.setup_world[c.target].tx) + ox,
                    self.setup_world[bi].ty + (target.ty - self.setup_world[c.target].ty) + oy,
                )
            } else {
                (target.tx + ox, target.ty + oy)
            };
            des_tx = cur.tx + (gx - cur.tx) * tm;
            des_ty = cur.ty + (gy - cur.ty) * tm_y;
        }
        // convert desired world rotation/position back into local pose
        let parent_world = skel.bones[bi]
            .parent
            .map(|p| world[p])
            .unwrap_or_else(Mat::identity);
        let inv = parent_world.inverse();
        let (lx, ly) = inv.apply(des_tx, des_ty);
        let p = &mut local[bi];
        if tm_any {
            p.x = lx;
            p.y = ly;
        }
        if rm > 0.0 {
            let parent_rot = parent_world.rotation();
            p.rotation = des_rot - parent_rot;
        }
        if sm_any || shm > 0.0 {
            // scale: desired world scale = target world scale * (1+offset) for the
            // absolute form; relative form scales by target's setup-relative change.
            let (mut dsx, mut dsy) = (cur.scale_x(), cur.scale_y());
            if sm_any {
                let (gsx, gsy) = if c.relative {
                    (
                        cur.scale_x()
                            * (target.scale_x() / self.setup_world[c.target].scale_x().max(1e-6))
                            * (1.0 + c.offset_scale_x),
                        cur.scale_y()
                            * (target.scale_y() / self.setup_world[c.target].scale_y().max(1e-6))
                            * (1.0 + c.offset_scale_y),
                    )
                } else {
                    (
                        target.scale_x() * (1.0 + c.offset_scale_x),
                        target.scale_y() * (1.0 + c.offset_scale_y),
                    )
                };
                dsx = cur.scale_x() + (gsx - cur.scale_x()) * sm;
                dsy = cur.scale_y() + (gsy - cur.scale_y()) * sm_y;
            }
            let psx = parent_world.scale_x().max(1e-6);
            let psy = parent_world.scale_y().max(1e-6);
            if sm_any {
                p.scale_x = dsx / psx * sign_of(parent_world.a, parent_world.c, p.scale_x);
                p.scale_y = dsy / psy * sign_of(parent_world.b, parent_world.d, p.scale_y);
            }
            let _ = shm; // shear mix: second-order; rotation path above covers the common case
        }
        true
    }
}

fn sign_of(a: f32, c: f32, cur: f32) -> f32 {
    // keep the bone's existing scale sign convention (parent columns are
    // rotation-dominated; magnitudes handled by division)
    let _ = (a, c);
    if cur < 0.0 {
        -1.0
    } else {
        1.0
    }
}

/// Interpolate a deform timeline at time t into a full vertex-offset array
/// of length `vertex_floats` (2 per vertex). Sparse keys expand with zeros.
pub fn sample_deform(keys: &[DeformKey], t: f32, vertex_floats: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; vertex_floats];
    if keys.is_empty() || t < keys[0].time {
        return out;
    }
    let expand = |k: &DeformKey| -> Vec<f32> {
        let mut v = vec![0.0f32; vertex_floats];
        for (i, val) in k.vertices.iter().enumerate() {
            let idx = k.offset + i;
            if idx < vertex_floats {
                v[idx] = *val;
            }
        }
        v
    };
    let last = keys.len() - 1;
    if t >= keys[last].time {
        return expand(&keys[last]);
    }
    let mut i = 0;
    while i < last && keys[i + 1].time <= t {
        i += 1;
    }
    let k0 = &keys[i];
    let k1 = &keys[i + 1];
    let span = k1.time - k0.time;
    if span <= 0.0 {
        return expand(k1);
    }
    let percent = (t - k0.time) / span;
    let alpha = curve_alpha(&k0.curve, percent, 0);
    let a = expand(k0);
    let b = expand(k1);
    for j in 0..vertex_floats {
        out[j] = a[j] + (b[j] - a[j]) * alpha;
    }
    out
}

/// A path attachment's world geometry as an arc-length-parameterised
/// polyline: each cubic Bézier segment (start, c1, c2, end — the
/// vertex layout the readers produce) is subdivided into 16 chords.
/// Deterministic by construction (fixed subdivision, no adaptivity).
pub struct PathCurve {
    pts: Vec<(f32, f32)>,
    cum: Vec<f32>,
    pub total: f32,
}

impl PathCurve {
    pub fn new(world: &[(f32, f32)]) -> Self {
        let mut pts: Vec<(f32, f32)> = Vec::new();
        if world.len() >= 4 {
            pts.push(world[0]);
            let segments = (world.len() - 1) / 3;
            for s in 0..segments {
                let p0 = world[s * 3];
                let p1 = world[s * 3 + 1];
                let p2 = world[s * 3 + 2];
                let p3 = world[s * 3 + 3];
                for i in 1..=16 {
                    let u = i as f32 / 16.0;
                    let v = 1.0 - u;
                    let x = v * v * v * p0.0
                        + 3.0 * v * v * u * p1.0
                        + 3.0 * v * u * u * p2.0
                        + u * u * u * p3.0;
                    let y = v * v * v * p0.1
                        + 3.0 * v * v * u * p1.1
                        + 3.0 * v * u * u * p2.1
                        + u * u * u * p3.1;
                    pts.push((x, y));
                }
            }
        }
        let mut cum = vec![0.0f32; pts.len()];
        let mut total = 0.0f32;
        for i in 1..pts.len() {
            let dx = pts[i].0 - pts[i - 1].0;
            let dy = pts[i].1 - pts[i - 1].1;
            total += (dx * dx + dy * dy).sqrt();
            cum[i] = total;
        }
        PathCurve { pts, cum, total }
    }

    /// Point and tangent angle (degrees) at arc distance `d`, clamped
    /// to the path ends.
    pub fn sample(&self, d: f32) -> (f32, f32, f32) {
        if self.pts.is_empty() {
            return (0.0, 0.0, 0.0);
        }
        if self.pts.len() == 1 || d <= 0.0 {
            let (x, y) = self.pts[0];
            let ang = if self.pts.len() > 1 {
                (self.pts[1].1 - y).atan2(self.pts[1].0 - x).to_degrees()
            } else {
                0.0
            };
            return (x, y, ang);
        }
        if d >= self.total {
            let n = self.pts.len();
            let (x, y) = self.pts[n - 1];
            let (px, py) = self.pts[n - 2];
            return (x, y, (y - py).atan2(x - px).to_degrees());
        }
        // binary search for the chord containing d
        let mut lo = 1usize;
        let mut hi = self.cum.len() - 1;
        while lo < hi {
            let mid = (lo + hi) / 2;
            if self.cum[mid] < d {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        let i = lo;
        let seg_len = self.cum[i] - self.cum[i - 1];
        let f = if seg_len > 0.0 {
            (d - self.cum[i - 1]) / seg_len
        } else {
            0.0
        };
        let (x0, y0) = self.pts[i - 1];
        let (x1, y1) = self.pts[i];
        (
            x0 + (x1 - x0) * f,
            y0 + (y1 - y0) * f,
            (y1 - y0).atan2(x1 - x0).to_degrees(),
        )
    }
}

/// Resolve a mesh attachment for a (skin, slot, placeholder), following
/// linked meshes to their parent mesh (when deform is allowed).
pub fn resolve_mesh<'a>(
    skel: &'a SkeletonData,
    skin_idx: usize,
    slot: usize,
    placeholder: &str,
) -> Option<&'a Attachment> {
    let skin = &skel.skins[skin_idx];
    let att = skin.find(slot, placeholder)?;
    match att {
        Attachment::Mesh { .. }
        | Attachment::BoundingBox { .. }
        | Attachment::Path { .. }
        | Attachment::Clipping { .. } => Some(att),
        Attachment::LinkedMesh {
            parent,
            skin: src_skin,
            deform,
            ..
        } => {
            if !deform {
                return None;
            }
            let src_idx = src_skin.as_ref().map(|n| skel.skin_index(n)).unwrap_or(0);
            let src = &skel.skins[src_idx];
            src.find(slot, parent)
        }
        _ => None,
    }
}

/// World-space vertices of a vertex attachment under a pose frame.
pub fn world_vertices(
    skel: &SkeletonData,
    frame: &PoseFrame,
    slot: usize,
    att: &Attachment,
    deform_offsets: Option<&[f32]>,
) -> Vec<(f32, f32)> {
    let verts: &Vertices = match att {
        Attachment::Mesh { vertices, .. } => vertices,
        Attachment::BoundingBox { vertices, .. } => vertices,
        Attachment::Path { vertices, .. } => vertices,
        Attachment::Clipping { vertices, .. } => vertices,
        _ => return Vec::new(),
    };
    let slot_bone = skel.slots[slot].bone;
    let n = verts.count();
    let mut out = Vec::with_capacity(n);
    match verts {
        Vertices::Unweighted(xy) => {
            let m = frame.world[slot_bone];
            for i in 0..n {
                let (dx, dy) = deform_offsets
                    .map(|d| {
                        (
                            d.get(i * 2).copied().unwrap_or(0.0),
                            d.get(i * 2 + 1).copied().unwrap_or(0.0),
                        )
                    })
                    .unwrap_or((0.0, 0.0));
                out.push(m.apply(xy[i * 2] + dx, xy[i * 2 + 1] + dy));
            }
        }
        Vertices::Weighted(infl) => {
            for (i, list) in infl.iter().enumerate() {
                let (dx, dy) = deform_offsets
                    .map(|d| {
                        (
                            d.get(i * 2).copied().unwrap_or(0.0),
                            d.get(i * 2 + 1).copied().unwrap_or(0.0),
                        )
                    })
                    .unwrap_or((0.0, 0.0));
                let (mut wx, mut wy) = (0.0f32, 0.0f32);
                for (bone, bx, by, w) in list {
                    let m = frame.world[*bone];
                    let (px, py) = m.apply(bx + dx, by + dy);
                    wx += px * w;
                    wy += py * w;
                }
                out.push((wx, wy));
            }
        }
    }
    out
}
