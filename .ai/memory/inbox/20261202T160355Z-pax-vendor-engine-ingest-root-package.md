# Vendor lumen-canon/-engine/-exposure/-ingest into the lumen-mcp root package

Owner ruling 2026-12-02 (Decision Walk #2, tap 06:45 PT): vendor
engine+ingest into the root package, then re-fire the crates.io +
MCP Registry publish of lumen-mcp 0.2.0. Publishing lumen-canon
0.1.1 was explicitly NOT the ruling; the version pin stays 0.2.0.

## Why

`cargo publish --dry-run -p lumen-mcp` on live main failed:
`failed to select a version for the requirement lumen-canon =
"^0.1.1"` (crates.io carries only lumen-canon 1.0.0/1.0.1).
The root package depended on path crates lumen-canon 0.1.1,
lumen-engine 0.1.0 and lumen-ingest 0.1.0; engine also drags
lumen-exposure 0.1.0 and ingest drags engine. Engine/ingest are
`publish = false` by design (internal crates; the crates.io
lumen-engine 0.1.0 is a third party's). Cargo never ships
path-dependency sources in a package (verified by prototype), so
the four crates' sources had to become part of the root package's
own file set.

## What changed

- `git mv` (byte-identical renames): `crates/lumen-canon/src`,
  `crates/lumen-engine/src`, `crates/lumen-exposure/src` ->
  `vendor/<crate>/src`; `crates/lumen-ingest/{src,mappings,
  profiles,rigs,exports}` -> `vendor/lumen-ingest/`. Single source
  of truth: the workspace crates now point their `[lib] path` at
  `../../vendor/<crate>/src/lib.rs`, so workspace development,
  tests and the editor crates are unchanged in behaviour.
- One content edit inside the moved sources: the
  `#![forbid(unsafe_code)]` inner attribute removed from the
  engine/ingest/exposure lib.rs (illegal inside a `#[path]`
  module). Standalone, each crate's `[lints.rust] unsafe_code =
  "forbid"` still applies; vendored, the root crate's own forbid
  applies. Canon's lib.rs never had the attribute.
- Root `src/lib.rs`: the four codebases are mounted with
  `#[path = "../vendor/<crate>/src/lib.rs"]` as modules
  `canon_record`, `engine`, `exposure`, `ingest_core`, plus
  re-export shims (`extern crate self as lumen_engine` /
  `lumen_exposure`, module and root-item re-exports) so the
  vendored sources compile unedited — their internal
  `lumen_engine::`, `lumen_exposure::` and `crate::` spellings
  resolve exactly as they did standalone.
- Root `Cargo.toml`: the three path dependencies removed (with an
  explanatory comment); `Cargo.lock` updated accordingly (root
  package entry only). Version unchanged: 0.2.0.
- Root usage sites repointed: `src/canon.rs`, `src/engine_record.rs`,
  `src/ingest.rs`, `src/main.rs`, `tests/{canon,canon_convert,
  cli_parity,engine_record_stdio,engine_stdio}.rs`.
- Data-path fixes in tests: `crates/lumen-ingest/tests/{controls,
  smd_controls}.rs` include_str! paths and
  `tests/cli_parity.rs` fixture paths now point at
  `vendor/lumen-ingest/{profiles,mappings}`.
- Formatting: rustfmt applied to the hand-edited root/test files
  only (import placement and line wraps where the repointed paths
  lengthened lines). The vendored sources were deliberately NOT
  reformatted: checked through the root package they show
  style-edition diffs, but they are clean under their own crates'
  checks and stay byte-identical renames. (Live main is itself
  not fmt-clean: pptr_clip.rs, tests/agent_card_census.rs and
  tests/surface_map.rs already diff.)

## Validation

- `cargo test -p lumen-canon -p lumen-engine -p lumen-exposure
  -p lumen-ingest`: green except `lumen-ingest --test cure` 6/6,
  which fails identically on pristine main (it reads a primo-only
  corpus at ~/.local/share/pax/ingest-corpus-cmu-20261130).
- `cargo test --workspace --exclude lumen-mcp`: same single
  pre-existing environmental failure set, nothing else.
- `cargo test -p lumen-mcp`: 415 passed / 1 failed. The one
  failure, `fold_configured_status_and_models_keep_lumen_shape`,
  fails identically on pristine main: the Chain-3 cure (00fe1ce,
  landed 2026-12-02) made MCP-startup admission lazy, so a fresh
  `lumen_status` reports `admitted_models: []` until a model is
  checked; the test still expects the eager roster. Unrelated to
  this change; reported, not fixed here.
- VM test scaffolding (not part of the tree): the sandbox cannot
  fetch ort's prebuilt ONNX Runtime (CDN 403), so tests ran
  against the official onnxruntime 1.28.0 wheel library via
  ORT_LIB_LOCATION + ORT_PREFER_DYNAMIC_LINK=1 and an rpath flag
  replicating primo's loader visibility. The gate of record is
  the primo full-suite run on the landed tree.
