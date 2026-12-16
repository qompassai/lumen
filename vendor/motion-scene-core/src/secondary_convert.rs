//! `secondary_convert` — rung R2: the registered conversions
//! `magica-v1` and `dynamicbone-v1`, deriving a chain's
//! [`SolverBlock`] from its production-form authored values.
//!
//! ## The shared core: the discrete-oscillator equivalence
//!
//! Both production systems drive a particle by the same discrete
//! per-tick form, and the estate's one *validated* statement of
//! that form is ASTRA Phase 08's synthetic single-particle model
//! (a position-Verlet chain built from the components' named
//! parameters; `spring-fit.json`, status `synthetic_hypothesis` —
//! no shipped binary was loaded or run). In its linear,
//! unsaturated regime one tick of that model is
//!
//! ```text
//! x' = (1 − e) · (x + (1 − d) · (x − x_prev))
//! ```
//!
//! where `d` is the per-tick velocity retention loss (DynamicBone
//! `damping`; MagicaCloth `damping`) and `e` is the fractional
//! pull toward the rest pose per tick (DynamicBone `elasticity`;
//! MagicaCloth `springPower` — a normalised force scale in the
//! same slot of the same recurrence). The recurrence's poles are
//! the roots of `λ² − (1−e)(2−d)·λ + (1−e)(1−d) = 0`, and the
//! continuous oscillator equivalent to those poles is the
//! conversion:
//!
//! - complex poles: with `u = (1−e)(1−d)`,
//!   `α = −fs · ½ · ln u` (decay rate), `cos θ = (1−e)(2−d) /
//!   (2·√u)`, `ω_d = fs · θ`, then `ω = √(α² + ω_d²)` and
//!   `ζ = α / ω`;
//! - real poles: the slow (dominant) pole `λ₊` sets the rate,
//!   `ω = −fs · ln λ₊`, `ζ = 1` (a pure decay has no oscillation
//!   to ratio against).
//!
//! **Evidence.** Phase 08's fit file carries, per parameter
//! group, the `(ω_n, ζ)` its fitted single-particle response
//! agrees with; its procedure check admitted all six groups
//! (`procedure_check_single_particle.admitted = true`, fit vs
//! known ≤ 0.08% relative). This equivalence reproduces those
//! known values to machine precision (relative error ≤ 2e-16,
//! re-derived at R2 build time) for every distinct group —
//! including group g5, whose particles carry `inert = 0.339`:
//! inert does not enter `(ω, ζ)`. The chain-level fits were NOT
//! admitted (L-08-1b: multi-mode chains are not single
//! oscillators), and this conversion claims nothing at chain
//! level beyond the per-depth pointwise equivalence: curves are
//! converted pointwise at the union of the two input curves'
//! key depths, and the format's piecewise-linear interpolation
//! governs between keys, exactly as it governs every other
//! curve in the schema.
//!
//! **Refusals** (all [`TG_SECM_RANGE`] unless noted): a
//! non-positive or non-finite tick rate; a restoring scale
//! `e ≤ 0` (the recurrence then has a unit pole — no restoring
//! force, no finite ω); `(1−e)(1−d) < 0` (outside the
//! equivalence's domain); a dominant real pole outside the open
//! unit disc (including `e = 1`, the snap-to-rest case whose
//! rate is infinite); a stiffness guard bound that is not
//! positive. A chain carrying **both** an authored block and a
//! solver block under one of these conversions refuses
//! ([`TG_SECM_STRUCTURE`]): the conversion derives the solver
//! block, so a stored one is either stale or a `direct`
//! fragment mislabelled. A conversion id naming the other
//! family refuses [`TG_SECM_NO_PARAMS`] — no registered
//! conversion consumes that block under this id.
//!
//! ## `magica-v1` field dispositions
//!
//! Tick rate: the fragment's `frame_rate_hz`. MagicaCloth's
//! authored scales are per-tick quantities; the conversion
//! interprets them at the fragment's declared evaluation rate.
//! The D7 population's `updateMode` is 10 on all 80 reads, but
//! no estate read decodes that mode into a rate, so no other
//! tick is claimed (a read that decodes it supersedes this rule
//! in a new conversion version). ζ is rate-invariant under the
//! equivalence; ω scales with the rate.
//!
//! - `damping` + `spring_power` curves → `omega`/`zeta` curves
//!   (the equivalence above).
//! - `gravity_scale` × 9.81 × `gravity_direction` → `gravity`
//!   (the direction is used as authored, not normalised; the
//!   scale modes in the D7 reads are {0 ×32, 1 ×9, 2 ×9, 4 ×4,
//!   5 ×26}).
//! - `distance` (compression, stretch) → `distance_weight` =
//!   max of the pair: the strand solver applies one symmetric
//!   weight, so v1 takes the greater — never weaker than either
//!   authored value. Absent → 1.0 (the tether block was read on
//!   all 80; an absent block in spec data means the constraint
//!   holds at full weight, the schema's own default shape).
//! - `bending_stiffness` → `bending_weight` = the curve's
//!   maximum, clamped to [0, 1] (constraint weights are
//!   fractions in the solver-block domain). Absent → 0.0.
//! - `spring` (limit_distance, normal_limit_ratio, noise) →
//!   **not converted** (validation warns): no estate read
//!   establishes the spring constraint's limit semantics, and
//!   the schema's own motion-guard field is the separate
//!   `motion_max_distance` (seeded from the motionConstraint
//!   block — `useMaxDistance` is false on all 80 reads, so the
//!   population converts with no guard). Inventing a guard
//!   from the spring limit would put an unmeasured constraint
//!   at the centre of every converted strand.
//! - `wind` → **not converted**: the D7 census found no wind
//!   source in the read scenes (MagicaWindZone NOT FOUND), so
//!   the authored wind block modulates a force the read data
//!   does not establish; converting it would fabricate a
//!   magnitude. Validation warns when the block is present with
//!   influence > 0. Scenes that establish a wind author it
//!   under `direct`.
//! - `angle_restoration` → **converted by identity** (since
//!   rung R3, which built the `chain3d` angle constraints):
//!   the authored stiffness curve becomes the solver block's
//!   restoration weight curve unchanged. The D7 reads
//!   establish the field's form — `useAngleRestoration` with a
//!   per-depth stiffness curve whose values are weights in
//!   [0, 1] (sample: 1 → 0.0973…; the population's curves are
//!   in the R2 evidence JSON) — and the chain3d constraint
//!   consumes exactly a per-depth weight in [0, 1], so the
//!   identity is a unit-preserving carry, not an invented
//!   mapping. A curve leaving [0, 1] refuses
//!   ([`TG_SECM_RANGE`]): a weight outside the interval is
//!   outside the read form. Under the strand2d/osc1d profiles
//!   the converted field is carried but not applied (those
//!   profiles have no angle constraint).
//! - `angle_limit` → **not converted** (validation warns):
//!   the D7 read carries a single `limitAngle` value in
//!   degrees ({15, 45, 60, 75, 80} over the population, use
//!   on 49 of 80) whose referent — bend angle at a node,
//!   deviation from the animated direction, or another angle
//!   — no estate read establishes, and one value does not
//!   determine the schema's `(min_rad, max_rad)` pair. This
//!   is the spring-limit discipline applied to the angle
//!   field: unestablished semantics do not convert. The
//!   chain3d solver implements the pair (estate-defined: the
//!   bend angle at each interior node), authored outright
//!   under `direct`.
//! - `friction` = 0.0: the authored schema carries no friction
//!   field (the D7 sample's friction 0.05 lives in a constraint
//!   block the schema does not carry).
//! - `radius` and `update_mode` do not enter the conversion:
//!   radius is already per-node spec data, and `update_mode`
//!   is not decoded by any estate read (Phase 08's own note is
//!   the precedent: "update mode does not enter a fixed 60 Hz
//!   synthetic step; recorded only").
//!
//! Population check (D7, 80 reads, joint pairs re-read at R2
//! build time): the six occurring (damping, springPower) pairs
//! convert at 60 Hz to ω ∈ [6.09, 16.31] rad/s and ζ ∈
//! [0.302, 1.0] — the (0.3, 0.03) pair is genuinely overdamped
//! under the equivalence. No per-object Magica *behaviour* was
//! ever measured in the estate, so magica-v1's error against
//! held behaviour is bounded by the R2 population gate's
//! behavioural envelope (record), not by a fit.
//!
//! ## `dynamicbone-v1` field dispositions
//!
//! Tick rate: the component's own `update_rate_hz` (60 Hz on
//! all 91 Phase 03 census rows) — the discrete model is
//! per-tick at the component's rate, and the resulting
//! continuous `(ω, ζ)` are the rate-independent equivalents the
//! estate solvers integrate at the fragment's frame rate.
//!
//! - `damping` + `elasticity` curves → `omega`/`zeta` curves
//!   (the equivalence above; Phase 08's groups are this
//!   family's population).
//! - `stiffness` curve → the motion guard: Phase 08's model
//!   clamps each particle's offset from its rest target to
//!   `rest_len · (1 − stiffness) · 2`; the estate guard is an
//!   outer bound measured from the animated pose, so the
//!   conversion takes the tightest per-node bound,
//!   `min over free nodes i of 2 · (1 − stiffness(depth_i)) ·
//!   |rest_i − rest_{i−1}|`. A single-node chain has no segment
//!   and gets no guard.
//! - `gravity` = [0, 0, 0], `wind` = none, `friction` = 0.0:
//!   Phase 08's fitted model carries gravity, force, end bone
//!   and colliders as zero or absent, and `m_Friction = 0` in
//!   all six groups.
//! - `distance_weight` = 1.0: the fitted model's constraint set
//!   includes the exact length hold (`fixed_length`).
//! - `bending_weight` = 0.0: no bending term exists in the
//!   fitted model's constraint set (elasticity-to-rest,
//!   stiffness clamp, fixed length).
//! - `inert` → **not converted** (validation warns when
//!   non-zero): the g5 evidence above. Root coupling in the
//!   estate solvers is structural (the root is pinned to the
//!   driver), not a converted parameter.
//! - `radius` is already per-node spec data.
//!
//! ## Determinism
//!
//! Conversion runs at solve time, never in the integration
//! path, and is a pure function of the fragment: twin
//! evaluation of a converted fragment is byte-identical
//! whenever twin evaluation of a `direct` fragment is (the R2
//! battery proves both). The conversion uses `ln`/`acos`,
//! which the solvers' integration path forbids itself; the
//! determinism claim is the crate's standing one — same-build
//! twin-evaluation byte-identity, not cross-architecture
//! bit-identity.

