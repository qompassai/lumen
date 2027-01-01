---
name: dev-anim-lumen-face-conductor
description: "Drive lumen faces with lumen-face-conductor, the dual-track facial conductor above lumen-viseme and lumen-facestate: independent phoneme and emotion tracks with caches and generation counters, atomic set_phoneme_and_emotion, clip-form and frame-form authoring, shape-manager combined channels, eye keys and gaze control, a deterministic blink track, phoneme markers on dialogue timing, and SHA-256-carrying baked sequences played back hold-last. Use when lumen work needs a facial conductor, emotion track, blink track, phoneme markers, or baked facial playback. Trigger keywords: lumen-face-conductor, Conductor, set_phoneme_and_emotion, BlinkTrack, PhonemeMarker, BakedPlayer, miHoYoEmotion, baked face sequence."
license: Apache-2.0
compatibility: >
  Requires the landed lumen-face-conductor crate in lumen (primo
  ~/.GH/Qompass/lumen/crates/lumen-face-conductor, landed on lumen main
  f80fca8, 2026-12-25) and a Rust toolchain for cargo test; usable
  by any coding agent that can read the guide and the crate source.
  Host code is Rust under Tiger Style Rust, edition 2024.
metadata:
  content_label: sfw
  engine: lumen
  family: zzz-capability-gap
allowed-tools: Read Edit Bash
---

# Lumen Face Conductor — dual-track phoneme ∥ emotion conductor

## Purpose

Use the landed lumen foundation for the dual-track phoneme ∥ emotion facial conductor and its baked-sequence artefacts in lumen-face-conductor. This skill
describes the surface that actually landed — no more. The full
guide lives in [references/FACE_CONDUCTOR_GUIDE.md](references/FACE_CONDUCTOR_GUIDE.md);
the estate map (tools, MCPs, paths) is
[references/estate-map.md](references/estate-map.md).

Facts of record: the ZZZ capability-gap census (hatch
`~/workspace/zzz-capability-gaps-20261225/RECORD.md` §3) named
this gap, and the lumen landing account (hatch
`~/workspace/zzz-capability-gaps-20261225/child-lumen.md`)
records what landed in `lumen-face-conductor` on lumen main `f80fca8`.
Where this skill and the landing account disagree, the landing
account and the crate source win.

## Workflow

1. **Set tracks through the conductor.** Use `Conductor::set_phoneme` / `set_emotion` for single tracks, or `set_phoneme_and_emotion` when both must move together — the combined call is atomic: an invalid side changes neither cache. Each track keeps its own cache and generation counter (`phoneme_cache()` / `emotion_cache()`).
2. **Read the combined face from the shape manager.** `combined_channels()` merges the tracks into one `ChannelValues` map; on a channel collision the emotion track wins — design authoring around that rule instead of fighting it.
3. **Author eyes and blink explicitly.** Eye keys via `set_eye_key`, gaze/open via `set_eye_control(EyeControl{open, gaze_x, gaze_y})` (range-checked), and blink as a `BlinkTrack` of (start, duration) pairs — overlapping blinks are refused; `closed_at(t)` is a deterministic triangle wave.
4. **Place phoneme markers on dialogue timing.** `add_marker(PhonemeMarker{phoneme, start, end, dialogue_line})` and query with `marker_at(time)`; markers carry the dialogue-line timing position, nothing more.
5. **Bake, then play back through the verifying player.** `bake(&ConductorClip, fps)` (clip form) or `bake_frames(&ConductorFrames)` (frame form) produces a headered artefact carrying its SHA-256. Playback goes through `BakedPlayer::load`, which verifies the hash before any frame is served; `frame_at(time)` reproduces frames hold-last.

## Operating Rules

- **Atomicity is the contract.** Never emulate `set_phoneme_and_emotion` with two single-track calls in production code — a failure between them leaves a half-updated face the combined call exists to prevent.
- **Baked artefacts are verified, never trusted.** A tampered or truncated artefact fails `BakedPlayer::load` on its SHA-256; do not add a bypass or a hash-less load path.
- **Emotion wins channel collisions** in `combined_channels()` — a named rule of the landed surface, not a bug to work around silently.
- **Errors are typed and coded** (`ConductorError::code()`); blink overlap, out-of-range gaze, and invalid channel values are refusals, not clamps.

## NOT-YET-COVERED (programme-deferred — not usable capability)

- ZZZ's phoneme inventory, viseme mapping, and shape-channel layout — data-resident (census §6.1), a Phase 4 programme item; this crate conducts caller-supplied channel values, it does not ship ZZZ's inventory.
- Any modification of lumen-viseme or lumen-facestate — the conductor sits above both and neither was modified by the landing.
- Audio-driven phoneme extraction — markers are authored data with dialogue timing; no speech analysis exists in the landed surface.

## Output Contract

Work produced under this skill names the `lumen-face-conductor` surface
it uses, respects its coded refusals, proves determinism the
landed way (twin-run byte/hash identity where the crate emits
an artefact), and never presents a NOT-YET-COVERED item as
available capability.

## Review Checklist

- [ ] Every call named here exists in the landed crate source (primo seat crates/lumen-face-conductor/src/lib.rs).
- [ ] Coded errors handled by code, not message text.
- [ ] Foundation-scope simplifications stated wherever the work touches them (see guide).
- [ ] No NOT-YET-COVERED item used, implied, or documented as available.
- [ ] Determinism proof recorded for any artefact the work emits.
