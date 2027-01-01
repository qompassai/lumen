# Lumen Batch Sampler — flat-bone batch curve sampling — Guide

The deep reference behind `dev-anim-lumen-batch-sampler`. SKILL.md is the
operational core; this guide carries the landed surface in
full, the foundation-scope simplifications, and the
programme-deferred remainders. Sources of record: the crate
source on primo (`crates/lumen-batch-sampler/src/lib.rs` in the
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

1. **Register clips first.** Build each `Clip` with `Clip::new(name, duration, curves, bindings, &skeleton)` and `Registry::register`; duplicate names and a full registry (MAX_CLIPS = 256) are refused by name — handle the `SamplerError` code, do not overwrite.
2. **Build the skeleton as a flat parent array.** `Skeleton::new(parents)` where each parent index is strictly less than its bone index (acyclic by construction); bone count is bounded by MAX_BONES = 1024 and each curve by MAX_KEYS_PER_CURVE = 4096 keys.
3. **Address curves by CurveId.** Curves carry generic `CurveId` (u32) values; a `CurveBinding` maps a curve to (bone, `Channel`) where Channel is one of PosX/Y/Z, RotX/Y/Z/W, ScaleX/Y/Z. Sample a single curve with `Curve::value_at(t)`.
4. **Sample the batch.** Call `sample_batch(&registry, &skeleton, &rest, &[WeightedClip{clip, weight, time}])`. Weights are normalised; quaternions are sign-aligned, summed weighted, and renormalised. A single clip samples via `Clip::sample`.
5. **Use the Animage-shaped component where that contract fits.** `AnimageComponent{clip_a, clip_b}` with `evaluate(&registry,&skeleton,&params,&last_frame)`: typed `ControlParam` (Float/Int/Vec2/Vec3/Vec4/PosQuat/PosQuatWithScale) in, last-frame bone state in, posed bones out, driven by the `mix` / `time` / `root_offset` parameters.
6. **Prove determinism.** Compare `pose_hash(pose)` / `pose_bytes(pose)` across twin runs of the same batch; the landed twin-run pose-hash identity test is the pattern. A differing hash is a defect, not noise.

## 2. Workflow detail

The crate follows lumen idioms: typed stable-code errors
(`code()` on the error type), `publish = false`, edition 2024,
`#![forbid(unsafe_code)]`, serde/sha2 discipline matching
lumen-viseme / lumen-facestate. Its landed test suite passed
on primo at landing (see child-lumen.md Gates); re-run with
`cargo test -p lumen-batch-sampler` (RUSTC_WRAPPER= on primo) before
relying on any surface.

## 3. Foundation-scope simplifications (honest limits)

- **Weighted-sum quaternion blend — not slerp.** The landed blend sign-aligns each quaternion to the first, takes the weighted sum, and renormalises. Do not describe or rely on spherical interpolation, and do not promise slerp-quality interpolation near opposing orientations.
- **Bounds are contracts.** MAX_BONES 1024, MAX_CLIPS 256, MAX_KEYS_PER_CURVE 4096 are refused at construction/registration with stable error codes (e.g. `LBS-TOO-MANY-BONES`, `LBS-TOO-MANY-CLIPS`, `LBS-BAD-KEYS`); never bypass them by editing constants for one call site.
- **Errors are typed and coded.** Every fallible call returns `Result<T, SamplerError>` with a stable `code()`; match the code, never the message text.
- **Rest pose is an input, not a default.** `sample_batch` and `Clip::sample` take the caller's `rest: &[BoneTransform]`; channels no curve binds come from there.

## 4. NOT-YET-COVERED — programme-deferred remainders

These are named in the census and both parity ledgers as
programme items. They are NOT usable capability and must
never be presented as part of this skill's surface:

- Animage graph semantics — the landed surface is the two-clip component contract only; ZZZ's Animage graph semantics are census STUDY-DEEPER and remain a Phase 1/4 programme item.
- Key-value curve decode from ZZZ payloads (census A1b) and the non-fork clip layouts (A1a) — fathom RE programme items; this crate consumes clips already expressed as curves, it does not decode ZZZ clips.
- Slerp / nlerp-selectable blending, additive blending, and layer masks — none exist in the landed surface.

## 5. Failure catalogue

- Treating a coded refusal as a bug and working around it
  (raising a bound, skipping a hash check, clamping a value
  the crate refuses) — every refusal above is a contract.
- Describing the foundation with the ZZZ system's full name
  surface: the census evidence scopes what was built; the
  remainder is programme work, listed in §4.
- Claiming determinism without the twin-run proof the landed
  tests demonstrate.
