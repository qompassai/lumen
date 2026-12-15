# motion-scene-core — the shared state and scene mechanism, as a spec

The semantics of record for the two document formats are the
`torogao-motion-state/1` and `torogao-motion-scene/1` entries in
`torogao-format`'s `FORMATS.md`. This file covers what the crate is, what
an engine must supply, and how two engines are compared.

## What the crate is

- `motion_state`: named states, motion sets, layers, baked crossfades,
  typed parameters, and the whole-set override swap, on integer frames.
- `motion_scene`: several characters under one clock, with shared
  parameters and cross-character cues.
- `clip_seam`: the only thing the two modules need from an engine.

It performs no I/O and reads no clock or random source. It holds no
clips, state sets, or scenes.

## What an engine supplies (`ClipEngine`, `ClipPlayback`)

| Call | Contract |
|---|---|
| `freeze_hash` | Lowercase hex SHA-256 of the canonical document without its freeze block. The canonical writer stays in the engine. |
| `inspect_clip` | Validates; returns name, rig, recorded freeze hash. Refusal codes and messages pass through unchanged. |
| `open_clip` | Returns an immutable, deterministic playback. |
| `frame_span` | First and last frame, inclusive. |
| `has_loop` | Whether the document declares a loop range. |
| `effective_frame` | Wraps in the declared loop, else clamps into the range. Integer in, integer out. |
| `channels` | Numeric channels in document order. |
| `sample` | Channel value at a resolved frame, in f64. |

A state that loops over a clip with no declared loop repeats the whole
inclusive span; that rule is the crate's, not the engine's.

## Housing

The source of truth is `vendor/motion-scene-core/src` in the lumen
repository. The other bundled copy mirrors `src/`, `tests/`, `SPEC.md`,
`vectors.json`, and `reference.json` byte for byte. Neither engine
depends on the other. A change lands in both copies in one act.

## Comparing engines

`vectors.json` holds neutral documents and a 160-frame script.
`reference.json` holds one engine's run of it:

- `structure` (clock, active set, states, every weight, cues) must match
  exactly in every engine. A difference is a defect, never a tolerance.
- `channels` and `clips` match exactly in the engine that wrote the file.
  An engine that stores keys in f32 compares against a bound computed per
  sample from the quantization of the keys it stores, plus `1e-12`.
