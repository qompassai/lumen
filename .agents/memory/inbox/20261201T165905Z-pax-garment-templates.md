# Garment + hair template tooling — lumen-garment (Pax lane, 2026-12-01)

New shared-core crate `crates/lumen-garment`: the
`garment-template/1` + `hair-template/1` family — parametric
pattern data (panels, measurements relative to a closed
body-quantity vocabulary, bounded fit parameters, material
slots bound to lumen-style-table/1 ids), a pure binding to
`resolved-garment/1` / `resolved-hair/1` concrete
measurements, freeze hashes, and catalogue tooling
(`garment-cat` CLI: list/get/validate/census/resolve/hash).
Field-strict, fail-closed, twin-run deterministic — the
lumen-style pattern. Seed catalogue: a generic classic
brief + a generic bob (character-derived templates live
NTRanch-side only, Bloch). Torogao carries its own
independent implementation (torogao-garment) pinned to this
one by cross-implementation hash agreement tests.
Format of record: garment-templates programme FORMAT.md.
Gates: 16/16 crate tests incl. planted refusals and the
hand-vs-code dual-usability parity trial; clippy/fmt clean.
