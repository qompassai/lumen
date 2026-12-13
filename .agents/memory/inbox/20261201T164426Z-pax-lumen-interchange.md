# lumen-interchange landed: XDTS + OCA export (OpenToonz walk Item 14B)

New self-contained shared-core crate `crates/lumen-interchange` (0.1.0):
XDTS export from a clip document's `exposure` section and OCA export
from vector levels + paint layers, each with a machine-readable loss
report (`lumen-interchange-loss/1`). Export only — no importer.

Durable discoveries:

- The XDTS schema (CELSYS/Toei, version 10) has **no frame-rate field**
  anywhere; frame rate is therefore a standing loss-report entry on
  every XDTS export, never silently dropped. Cell marks likewise have
  no XDTS home and are reported per distinct mark.
- XDTS reference writers emit change points, not dense per-frame rows,
  and terminate each track with `SYMBOL_NULL_CELL` at `frame ==
  duration`. An asset id equal to a reserved `SYMBOL_*` string would
  change meaning on read, so the writer refuses it (`INT-XDTS-RESERVED`).
- The crate reads the exposure section from the clip **document**,
  mirroring lumen-exposure's census under `INT-EXP-*` codes, rather
  than depending on the exposure crate (unlanded when this was built).
  If the exposure crate lands and the two readers ever diverge, the
  document contract is the arbiter; a future consolidation should
  delete one reader, not grow a third.
- OCA (RxLab spec 1.3.0): layers are stored bottom-to-top, `endTime`
  is exclusive, layer names must be unique, and there is no alpha-lock
  property (`inheritAlpha` is a different mechanism) — paint layers
  with `lock_alpha` set are a standing loss entry.
- Sandbox build note: the root `lumen-mcp` package cannot build in the
  Muse sandbox — `ort-sys` downloads ONNX Runtime binaries from
  cdn.pyke.io and gets 403. Workspace gates here run
  `--exclude lumen-mcp`; the root package's gates belong on primo.
  Likewise 13 `lumen-ingest` tests read primo-only corpus fixtures
  (`/home/phaedrus/.local/share/pax/...`) and fail anywhere else by
  design.
