# Inbox — exposure-sheet track + Slint editor (OpenToonz adaptation Item 1)

- **Actor:** Pax lane (Owner ruling 2026-12-01 06:00 PT, OpenToonz
  walk Item 1; independence + dual-usability steers 06:01 / 06:09 PT).
- **What landed:**
  - New self-contained shared-core crate `lumen-exposure`: the
    exposure track model (column + cells of asset id / hold span /
    optional mark), the freeze census (typed `TG-CLIP-EXPOSURE-*`
    refusals; a gap or overlap fails), per-frame resolution, and
    the clip-document section IO. Depends only on serde/serde_json;
    neither engine is a dependency of the other — each bundles it.
  - `lumen-engine` consumes it: clip validation runs the census
    (so `freeze_document` is gated on it), `Clip`/`ClipReport`
    carry the tracks and counts, the evaluator resolves each
    track at the clip frame into `Pose.exposure` (the canonical
    pose form gains the array only when non-empty — pinned pose
    hashes of section-less clips are unchanged; blend-graph
    poses carry none, exposure is discrete and never blended).
  - New app crate `lumen-exposure-editor`: the Slint
    exposure-sheet surface. Every mutation is a named,
    serialisable command (`assign-cell`, `extend-hold`,
    `set-mark`, composites) on an inspectable undo/redo stack
    per the estate editor command-stack standard; a command
    whose result fails the census is refused and rolled back.
    No existing Slint editor home existed in the tree
    (lumen-shell is a playback shell), so the surface is a new
    crate; it reads/writes the same clip format — no second
    format.
- **Evidence:** full record at
  `~/workspace/opentoonz-adaptation-20261201/ITEM1-RECORD.md`
  (workspace copy, not in-repo). Gates on this tree in the lane
  sandbox: member crates 222 passed / 13 failed vs baseline
  201 / 13 on `d0b5685` — the 13 are the pre-existing
  environmental lumen-ingest failures (primo-only CMU corpus
  paths); new suites: lumen-exposure 7, engine exposure 6
  (incl. the held-composition frame-diff trial: zero differing
  frames over 0..=120, and planted gap/overlap controls
  tripping at freeze and parse), editor battery 8. fmt clean;
  clippy clean (all targets, eight buildable packages). The
  root `lumen-mcp` package does not build in the lane sandbox
  (ort-sys ONNX Runtime download 403 — environmental).
- **Validation commands:** `cargo test -p lumen-canon
  -p lumen-engine -p lumen-exposure -p lumen-exposure-editor
  -p lumen-ingest -p lumen-lvn -p lumen-render -p lumen-shell
  --no-fail-fast`; `cargo clippy (same set) --all-targets`;
  `cargo fmt --all --check`.
