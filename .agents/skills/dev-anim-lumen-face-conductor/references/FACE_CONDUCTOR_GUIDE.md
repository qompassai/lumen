# Lumen Face Conductor — dual-track phoneme ∥ emotion conductor — Guide

The deep reference behind `dev-anim-lumen-face-conductor`. SKILL.md is the
operational core; this guide carries the landed surface in
full, the foundation-scope simplifications, and the
programme-deferred remainders. Sources of record: the crate
source on primo (`crates/lumen-face-conductor/src/lib.rs` in the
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

1. **Set tracks through the conductor.** Use `Conductor::set_phoneme` / `set_emotion` for single tracks, or `set_phoneme_and_emotion` when both must move together — the combined call is atomic: an invalid side changes neither cache. Each track keeps its own cache and generation counter (`phoneme_cache()` / `emotion_cache()`).
2. **Read the combined face from the shape manager.** `combined_channels()` merges the tracks into one `ChannelValues` map; on a channel collision the emotion track wins — design authoring around that rule instead of fighting it.
3. **Author eyes and blink explicitly.** Eye keys via `set_eye_key`, gaze/open via `set_eye_control(EyeControl{open, gaze_x, gaze_y})` (range-checked), and blink as a `BlinkTrack` of (start, duration) pairs — overlapping blinks are refused; `closed_at(t)` is a deterministic triangle wave.
4. **Place phoneme markers on dialogue timing.** `add_marker(PhonemeMarker{phoneme, start, end, dialogue_line})` and query with `marker_at(time)`; markers carry the dialogue-line timing position, nothing more.
5. **Bake, then play back through the verifying player.** `bake(&ConductorClip, fps)` (clip form) or `bake_frames(&ConductorFrames)` (frame form) produces a headered artefact carrying its SHA-256. Playback goes through `BakedPlayer::load`, which verifies the hash before any frame is served; `frame_at(time)` reproduces frames hold-last.

## 2. Workflow detail

The crate follows lumen idioms: typed stable-code errors
(`code()` on the error type), `publish = false`, edition 2024,
`#![forbid(unsafe_code)]`, serde/sha2 discipline matching
lumen-viseme / lumen-facestate. Its landed test suite passed
on primo at landing (see child-lumen.md Gates); re-run with
`cargo test -p lumen-face-conductor` (RUSTC_WRAPPER= on primo) before
relying on any surface.

## 3. Foundation-scope simplifications (honest limits)

- **Atomicity is the contract.** Never emulate `set_phoneme_and_emotion` with two single-track calls in production code — a failure between them leaves a half-updated face the combined call exists to prevent.
- **Baked artefacts are verified, never trusted.** A tampered or truncated artefact fails `BakedPlayer::load` on its SHA-256; do not add a bypass or a hash-less load path.
- **Emotion wins channel collisions** in `combined_channels()` — a named rule of the landed surface, not a bug to work around silently.
- **Errors are typed and coded** (`ConductorError::code()`); blink overlap, out-of-range gaze, and invalid channel values are refusals, not clamps.

## 4. NOT-YET-COVERED — programme-deferred remainders

These are named in the census and both parity ledgers as
programme items. They are NOT usable capability and must
never be presented as part of this skill's surface:

- ZZZ's phoneme inventory, viseme mapping, and shape-channel layout — data-resident (census §6.1), a Phase 4 programme item; this crate conducts caller-supplied channel values, it does not ship ZZZ's inventory.
- Any modification of lumen-viseme or lumen-facestate — the conductor sits above both and neither was modified by the landing.
- Audio-driven phoneme extraction — markers are authored data with dialogue timing; no speech analysis exists in the landed surface.

## 5. Failure catalogue

- Treating a coded refusal as a bug and working around it
  (raising a bound, skipping a hash check, clamping a value
  the crate refuses) — every refusal above is a contract.
- Describing the foundation with the ZZZ system's full name
  surface: the census evidence scopes what was built; the
  remainder is programme work, listed in §4.
- Claiming determinism without the twin-run proof the landed
  tests demonstrate.
