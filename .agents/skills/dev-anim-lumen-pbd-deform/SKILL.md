---
name: dev-anim-lumen-pbd-deform
description: "Deform generated meshes in lumen with lumen-pbd, the deterministic fixed-step position-based-dynamics solver: ribbon and rectangle mesh generation, the six landed constraint classes (Distance, Fix, Volume, AngleLimit, AngleMotor, Joint), Sphere/Capsule/Box primitive colliders with push-out, generated-bone handoff, and frozen position bakes. Use when lumen work needs a PBD solver, ribbon or rectangle mesh generation, a named PBD constraint or primitive collider, particle-to-bone handoff, or a deterministic deform bake. Trigger keywords: lumen-pbd, PBD, position based dynamics, ribbon mesh, rectangle mesh, AngleMotor, capsule collider, bone handoff, PBDDeform."
license: Apache-2.0
compatibility: >
  Requires the landed lumen-pbd crate in lumen (primo
  ~/.GH/Qompass/lumen/crates/lumen-pbd, landed on lumen main
  f80fca8, 2026-12-25) and a Rust toolchain for cargo test; usable
  by any coding agent that can read the guide and the crate source.
  Host code is Rust under Tiger Style Rust, edition 2024.
metadata:
  content_label: sfw
  engine: lumen
  family: zzz-capability-gap
allowed-tools: Read Edit Bash
---

# Lumen PBD Deform — generated-mesh position-based dynamics

## Purpose

Use the landed lumen foundation for generated-mesh PBD deformation with the six landed constraint classes and three primitive colliders in lumen-pbd. This skill
describes the surface that actually landed — no more. The full
guide lives in [references/PBD_DEFORM_GUIDE.md](references/PBD_DEFORM_GUIDE.md);
the estate map (tools, MCPs, paths) is
[references/estate-map.md](references/estate-map.md).

Facts of record: the ZZZ capability-gap census (hatch
`~/workspace/zzz-capability-gaps-20261225/RECORD.md` §3) named
this gap, and the lumen landing account (hatch
`~/workspace/zzz-capability-gaps-20261225/child-lumen.md`)
records what landed in `lumen-pbd` on lumen main `f80fca8`.
Where this skill and the landing account disagree, the landing
account and the crate source win.

## Workflow

1. **Generate the mesh.** `ribbon(segments, radius, length)` or `rectangle(seg_x, seg_y, width, height)` produce a `Mesh{particles, indices}` with UVs; degenerate inputs are refused with coded `PbdError`s — fix the inputs, do not patch the mesh afterwards.
2. **Declare constraints in order.** Build the `Constraint` list — Distance{a,b,rest,stiffness}, Fix{particle,at} (pins by inv_mass = 0 at construction), Volume{particles,rest_volume,stiffness}, AngleLimit{a,b,c,min_cos,max_cos}, AngleMotor{a,b,c,target_cos,stiffness}, Joint{a,b,max_dist}. The solver iterates constraints in declared order; order is part of the result.
3. **Construct the solver inside its bounds.** `Solver::new(mesh, constraints, dt, iterations)` — dt and iteration count are bounded at construction. Add primitive colliders (Sphere/Capsule/Box) for push-out.
4. **Step deterministically.** `step()` advances one fixed step; `run(steps)` repeats it. Same inputs, same step count, same positions — that is the determinism contract.
5. **Hand off to bones and freeze.** `bone_handoff(&solver, &BoneMapping{particle_to_bone}, bone_count)` yields per-bone (translation, identity rotation, unit scale), range-checked. `bake()` freezes particle positions to bytes and `bake_hash()` hashes them; twin bakes are byte-identical.

## Operating Rules

- **Single-tetrahedron volume.** The landed Volume constraint is a single-tetrahedron form. Do not present it as a general closed-mesh volume solver, and do not build garment-class volume behaviour on it without naming the gap.
- **The angle solver moves only the third particle** of its (a, b, c) triple — a foundation-scope simplification recorded at landing. Designs that need symmetric angle correction are programme work, not a call-site tweak.
- **Declared order is semantics.** Constraint iteration follows the declared list order; reordering constraints is a behaviour change and must be reviewed as one.
- **Fix pins at construction** (inv_mass = 0). Moving a pin means rebuilding the solver, not mutating a particle mid-run.

## NOT-YET-COVERED (programme-deferred — not usable capability)

- The ZZZ solver's integration order / stiffness model — census STUDY-DEEPER, a Phase 7 programme item; the landed solver's declared-order fixed-step model is lumen's own foundation, not a measured copy of ZZZ's.
- Garment-class collision robustness — primitive colliders only (Sphere/Capsule/Box); no mesh-vs-mesh or self-collision exists in the landed surface.
- General volume preservation beyond the single-tetrahedron form, and symmetric angle solving — see the foundation-scope simplifications in the guide.

## Output Contract

Work produced under this skill names the `lumen-pbd` surface
it uses, respects its coded refusals, proves determinism the
landed way (twin-run byte/hash identity where the crate emits
an artefact), and never presents a NOT-YET-COVERED item as
available capability.

## Review Checklist

- [ ] Every call named here exists in the landed crate source (primo seat crates/lumen-pbd/src/lib.rs).
- [ ] Coded errors handled by code, not message text.
- [ ] Foundation-scope simplifications stated wherever the work touches them (see guide).
- [ ] No NOT-YET-COVERED item used, implied, or documented as available.
- [ ] Determinism proof recorded for any artefact the work emits.
