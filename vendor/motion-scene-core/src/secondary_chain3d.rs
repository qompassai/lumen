//! `secondary_chain3d` — the rung R3 solver for the authored
//! secondary-motion layer: the `chain3d` profile, a
//! driver-coupled 3D particle chain over the **animated pose
//! field**.
//!
//! ## The formulation (what makes this profile different)
//!
//! `strand2d` (rung R1) is driven by a root position stream
//! alone: its nodes integrate gravity/wind and hold their rest
//! lengths, and nothing else ties them to the driver's pose.
//! The R2 gate named the consequence exactly: a root-pinned
//! constraint chain has a rotational zero-mode, and with no
//! gravity field nothing lifts it — the R2 behavioural leg had
//! to scope itself to the 48 gravity>0 population sets because
//! a root-only fixture cannot represent gravity-0 cloth.
//! Production lifts the mode with the animated pose field
//! (blendWeight 1 on all 80 D7 reads — every particle is
//! skinned to the animated mesh).
//!
//! `chain3d` is that production formulation. The evaluation
//! input is the chain's **animated pose stream**: for every
//! frame, the position every node would occupy with the layer
//! off (the base pose the frozen spec's clips produce). The
//! pose field enters the step four ways:
//!
//! 1. the root node is pinned to its animated position;
//! 2. every free node is pulled toward its animated position
//!    by the (ω, ζ) oscillator of its solver block — this is
//!    the force the rung R2 conversions derive (ω, ζ) for:
//!    Phase 08's validated per-tick model is a pull toward the
//!    animated target with per-tick retention loss, and the
//!    discrete-oscillator equivalence is stated in exactly
//!    that offset frame;
//! 3. the angle-restoration constraint pulls each segment's
//!    direction toward its *animated* segment direction;
//! 4. the motion guard is measured from the animated pose
//!    (the solver block's own definition of the guard).
//!
//! Inertia enters through the pose field's motion: a node's
//! world velocity persists across frames while its target
//! moves, so root acceleration shows up as chain lag — the
//! planted controls measure both (oscillating-root lag
//! monotone in ζ; steady tilt under constant root
//! acceleration, growing with the acceleration).
//!
//! ## Integration form (chain3d profile v1)
//!
//! Fixed-step semi-implicit Euler at the fragment's substep
//! count, f64, canonical node order — the crate's standing
//! determinism contract (design §1.2): no wall clock, no RNG,
//! no platform transcendentals in the integration path (only
//! `+ − × ÷` and `sqrt`); the angle limit's two cosines are
//! spec constants computed once per evaluation, in the entry
//! point, the same setup class as the conversions' `ln`/`acos`
//! at solve time. Per substep, in order:
//!
//! 1. the root is pinned to the animated position and given
//!    the animated root velocity (finite difference of the
//!    pose stream over the frame — never a wall clock);
//! 2. free nodes integrate: acceleration = ω²·(animated −
//!    position) + gravity + wind; velocity updates, then the
//!    strand family's rational damping is applied to the
//!    velocity **relative to the node's animated velocity**,
//!    `v = vA + (v − vA) / (1 + ζ·ω·dt)` — a node moving
//!    exactly with its animated pose is an equilibrium of the
//!    spring/damping pair, so damping never fights rigid
//!    following; position integrates the new velocity. The
//!    animated target is interpolated linearly across the
//!    frame's substeps (substep-end samples of the segment
//!    from the previous frame's pose to this frame's), and
//!    the animated velocity is that segment's slope. (The
//!    first R3 battery run showed why this is not the osc1d
//!    target-holding rule: a frame-end target held constant
//!    across substeps is a staircase that leads the true
//!    pose ramp, and under a constantly accelerating root
//!    the follower's lead grew secularly with the root's
//!    velocity — the chain drifted rigidly ahead of its
//!    driver instead of trailing it. With the interpolated
//!    target the follower holds the physical −a/ω²
//!    deflection; the planted control gates exactly this.)
//! 3. bounded constraint relaxation (the fragment's
//!    `constraint_iterations`, never a convergence loop), in
//!    the design §2 order: distance (tether), second-neighbour
//!    bending, angle restoration, angle limit, colliders
//!    (sphere/capsule), motion guard;
//! 4. position-consistent velocity: each free node's velocity
//!    is re-derived from its net displacement over the substep
//!    (the strand2d profile v1 rule), so constraint work feeds
//!    back into velocity and a held chain settles instead of
//!    jittering.
//!
//! ## The angle constraints
//!
//! - **Angle restoration** (solver block `angle_restoration`,
//!   a per-depth weight curve in [0, 1]): each segment's
//!   direction is pulled toward its animated segment direction
//!   by a normalised lerp of weight `w` at the node's depth,
//!   preserving the segment's current length. `w = 1` snaps to
//!   the animated direction; `w = 0` disables the pull at that
//!   depth. Under `magica-v1` the field is converted from the
//!   authored stiffness curve by identity (see
//!   [`super::secondary_convert`]).
//!
//!   Blend-form weights in this profile — restoration and
//!   bending — are **per-frame totals**: the entry point
//!   distributes each authored weight evenly over the frame's
//!   relaxation applications (`substeps × constraint_iterations`)
//!   as `w_app = 1 − (1 − w)^(1/applications)`, so a fragment's
//!   meaning does not depend on its solver iteration budget.
//!   (The corpus gate's first run is the evidence: per-application
//!   weights compounded a population-typical restoration curve
//!   into a near-total projection and the layer's deviation
//!   collapsed to milliradians; see the entry point's comment.)
//! - **Angle limit** (solver block `angle_limit`, a
//!   `(min_rad, max_rad)` pair): the bend angle at each
//!   interior node — the angle between its incoming and
//!   outgoing segment directions, 0 = straight — is clamped
//!   into `[min, max]` by rotating the outgoing segment's
//!   direction in the bend plane, preserving its length. The
//!   clamp is expressed on the dot product (cos is monotone
//!   on [0, π]), so the integration path needs only `sqrt`.
//!   `magica-v1` does **not** convert the authored angle
//!   limit: the D7 read carries a single `limitAngle` value in
//!   degrees whose referent no estate read establishes, and
//!   one value does not determine this pair (see the
//!   conversion module). The limit is authored outright under
//!   `direct`.
//!
//! ## What this profile does not implement (named, not silent)
//!
//! - Self-collision: `surface_thickness` is schema data the
//!   chain profiles do not apply (strand2d set the precedent);
//!   it waits for a rung that can gate it.
//! - The MagicaCloth spring constraint tuple: no solver field
//!   carries it (rung R2's disposition stands — its limit
//!   semantics are unestablished, and the motion guard is the
//!   separate `motion_max_distance` field).
//! - Anticipation events and authored overshoot shaping:
//!   schema + validation only, evaluation is rung R4 — as for
//!   every profile.
//! - Plane colliders refuse at validation
//!   ([`super::secondary::TG_SECM_RESERVED`]) before any
//!   solver runs.
//!
//! [`TG_SECM_PROFILE_UNIMPLEMENTED`] now fires only for
//! wrong-solver use (a chain3d fragment handed to the osc1d or
//! strand2d entry, or another profile handed here) — never for
//! a chain3d fragment evaluated through this module.

