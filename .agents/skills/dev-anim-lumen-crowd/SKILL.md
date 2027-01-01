---
name: dev-anim-lumen-crowd
description: "Build crowd animation data in lumen with lumen-crowd: a deterministic clip-texture baker over lumen-batch-sampler (frames x bones x 10 channels, vertical atlas layout, pose_at round-trip), a OneState-class CPU graph sampler (clip, speed, looping, per-agent phase), and a prioritised montage data model over agent ranges with deterministic evaluation. Use when lumen work needs crowd animation, a clip texture or atlas bake, ClipTexture, bake_clip_texture, a OneState graph, sample_one_state, or a Montage over agent ranges. Trigger keywords: lumen-crowd, ClipTexture, bake_clip_texture, OneState, montage, NPCCrowd, crowd animation, clip atlas."
license: Apache-2.0
compatibility: >
  Requires the landed lumen-crowd crate in lumen (primo
  ~/.GH/Qompass/lumen/crates/lumen-crowd, landed on lumen main
  f80fca8, 2026-12-25) and a Rust toolchain for cargo test; usable
  by any coding agent that can read the guide and the crate source.
  Host code is Rust under Tiger Style Rust, edition 2024.
metadata:
  content_label: sfw
  engine: lumen
  family: zzz-capability-gap
allowed-tools: Read Edit Bash
---

# Lumen Crowd — clip-texture baking, OneState graph, montage data

## Purpose

Use the landed lumen foundation for clip-texture baking, the OneState CPU graph sampler, and the montage data model in lumen-crowd. This skill
describes the surface that actually landed — no more. The full
guide lives in [references/CROWD_GUIDE.md](references/CROWD_GUIDE.md);
the estate map (tools, MCPs, paths) is
[references/estate-map.md](references/estate-map.md).

Facts of record: the ZZZ capability-gap census (hatch
`~/workspace/zzz-capability-gaps-20261225/RECORD.md` §3) named
this gap, and the lumen landing account (hatch
`~/workspace/zzz-capability-gaps-20261225/child-lumen.md`)
records what landed in `lumen-crowd` on lumen main `f80fca8`.
Where this skill and the landing account disagree, the landing
account and the crate source win.

## Workflow

1. **Bake the clip texture from the sampler.** `bake_clip_texture(&registry, &skeleton, &rest, clip_name, fps)` samples the named B1 clip into a `ClipTexture`: frames x bones x CHANNELS_PER_BONE (10 = pos3 + quat4 + scale3), laid out vertically — frame rows are the atlas rows.
2. **Round-trip before trusting an atlas.** Read back with `ClipTexture::row(frame)` or reconstruct poses with `pose_at(frame)`; freeze/compare artefacts with `to_bytes()` and `hash()` — twin bakes are byte-identical.
3. **Sample agents with the OneState graph.** A `OneState{clip, speed, looping}` graph plus a per-agent `Agent{phase}` goes to `sample_one_state(&registry, &skeleton, &rest, &graph, &agent, time)` — the CPU path, one state per graph, phase separating agents.
4. **Layer behaviour with the montage model.** `Montage{segments}` where each `MontageSegment{clip, priority, start, duration, agent_from, agent_to}` claims an agent range for a window. `validate(&registry)` first, then `active_segment(agent, time)` or `evaluate(...)` for all agents; evaluation is deterministic — priority first, then data order — and agents no segment claims hold the rest pose.

## Operating Rules

- **Data and CPU sampling only.** The landed surface bakes clip textures and samples them on the CPU; there is no GPU instanced rendering path in this crate and none may be implied.
- **Montage resolution is deterministic by construction** — higher priority wins, ties break by data order. Never add time-of-check or hash-map-order dependence to segment resolution.
- **The atlas layout is vertical** (frame rows). Tools that consume `to_bytes()` must honour frames x bones x 10 channels in that order.
- **Errors are typed and coded** (`CrowdError::code()`), including conversion from B1's `SamplerError`; an unknown clip name is a refusal, not a rest-pose fallback — except idle agents in montage evaluation, which hold rest by design.

## NOT-YET-COVERED (programme-deferred — not usable capability)

- The full three-path ZZZ crowd runtime — only the clip-texture bake + OneState CPU path + montage data landed; the GPU clip-texture rendering path with instancing is a programme item.
- The LookAt-IK job pass with fades (part of ZZZ's NPCCrowd stack) — programme item in the Phase 8/runtime ledger; no look-at code exists in the landed crate.
- Multi-state crowd graphs — the landed graph is OneState-class (one clip, speed, looping); state machines over crowd agents are not in the surface.

## Output Contract

Work produced under this skill names the `lumen-crowd` surface
it uses, respects its coded refusals, proves determinism the
landed way (twin-run byte/hash identity where the crate emits
an artefact), and never presents a NOT-YET-COVERED item as
available capability.

## Review Checklist

- [ ] Every call named here exists in the landed crate source (primo seat crates/lumen-crowd/src/lib.rs).
- [ ] Coded errors handled by code, not message text.
- [ ] Foundation-scope simplifications stated wherever the work touches them (see guide).
- [ ] No NOT-YET-COVERED item used, implied, or documented as available.
- [ ] Determinism proof recorded for any artefact the work emits.
