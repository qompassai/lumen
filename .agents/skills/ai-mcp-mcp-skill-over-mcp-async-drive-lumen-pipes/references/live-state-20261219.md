# Live state of record — lumen SFW pipes refresh, 2026-12-19

GQ-05 wave-3 refresh. Every fact below was read firsthand on
primo in this act (via `primo-ssh`, read-only) or on hatch.
Defect list of record: hatch
`~/workspace/fleet-grill-evaluation-20261219/L04-lumen.md`.

## Install (primo /opt/lumen)

- `lumen --version` → `lumen 0.4.0`; `/opt/lumen/bin/lumen`
  sha256 `80613b68883a90a33163a3f211f596fb1771827e3ae6444b5efd96a82cc3b47f`
  (unchanged since the 2026-12-16 live probe: 0.4.0, 32 tools).
- Installed `/opt/lumen/specs/server.json`: top-level version
  0.4.0, package entry 0.3.0 (install stale). Repo main cured
  the package entry at `29b0174`.
- Installed `/opt/lumen/specs/agent-card.json` (generated
  2026-12-11, sourceCommit `27da6c0`) lists exactly 32 tool
  names, agreeing with the 2026-12-16 probe.
- `/opt/lumen/bin/geofunc_probe` sha256 `ae73b5d1…` (T4);
  pre-T4 backup `geofunc_probe.bak-20261218-preT4` is the old
  pin `2d25b6c8…`. Torogao's copy `/opt/torogao/bin/geofunc_probe`
  is `03bc45df…` (did not take T4).
- No `/opt/lumen/bin/lumen-factory` exists. The factory binary
  is `/opt/lumen/tools/lumen-factory` sha256 `c4986360…`;
  `/opt/lumen/tools/lumen-gl-oracle` sha256 `38643bd4…`.
- GeoFunc registry `/opt/lumen/specs/geofunc/registry_data.json`
  sha256 `87cf2698…` — the skill pin still holds.

## Serve state (the honest caveat)

A fresh stdio probe of the installed binary on 2026-12-19 was
refused at startup: `AtelierError ProfileRootInvalid` —
`profiles.qompass.source_roots[0]`
(`/home/phaedrus/.local/share/lumen/qompass/src`) cannot be
canonicalized. The live config primo
`~/.config/lumen/lumen.toml` was migrated 2026-12-16
(backup `lumen.toml.bak-20261216-atelier`) from
`~/.local/share/atelier/…` roots to `~/.local/share/lumen/…`
roots; neither tree exists on primo now. Under a clean HOME
(no config) the same binary starts and answers in the modern
era (it demands the `_meta` protocol fields) — the binary is
sound; the configured profile roots are missing. The 32-tool
count therefore stands on the 2026-12-16 probe of record,
not on a fresh probe.

## Tree (primo ~/.GH/Qompass/lumen)

- main HEAD `18b74dd` (geofunc T4 parts export, 2026-12-18),
  after `841bdf3` (FBX-ingest merge) and `29b0174`
  (server.json package 0.4.0).
- `scripts/pipes/` (check_lane.py, canon_census.py,
  run_record.py, sweep_variants.py, asset_record_check.py,
  author_fixtures.py, enemy_genesis.py, fx_eval.py) and
  `docs/pipes/PIPES.md` are on main.
- No local branch `pax/lumen-sfw-pipes`; remote ref
  `origin/pax/lumen-sfw-pipes` @ `ead24cb`. The worktree
  `~/.local/share/pax/sfw-pipes-20261103/` does not exist.
- F7 branch `pax/buildout-f7-parity-20261201` @ `7359318`:
  `merge-base --is-ancestor` against main FAILS (not merged).
- 2026-12-19 branches (all based on `18b74dd`, all pushed per
  `git ls-remote`, none in main):
  - `pax/foundry-builder-20261219` @ `0cb3ac8` — tools/foundry/
  - `pax/physics-atelier-lumen-20261219` @ `38602ba` — stacked
    on the foundry branch; tools/foundry springs files
  - `pax/avatar-transfer-adapter-20261219` @ `c712718` —
    crates/lumen-avatar-transfer
  - `pax/sprite-motion-fold-lumen-20261219` @ `e54faa5` —
    crates/sprite-motion-core + crates/lumen-sprite-motion
    (pushed — supersedes L04's "no remote counterpart" line)
  - `pax/dfec-lumen-equivalent-20261219` @ `e99cfc9` —
    crates/lumen-facestate DFEC modules + tests; the mirror
    checkout currently sits on this branch with uncommitted
    edits to `server.json` and `.well-known/agent-card.json`
- `crates/lumen-factory` on main: code-first character
  factory (lib contract per PHASE1-CENSUS §1) with bins
  gltf_ingest / gltf_rig / pmx_census / pmx_convert.
- `crates/lumen-facestate` already exists on main (F4 hookup
  `a44efb4`); the DFEC branch adds the DFEC modules/tests.