use super::secondary::{
    Chain, InitialState, LoopMode, SecError, SecResult, SecondaryFragment, SolverBlock,
    TG_SECM_PROFILE_UNIMPLEMENTED, TG_SECM_STRUCTURE,
};
use super::secondary_solve::effective_solver_params;

/// Chain particle state: absolute positions and velocities in
/// spec space (metres).
#[derive(Debug, Clone, PartialEq)]
pub struct Chain3dState {
    pub positions: Vec<[f64; 3]>,
    pub velocities: Vec<[f64; 3]>,
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn norm(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    norm(sub(a, b))
}

fn require_chain3d_profile(fragment: &SecondaryFragment) -> SecResult<()> {
    if fragment.solver_profile.id == super::secondary::PROFILE_CHAIN3D {
        return Ok(());
    }
    Err(SecError::new(
        TG_SECM_PROFILE_UNIMPLEMENTED,
        format!(
            "fragment profile {:?} cannot be evaluated by the chain3d solver",
            fragment.solver_profile.id
        ),
    ))
}

/// Every frame of the pose stream must carry exactly one
/// position per node: a short or long frame is a structural
/// defect in the caller's stream, refused by name rather than
/// indexed into a panic or silently truncated.
fn check_stream(chain: &Chain, animated: &[Vec<[f64; 3]>]) -> SecResult<()> {
    for (i, frame) in animated.iter().enumerate() {
        if frame.len() != chain.nodes.len() {
            return Err(SecError::new(
                TG_SECM_STRUCTURE,
                format!(
                    "chain {:?}: animated frame {i} carries {} positions for {} nodes",
                    chain.name,
                    frame.len(),
                    chain.nodes.len()
                ),
            ));
        }
    }
    Ok(())
}

/// The chain's initial state under the spec: `Rest` places the
/// nodes at the first frame's animated pose with zero velocity
/// (the strand2d rest rule, lifted to the pose field);
/// `Explicit` takes the spec'd positions and velocities.
pub fn chain3d_initial(chain: &Chain, animated0: &[[f64; 3]]) -> Chain3dState {
    match &chain.initial_state {
        InitialState::Rest => Chain3dState {
            positions: animated0.to_vec(),
            velocities: vec![[0.0, 0.0, 0.0]; chain.nodes.len()],
        },
        InitialState::Explicit {
            positions,
            velocities,
        } => Chain3dState {
            positions: positions.clone(),
            velocities: velocities.clone(),
        },
    }
}

/// The angle limit expressed on cosines, computed once per
/// evaluation from the spec constants: `(cos(max), cos(min))`
/// — cos decreases on [0, π], so the bend angle lies in
/// [min, max] iff its cosine lies in [cos(max), cos(min)].
fn angle_limit_cos(params: &SolverBlock) -> Option<(f64, f64)> {
    params.angle_limit.map(|(min, max)| (max.cos(), min.cos()))
}

/// Advance the chain one frame. `animated` is this frame's
/// pose field and `animated_prev` last frame's (animated
/// velocities are the finite difference of the two over
/// `frame_dt`). `angle_limit_cos` is the entry point's
/// precomputed form of the solver block's angle limit (module
/// docs: spec constants, setup class).
#[allow(clippy::too_many_arguments)]
pub fn chain3d_step(
    state: &mut Chain3dState,
    chain: &Chain,
    params: &SolverBlock,
    animated: &[[f64; 3]],
    animated_prev: &[[f64; 3]],
    frame_dt: f64,
    substeps: u32,
    constraint_iterations: u32,
    angle_limit_cos: Option<(f64, f64)>,
    bending_app: f64,
    restoration_app: Option<&[f64]>,
) {
    let n = chain.nodes.len();
    let dt = frame_dt / f64::from(substeps);
    // Animated velocities, per frame, held across substeps.
    let target_vel: Vec<[f64; 3]> = (0..n)
        .map(|i| scale(sub(animated[i], animated_prev[i]), 1.0 / frame_dt))
        .collect();
    // Rest lengths from the spec's rest shape (canonical order).
    let rest_len: Vec<f64> = (0..n - 1)
        .map(|i| dist(chain.nodes[i].rest, chain.nodes[i + 1].rest))
        .collect();
    let rest_len2: Vec<f64> = (0..n.saturating_sub(2))
        .map(|i| dist(chain.nodes[i].rest, chain.nodes[i + 2].rest))
        .collect();
    for sub_idx in 0..substeps {
        state.positions[0] = animated[0];
        state.velocities[0] = target_vel[0];
        // Positions at substep entry, for the position-
        // consistent velocity update after relaxation.
        let entry_positions = state.positions.clone();
        // Substep-end sample of the frame's interpolated
        // target segment (see the module docs for why the
        // target is interpolated rather than held).
        let s = f64::from(sub_idx + 1) / f64::from(substeps);
        // Integrate free nodes under the pose-field spring,
        // gravity, and wind.
        for i in 1..n {
            let node = &chain.nodes[i];
            let omega = params.omega.sample(node.depth);
            let zeta = params.zeta.sample(node.depth);
            let target = add(
                animated_prev[i],
                scale(sub(animated[i], animated_prev[i]), s),
            );
            let p = state.positions[i];
            let mut a = [
                omega * omega * (target[0] - p[0]) + params.gravity[0],
                omega * omega * (target[1] - p[1]) + params.gravity[1],
                omega * omega * (target[2] - p[2]) + params.gravity[2],
            ];
            if let Some(w) = &params.wind {
                a = add(a, scale(w.velocity, w.influence));
            }
            let damp = 1.0 / (1.0 + zeta * omega * dt);
            let tv = target_vel[i];
            let v = &mut state.velocities[i];
            for k in 0..3 {
                v[k] += a[k] * dt;
                v[k] = tv[k] + (v[k] - tv[k]) * damp;
            }
            let v_now = *v;
            state.positions[i] = add(p, scale(v_now, dt));
        }
        // Constraint relaxation, fixed iteration count, in the
        // design §2 order.
        for _ in 0..constraint_iterations {
            state.positions[0] = animated[0];
            relax_distance(state, params, &rest_len);
            relax_bending(state, bending_app, &rest_len2);
            relax_angle_restoration(state, restoration_app, animated);
            relax_angle_limit(state, angle_limit_cos);
            // Colliders.
            for i in 1..n {
                let node_radius = chain.nodes[i].radius;
                for col in &chain.colliders {
                    collide_node(
                        &mut state.positions[i],
                        &mut state.velocities[i],
                        node_radius,
                        col,
                        params.friction,
                    );
                }
            }
            // Motion guard: no node sits further than the
            // spec'd distance from its animated pose.
            if let Some(max_d) = params.motion_max_distance {
                for i in 1..n {
                    let anchor = animated[i];
                    let p = state.positions[i];
                    let d = dist(p, anchor);
                    if d > max_d && d > 1e-12 {
                        state.positions[i] = add(anchor, scale(sub(p, anchor), max_d / d));
                    }
                }
            }
        }
        state.positions[0] = animated[0];
        // Position-consistent velocity (chain3d profile v1):
        // after relaxation, a free node's velocity is its net
        // displacement over the substep.
        for i in 1..n {
            state.velocities[i] = scale(sub(state.positions[i], entry_positions[i]), 1.0 / dt);
        }
        state.velocities[0] = target_vel[0];
    }
}

/// Distance (tether) relaxation, root→tip Gauss-Seidel: the
/// root end of a root segment is pinned, so the free end takes
/// the full correction; interior segments split it.
fn relax_distance(state: &mut Chain3dState, params: &SolverBlock, rest_len: &[f64]) {
    let n = state.positions.len();
    if params.distance_weight <= 0.0 {
        return;
    }
    for i in 0..n - 1 {
        let target = rest_len[i];
        if target <= 0.0 {
            continue;
        }
        let a = state.positions[i];
        let b = state.positions[i + 1];
        let d = dist(a, b);
        if d <= 1e-12 {
            continue;
        }
        let diff = (d - target) / d * params.distance_weight;
        if i == 0 {
            state.positions[i + 1] = sub(b, scale(sub(b, a), diff));
        } else {
            let half = diff * 0.5;
            state.positions[i] = add(a, scale(sub(b, a), half));
            state.positions[i + 1] = sub(b, scale(sub(b, a), half));
        }
    }
}

/// Bending relaxation: second-neighbour distance toward its
/// rest length, weighted — the chain family's bending form
/// (strand2d's, in 3D). The weight is the per-application
/// share of the authored per-frame total (entry point).
fn relax_bending(state: &mut Chain3dState, weight: f64, rest_len2: &[f64]) {
    let n = state.positions.len();
    if weight <= 0.0 {
        return;
    }
    for i in 0..n.saturating_sub(2) {
        let target = rest_len2[i];
        if target <= 0.0 {
            continue;
        }
        let a = state.positions[i];
        let b = state.positions[i + 2];
        let d = dist(a, b);
        if d <= 1e-12 {
            continue;
        }
        let diff = (d - target) / d * weight * 0.5;
        if i == 0 {
            state.positions[i + 2] = sub(b, scale(sub(b, a), diff));
        } else {
            state.positions[i] = add(a, scale(sub(b, a), diff));
            state.positions[i + 2] = sub(b, scale(sub(b, a), diff));
        }
    }
}

/// Angle restoration: each segment's direction is pulled
/// toward its animated segment direction by the per-depth
/// weight (normalised lerp), preserving the segment's current
/// length. Root→tip, so a restored segment re-bases the next.
/// The weights are the per-application shares of the authored
/// per-frame totals (entry point).
fn relax_angle_restoration(
    state: &mut Chain3dState,
    restoration_app: Option<&[f64]>,
    animated: &[[f64; 3]],
) {
    let Some(weights) = restoration_app else {
        return;
    };
    let n = state.positions.len();
    for i in 1..n {
        let w = weights[i];
        if w <= 0.0 {
            continue;
        }
        let base = state.positions[i - 1];
        let seg = sub(state.positions[i], base);
        let len = norm(seg);
        if len <= 1e-12 {
            continue;
        }
        let aseg = sub(animated[i], animated[i - 1]);
        let alen = norm(aseg);
        if alen <= 1e-12 {
            continue;
        }
        let d = scale(seg, 1.0 / len);
        let ad = scale(aseg, 1.0 / alen);
        let m = add(scale(d, 1.0 - w), scale(ad, w));
        let ml = norm(m);
        if ml <= 1e-12 {
            // Opposing directions at w = 0.5: the lerp has no
            // direction to take; the segment keeps its own.
            continue;
        }
        state.positions[i] = add(base, scale(m, len / ml));
    }
}

/// Angle limit: the bend angle at each interior node is
/// clamped into the spec'd [min, max] by rotating the outgoing
/// segment's direction inside the bend plane, preserving its
/// length. Expressed on cosines (module docs).
fn relax_angle_limit(state: &mut Chain3dState, angle_limit_cos: Option<(f64, f64)>) {
    let Some((cos_max, cos_min)) = angle_limit_cos else {
        return;
    };
    let n = state.positions.len();
    for i in 1..n.saturating_sub(1) {
        let base = state.positions[i];
        let s0 = sub(base, state.positions[i - 1]);
        let l0 = norm(s0);
        if l0 <= 1e-12 {
            continue;
        }
        let u = scale(s0, 1.0 / l0);
        let s1 = sub(state.positions[i + 1], base);
        let l1 = norm(s1);
        if l1 <= 1e-12 {
            continue;
        }
        let v = scale(s1, 1.0 / l1);
        let c = dot(u, v);
        let ct = if c > cos_min {
            cos_min
        } else if c < cos_max {
            cos_max
        } else {
            continue;
        };
        // The bend plane's in-plane perpendicular to u.
        let wr = sub(v, scale(u, c));
        let wl = norm(wr);
        if wl <= 1e-12 {
            // Collinear segments outside the limit (a fold
            // past straight, against a min angle): no bend
            // plane exists to rotate in; named degenerate,
            // the segment keeps its direction this iteration.
            continue;
        }
        let w = scale(wr, 1.0 / wl);
        let st = (1.0 - ct * ct).max(0.0).sqrt();
        let nv = add(scale(u, ct), scale(w, st));
        state.positions[i + 1] = add(base, scale(nv, l1));
    }
}

fn collide_node(
    pos: &mut [f64; 3],
    vel: &mut [f64; 3],
    node_radius: f64,
    col: &super::secondary::Collider,
    friction: f64,
) {
    use super::secondary::Collider;
    let (closest, radius) = match col {
        Collider::Sphere { center, radius } => (*center, *radius),
        Collider::Capsule {
            center,
            radius,
            height,
            direction,
        } => {
            // The capsule axis is a spec'd unit direction
            // (0 = x, 1 = y, 2 = z — all three are native in
            // 3D; strand2d is the profile that cannot project
            // direction 2).
            let axis = match direction {
                0 => [1.0, 0.0, 0.0],
                1 => [0.0, 1.0, 0.0],
                _ => [0.0, 0.0, 1.0],
            };
            let half = height / 2.0;
            let a = sub(*center, scale(axis, half));
            let b = add(*center, scale(axis, half));
            (closest_on_segment(*pos, a, b), *radius)
        }
        Collider::Plane { .. } => return, // refused at validation
    };
    let rr = radius + node_radius;
    let d = dist(*pos, closest);
    if d < rr {
        let push = if d > 1e-12 {
            scale(sub(*pos, closest), 1.0 / d)
        } else {
            [0.0, 1.0, 0.0]
        };
        *pos = add(closest, scale(push, rr));
        // Friction: contact bleeds velocity (profile v1 form,
        // shared with strand2d).
        for comp in vel.iter_mut() {
            *comp *= 1.0 - friction;
        }
    }
}

fn closest_on_segment(p: [f64; 3], a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    let ab = sub(b, a);
    let denom = dot(ab, ab);
    if denom <= 1e-12 {
        return a;
    }
    let mut t = dot(sub(p, a), ab) / denom;
    t = t.clamp(0.0, 1.0);
    add(a, scale(ab, t))
}

/// Evaluate one `chain3d` chain against its animated pose
/// stream. Returns the node positions after each frame.
pub fn evaluate_chain3d_chain(
    fragment: &SecondaryFragment,
    chain: &Chain,
    animated: &[Vec<[f64; 3]>],
) -> SecResult<Vec<Vec<[f64; 3]>>> {
    evaluate_chain3d_chain_cycles(fragment, chain, animated, 1)
}

/// Evaluate one `chain3d` chain over `cycles` repetitions of
/// the pose stream, honouring the spec'd loop mode: `Reset`
/// restarts every cycle from the spec'd initial state (and
/// from the stream's first frame as the velocity reference);
/// `Carry` threads the state across the boundary, with the
/// previous cycle's last frame as the velocity reference.
pub fn evaluate_chain3d_chain_cycles(
    fragment: &SecondaryFragment,
    chain: &Chain,
    animated: &[Vec<[f64; 3]>],
    cycles: u32,
) -> SecResult<Vec<Vec<[f64; 3]>>> {
    require_chain3d_profile(fragment)?;
    let params = effective_solver_params(fragment, chain)?;
    check_stream(chain, animated)?;
    if animated.is_empty() || cycles == 0 {
        return Ok(Vec::new());
    }
    let cos = angle_limit_cos(&params);
    // Blend-form constraints (bending, angle restoration)
    // apply their authored weight as a per-frame total,
    // distributed evenly over the frame's relaxation
    // applications (substeps x iterations):
    // w_app = 1 - (1 - w)^(1/applications). The corpus gate's
    // first run is the evidence for this semantics: applied
    // per application, a population-typical restoration curve
    // compounded over 32 applications per frame into a
    // near-total projection of every segment direction onto
    // the animated pose (tip deviation 0.0047 rad ptp, Q-SECO
    // activity share 0.0002 against the keyframed baseline's
    // 0.2800 — the layer annihilated by its own constraint);
    // with restoration removed the same chain read share
    // 0.8796. Frame-total weights also make a fragment's
    // meaning independent of its substep/iteration budget,
    // which is a solver convergence budget, not authoring.
    // Computed once per evaluation (setup class, like the
    // angle-limit cosines).
    let applications = f64::from(fragment.substeps) * f64::from(fragment.constraint_iterations);
    let blend_app = |w: f64| -> f64 {
        if w <= 0.0 {
            0.0
        } else if w >= 1.0 {
            1.0
        } else {
            1.0 - (1.0 - w).powf(1.0 / applications)
        }
    };
    let bending_app = blend_app(params.bending_weight);
    let restoration_app: Option<Vec<f64>> = params.angle_restoration.as_ref().map(|curve| {
        chain
            .nodes
            .iter()
            .map(|node| blend_app(curve.sample(node.depth)))
            .collect()
    });
    let frame_dt = fragment.frame_dt();
    let mut out = Vec::with_capacity(animated.len() * cycles as usize);
    let mut state = chain3d_initial(chain, &animated[0]);
    for cycle in 0..cycles {
        if cycle > 0 && chain.loop_mode == LoopMode::Reset {
            state = chain3d_initial(chain, &animated[0]);
        }
        for (fi, frame) in animated.iter().enumerate() {
            let prev: &[[f64; 3]] = if fi > 0 {
                &animated[fi - 1]
            } else if cycle > 0 && chain.loop_mode == LoopMode::Carry {
                &animated[animated.len() - 1]
            } else {
                &animated[0]
            };
            chain3d_step(
                &mut state,
                chain,
                &params,
                frame,
                prev,
                frame_dt,
                fragment.substeps,
                fragment.constraint_iterations,
                cos,
                bending_app,
                restoration_app.as_deref(),
            );
            out.push(state.positions.clone());
        }
    }
    Ok(out)
}
