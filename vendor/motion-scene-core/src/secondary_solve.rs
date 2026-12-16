//! `secondary_solve` — the rung R1 solvers for the authored
//! secondary-motion layer: `osc1d` and `strand2d`, as pure
//! functions of (fragment, driver stream).
//!
//! ## Determinism contract (design §1.2)
//!
//! - Fixed-step semi-implicit (symplectic) Euler integration;
//!   substep count and solver profile id+version are fields of
//!   the fragment, so changing either is a spec change.
//! - f64 throughout; canonical node ordering (spec order, never
//!   hash-map iteration); constraint iteration count is the
//!   fragment's bounded field, never a convergence loop.
//! - No wall clock, no RNG, no platform transcendental functions
//!   in the integration path (only `+ − × ÷` and `sqrt`, which is
//!   IEEE correctly-rounded).
//! - Initial conditions and loop behaviour are spec data
//!   (`initial_state`, `loop`), threaded explicitly through the
//!   state types below — a looping clip's second cycle is as
//!   determined as its first.
//!
//! Cross-architecture bit-identity is **not** claimed; the claim
//! is same-build twin-evaluation byte-identity, proven per gate.
//!
//! ## Profile scopes (design §6, the prototype's finding)
//!
//! - `osc1d` is a per-channel oscillator tracking the channel's
//!   own authored curve. The measured prototype showed this is a
//!   low-pass for self-referential channels: it produces lag and
//!   smoothness, and it *removes* activity. It is scoped to
//!   channels whose intent is exactly that lagged, smoothed
//!   response — it is **not** the hair/cloth mechanism.
//! - `strand2d` is driver-coupled: nodes integrate from the
//!   driver (root) position stream plus gravity/wind, with the
//!   rest shape from the spec. Its energy comes from the driver,
//!   not from the strand's own curve. The full `chain3d` profile
//!   (rung R3) lives in [`super::secondary_chain3d`] — driven by
//!   the whole animated pose field, not a root stream — and a
//!   chain3d fragment handed to these solvers still refuses
//!   ([`TG_SECM_PROFILE_UNIMPLEMENTED`]).
//!
//! ## Relationship to prior art
//!
//! - `torogao-creator`'s strand-physics schema (branch
//!   `pax/l2d-strand-physics-20261215`) is a *compiler* to INP
//!   SimplePhysics; it carries no particle solver. Its authored
//!   period/damping scales are production-form values of exactly
//!   the kind the fragment's `authored` layer holds; this solver
//!   neither consumes nor replaces that compiler (see the lane
//!   record for the per-mechanism reconciliation).
//! - `torogao-springs` is the runtime evaluator for *derived*
//!   softbody payloads (gate-5b artefacts). This module is the
//!   spec-side mechanism: authored fragments in the shared motion
//!   core. Different input form, different layer; neither
//!   supersedes the other.

use std::borrow::Cow;

use super::secondary::{
    Chain, ConversionResolution, InitialState, LoopMode, PROFILE_OSC1D, PROFILE_STRAND2D, SecError,
    SecResult, SecondaryFragment, SolverBlock, TG_SECM_CONVERSION_REQUIRED,
    TG_SECM_CONVERSION_UNAVAILABLE, TG_SECM_CONVERSION_UNKNOWN, TG_SECM_NO_PARAMS,
    TG_SECM_PROFILE_UNIMPLEMENTED,
};