use super::secondary::{
    AuthoredBlock, Chain, ConversionResolution, DepthCurve, DynamicBoneAuthored, MagicaAuthored,
    SecError, SecResult, SecondaryFragment, SolverBlock, TG_SECM_CONVERSION_UNAVAILABLE,
    TG_SECM_CONVERSION_UNKNOWN, TG_SECM_NO_PARAMS, TG_SECM_RANGE, TG_SECM_STRUCTURE,
    resolve_conversion,
};

fn fail<T>(code: &'static str, message: impl Into<String>) -> SecResult<T> {
    Err(SecError::new(code, message))
}

/// Standard gravity (m/s²) the `magica-v1` gravity scale
/// multiplies. Named here because the conversion is the only
/// place the scale becomes an acceleration.
const STANDARD_GRAVITY: f64 = 9.81;

/// Derive the solver block for `chain` under the fragment's
/// named conversion.
///
/// Returns `Ok(None)` when the named conversion has nothing to
/// derive for this chain (`direct`, or no authored block of the
/// conversion's family): the caller then uses the chain's
/// stored solver block. Refusals follow the module docs.
pub fn convert_chain(
    fragment: &SecondaryFragment,
    chain: &Chain,
) -> SecResult<Option<SolverBlock>> {
    let Some(id) = fragment.conversion.as_deref() else {
        return Ok(None);
    };
    match resolve_conversion(id) {
        ConversionResolution::Direct => Ok(None),
        ConversionResolution::MagicaV1 => match &chain.authored {
            Some(AuthoredBlock::Magica(m)) => {
                refuse_stored_solver(chain, id)?;
                Ok(Some(convert_magica(fragment, chain, m)?))
            }
            Some(AuthoredBlock::DynamicBone(_)) => fail(
                TG_SECM_NO_PARAMS,
                format!(
                    "chain {:?}: conversion {id:?} consumes a MagicaCloth authored block; this chain carries a DynamicBone block",
                    chain.name
                ),
            ),
            None => Ok(None),
        },
        ConversionResolution::DynamicBoneV1 => match &chain.authored {
            Some(AuthoredBlock::DynamicBone(d)) => {
                refuse_stored_solver(chain, id)?;
                Ok(Some(convert_dynamicbone(chain, d)?))
            }
            Some(AuthoredBlock::Magica(_)) => fail(
                TG_SECM_NO_PARAMS,
                format!(
                    "chain {:?}: conversion {id:?} consumes a DynamicBone authored block; this chain carries a MagicaCloth block",
                    chain.name
                ),
            ),
            None => Ok(None),
        },
        ConversionResolution::KnownUnavailable => fail(
            TG_SECM_CONVERSION_UNAVAILABLE,
            format!(
                "chain {:?}: conversion {id:?} is named but not registered in this build",
                chain.name
            ),
        ),
        ConversionResolution::Unknown => fail(
            TG_SECM_CONVERSION_UNKNOWN,
            format!("conversion {id:?} is not a conversion this spec revision knows"),
        ),
    }
}

