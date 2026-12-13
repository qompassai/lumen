# lumen-composite + lumen-composite-editor landed (Item 5)

Date: 2026-12-01. Source: OpenToonz adaptation walk Item 5 lane.
Full record: `~/workspace/opentoonz-adaptation-20261201/ITEM5-RECORD.md`.

## What

- `crates/lumen-composite` — a self-contained shared-core
  composite graph crate (format `lumen-composite/1`): curated
  10-op node set (input, blend, grade, blur, glow, bokeh, warp,
  matte, key_mix, grain), linear-light f32 frames, deterministic
  evaluation, total validation at freeze (unknown op, dangling
  edge, cycle, missing slot/output are typed refusals). No
  engine dependencies: lumen and torogao bundle it
  independently.
- `crates/lumen-composite-editor` — Slint schematic editor over
  a command-stack core (all mutations via named data-carrying
  commands; parity with the data format proven by test).

## Evidence

- Landings on main: `67d7d89c` (composite), `a6ef2234`
  (editor). Remote tree read back and blob-compared against
  the local gated tree: 15 files, zero mismatches.
- Validation: `cargo test -p lumen-composite` 21/21,
  `cargo test -p lumen-composite-editor` 8/8, on base
  `c836790c`; fmt clean; clippy clean for lumen-composite,
  HELD-UNTESTED (fleet build contention) for the editor.
- Build note: this VM's cargo needs `RUSTC_WRAPPER=` emptied
  (sccache wrapper fails on this graph) and `~/.cargo/bin` on
  PATH in non-interactive shells.
