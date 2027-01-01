---
name: ai-mcp-mcp-skill-over-mcp-async-drive-lumen
description: >-
  Drive lumen, the estate's game engine and torogao's
  sibling, from its /opt install: the lumen MCP face, lumen-factory,
  the GeoFunc geometry host (geofunc_probe, registry at
  /opt/lumen/specs/geofunc), and the host-state caveat that blocks
  serve smoke on primo. Use when a lane needs lumen's installed
  surface, its version of record, or the GeoFunc durable home.
  Trigger keywords: lumen, lumen-factory, geofunc_probe,
  lumen-policy, /opt/lumen.
compatibility: Requires the lumen install of record under /opt/lumen (the lumen MCP face, lumen-factory, and the GeoFunc geometry host with its registry at /opt/lumen/specs/geofunc), probed live on primo.
metadata:
  origin_lane: qompassai
  content_label: sfw
---

# Lumen — engine (install of record)

## Install of record (/opt) — 2026-12-08

- Binary: `/opt/lumen/bin/lumen` (sha256 `94f55fe1…`).
  Version of record: **0.3.0** per the installed pair
  (`/opt/lumen/specs/server.json`: Lumen / ai.qompass/lumen;
  card joins it). The repo card and the fleet MANIFEST
  say 0.2.0 — a documented disagreement; the installed
  pair governs.
- Refreshed 2026-12-16 (supersedes the version and pin
  above): live probe (bare `lumen`, modern-era
  `server/discover` + `tools/list`) reports server
  version **0.4.0** and **32 tools**; binary sha256 is
  now `80613b68…`. The installed pair now disagrees
  internally: server.json's top-level version is 0.4.0
  while its package entry still says 0.3.0, and the
  agent card (0.4.0) was generated 2026-12-11 — cite
  the live probe for the surface. The `geofunc_probe`
  pin below was cured 2026-12-20 (M-3): it had named
  the pre-T4 backup's hash (`2d25b6c8…`); it now pins
  lumen's own live build (`ae73b5d1…`), verified
  firsthand on primo the same day.
- Also in /opt: `/opt/lumen/bin/lumen-factory`,
  `/opt/lumen/bin/geofunc_probe` (sha256 `ae73b5d1…`),
  `/opt/lumen/tools/lumen-gl-oracle`.
- Config of record: `/opt/lumen/config/lumen-policy.toml`
  and `/opt/lumen/config/geofunc.env`.
- GeoFunc durable home (L9 cure, 2026-12-08): registry +
  corpus at `/opt/lumen/specs/geofunc/` (registry sha256
  `87cf2698…`, == the compiled pin), venv at
  `/opt/lumen/tools/geofunc-venv/`, pinned Blender 5.0.1
  at `/opt/lumen/tools/blender-5.0.1-linux-x64/`.
  Acceptance ran with the lane seats hidden: G-REG,
  doctor, G-VAL 291/291 + 25/25 examples, gear GLB
  byte-identical.
  Ownership (M-3 determination, 2026-12-20, engine
  separation doctrine): lumen owns this copy in its own
  tree; torogao owns a separate copy in its tree —
  neither consumes the other's artefact or pin. Parity
  is identical verb sets + the same gate discipline in
  each tree, not hash equality.

## Known host-state caveat — SUPERSEDED 2026-12-16

The /opt lumen serve surface could not be smoke-verified on
primo at the 2026-12-08 census: the binary failed on the missing
atelier profile root (`~/.local/share/atelier/qompass/src`
did not exist), and the pre-existing `~/.cargo/bin/lumen`
(since retired in the /opt harvest, MANIFEST §8.2)
failed identically at census time — host state, not a
build defect. The
agent card therefore rested on the repo card's skill
structure plus the installed server.json pair and was
flagged not-smoke-verified in the 2026-12-08
documentation pass record. That caveat no longer stands:
on 2026-12-16 the /opt binary answered a modern-era
`tools/list` probe with 32 tools and server version
0.4.0 — the serve surface is smoke-verified.

## Adjacent skills

`ai-mcp-mcp-skill-over-mcp-async-drive-lumen-pipes` (the pipeline procedures) and
`ai-mcp-mcp-skill-over-mcp-async-drive-lumen-sprite-to-3d` (the parametric factory route)
run on top of this surface; this skill is the install
record they share. Lumen and torogao are independent:
shared mechanisms live in self-contained shared-core
crates each engine bundles; neither is a runtime
dependency of the other.

## Guardrails

- Preconditions: the surface is cited from the live probe (bare `lumen`, server/discover + tools/list) — the installed pair governs where the repo card, the fleet MANIFEST, and server.json's own entries disagree, and the disagreement is named when cited.
- Forbidden: citing the repo card or MANIFEST version/count against the live probe; treating the documented host-state caveat's superseded form as current — the caveat of record is the 2026-12-16 supersession in this file.
- Stop conditions: the live probe disagrees with the version of record the task was planned against — stop, name the disagreement, and re-derive before any count or version is quoted.
- Owner-escalation acts: installing, upgrading, or re-pinning lumen in /opt stays an Owner / programme act.

## Outputs

- Artefacts: the lumen surface facts: the live version of record and tool count, the lumen-factory and GeoFunc host facts (geofunc_probe pin, registry home), each quoted from the live probe.
- Homes: the calling lane's record home; this skill writes nothing of its own
- Formats: the server's own discover / tools/list result shapes, with counts taken from the live response, never from this file.
- Verification: the geofunc_probe pin verifies against lumen's own live build (the M-3 cure of record); versions and counts reproduce from a fresh probe in the same session.
- Failure output: the tool's refusal verbatim, naming the target it failed on
