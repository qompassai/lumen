# lumen-viseme

The shared-core home of the estate's viseme contracts:
lip sync baked at authoring time. Rhubarb Lip Sync
analyses an existing recording and emits timed
mouth-shape cues; this crate converts a cue file into a
60 Hz morph-weight track over the governed Fac_ mouth
channels. The oracle runs at authoring time only — what
ships is the baked track, and the runtime never depends
on Rhubarb.

Origin: lifted 2026-12-01 from `torogao-viseme`
(NTRanch/torogao) under the OpenToonz adaptation walk
Item 11 ruling, contracts unchanged — the cue format,
the mapping table, the bake law, the error codes, and
the provenance names (`torogao-viseme/1`,
`torogao-viseme-map/1`, `torogao-viseme-track/1`) are
the contracts of record and do not rename with the
lift. The mechanism is generic (Rhubarb's shape set →
mouth morph weights); no torogao content crosses with
it. Torogao's crate carries the same contracts
identically (see "One governing table" below), so each
engine bundles the converter independently and neither
engine is a dependency of the other.

## The oracle of record

- **Tool:** Rhubarb Lip Sync, by Daniel Wolf —
  <https://github.com/DanielSWolf/rhubarb-lip-sync>
- **Version of record:** 1.14.0 (release of 2025-04-03).
  Linux release archive SHA-256:
  `a9a9074862cff47b2d59b8bf399a678a3b0b74f9452ad6ad94cb292913dd8667`.
- **Licence:** MIT. Verified from the licence file
  inside the release archive itself (`LICENSE.md`:
  "Rhubarb Lip Sync is released under the MIT License",
  copyright Daniel Wolf; the same file confirms the
  mouth-shape images are MIT — the author's Dec 2024
  clarification the survey cited). Rhubarb's own summary
  adds that lip-sync data produced by running it belongs
  to the user alone.
- **Invocation of record:**
  `rhubarb -f json --extendedShapes GHX -o cues.json <recording.wav>`
  (JSON cues with explicit end times; the full A–H + X
  shape set).

Nothing here synthesises speech. The oracle consumes
recordings that already exist, and this crate consumes
the oracle's cue files. Audio is handled as files,
never played (the audio silence rule).

## What the crate does

`viseme-bake <cue-file> <track-file> [--duration <seconds>]`

1. Parses a Rhubarb cue file (JSON, or TSV by the same
   laws — see `src/cue.rs`). Validation is total: sorted,
   non-overlapping, finite cues or a typed `TV-` failure.
   An unknown shape token is a loud error
   (`TV-CUE-UNMAPPED-SHAPE`), never a substitution.
2. Resolves each shape through the mapping table
   (below) onto Fac_ mouth channel weights.
3. Bakes `torogao-viseme-track/1`: a face-group track
   document in the motion-clip spec's shape (§4.3 scalar
   tracks; §6 provenance naming converter
   `torogao-viseme/1`, source class `converted`, and the
   cue file's SHA-256). The bake law — 60 Hz sampling,
   `round(t × 60)`, stepped keys, rest gaps, counted
   sub-frame drops — is stated normatively in
   `src/bake.rs`. Same cue file in, byte-identical track
   out.

Each engine binds the baked track's named channels to
its own facestate morphs (torogao's Fac_ morph set;
lumen-engine's declared face morphs). The bake law
depends only on the cue list and the map.

No frame map is recorded: a cue sheet is continuous-time
data, not a frame sequence, so no frame retime happened
(motion-clip spec §6.2); the sampling law above is this
converter's named retime.

## The mapping table (`torogao-viseme-map/1`)

`data/viseme-map-1.json` — data, not code. Every Rhubarb
shape (rows) carries an explicit weight for every
governed Fac_ mouth channel (columns, the `mmd-profile/1`
vocabulary): Aa, Ee, Ii, L_Down, L_In, L_Out, L_Up, Oo,
R_Down, R_In, R_Out, R_Up, Uu. A missing row or cell is
a load-time failure, never a silent zero; the zeros in
the table are authored zeros. Retuning a weight amends
the data and bumps the map id.

Weights are authored against Rhubarb's own shape
definitions (its README's mouth-shape table):

- **X** (idle, relaxed closed) and **A** (closed with lip
  pressure, P/B/M): all zeros. The Fac_ vocabulary has no
  lip-press morph, so closure is the zero state; A and X
  remain distinct cues in the sheet even where their
  weights coincide.
- **B** (slightly open, clenched teeth; EE): Aa 0.20,
  Ee 0.30, Ii 0.10 — a narrow opening with teeth spread.
- **C** (open; EH/AE): Ee 0.50, Aa 0.40.
- **D** (wide open; AA): Aa 1.00, with L/R_Down 0.10 for
  the jaw-drop drag on the lip corners.
- **E** (slightly rounded; AO/ER — never wider than C):
  Oo 0.80, Aa 0.25, Uu 0.20.
- **F** (puckered; UW/OW/W): Uu 1.00, L/R_In 0.30
  (corners drawn in), Oo 0.15.
- **G** (upper teeth on lower lip; F/V): L/R_Down 0.45,
  L/R_In 0.25 (lower lip drawn in under the teeth),
  Aa 0.15.
- **H** (tongue raised; L — open between C and D):
  Aa 0.55, Ee 0.20. The Fac_ vocabulary has no tongue
  morph; the shape reads through its openness.

## One governing table

The independence ruling forbids a cross-repo build
dependency, so the table is carried identically in this
crate and in torogao's `torogao-viseme` rather than
imported. It stays one table in fact, mechanically:
both suites assert their embedded copy hashes to the
recorded canonical constant (`MAP_JSON_SHA256` in
`src/map.rs`), and both bake a shared neutral fixture
cue file to the same recorded track hash
(`tests/conformance_tests.rs`). A unilateral edit in
either tree fails that tree's own tests. Amending the
table or the bake law is a deliberate act in both trees
in the same act — data, map id or `CONVERTER_VERSION`,
and the recorded hashes together.

## Dual surface

- **Code surface:** the library API plus the
  `viseme-bake` CLI — every input is data (the cue file,
  the table document, the optional duration), every
  parameter exact, the output byte-reproducible. This is
  the surgical surface, model-agnostic.
- **Hand surface:** the mapping table itself — a human
  retunes lip sync by editing `data/viseme-map-1.json`
  as data and re-baking; no code changes for a retune,
  and the validation refuses an incomplete or
  out-of-range table loudly. There is no graphical
  editor for the table; the hand surface is the table
  document level, stated plainly.

## Bounds and errors

Input bounds are named constants (`INPUT_BYTES_MAX`,
`CUES_MAX`, `TIMELINE_SECONDS_MAX`, `FRAMES_MAX`).
Failures are typed `TV-` errors (`src/error.rs`): cue
malformation, overlap, unmapped shape, invalid map,
invalid duration, I/O. Nothing panics on untrusted
input, and nothing degrades silently.
