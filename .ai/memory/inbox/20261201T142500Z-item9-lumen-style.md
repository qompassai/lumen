# lumen-style: shared style tables landed (OpenToonz walk Item 9)

`crates/lumen-style` is a new self-contained shared-core crate
implementing `lumen-style-table/1`: named styles (colour /
texture reference) in studio and scene scopes, referenced by ID
instead of baked colour values; scene shadows studio at
resolution; colour styles may carry animation curves
(piecewise-linear, held outside the key range) resolved as a pure
function of (table, id, frame). Freeze = canonical bytes + SHA-256
(same canonical byte form as lumen-vector); the freeze census
(`Resolver::freeze_census`) refuses any reference set containing
an unresolved ID with `STY-201`.

Governance over lumen-vector levels lives in `govern.rs`:
`govern_level` re-issues a level with shared-governed palette
entries replaced at a frame — palette-only transformation
(strokes byte-identical, proven in tests). A texture-typed style
governing a colour slot is a typed refusal (`STY-206`).

Evidence: `cargo test -p lumen-style` 14 passed (incl. planted
unknown-ID / duplicate / malformed-curve controls); trial example
`trial_lighting` migrates the Item 2 trial character to studio
governance and produces day/dusk/night states from table edits
alone (day→night: 79,922 px changed, 0 outside the edited
styles' coverage).

Affected paths: `Cargo.toml` (workspace members), `Cargo.lock`,
`crates/lumen-style/**`.
Validation: `cargo test -p lumen-style -p lumen-vector`,
`cargo clippy -p lumen-style --all-targets` (0 warnings),
`cargo fmt -p lumen-style -- --check`.