/// Resolve the solver parameters a chain evaluates with,
/// enforcing the mapping rule (design §3):
///
/// - authored values + no named conversion → refuse
///   ([`TG_SECM_CONVERSION_REQUIRED`]);
/// - authored values + a registered conversion (`magica-v1`,
///   `dynamicbone-v1`) → the conversion derives the block
///   ([`super::secondary_convert`]); the derived block is owned,
///   hence the `Cow`;
/// - authored values + a known-but-unregistered conversion →
///   refuse ([`TG_SECM_CONVERSION_UNAVAILABLE`]) — a mapping is
///   never invented here (no current id resolves there);
/// - a solver block under `direct` (or with no authored block)
///   → the solver block drives;
/// - neither block → refuse ([`TG_SECM_NO_PARAMS`]).
pub fn effective_solver_params<'a>(
    fragment: &SecondaryFragment,
    chain: &'a Chain,
) -> SecResult<Cow<'a, SolverBlock>> {
    if chain.authored.is_some() {
        match fragment.conversion.as_deref() {
            None => {
                return Err(SecError::new(
                    TG_SECM_CONVERSION_REQUIRED,
                    format!(
                        "chain {:?} carries authored values but the fragment names no conversion",
                        chain.name
                    ),
                ));
            }
            Some(id) => match super::secondary::resolve_conversion(id) {
                ConversionResolution::Direct => {}
                ConversionResolution::MagicaV1 | ConversionResolution::DynamicBoneV1 => {
                    if let Some(block) = super::secondary_convert::convert_chain(fragment, chain)? {
                        return Ok(Cow::Owned(block));
                    }
                }
                ConversionResolution::KnownUnavailable => {
                    return Err(SecError::new(
                        TG_SECM_CONVERSION_UNAVAILABLE,
                        format!(
                            "chain {:?}: conversion {id:?} is named but not registered in this build",
                            chain.name
                        ),
                    ));
                }
                ConversionResolution::Unknown => {
                    return Err(SecError::new(
                        TG_SECM_CONVERSION_UNKNOWN,
                        format!("conversion {id:?} is not a conversion this spec revision knows"),
                    ));
                }
            },
        }
    }
    chain.solver.as_ref().map(Cow::Borrowed).ok_or_else(|| {
        SecError::new(
            TG_SECM_NO_PARAMS,
            format!(
                "chain {:?} carries no solver block and no convertible authored block",
                chain.name
            ),
        )
    })
}

fn require_profile(fragment: &SecondaryFragment, want: &str) -> SecResult<()> {
    if fragment.solver_profile.id == want {
        return Ok(());
    }
    if fragment.solver_profile.id == super::secondary::PROFILE_CHAIN3D {
        return Err(SecError::new(
            TG_SECM_PROFILE_UNIMPLEMENTED,
            "the chain3d profile is evaluated by secondary_chain3d::evaluate_chain3d_chain, not by the osc1d/strand2d solvers",
        ));
    }
    Err(SecError::new(
        TG_SECM_PROFILE_UNIMPLEMENTED,
        format!(
            "fragment profile {:?} cannot be evaluated by the {want} solver",
            fragment.solver_profile.id
        ),
    ))
}

// ----------------------------------------------------------------
// osc1d — per-channel oscillator (prototype semantics, design §6)
// ----------------------------------------------------------------

/// Oscillator state for one channel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Osc1dState {
    pub value: f64,
    pub velocity: f64,
}

/// The integration parameters of one `osc1d` evaluation: frame
/// step, ω (rad/s), ζ, and the substep count. All four are spec
/// data (fragment fields + the chain's solver block), bundled so
/// a call site cannot silently mix two fragments' values.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Osc1dParams {
    pub frame_dt: f64,
    pub omega: f64,
    pub zeta: f64,
    pub substeps: u32,
}

/// Advance one frame: the target is held constant across the
/// frame's substeps (the prototype's `np.repeat` semantics).
/// Semi-implicit Euler: velocity updates first, then position
/// integrates the new velocity.
pub fn osc1d_step(state: Osc1dState, target: f64, params: &Osc1dParams) -> Osc1dState {
    let dt = params.frame_dt / f64::from(params.substeps);
    let (omega, zeta) = (params.omega, params.zeta);
    let mut y = state.value;
    let mut yv = state.velocity;
    for _ in 0..params.substeps {
        yv += (omega * omega * (target - y) - 2.0 * zeta * omega * yv) * dt;
        y += yv * dt;
    }
    Osc1dState {
        value: y,
        velocity: yv,
    }
}

/// Track a target series from an explicit initial state.
pub fn osc1d_track(targets: &[f64], params: &Osc1dParams, initial: Osc1dState) -> Vec<f64> {
    let mut state = initial;
    let mut out = Vec::with_capacity(targets.len());
    for &t in targets {
        state = osc1d_step(state, t, params);
        out.push(state.value);
    }
    out
}

