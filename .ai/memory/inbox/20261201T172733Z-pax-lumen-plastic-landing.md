# Item 8 (Plastic route) — lumen landing completed

The `lumen-plastic` + `lumen-plastic-editor` commit, gated earlier on
base `c836790` and held first by window expiry and then by an
execution-risk flag on the lane clone, landed on lumen main on
2026-12-01 after the Owner cleared the clone by name (09:15 PT).

- Rebase onto main `f3288bec` (Items 1/5/6/9/11/14B/14A + garment had
  landed since the clone was cut): the only conflict was the
  workspace members line in the root `Cargo.toml`, resolved as the
  plain union (plastic crates inserted alphabetically); `Cargo.lock`
  auto-merged. No semantic clash with any landed item.
- The clippy confirmation re-run that the build record left NOT RUN
  (environmental) was executed at landing: it surfaced 3 lints in the
  editor bin target (`needless_range_loop`, 2× identity `map_err`),
  fixed in a separate small commit; clippy then zero, fmt clean.
- Gates on the final base: `cargo test -p lumen-plastic
  -p lumen-plastic-editor` = 18 passed / 0 failed, including the
  doctrine trial (`hand_and_code_paths_freeze_byte_identically` —
  hand-authored and code-authored puppets freeze byte-identically).

Validation commands:
`cargo test -p lumen-plastic -p lumen-plastic-editor`,
`cargo clippy -p lumen-plastic -p lumen-plastic-editor --all-targets`,
`cargo fmt --check -p lumen-plastic -p lumen-plastic-editor`.

Full record: `~/workspace/opentoonz-adaptation-20261201/ITEM8-RECORD.md`
(workspace side, not in this repo).
