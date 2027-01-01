---
name: dev-anim-lumen-batch-sampler
description: "Sample animation in lumen with lumen-batch-sampler, the deterministic batch curve sampler: clips registered by name, bones as a flat parent array, curves addressed by generic CurveId bindings to (bone, channel), weighted multi-clip sampling, and the Animage-shaped component contract. Use when lumen work needs batch curve sampling, a clip Registry, a Skeleton over flat bone arrays, sample_batch over WeightedClip entries, pose_bytes or pose_hash determinism checks, or AnimageComponent evaluation with typed ControlParam values. Trigger keywords: lumen-batch-sampler, batch sampler, CurveId, sample_batch, WeightedClip, AnimageComponent, ControlParam, pose_hash, NapAnimator, Animage."
license: Apache-2.0
compatibility: >
  Requires the landed lumen-batch-sampler crate in lumen (primo
  ~/.GH/Qompass/lumen/crates/lumen-batch-sampler, landed on lumen main
  f80fca8, 2026-12-25) and a Rust toolchain for cargo test; usable
  by any coding agent that can read the guide and the crate source.
  Host code is Rust under Tiger Style Rust, edition 2024.
metadata:
  content_label: sfw
  engine: lumen
  family: zzz-capability-gap
allowed-tools: Read Edit Bash
---

# Lumen Batch Sampler — flat-bone batch curve sampling

## Purpose

Use the landed lumen foundation for deterministic batch curve sampling over flat bone arrays in lumen-batch-sampler. This skill
describes the surface that actually landed — no more. The full
guide lives in [references/BATCH_SAMPLER_GUIDE.md](references/BATCH_SAMPLER_GUIDE.md);
the estate map (tools, MCPs, paths) is
[references/estate-map.md](references/estate-map.md).

Facts of record: the ZZZ capability-gap census (hatch
`~/workspace/zzz-capability-gaps-20261225/RECORD.md` §3) named
this gap, and the lumen landing account (hatch
`~/workspace/zzz-capability-gaps-20261225/child-lumen.md`)
records what landed in `lumen-batch-sampler` on lumen main `f80fca8`.
Where this skill and the landing account disagree, the landing
account and the crate source win.

## Workflow

1. **Register clips first.** Build each `Clip` with `Clip::new(name, duration, curves, bindings, &skeleton)` and `Registry::register`; duplicate names and a full registry (MAX_CLIPS = 256) are refused by name — handle the `SamplerError` code, do not overwrite.
2. **Build the skeleton as a flat parent array.** `Skeleton::new(parents)` where each parent index is strictly less than its bone index (acyclic by construction); bone count is bounded by MAX_BONES = 1024 and each curve by MAX_KEYS_PER_CURVE = 4096 keys.
3. **Address curves by CurveId.** Curves carry generic `CurveId` (u32) values; a `CurveBinding` maps a curve to (bone, `Channel`) where Channel is one of PosX/Y/Z, RotX/Y/Z/W, ScaleX/Y/Z. Sample a single curve with `Curve::value_at(t)`.
4. **Sample the batch.** Call `sample_batch(&registry, &skeleton, &rest, &[WeightedClip{clip, weight, time}])`. Weights are normalised; quaternions are sign-aligned, summed weighted, and renormalised. A single clip samples via `Clip::sample`.
5. **Use the Animage-shaped component where that contract fits.** `AnimageComponent{clip_a, clip_b}` with `evaluate(&registry,&skeleton,&params,&last_frame)`: typed `ControlParam` (Float/Int/Vec2/Vec3/Vec4/PosQuat/PosQuatWithScale) in, last-frame bone state in, posed bones out, driven by the `mix` / `time` / `root_offset` parameters.
6. **Prove determinism.** Compare `pose_hash(pose)` / `pose_bytes(pose)` across twin runs of the same batch; the landed twin-run pose-hash identity test is the pattern. A differing hash is a defect, not noise.

## Operating Rules

- **Weighted-sum quaternion blend — not slerp.** The landed blend sign-aligns each quaternion to the first, takes the weighted sum, and renormalises. Do not describe or rely on spherical interpolation, and do not promise slerp-quality interpolation near opposing orientations.
- **Bounds are contracts.** MAX_BONES 1024, MAX_CLIPS 256, MAX_KEYS_PER_CURVE 4096 are refused at construction/registration with stable error codes (e.g. `LBS-TOO-MANY-BONES`, `LBS-TOO-MANY-CLIPS`, `LBS-BAD-KEYS`); never bypass them by editing constants for one call site.
- **Errors are typed and coded.** Every fallible call returns `Result<T, SamplerError>` with a stable `code()`; match the code, never the message text.
- **Rest pose is an input, not a default.** `sample_batch` and `Clip::sample` take the caller's `rest: &[BoneTransform]`; channels no curve binds come from there.

## NOT-YET-COVERED (programme-deferred — not usable capability)

- Animage graph semantics — the landed surface is the two-clip component contract only; ZZZ's Animage graph semantics are census STUDY-DEEPER and remain a Phase 1/4 programme item.
- Key-value curve decode from ZZZ payloads (census A1b) and the non-fork clip layouts (A1a) — fathom RE programme items; this crate consumes clips already expressed as curves, it does not decode ZZZ clips.
- Slerp / nlerp-selectable blending, additive blending, and layer masks — none exist in the landed surface.

## Output Contract

Work produced under this skill names the `lumen-batch-sampler` surface
it uses, respects its coded refusals, proves determinism the
landed way (twin-run byte/hash identity where the crate emits
an artefact), and never presents a NOT-YET-COVERED item as
available capability.

## Review Checklist

- [ ] Every call named here exists in the landed crate source (primo seat crates/lumen-batch-sampler/src/lib.rs).
- [ ] Coded errors handled by code, not message text.
- [ ] Foundation-scope simplifications stated wherever the work touches them (see guide).
- [ ] No NOT-YET-COVERED item used, implied, or documented as available.
- [ ] Determinism proof recorded for any artefact the work emits.
