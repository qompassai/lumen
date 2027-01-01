# Lumen Crowd — clip-texture baking, OneState graph, montage data — Guide

The deep reference behind `dev-anim-lumen-crowd`. SKILL.md is the
operational core; this guide carries the landed surface in
full, the foundation-scope simplifications, and the
programme-deferred remainders. Sources of record: the crate
source on primo (`crates/lumen-crowd/src/lib.rs` in the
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

1. **Bake the clip texture from the sampler.** `bake_clip_texture(&registry, &skeleton, &rest, clip_name, fps)` samples the named B1 clip into a `ClipTexture`: frames x bones x CHANNELS_PER_BONE (10 = pos3 + quat4 + scale3), laid out vertically — frame rows are the atlas rows.
2. **Round-trip before trusting an atlas.** Read back with `ClipTexture::row(frame)` or reconstruct poses with `pose_at(frame)`; freeze/compare artefacts with `to_bytes()` and `hash()` — twin bakes are byte-identical.
3. **Sample agents with the OneState graph.** A `OneState{clip, speed, looping}` graph plus a per-agent `Agent{phase}` goes to `sample_one_state(&registry, &skeleton, &rest, &graph, &agent, time)` — the CPU path, one state per graph, phase separating agents.
4. **Layer behaviour with the montage model.** `Montage{segments}` where each `MontageSegment{clip, priority, start, duration, agent_from, agent_to}` claims an agent range for a window. `validate(&registry)` first, then `active_segment(agent, time)` or `evaluate(...)` for all agents; evaluation is deterministic — priority first, then data order — and agents no segment claims hold the rest pose.

## 2. Workflow detail

The crate follows lumen idioms: typed stable-code errors
(`code()` on the error type), `publish = false`, edition 2024,
`#![forbid(unsafe_code)]`, serde/sha2 discipline matching
lumen-viseme / lumen-facestate. Its landed test suite passed
on primo at landing (see child-lumen.md Gates); re-run with
`cargo test -p lumen-crowd` (RUSTC_WRAPPER= on primo) before
relying on any surface.

## 3. Foundation-scope simplifications (honest limits)

- **Data and CPU sampling only.** The landed surface bakes clip textures and samples them on the CPU; there is no GPU instanced rendering path in this crate and none may be implied.
- **Montage resolution is deterministic by construction** — higher priority wins, ties break by data order. Never add time-of-check or hash-map-order dependence to segment resolution.
- **The atlas layout is vertical** (frame rows). Tools that consume `to_bytes()` must honour frames x bones x 10 channels in that order.
- **Errors are typed and coded** (`CrowdError::code()`), including conversion from B1's `SamplerError`; an unknown clip name is a refusal, not a rest-pose fallback — except idle agents in montage evaluation, which hold rest by design.

## 4. NOT-YET-COVERED — programme-deferred remainders

These are named in the census and both parity ledgers as
programme items. They are NOT usable capability and must
never be presented as part of this skill's surface:

- The full three-path ZZZ crowd runtime — only the clip-texture bake + OneState CPU path + montage data landed; the GPU clip-texture rendering path with instancing is a programme item.
- The LookAt-IK job pass with fades (part of ZZZ's NPCCrowd stack) — programme item in the Phase 8/runtime ledger; no look-at code exists in the landed crate.
- Multi-state crowd graphs — the landed graph is OneState-class (one clip, speed, looping); state machines over crowd agents are not in the surface.

## 5. Failure catalogue

- Treating a coded refusal as a bug and working around it
  (raising a bound, skipping a hash check, clamping a value
  the crate refuses) — every refusal above is a contract.
- Describing the foundation with the ZZZ system's full name
  surface: the census evidence scopes what was built; the
  remainder is programme work, listed in §4.
- Claiming determinism without the twin-run proof the landed
  tests demonstrate.
