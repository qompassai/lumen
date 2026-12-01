# Viseme contracts lifted to shared core (crates/lumen-viseme)

2026-12-01, OpenToonz adaptation walk Item 11 (Owner ruling
2026-12-01 06:14 PT). The estate's viseme contracts — Rhubarb
cue parsing, the `torogao-viseme-map/1` table, the deterministic
60 Hz bake — were lifted from `torogao-viseme` (NTRanch/torogao)
into the new self-contained shared-core crate `crates/lumen-viseme`,
contracts unchanged (format ids `torogao-viseme/1`,
`torogao-viseme-map/1`, `torogao-viseme-track/1` do not rename).

Durable facts:

- Independence: neither engine depends on the other. The table is
  carried byte-identically in both crates and pinned by the
  recorded canonical SHA-256 (`MAP_JSON_SHA256` in each crate's
  `src/map.rs`, asserted by both test suites); both crates bake a
  shared neutral fixture to the same recorded track hash
  (`tests/conformance_tests.rs` in both). Amending the table or
  the bake law is a deliberate two-tree act.
- `CONVERTER_VERSION` is a pinned constant ("0.5.3") in both
  crates, not a host package version: torogao's bake previously
  emitted its workspace version, which drifted 0.5.0 → 0.5.3 on
  workspace bumps with no bake-law change. The pin keeps baked
  tracks byte-identical across the lift (verified: unmodified
  torogao crate and lifted lumen crate produce byte-identical
  output on the fixture, SHA-256
  3a42104015f7f71e6d05c12364b5c46e91620463de1be5d62549a0769e2e7e23).
- Evidence / validation: `cargo test -p lumen-viseme` (25 tests),
  `cargo test -p torogao-viseme` on the torogao side (25 tests),
  full lumen workspace suite re-measured on the landing base.
  Lane record: `~/workspace/opentoonz-adaptation-20261201/ITEM11-RECORD.md`.
- Affected paths: `crates/lumen-viseme/**`, workspace `Cargo.toml`
  (members), `Cargo.lock`.
