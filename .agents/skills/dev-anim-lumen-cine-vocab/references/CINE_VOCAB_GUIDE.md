# Lumen Cine Vocab — timeline tracks, camera sequences, time effects as data — Guide

The deep reference behind `dev-anim-lumen-cine-vocab`. SKILL.md is the
operational core; this guide carries the landed surface in
full, the foundation-scope simplifications, and the
programme-deferred remainders. Sources of record: the crate
source on primo (`crates/lumen-cine/src/lib.rs` in the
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

1. **Pick tracks from the catalogue.** `track_catalogue()` returns the six landed kinds — AnimationOverride, LookAt, Dialogue, Audio, MaterialRecord, TextureSheet. Build a `Track::new(kind, name, clips)` of `TimelineClip{start, duration, payload}` where the `ClipPayload` variant must match the track kind; kind mismatches and overlapping clips on a track are refused. Query with `Track::active_at(t)`.
2. **Model camera work as sequences.** A `Shot{name, duration, events}` carries `TimedEvent{at, event}` entries; a `CameraSequence` is its shots in order (`duration()`, `events()`, `events_up_to(t)`); a `SequenceCollection` holds named sequences (`get(name)`); a `Composite{name, members}` chains sequences by name and resolves duration/events through the collection.
3. **Use the full state-event vocabulary as written.** StateEvent: EnableLookAtIk / DisableLookAtIk, TimeSlow{factor}, TimeSlowByAnim{clip, factor}, DisableInput / EnableInput, DisableMotionBlur / EnableMotionBlur, DisableHud / EnableHud, BlackCurtain{down}. These are emitted on the sequence timeline as data — evaluation emits them; it does not execute them.
4. **Key time as a track.** `TimeTrack::new(keys)` of `TimeKey{at, effect}` where effect is `Some(TimeEffect::Freeze)`, `Some(TimeEffect::Slow{factor})` with factor in (0,1), or None to restore normal time. `scale_at(t)` is hold-last; `advance(from, real_dt, max_step)` integrates in fixed substeps deterministically.

## 2. Workflow detail

The crate follows lumen idioms: typed stable-code errors
(`code()` on the error type), `publish = false`, edition 2024,
`#![forbid(unsafe_code)]`, serde/sha2 discipline matching
lumen-viseme / lumen-facestate. Its landed test suite passed
on primo at landing (see child-lumen.md Gates); re-run with
`cargo test -p lumen-cine` (RUSTC_WRAPPER= on primo) before
relying on any surface.

## 3. Foundation-scope simplifications (honest limits)

- **Data + evaluation only.** lumen-cine emits no rendering, performs no recording, and drives no renderer. A design that needs capture/restore or an actual camera must name those as other systems' work.
- **Payload kind must match track kind** — a Dialogue payload on an Audio track is a construction refusal, not a runtime surprise.
- **Slow factors live in (0,1)** and Freeze is exactly scale 0; out-of-range factors are refused at construction/validation, never clamped into range.
- **Time is hold-last.** Between keys, `scale_at` returns the last key's effect; there is no interpolation of time scale in the landed surface.

## 4. NOT-YET-COVERED — programme-deferred remainders

These are named in the census and both parity ledgers as
programme items. They are NOT usable capability and must
never be presented as part of this skill's surface:

- Data-oriented camera ECS internals (ZZZ PipelineCamera's runtime form) — field-resident, a programme item; the landed model is sequences/composites as spec data.
- Recorder capture/restore semantics for MaterialRecord — the track kind and payload are data; no recorder captures or restores material state in the landed crate.
- Any renderer, Wwise runtime, or dialogue playback integration — Audio payloads name events, Dialogue payloads name line ids; playback belongs to other systems.

## 5. Failure catalogue

- Treating a coded refusal as a bug and working around it
  (raising a bound, skipping a hash check, clamping a value
  the crate refuses) — every refusal above is a contract.
- Describing the foundation with the ZZZ system's full name
  surface: the census evidence scopes what was built; the
  remainder is programme work, listed in §4.
- Claiming determinism without the twin-run proof the landed
  tests demonstrate.
