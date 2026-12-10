# boneguide folded in as a self-contained shared-core crate

2026-12-09 (Owner ruling, DECISION-RULED `boneguide-repo-home` in the
port's record of record, `BONEGUIDE.md` in the Gumroad programme
workspace): the Bone Guide Rust port (zero-dependency crate, 52/52
tests, measured parity against the original add-on's apply paths)
is folded into this tree at `crates/boneguide/`.

- It is deliberately NOT a workspace member: the root `Cargo.toml`
  carries it in the workspace `exclude` list, so it keeps its own
  toolchain pin (nightly-2026-10-30; the workspace pins
  nightly-2026-09-25) and its own `Cargo.lock`. This is the
  lumen/torogao independence pattern: each engine bundles the crate
  standalone; neither becomes a runtime dependency of the other.
- Source of the fold: `boneguide-port/` commit `1eef9bc` in
  `~/workspace/gumroad-extraction-decisions-20261209/` (hatch).
- Validation (primo, 2026-12-09): inside `crates/boneguide` —
  `cargo fmt --check` clean, `cargo clippy --all-targets --
  -D warnings` clean, `cargo test` 52 passed / 0 failed.
  Workspace gates on the merged tree (brokered, class cpu):
  `cargo fmt --check` clean, `cargo build --workspace` green,
  `cargo test --workspace` 237 passed / 6 failed — the 6 failures
  are all in `crates/lumen-ingest/tests/cure.rs` and are
  PRE-EXISTING: a control run of the same target on a pristine
  worktree of the base commit (9d5035a) fails identically
  (0 passed / 6 failed). Cause: the tests read a CMU corpus at
  `~/.local/share/pax/ingest-corpus-cmu-20261130/`, which does not
  exist on primo (seat absent). Unrelated to this fold.
