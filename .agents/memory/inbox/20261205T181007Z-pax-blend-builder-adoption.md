# Blend-graph builder API — ADOPTED as the format of record and landed on main

- **Ruling:** Owner ruling 2026-12-05 10:06 PT — "Adopt the builder API
  as the blend-graph format of record and land it." This disposes of
  the C-10 proposal of record (builder API form for authoring
  `lumen-blend-graph/1` documents); the disposition
  COORDINATOR-PENDING recorded in the C-10 lane's inbox note
  (`20261205T140442Z-pax-blend-builder-c10.md`) is superseded by this
  adoption.
- **What landed:** the builder API of lane commits `1ca35c9` +
  `af925d4` (lane clone branch `pax/blend-builder-c10-20261205`),
  ported onto main's current layout — since the lane branched, main
  vendored the engine sources into the root package (commit
  `af7f4fa`), so the module lands at the single source of truth:
  - `vendor/lumen-engine/src/blend_build.rs` (sha256 `e5d89040…`,
    byte-identical to the gated lane file) + one registration line in
    `vendor/lumen-engine/src/lib.rs` (`pub mod blend_build;`).
  - `crates/lumen-engine/tests/blend_builder.rs` (sha256 `065e2d1e…`,
    byte-identical) and
    `crates/lumen-engine/examples/dump_builder_graph.rs`.
  The vendored `blend.rs` on main is byte-identical to the lane's, so
  no format code changed; the frozen format `lumen-blend-graph/1` is
  untouched.
- **Gate (re-verified at landing):** the builder-authored C1 worked
  example is byte-identical in canonical form to the hand-written
  document, reproduces the pinned sequence digest
  `a1fc3459ab9c712a7877903c8116fb06dbd9b489f39e8b5e8b8759caff624453`
  and the trial measures (arm step 9.58°, leg swing 1.68° → 18.00°);
  planted controls trip (`LMN-BLD-FREEZE-MISMATCH`,
  `LMN-BLD-PARAM-DUP`, `LMN-BLD-TRACK-INTERP`). Full results in
  `~/workspace/remakes-originals-audit-20261130/commissions/C-10-RECORD.md`
  §8.
- **Still open (unchanged by this landing):** torogao-side adoption
  (C-10 part (b), deferred design of record) and the believability
  verdict pack from a real rig (part (c), NOT RUN — blend-graph output
  remains mechanics-proven only until the Owner's eye gate passes).
