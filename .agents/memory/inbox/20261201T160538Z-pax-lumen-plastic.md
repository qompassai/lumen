# lumen-plastic: bone-skinned 2D mesh deformer + command-stack editor

Discovery (2026-12-01, OpenToonz adaptation walk Item 8, §2.8):
the estate gained the Plastic route as an *additional* 2D
technique — a bone-skinned mesh deformer over paint/raster
documents, adapted mechanism-level from OpenToonz's Plastic
tool. It does not replace the rig / sprite-to-3D routes; its
recorded limits are flat 2D warp, weak for true rotation,
volume, and large-amplitude performance.

What landed:

- `crates/lumen-plastic` — the shared-core deformer.
  Document format `lumen-plastic/1`: triangulated mesh,
  bones with angle limits (parent indices precede children),
  sparse per-vertex skin weights (sum 1 ± 1e-4), per-vertex
  rigidity (evaluated = rest + (1 − rigidity) · (skinned −
  rest)), bone angle tracks + root translation keys sampled
  hold/linear, frozen by SHA-256 over canonical JSON (same
  canonical law as lumen-engine). `Puppet::evaluate(frame)`
  is a pure function; limit clamps are reported as
  `LimitEvent`s, never silent.
- `crates/lumen-plastic-editor` — the by-hand parity surface
  under the editor command-stack standard: every mutation a
  named `Command` with before/after data payloads, validated
  before commit, exact undo/redo; gesture builders for grid
  generation, vertex/bone removal, weight and rigidity
  painting; a Slint surface (estate pin 1.19.1) over the same
  `Editor::execute` path. Note: no package-level
  `unsafe_code = "forbid"` lint here — Slint's generated
  `#[allow(unsafe_code)]` turns it into E0453 in the bin
  target (same note as lumen-shell); the lib keeps its own
  `#![forbid(unsafe_code)]`.
- The paint-side binding lives torogao-side in
  `torogao-plastic` (NTRanch tree): a puppet's `source`
  binding is derived from a live torogao-paint document's
  saved container hash, so the crates stay independent —
  neither tree depends on the other.

Evidence: planted controls in `crates/lumen-plastic/tests/controls.rs`
(computed displacement, rigidity pin, clamp reporting, chain
FK, twin-run byte-identity, coded refusals); the doctrine
trial in `crates/lumen-plastic-editor/tests/trial.rs` authors
one breathing + sway puppet by hand (commands) and as data
(struct) and asserts byte-identical frozen documents.

Validation: `cargo test -p lumen-plastic -p lumen-plastic-editor`,
`cargo clippy -p lumen-plastic -p lumen-plastic-editor --all-targets`,
`cargo fmt --check`. Record of the lane:
`~/workspace/opentoonz-adaptation-20261201/ITEM8-RECORD.md`.
