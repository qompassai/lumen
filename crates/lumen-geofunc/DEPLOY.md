# Deployment of record — the durable home (cure, 2026-12-08)

The T1–T3 build ran the probe from a lane seat: the executor venv lived
in the CAS space seat (`~/.local/share/pax/code-any-shape-space-20261208/
venv-exec`), the bridge scripts and work root in the build seat, and the
probe binary was never installed. Cleanup law can delete any of those;
the landed feature must not depend on them. This file is the deployment
of record that cures it (readiness row 17, L9 resumption).

## Layout (primo, per the /opt placement rule)

| Artefact | Durable home |
| --- | --- |
| `geofunc_probe` (release, built from lumen main `039b6fe`) | `/opt/lumen/bin/geofunc_probe` |
| Registry + corpus manifest (data of record; also embedded in the binary, hash-pinned in `registry.rs` / `corpus.rs`) | `/opt/lumen/specs/geofunc/{registry_data.json, corpus_manifest.json}` |
| Publisher corpus inputs (conformance `cases.py` + golden, 25 example `pred.py`) + G-VAL expectations + seed fixture | `/opt/lumen/specs/geofunc/publisher/…`, `/opt/lumen/specs/geofunc/{expectations_gval.json, fixtures/}` |
| Bridge scripts + G-VAL harness (deployed copies of this crate's `bridge/` and `tools/`) | `/opt/lumen/tools/geofunc/` |
| Blender 5.0.1 (pinned executor; binary sha256 `76ee5603…` = the doctor pin) | `/opt/lumen/tools/blender-5.0.1-linux-x64/` |
| Executor venv (Python 3.14; `geofunc==1.0.1`, `geofunc-extra-objects==1.0.1` posture-off, `numpy==2.5.5`, `pillow==13.0.0` — the seat freeze, reproduced exactly) | `/opt/lumen/tools/geofunc-venv/` |
| Bridge paths of record | `/opt/lumen/config/geofunc.env` |
| Job work root | `~/.local/share/lumen-geofunc/work` (state, not a pax seat) |

Why here: the placement rule puts fleet installs under `/opt/<name>/`
(`bin` the only PATH part; `config`/`specs`/`tools` alongside), and the
registry/corpus are versioned data the binary already pins by hash —
`/opt/lumen/specs` is their durable mirror, so a seat deletion can no
longer take the data, the executor, or the binary. The probe still
takes explicit `--blender/--python/--driver/--prepare/--work-root`
flags by design (the bridge never guesses); `config/geofunc.env` names
the values of record.

## Re-verification (2026-12-08, on the cured install)

Run inside a mount namespace with `~/.local/share/pax` bind-hidden
(zero seat entries visible), all paths from `config/geofunc.env`:

- `corpus`: 291 programmes / 25 examples, `registry_sha256`
  `87cf2698…` — G-REG identity holds on the deployed data.
- `doctor`: green — Blender 5.0.1 (sha pin matches), geofunc 1.0.1,
  Landlock ABI 11, sandbox self-test ok.
- G-VAL: the crate's own `run_gval.py` against the deployed publisher
  inputs and expectations — 291 cases, 0 disagreements, 0 examples
  failing VALID, **RUN PASS**.
- Executor spot leg (gear): `run` class OK; output GLB sha256
  byte-identical to the manifest's shipped `pred.glb` expectation.

The torogao bundle copy (`crates/torogao-geofunc`) needs the same cure
when its landing unblocks; it is not covered here.