/// Track a target series for `cycles` loop iterations, honouring
/// the spec'd loop mode: `Reset` restarts every cycle from
/// `initial`; `Carry` threads the state across the boundary.
pub fn osc1d_track_cycles(
    targets: &[f64],
    cycles: u32,
    params: &Osc1dParams,
    initial: Osc1dState,
    loop_mode: LoopMode,
) -> Vec<f64> {
    let mut out = Vec::with_capacity(targets.len() * cycles as usize);
    let mut state = initial;
    for _ in 0..cycles {
        if loop_mode == LoopMode::Reset {
            state = initial;
        }
        for &t in targets {
            state = osc1d_step(state, t, params);
            out.push(state.value);
        }
    }
    out
}

/// Evaluate one `osc1d` chain against its channel's target
/// series. ω/ζ are sampled from the chain's solver block at the
/// single node's depth; the initial state comes from the spec
/// (`Rest` = first target, zero velocity).
pub fn evaluate_osc1d_chain(
    fragment: &SecondaryFragment,
    chain: &Chain,
    targets: &[f64],
) -> SecResult<Vec<f64>> {
    require_profile(fragment, PROFILE_OSC1D)?;
    let params = effective_solver_params(fragment, chain)?;
    if targets.is_empty() {
        return Ok(Vec::new());
    }
    let depth = chain.nodes[0].depth;
    let omega = params.omega.sample(depth);
    let zeta = params.zeta.sample(depth);
    let initial = match &chain.initial_state {
        InitialState::Rest => Osc1dState {
            value: targets[0],
            velocity: 0.0,
        },
        InitialState::Explicit {
            positions,
            velocities,
        } => Osc1dState {
            value: positions[0][0],
            velocity: velocities[0][0],
        },
    };
    Ok(osc1d_track(
        targets,
        &Osc1dParams {
            frame_dt: fragment.frame_dt(),
            omega,
            zeta,
            substeps: fragment.substeps,
        },
        initial,
    ))
}

// ----------------------------------------------------------------
// strand2d — driver-coupled strand particles (design §2 subset:
// distance + bending + gravity + wind + colliders + motion guard)
// ----------------------------------------------------------------

/// Strand particle state: absolute positions and velocities in
/// strand space (x/y of the spec's rest vectors).
#[derive(Debug, Clone, PartialEq)]
pub struct Strand2dState {
    pub positions: Vec<[f64; 2]>,
    pub velocities: Vec<[f64; 2]>,
}

fn rest2(node: &super::secondary::ChainNode) -> [f64; 2] {
    [node.rest[0], node.rest[1]]
}

fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    (dx * dx + dy * dy).sqrt()
}

/// The strand's initial state under the spec: `Rest` places the
/// nodes at the animated pose of the first root position with
/// zero velocity; `Explicit` takes the spec'd positions and
/// velocities (x/y components).
pub fn strand2d_initial(chain: &Chain, root0: [f64; 2]) -> Strand2dState {
    match &chain.initial_state {
        InitialState::Rest => Strand2dState {
            positions: chain
                .nodes
                .iter()
                .map(|n| {
                    let r = rest2(n);
                    [root0[0] + r[0], root0[1] + r[1]]
                })
                .collect(),
            velocities: vec![[0.0, 0.0]; chain.nodes.len()],
        },
        InitialState::Explicit {
            positions,
            velocities,
        } => Strand2dState {
            positions: positions.iter().map(|p| [p[0], p[1]]).collect(),
            velocities: velocities.iter().map(|p| [p[0], p[1]]).collect(),
        },
    }
}

