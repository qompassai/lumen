---
origin_lane: qompassai
content_label: sfw
kind: lesson-candidate
date: 2026-11-08
source_task: D-1102 Light Show 3D cast-asset programme stand-up
---

# Candidate: census the factory's input contract before scheduling builds

## Lesson

The lumen sprite-to-3D factory's `ingest` step has a hard input
contract that appears in no doc: it requires
`companions/<name>_animated_base.gif` (fail-closed refusal) and
prefers `<name>_animated_mature.gif` as the proportions source.
Of the ten Light Show companions, only two (Séraphine, Linka)
satisfy the base-GIF requirement; Lattice and Ondine hold the
mature GIF but not the base. A programme scheduled from the docs
alone would have discovered this eight times, once per failed
build. One refused ingest command at census time priced the whole
fleet's true dependency: upstream canonical idle GIFs, not compute.

Rule of thumb: for any factory/pipeline adoption, run the first
stage against a real target at census time and read the refusal —
the input contract lives in the source and the error strings, not
in the status docs.

## Friction (same task)

The `local-lumen-sprite-to-3d` skill's status block (2026-10-03:
"architecture phase… No 3D MCP tools have shipped yet") is a month
stale against a built factory with a measured cast build in tree
(Séraphine GLB/VRM + FIDELITY.md numbers, 2026-10-29→11-01). It
nearly mis-scoped the D-1102 census budget toward building a
pipeline that already exists. Skill status blocks that assert
build state need a re-verification date, or they become
anti-documentation.

## Evidence

- Sandbox `~/workspace/lightshow-3d-assets-20261108/REPORT.md` §2.4, §3, §6
- Primo `~/.GH/Qompass/lumen/crates/lumen-factory/src/identity.rs`
  (base-GIF requirement + proportions-source rule)
- Primo `~/.GH/Qompass/lumen/crates/lumen-factory/FIDELITY.md`
  (Séraphine measurement, 2026-10-29)
- Refused-ingest record: primo
  `~/.local/share/pax/lightshow-3d-20261108/STATE.md` (2026-11-08 22:23 PST)
