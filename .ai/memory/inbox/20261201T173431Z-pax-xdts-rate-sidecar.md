# lumen-interchange — XDTS rate sidecar + Item 14B decision-walk rulings

**Date:** 2026-12-01 · **Lane:** OpenToonz adaptation Item 14B
follow-on (decision walk, Owner rulings 2026-12-01 09:01–09:07 PT)

## What changed (crate `lumen-interchange` only)

- **XDTS rate sidecar** (`src/xdts_sidecar.rs`, format
  `lumen-interchange-xdts-sidecar/1`): written beside every XDTS
  export as `<out>.sidecar.json` (the crate's `<out>.loss.json`
  convention). Canonical JSON — twin exports byte-identical,
  sidecar included — carrying the exact rate `{num, den}` (the clip
  document's native pair), the XDTS document's SHA-256, and a
  sidecar self-hash over its own contents (a rate edit breaks it).
  `export_xdts_bundle` + `XdtsExport::write_to` write document,
  loss report, then sidecar last; a failed write is the typed
  refusal `INT-XDTS-IO` — an XDTS export without its sidecar is a
  failed export. `parse_xdts_with_sidecar` verifies the pairing
  when a sidecar is present (`INT-XDTS-SIDECAR-MISMATCH` on any
  mismatch — tamper or swap), applies the exact rate, and reads
  legacy sidecar-less files with the rate unknown, never refused.
  The loss report's frame-rate entry is now disposition
  `carried-by-sidecar` (`LossDisposition::CarriedBySidecar`);
  lost entries serialize exactly as before.
- **Reserved-symbol rename opt-in** (walk #2, as amended):
  `XdtsOptions.allow_symbol_rename` / CLI `--allow-symbol-rename`,
  default off = the standing `INT-XDTS-RESERVED` refusal. On: a
  reserved id is written as `CELL_<id>` (never itself reserved,
  injective); a renamed target that already exists in the document
  refuses `INT-XDTS-RENAME-COLLISION`. Every rename is a
  `symbol-rename` loss entry naming both ids; the round-trip then
  carries the renamed ids — the flag's documented cost.
- **OCA refusal enumeration** (walks #3/#4): duplicate layer names
  refuse once, naming every collision group with its layer indices
  (`INT-OCA-DUP-LAYER`); mixed-media layers refuse once, naming
  each layer with the frame ranges of each kind
  (`INT-OCA-MIXED-MEDIA`).
- **Quantified width flattening** (walk #5): the
  `stroke-width-profile` loss entry now carries each flattened
  stroke's min/mean/max. Exported widths unchanged (peak) — the
  trial's OCA document and media hashes are byte-identical to the
  pre-change landing's.
- **OCA bundle meta** (walk #8): every bundle carries
  `lumen_meta.json` (`lumen-interchange-oca-meta/1`) at the bundle
  root — document SHA-256, exporter + version, format versions,
  loss-report name. `read_oca_meta` verifies the hash against the
  bundle's own document before surfacing it
  (`INT-OCA-META-MISMATCH`); absence reads as `None`.
- **`examples/retrial_item1_scene.rs`** (walk #7): Item 1's
  restaged held-composition scene ("exposure-test", 60/1,
  0..=120, head-cel holds 40/40/41) exported both ways and read
  back — no divergence between the exposure document contract and
  this crate's reading. Hashes pinned in the adaptation record.

## Validation

- `cargo test -p lumen-interchange`: 44 passed / 0 failed
  (25 unit + 19 conformance; the pre-change count was 26).
- `cargo fmt --all -- --check`: clean. `cargo clippy -p
  lumen-interchange --all-targets`: clean.
- Workspace suite on the landing base (walk #6 gate):
  `cargo test --workspace --exclude lumen-mcp --no-fail-fast` —
  393 passed / 13 failed / 0 ignored; the 13 failures are exactly
  the known `lumen-ingest` primo-corpus environmental set,
  compared by name. `lumen-mcp` NOT RUN (environmental ort-sys
  403), as before.

Full record: `~/workspace/opentoonz-adaptation-20261201/ITEM14B-RECORD.md`
("Rate sidecar" and "Decision walk" sections).