/// Advance the strand one frame. `root` is the driver's position
/// this frame and `root_prev` last frame's (the root's velocity
/// is derived from the two, per frame, never from a wall clock).
/// The root node is pinned to `root`; free nodes integrate under
/// gravity + wind with per-depth velocity damping
/// `v *= 1 / (1 + ζ·ω·dt)` (the strand2d profile v1 damping form:
/// rational, no transcendentals), then the bounded constraint
/// relaxation runs: distance, bending, colliders, motion guard.
/// After relaxation, each free node's velocity is re-derived
/// from its net displacement over the substep
/// (position-consistent velocity), so projections feed back
/// into velocity and a held strand settles rather than jitters.
#[allow(clippy::too_many_arguments)]
pub fn strand2d_step(
    state: &mut Strand2dState,
    chain: &Chain,
    params: &SolverBlock,
    root: [f64; 2],
    root_prev: [f64; 2],
    frame_dt: f64,
    substeps: u32,
    constraint_iterations: u32,
) {
    let n = chain.nodes.len();
    let dt = frame_dt / f64::from(substeps);
    let root_vel = [
        (root[0] - root_prev[0]) / frame_dt,
        (root[1] - root_prev[1]) / frame_dt,
    ];
    // Rest lengths from the spec's rest shape (canonical order).
    let rest_len: Vec<f64> = (0..n - 1)
        .map(|i| dist(rest2(&chain.nodes[i]), rest2(&chain.nodes[i + 1])))
        .collect();
    let rest_len2: Vec<f64> = (0..n.saturating_sub(2))
        .map(|i| dist(rest2(&chain.nodes[i]), rest2(&chain.nodes[i + 2])))
        .collect();
    for _ in 0..substeps {
        // Pin the root.
        state.positions[0] = root;
        state.velocities[0] = root_vel;
        // Positions at substep entry, for the position-consistent
        // velocity update after constraint relaxation.
        let entry_positions = state.positions.clone();
        // Integrate free nodes.
        for i in 1..n {
            let node = &chain.nodes[i];
            let omega = params.omega.sample(node.depth);
            let zeta = params.zeta.sample(node.depth);
            let mut ax = params.gravity[0];
            let mut ay = params.gravity[1];
            if let Some(w) = &params.wind {
                ax += w.velocity[0] * w.influence;
                ay += w.velocity[1] * w.influence;
            }
            let damp = 1.0 / (1.0 + zeta * omega * dt);
            let v = &mut state.velocities[i];
            v[0] = (v[0] + ax * dt) * damp;
            v[1] = (v[1] + ay * dt) * damp;
            let p = &mut state.positions[i];
            p[0] += v[0] * dt;
            p[1] += v[1] * dt;
        }
        // Constraint relaxation, fixed iteration count.
        for _ in 0..constraint_iterations {
            state.positions[0] = root;
            // Distance (tether) constraints.
            for i in 0..n - 1 {
                let target = rest_len[i];
                if target <= 0.0 || params.distance_weight <= 0.0 {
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
                    // Root pinned: the free end takes the full correction.
                    state.positions[i + 1] =
                        [b[0] - (b[0] - a[0]) * diff, b[1] - (b[1] - a[1]) * diff];
                } else {
                    let half = diff * 0.5;
                    state.positions[i] = [a[0] + (b[0] - a[0]) * half, a[1] + (b[1] - a[1]) * half];
                    state.positions[i + 1] =
                        [b[0] - (b[0] - a[0]) * half, b[1] - (b[1] - a[1]) * half];
                }
            }
            // Bending: second-neighbour distance toward its rest
            // length, weighted — the strand profile's bending form.
            if params.bending_weight > 0.0 {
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
                    let diff = (d - target) / d * params.bending_weight * 0.5;
                    if i == 0 {
                        state.positions[i + 2] =
                            [b[0] - (b[0] - a[0]) * diff, b[1] - (b[1] - a[1]) * diff];
                    } else {
                        state.positions[i] =
                            [a[0] + (b[0] - a[0]) * diff, a[1] + (b[1] - a[1]) * diff];
                        state.positions[i + 2] =
                            [b[0] - (b[0] - a[0]) * diff, b[1] - (b[1] - a[1]) * diff];
                    }
                }
            }
            // Colliders (2D projections of the spec'd shapes).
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
            // Motion guard: no node sits further than the spec'd
            // distance from its animated pose.
            if let Some(max_d) = params.motion_max_distance {
                for i in 1..n {
                    let r = rest2(&chain.nodes[i]);
                    let anchor = [root[0] + r[0], root[1] + r[1]];
                    let p = state.positions[i];
                    let d = dist(p, anchor);
                    if d > max_d && d > 1e-12 {
                        let s = max_d / d;
                        state.positions[i] = [
                            anchor[0] + (p[0] - anchor[0]) * s,
                            anchor[1] + (p[1] - anchor[1]) * s,
                        ];
                    }
                }
            }
        }
        state.positions[0] = root;
        // Position-consistent velocity (strand2d profile v1):
        // after relaxation, a free node's velocity is its net
        // displacement over the substep. Constraint projections
        // therefore feed back into velocity instead of leaving a
        // phantom velocity the positions never took — a held
        // strand settles instead of jittering around its rest
        // lengths.
        for i in 1..n {
            state.velocities[i] = [
                (state.positions[i][0] - entry_positions[i][0]) / dt,
                (state.positions[i][1] - entry_positions[i][1]) / dt,
            ];
        }
    }
}

