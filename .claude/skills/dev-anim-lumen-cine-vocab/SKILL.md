---
name: dev-anim-lumen-cine-vocab
description: "Author cinematic vocabulary as data in lumen with lumen-cine: the six-kind track catalogue (AnimationOverride, LookAt, Dialogue, Audio, MaterialRecord, TextureSheet) with typed clip payloads, the camera-sequence model (Shot, CameraSequence, SequenceCollection, Composite) with its full state-event vocabulary, and time-effect tracks (Freeze, Slow) with hold-last scale_at and a fixed-substep advance integrator. Use when lumen work needs a cinematic track type, a camera sequence or composite, state events such as DisableHud or BlackCurtain, or keyable time freeze and slow-down. Trigger keywords: lumen-cine, TrackKind, ClipPayload, CameraSequence, StateEvent, TimeTrack, TimeEffect, MoleMole Timeline, PipelineCamera, time freeze."
license: Apache-2.0
compatibility: >
  Requires the landed lumen-cine crate in lumen (primo
  ~/.GH/Qompass/lumen/crates/lumen-cine, landed on lumen main
  f80fca8, 2026-12-25) and a Rust toolchain for cargo test; usable
  by any coding agent that can read the guide and the crate source.
  Host code is Rust under Tiger Style Rust, edition 2024.
metadata:
  content_label: sfw
  engine: lumen
  family: zzz-capability-gap
allowed-tools: Read Edit Bash
---

# Lumen Cine Vocab — timeline tracks, camera sequences, time effects as data

## Purpose

Use the landed lumen foundation for the cinematic track catalogue, camera-sequence model, and time-effect tracks as spec data with deterministic evaluation in lumen-cine. This skill
describes the surface that actually landed — no more. The full
guide lives in [references/CINE_VOCAB_GUIDE.md](references/CINE_VOCAB_GUIDE.md);
the estate map (tools, MCPs, paths) is
[references/estate-map.md](references/estate-map.md).

Facts of record: the ZZZ capability-gap census (hatch
`~/workspace/zzz-capability-gaps-20261225/RECORD.md` §3) named
this gap, and the lumen landing account (hatch
`~/workspace/zzz-capability-gaps-20261225/child-lumen.md`)
records what landed in `lumen-cine` on lumen main `f80fca8`.
Where this skill and the landing account disagree, the landing
account and the crate source win.

## Workflow

1. **Pick tracks from the catalogue.** `track_catalogue()` returns the six landed kinds — AnimationOverride, LookAt, Dialogue, Audio, MaterialRecord, TextureSheet. Build a `Track::new(kind, name, clips)` of `TimelineClip{start, duration, payload}` where the `ClipPayload` variant must match the track kind; kind mismatches and overlapping clips on a track are refused. Query with `Track::active_at(t)`.
2. **Model camera work as sequences.** A `Shot{name, duration, events}` carries `TimedEvent{at, event}` entries; a `CameraSequence` is its shots in order (`duration()`, `events()`, `events_up_to(t)`); a `SequenceCollection` holds named sequences (`get(name)`); a `Composite{name, members}` chains sequences by name and resolves duration/events through the collection.
3. **Use the full state-event vocabulary as written.** StateEvent: EnableLookAtIk / DisableLookAtIk, TimeSlow{factor}, TimeSlowByAnim{clip, factor}, DisableInput / EnableInput, DisableMotionBlur / EnableMotionBlur, DisableHud / EnableHud, BlackCurtain{down}. These are emitted on the sequence timeline as data — evaluation emits them; it does not execute them.
4. **Key time as a track.** `TimeTrack::new(keys)` of `TimeKey{at, effect}` where effect is `Some(TimeEffect::Freeze)`, `Some(TimeEffect::Slow{factor})` with factor in (0,1), or None to restore normal time. `scale_at(t)` is hold-last; `advance(from, real_dt, max_step)` integrates in fixed substeps deterministically.

## Operating Rules

- **Data + evaluation only.** lumen-cine emits no rendering, performs no recording, and drives no renderer. A design that needs capture/restore or an actual camera must name those as other systems' work.
- **Payload kind must match track kind** — a Dialogue payload on an Audio track is a construction refusal, not a runtime surprise.
- **Slow factors live in (0,1)** and Freeze is exactly scale 0; out-of-range factors are refused at construction/validation, never clamped into range.
- **Time is hold-last.** Between keys, `scale_at` returns the last key's effect; there is no interpolation of time scale in the landed surface.

## NOT-YET-COVERED (programme-deferred — not usable capability)

- Data-oriented camera ECS internals (ZZZ PipelineCamera's runtime form) — field-resident, a programme item; the landed model is sequences/composites as spec data.
- Recorder capture/restore semantics for MaterialRecord — the track kind and payload are data; no recorder captures or restores material state in the landed crate.
- Any renderer, Wwise runtime, or dialogue playback integration — Audio payloads name events, Dialogue payloads name line ids; playback belongs to other systems.

## Output Contract

Work produced under this skill names the `lumen-cine` surface
it uses, respects its coded refusals, proves determinism the
landed way (twin-run byte/hash identity where the crate emits
an artefact), and never presents a NOT-YET-COVERED item as
available capability.

## Review Checklist

- [ ] Every call named here exists in the landed crate source (primo seat crates/lumen-cine/src/lib.rs).
- [ ] Coded errors handled by code, not message text.
- [ ] Foundation-scope simplifications stated wherever the work touches them (see guide).
- [ ] No NOT-YET-COVERED item used, implied, or documented as available.
- [ ] Determinism proof recorded for any artefact the work emits.
