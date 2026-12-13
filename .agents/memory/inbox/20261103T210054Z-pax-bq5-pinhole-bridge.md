---
origin_lane: qompass
content_label: sfw
proposer: pax
date: 2026-11-03
---

# Lesson candidate: decompose boundaries by face fans, protect every layer you copy, identity-key your before/after checks

Three lessons from the BQ-5 modelled-head converter's pinhole work
(first run D-641; curative bridge D-779). Evidence:
`~/workspace/bq5-pinhole-bridge-20261103/RUN-REPORT.md` and its
`evidence/` (probe censuses, both converter runs' stage records,
the synthetic test suite); first-run context in
`~/workspace/bq5-first-run-20261103/RUN-REPORT.md`.

1. **Boundary decomposition is a fan-pairing problem, not a walk.**
   The v3 converter walked boundary loops by vertex adjacency and
   followed an arbitrary branch at any vertex of boundary degree
   != 2. On the real weld that fragmented the openings into walks
   of 4/2/1/1 verts, and the fill filled fragments — it appeared to
   work only because the fragments were small. Fan pairing (at
   each boundary vertex, pair the two boundary edges of the same
   edge-connected face fan) decomposed the same boundary exactly:
   28 boundary edges -> 6 true cycles, one an 8-cycle touching
   itself at the single degree-4 vertex, filled as two lobes.
   Rule: any mesh-repair stage that enumerates holes must extract
   cycles by fan pairing (or an equivalent corner-based method);
   an adjacency walker's output at a shared vertex is fiction.

2. **A protection copy is only protected if every writer writes
   it.** The converter's UV discipline duplicates the active UV
   layer into a backup before the join (the headhack method's core
   guard). The bridge stage wrote both layers; the older fan stage
   wrote only the active one, leaving bmesh default (0,0) values
   in the backup corners of all 242 fan faces — for three
   converter generations, invisible because no check ever read the
   backup layer. Exposed by a per-vertex identity check covering
   both layers: 738 bad added corners, all in the backup, while
   every pre-existing corner in both layers was bit-clean. Rule:
   verify every layer you protect, and mirror every write to the
   copy; layers that are equal by construction must stay equal.

3. **Position-keyed before/after snapshots lie at coincident
   vertices; identity-key the check and probe the key first.**
   The v3 UV check keyed corners by rounded vertex position and
   overwrote on collision; near-coincident slit vertices (donor
   and body ring vertices at nearly the same point) collide under
   that keying, which is where its bounded FAIL lived. The v4
   check keys by a per-vertex integer attribute — but only after
   a probe proved the attribute survives the pipeline's joins and
   bmesh round trips, with converter-created vertices reading the
   default. Rule: when a platform offers a durable per-element
   identity (mesh attribute, custom data layer), prefer it over
   geometric keys for preservation gates, and prove its survival
   on a toy before trusting it on the asset.