/// Under a deriving conversion a stored solver block is either
/// stale output or a `direct` fragment mislabelled; refuse it
/// rather than silently preferring one layer over the other.
fn refuse_stored_solver(chain: &Chain, id: &str) -> SecResult<()> {
    if chain.solver.is_some() {
        return fail(
            TG_SECM_STRUCTURE,
            format!(
                "chain {:?}: carries both a solver block and authored values under conversion {id:?}; the conversion derives the solver block — remove the stored block, or name `direct` to keep it",
                chain.name
            ),
        );
    }
    Ok(())
}

/// The discrete-oscillator equivalence for one depth sample:
/// per-tick retention loss `damping` and restoring scale `pull`
/// at tick rate `fs` → continuous `(ω, ζ)`. Module docs carry
/// the derivation and its evidence.
fn oscillator_equivalence(
    chain_name: &str,
    depth: f64,
    damping: f64,
    pull: f64,
    fs: f64,
) -> SecResult<(f64, f64)> {
    if !fs.is_finite() || fs <= 0.0 {
        return fail(
            TG_SECM_RANGE,
            format!(
                "chain {chain_name:?}: conversion tick rate {fs} Hz is not a positive finite rate"
            ),
        );
    }
    if !damping.is_finite() || !pull.is_finite() {
        return fail(
            TG_SECM_RANGE,
            format!(
                "chain {chain_name:?}: non-finite authored value at depth {depth} (damping {damping}, restoring scale {pull})"
            ),
        );
    }
    if pull <= 0.0 {
        return fail(
            TG_SECM_RANGE,
            format!(
                "chain {chain_name:?}: restoring scale {pull} at depth {depth} is not positive; the discrete equivalence has a unit pole there — no restoring force, no finite ω"
            ),
        );
    }
    let a = (1.0 - pull) * (1.0 - damping);
    if a < 0.0 {
        return fail(
            TG_SECM_RANGE,
            format!(
                "chain {chain_name:?}: (damping {damping}, restoring scale {pull}) at depth {depth} is outside the equivalence's domain"
            ),
        );
    }
    let trace = (1.0 - pull) * (2.0 - damping);
    let disc = trace * trace - 4.0 * a;
    let (omega, zeta) = if disc < 0.0 {
        // Complex pole pair; |λ|² = a > 0 in this branch.
        let modulus = a.sqrt();
        let alpha = -fs * modulus.ln();
        let cos_theta = (trace / (2.0 * modulus)).clamp(-1.0, 1.0);
        let omega_d = fs * cos_theta.acos();
        let omega = alpha.hypot(omega_d);
        (omega, alpha / omega)
    } else {
        // Real poles: the dominant (slow) pole sets the rate;
        // the response is a pure decay, ζ = 1.
        let lambda = (trace + disc.sqrt()) / 2.0;
        if !(lambda > 0.0 && lambda < 1.0) {
            return fail(
                TG_SECM_RANGE,
                format!(
                    "chain {chain_name:?}: dominant pole {lambda} at depth {depth} is not inside the open unit disc (damping {damping}, restoring scale {pull}); no finite ω"
                ),
            );
        }
        (-fs * lambda.ln(), 1.0)
    };
    if !omega.is_finite() || omega <= 0.0 || !zeta.is_finite() || zeta < 0.0 {
        return fail(
            TG_SECM_RANGE,
            format!(
                "chain {chain_name:?}: equivalence at depth {depth} produced (ω {omega}, ζ {zeta}) from (damping {damping}, restoring scale {pull})"
            ),
        );
    }
    Ok((omega, zeta))
}

