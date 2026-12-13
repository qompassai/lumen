# Fold test expectation updated to lazy admission (2026-12-02)

`tests/generation.rs::fold_configured_status_and_models_keep_lumen_shape`
expected the pre-cure eager admission shape (`admitted_models ==
["iris", "wai"]` on a first-call `lumen_status`). The Chain-3 cure
`00fe1ce` (2026-12-02) made MCP-startup admission lazy by design, so
the test failed on live main, identically on a pristine clone —
the code was right, the expectation was stale.

The test now encodes the lazy contract as designed:

- first-call status: `admission_mode == "lazy"`,
  `admitted_models == []` (nothing is hashed at startup; admission
  is computed only when a generation job selects a model, in full,
  before any generation executes);
- models face: both registrations listed with
  `hash_check == "not_checked"`, `not_admitted == []`.

Regression property, verified by mutation: reverting the serve path
(`generation_state_from_setup` in `src/main.rs`) to eager
`generation::setup()` makes the updated test fail
(`admission_mode` left `"eager"` vs right `"lazy"`). The
fold-on-selection half of the contract is covered in-process by
`src/generation/tests/lazy.rs`.

Evidence (primo, gate of record): reproduction on live main
`af7f4fa7` — panic at tests/generation.rs:295, left `[]`, right
`["iris", "wai"]`. After the fix, full workspace suite:
1157 passed / 0 failed / 8 ignored (was 1156 / 1 / 8).

Validation commands:

- `cargo test --test generation fold_configured_status_and_models_keep_lumen_shape -- --exact`
- `cargo test --workspace --no-fail-fast`

Test-only change; no version bump. Owner ruling 2026-12-02 09:27 PT.