fn collide_node(
    pos: &mut [f64; 2],
    vel: &mut [f64; 2],
    node_radius: f64,
    col: &super::secondary::Collider,
    friction: f64,
) {
    use super::secondary::Collider;
    let (closest, radius) = match col {
        Collider::Sphere { center, radius } => ([center[0], center[1]], *radius),
        Collider::Capsule {
            center,
            radius,
            height,
            direction,
        } => {
            // 2D projection: the capsule axis lies along x
            // (direction 0) or y (direction 1). Direction 2 (z)
            // has no strand-plane projection; validation keeps
            // such colliders for chain3d, and strand2d treats the
            // capsule as its centre sphere of the same radius —
            // no: silently weakening a collider is a hidden
            // behaviour. The solve entry refuses direction-2
            // capsules for strand2d before stepping (see
            // evaluate_strand2d_chain); reaching here with one is
            // a programming error, handled by treating the axis
            // as zero-length (centre sphere) ONLY because the
            // entry point already refused. This branch is
            // unreachable through the public entry.
            let axis = match direction {
                0 => [1.0, 0.0],
                1 => [0.0, 1.0],
                _ => [0.0, 0.0],
            };
            let c = [center[0], center[1]];
            let half = height / 2.0;
            let a = [c[0] - axis[0] * half, c[1] - axis[1] * half];
            let b = [c[0] + axis[0] * half, c[1] + axis[1] * half];
            (closest_on_segment(*pos, a, b), *radius)
        }
        Collider::Plane { .. } => return, // refused at validation
    };
    let rr = radius + node_radius;
    let d = dist(*pos, closest);
    if d < rr {
        let push = if d > 1e-12 {
            [(pos[0] - closest[0]) / d, (pos[1] - closest[1]) / d]
        } else {
            [0.0, 1.0]
        };
        pos[0] = closest[0] + push[0] * rr;
        pos[1] = closest[1] + push[1] * rr;
        // Friction: contact bleeds velocity (profile v1 form).
        vel[0] *= 1.0 - friction;
        vel[1] *= 1.0 - friction;
    }
}

fn closest_on_segment(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let denom = ab[0] * ab[0] + ab[1] * ab[1];
    if denom <= 1e-12 {
        return a;
    }
    let mut t = ((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / denom;
    t = t.clamp(0.0, 1.0);
    [a[0] + ab[0] * t, a[1] + ab[1] * t]
}

/// Evaluate one `strand2d` chain against its driver's position
/// stream. Returns the node positions after each frame.
pub fn evaluate_strand2d_chain(
    fragment: &SecondaryFragment,
    chain: &Chain,
    root_positions: &[[f64; 2]],
) -> SecResult<Vec<Vec<[f64; 2]>>> {
    require_profile(fragment, PROFILE_STRAND2D)?;
    let params = effective_solver_params(fragment, chain)?;
    // A capsule whose axis is z has no strand-plane projection;
    // refuse rather than weaken it silently.
    for col in &chain.colliders {
        if let super::secondary::Collider::Capsule { direction, .. } = col
            && *direction == 2
        {
            return Err(SecError::new(
                super::secondary::TG_SECM_MALFORMED,
                format!(
                    "chain {:?}: capsule direction 2 (z) has no strand2d projection",
                    chain.name
                ),
            ));
        }
    }
    if root_positions.is_empty() {
        return Ok(Vec::new());
    }
    let mut state = strand2d_initial(chain, root_positions[0]);
    let mut out = Vec::with_capacity(root_positions.len());
    let mut prev_root = root_positions[0];
    for &root in root_positions {
        strand2d_step(
            &mut state,
            chain,
            &params,
            root,
            prev_root,
            fragment.frame_dt(),
            fragment.substeps,
            fragment.constraint_iterations,
        );
        prev_root = root;
        out.push(state.positions.clone());
    }
    Ok(out)
}