/// Convert a (damping, restoring-scale) curve pair pointwise at
/// the union of both curves' key depths. Two constants convert
/// to constants. Between keys the format's piecewise-linear
/// interpolation governs, as for every curve in the schema.
fn convert_curves(
    chain_name: &str,
    damping: &DepthCurve,
    pull: &DepthCurve,
    fs: f64,
) -> SecResult<(DepthCurve, DepthCurve)> {
    let mut depths: Vec<f64> = Vec::new();
    if let DepthCurve::Keys(keys) = damping {
        depths.extend(keys.iter().map(|k| k.0));
    }
    if let DepthCurve::Keys(keys) = pull {
        depths.extend(keys.iter().map(|k| k.0));
    }
    if depths.is_empty() {
        let (omega, zeta) =
            oscillator_equivalence(chain_name, 0.0, damping.sample(0.0), pull.sample(0.0), fs)?;
        return Ok((DepthCurve::Constant(omega), DepthCurve::Constant(zeta)));
    }
    depths.sort_by(|x, y| x.total_cmp(y));
    depths.dedup_by(|x, y| *x == *y);
    let mut omegas: Vec<(f64, f64)> = Vec::with_capacity(depths.len());
    let mut zetas: Vec<(f64, f64)> = Vec::with_capacity(depths.len());
    for depth in depths {
        let (omega, zeta) = oscillator_equivalence(
            chain_name,
            depth,
            damping.sample(depth),
            pull.sample(depth),
            fs,
        )?;
        omegas.push((depth, omega));
        zetas.push((depth, zeta));
    }
    Ok((DepthCurve::Keys(omegas), DepthCurve::Keys(zetas)))
}

