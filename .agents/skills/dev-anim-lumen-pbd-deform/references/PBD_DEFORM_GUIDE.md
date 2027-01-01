# Lumen PBD Deform — generated-mesh position-based dynamics — Guide

The deep reference behind `dev-anim-lumen-pbd-deform`. SKILL.md is the
operational core; this guide carries the landed surface in
full, the foundation-scope simplifications, and the
programme-deferred remainders. Sources of record: the crate
source on primo (`crates/lumen-pbd/src/lib.rs` in the
landing seat, lumen main f80fca8), the gap census hatch
`~/workspace/zzz-capability-gaps-20261225/RECORD.md` §3/§5,
and the landing account hatch
`~/workspace/zzz-capability-gaps-20261225/child-lumen.md`.

## Contents

1. What landed
2. Workflow detail
3. Foundation-scope simplifications (honest limits)
4. NOT-YET-COVERED — programme-deferred remainders
5. Failure catalogue

## 1. What landed

1. **Generate the mesh.** `ribbon(segments, radius, length)` or `rectangle(seg_x, seg_y, width, height)` produce a `Mesh{particles, indices}` with UVs; degenerate inputs are refused with coded `PbdError`s — fix the inputs, do not patch the mesh afterwards.
2. **Declare constraints in order.** Build the `Constraint` list — Distance{a,b,rest,stiffness}, Fix{particle,at} (pins by inv_mass = 0 at construction), Volume{particles,rest_volume,stiffness}, AngleLimit{a,b,c,min_cos,max_cos}, AngleMotor{a,b,c,target_cos,stiffness}, Joint{a,b,max_dist}. The solver iterates constraints in declared order; order is part of the result.
3. **Construct the solver inside its bounds.** `Solver::new(mesh, constraints, dt, iterations)` — dt and iteration count are bounded at construction. Add primitive colliders (Sphere/Capsule/Box) for push-out.
4. **Step deterministically.** `step()` advances one fixed step; `run(steps)` repeats it. Same inputs, same step count, same positions — that is the determinism contract.
5. **Hand off to bones and freeze.** `bone_handoff(&solver, &BoneMapping{particle_to_bone}, bone_count)` yields per-bone (translation, identity rotation, unit scale), range-checked. `bake()` freezes particle positions to bytes and `bake_hash()` hashes them; twin bakes are byte-identical.

## 2. Workflow detail

The crate follows lumen idioms: typed stable-code errors
(`code()` on the error type), `publish = false`, edition 2024,
`#![forbid(unsafe_code)]`, serde/sha2 discipline matching
lumen-viseme / lumen-facestate. Its landed test suite passed
on primo at landing (see child-lumen.md Gates); re-run with
`cargo test -p lumen-pbd` (RUSTC_WRAPPER= on primo) before
relying on any surface.

## 3. Foundation-scope simplifications (honest limits)

- **Single-tetrahedron volume.** The landed Volume constraint is a single-tetrahedron form. Do not present it as a general closed-mesh volume solver, and do not build garment-class volume behaviour on it without naming the gap.
- **The angle solver moves only the third particle** of its (a, b, c) triple — a foundation-scope simplification recorded at landing. Designs that need symmetric angle correction are programme work, not a call-site tweak.
- **Declared order is semantics.** Constraint iteration follows the declared list order; reordering constraints is a behaviour change and must be reviewed as one.
- **Fix pins at construction** (inv_mass = 0). Moving a pin means rebuilding the solver, not mutating a particle mid-run.

## 4. NOT-YET-COVERED — programme-deferred remainders

These are named in the census and both parity ledgers as
programme items. They are NOT usable capability and must
never be presented as part of this skill's surface:

- The ZZZ solver's integration order / stiffness model — census STUDY-DEEPER, a Phase 7 programme item; the landed solver's declared-order fixed-step model is lumen's own foundation, not a measured copy of ZZZ's.
- Garment-class collision robustness — primitive colliders only (Sphere/Capsule/Box); no mesh-vs-mesh or self-collision exists in the landed surface.
- General volume preservation beyond the single-tetrahedron form, and symmetric angle solving — see the foundation-scope simplifications in the guide.

## 5. Failure catalogue

- Treating a coded refusal as a bug and working around it
  (raising a bound, skipping a hash check, clamping a value
  the crate refuses) — every refusal above is a contract.
- Describing the foundation with the ZZZ system's full name
  surface: the census evidence scopes what was built; the
  remainder is programme work, listed in §4.
- Claiming determinism without the twin-run proof the landed
  tests demonstrate.
