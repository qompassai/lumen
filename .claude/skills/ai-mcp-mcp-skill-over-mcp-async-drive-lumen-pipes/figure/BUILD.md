# Explainer figure — SK-0026 · The Five-Station Spine

**Object.** The Describe-Propose-Freeze-Emit-Prove spine as a five-station production line: station blocks behind a conveyor spine, a freeze press over station 3, an emitter chimney at station 4, a prove gauge tower at station 5, a workpiece slab shown at one station per stage, and a lane gate with stamp block at the intake end.

**Mechanism.** Stage buttons walk the slab station to station, each readout carrying that station's law from the skill (written record before generation; proposal is not an asset, canon only by D-629 ruling; pin compared before the table is written; named deterministic emitters; run-record CONFORMS exit 0 / REVIEW exit 4). The lane selector feeds the gate sfw (accepted, exit 0), nsfw (lane_mismatch, exit 3) and missing label (lane_unclassified, exit 3, fail closed), with the gate lamp flipping red and the run leaving inputs byte-identical.

**Declared joints.** none

**Named stand-ins.** none

## Gates (evidence in `evidence/`)

- Geometric audit: **PASS** —
  382 faces, 23 solids,
  0 depth splits, findings: 0.
  Per-pose support / penetration / interpenetration /
  depth-order detail in `evidence/audit.json`.
- Planted controls (engine-level, run for every figure):
  floated solid, penetrating route, void leader anchor,
  interpenetrating solid, sabotaged draw order — each caught by
  its named check; the honest figure passes. Suite:
  `skill-explainers-20261223/engine/controls.py` (6/6,
  re-run before batch 1: 6/6).
- Visual verification: headless-Chromium captures in
  `evidence/` (both themes at rest, every control driven,
  zooms), console errors 0, pixel census clean
  (`evidence/capture.json`); captures read by eye before
  install.

## Artefact

- `explainer.html` sha256 `11ed9a81ac6f25872736ac10ed52a16569410084b533535d49fb823e2871f8d8`
- One standalone HTML file; renders in light and dark from the
  same drawing (CSS variables), print forces light, reduced
  motion disables transitions.
- Built with the estate explainer engine
  (`skill-explainers-20261223/engine/`, SK-0693 discipline),
  sweep batch 1 (2026-12-23).