fn convert_magica(
    fragment: &SecondaryFragment,
    chain: &Chain,
    m: &MagicaAuthored,
) -> SecResult<SolverBlock> {
    let (omega, zeta) = convert_curves(
        &chain.name,
        &m.damping,
        &m.spring_power,
        fragment.frame_rate_hz,
    )?;
    let g = m.gravity_scale * STANDARD_GRAVITY;
    let gravity = [
        m.gravity_direction[0] * g,
        m.gravity_direction[1] * g,
        m.gravity_direction[2] * g,
    ];
    let distance_weight = m.distance.map(|(c, s)| c.max(s)).unwrap_or(1.0);
    let bending_weight = m
        .bending_stiffness
        .as_ref()
        .map(|c| c.extrema().1.clamp(0.0, 1.0))
        .unwrap_or(0.0);
    // Angle restoration converts by identity (module docs);
    // the weight curve must stay inside the read form's
    // [0, 1] interval.
    let angle_restoration = match &m.angle_restoration {
        None => None,
        Some(c) => {
            let (lo, hi) = c.extrema();
            if lo < 0.0 || hi > 1.0 {
                return fail(
                    TG_SECM_RANGE,
                    format!(
                        "chain {:?}: magica angle_restoration range [{lo}, {hi}] outside [0, 1]; the read form is a stiffness weight curve in that interval",
                        chain.name
                    ),
                );
            }
            Some(c.clone())
        }
    };
    Ok(SolverBlock {
        omega,
        zeta,
        gravity,
        wind: None,
        distance_weight,
        bending_weight,
        friction: 0.0,
        motion_max_distance: m.motion_max_distance,
        angle_restoration,
        // Not converted (module docs): the read's single
        // degree value does not determine the pair.
        angle_limit: None,
    })
}

fn convert_dynamicbone(chain: &Chain, d: &DynamicBoneAuthored) -> SecResult<SolverBlock> {
    let (omega, zeta) = convert_curves(&chain.name, &d.damping, &d.elasticity, d.update_rate_hz)?;
    let motion_max_distance = stiffness_guard(chain, &d.stiffness)?;
    Ok(SolverBlock {
        omega,
        zeta,
        gravity: [0.0, 0.0, 0.0],
        wind: None,
        distance_weight: 1.0,
        bending_weight: 0.0,
        friction: 0.0,
        motion_max_distance,
        // The DynamicBone family carries no angle fields, and
        // Phase 08's fitted model has no angle constraint.
        angle_restoration: None,
        angle_limit: None,
    })
}

/// The `dynamicbone-v1` motion guard from the stiffness curve:
/// the tightest per-node clamp bound over the chain's free
/// nodes (module docs). `None` for a chain with no segment.
fn stiffness_guard(chain: &Chain, stiffness: &DepthCurve) -> SecResult<Option<f64>> {
    if chain.nodes.len() < 2 {
        return Ok(None);
    }
    let mut guard = f64::INFINITY;
    for i in 1..chain.nodes.len() {
        let a = chain.nodes[i - 1].rest;
        let b = chain.nodes[i].rest;
        let seg = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt();
        let s = stiffness.sample(chain.nodes[i].depth);
        let bound = 2.0 * (1.0 - s) * seg;
        if !bound.is_finite() || bound <= 0.0 {
            return fail(
                TG_SECM_RANGE,
                format!(
                    "chain {:?}: stiffness {s} at node {:?} leaves no positive motion bound (segment length {seg})",
                    chain.name, chain.nodes[i].name
                ),
            );
        }
        guard = guard.min(bound);
    }
    Ok(Some(guard))
}
