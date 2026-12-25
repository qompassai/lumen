# Parity ledger — LUMEN (Qompass tree)

Design of record: DESIGN.md §3.3 (hatch
`~/workspace/engine-capability-programme-20261225/DESIGN.md`).
A capability landed in lumen but not in torogao keeps its phase
OPEN. Faces: **H** headless (CLI/MCP) · **T** TUI · **G** GUI.
Ledger of record: opened by Phase 0 (2026-12-25) in the
Phase 0 home; landed in-tree (grill cure 2, G-7, 2026-12-25)
at `docs/programme/parity-ledger.md` in the lumen tree,
which is the ledger's home from that landing. The Phase 0
home copy is retained as the programme working copy.

## Phase entries

| Phase | State | Entry |
|---|---|---|
| 0 — Foundations & baselines | OPEN (2026-12-25) | Baselines, dependency census, R1/R2 packages, Vulkan follow-ons in flight; gate pending the lane's own record + grill |
| 0 — R1 foundry landing | LANDED (2026-12-25) | Owner ruling 2026-12-25 08:10 PT ("Land base + springs in both repos, one act"). Base kit `0cb3ac86` + stacked spring branch `38602ba0` merged into main (merge `171b548`) + README landed-wording cure (`913a5ea`); main tip **`913a5ea97c278f8d19ba49be1894af34780fd616`**, read back on `origin`. Gates re-run on the landing tip: factory `gate.py` PASS (27/27 landmarks, both references, Blender 5.3.0 route; derived specs byte-identical to torogao's run — cross-tree equivalence in substance, sole gate_result.json differences are the seat output paths); `probe_springs.py` all PASS (fixtures, refusal controls, determinism; output artefact banked under grill cure 3 — Phase 0 record §11). Spring mechanism is per-tree (named-profile resolution here vs PMX-record derivation in torogao) — recorded as equivalent-capability, different-mechanism per the landing package §2. |
| 0 — Ledger in-tree landing (grill cure 2, G-7) | LANDED (2026-12-25) | This ledger landed in-tree at `docs/programme/parity-ledger.md` in the lumen tree, under the Owner's plain-words go-ahead for the primo cure seat (2026-12-25 08:27 PT). Landing recorded in the Phase 0 record §11. |

## Capability state at Phase 0 opening (from census 2026-12-25)

| Capability | Faces H/T/G | Register support | Determinism contract | Residual |
|---|---|---|---|---|
| Character factory (lumen-factory + foundry kit) | H only | cel | GLB byte-identical from one identity record (factory + kit) | Foundry kit ON MAIN as of the R1 landing (2026-12-25, tip `913a5ea`); kit gates re-run on the landing tip PASS (see Phase entries). Base kit byte-identical across both trees; spring layer per-tree mechanism (see R1 entry). |
| Conversion / ingest (gltf_ingest, gltf_rig, pmx_census, pmx_convert) | H only | — | gated census/convert runs | Census/convert surface only for foreign rigs (D2) |
| Rig authoring | H only (factory-derived) | — | A10.2 weight gates with planted controls | No weight paint / corrective authoring surface (Phase 2) |
| Mesh modelling | H only (procedural base mesh from params) | — | byte-identical GLB from params v1 | No interactive mesh edit / sculpt / retopo / UV authoring (Phase 3) |
| Animation | H only | cel | frozen-spec discipline per tree stack | No clip blending / NLA layer (Phase 1); no editor timeline surface (Phase 2) |
| Materials — cel | H only | **cel: LANDED** (0.6.0; 762/762 root suite) | twin renders byte-identical; exactly 10 subject values, top-8 share 0.9793 | No node-graph authoring, no general PBR (Phase 6) |
| Renderer | H only | cel landed; stylised-real ABSENT as a register (no render3d-depth programme on record); photoreal ABSENT | deterministic cel surface | Renderer breadth is Phase 6, built in lumen's own tree |
| Secondary motion (R-6 springs, own tree) | H only | cel | derived per-spec, probed | Character-local only; no cloth solver (Phase 7) |
| Game runtime | H only | — | per-title runtime pattern | No general physics, no runtime UI toolkit, no networking (Phases 8–9) |
| Editor | **NONE** | — | — | The census's most doctrine-owed gap (D10): lumen is PARTIAL by dual-usability law until an editor exists (Phase 2; Phase 1 seeds the command-stack shell) |
| Pipeline (GLB-first, adapters) | H only | — | gated conversions | No LOD chain, no in-tree baking (Phase 5); console targets absent (Phase 5/10, R7 business gates) |

## Reconciliation vs torogao ledger

At opening, lumen trails torogao on: editor existence (none vs
G partial), renderer programme depth, probed tool surface.
Lumen-only leads: none recorded at opening. Every shared
capability row must reconcile at each phase gate; divergence
is recorded here, never silently.

## ZZZ capability-gap foundations (2026-12-25)

| Foundation | State | Entry |
|---|---|---|
| B1 batch curve sampler | LANDED (2026-12-25) | lumen-batch-sampler: clips by name, flat index/parent bones, curve-ID curves, weighted multi-clip batch sampling, Animage-shaped component contract (typed params in, last-frame state in, posed bones out); 8/8 tests, twin-run pose-hash identity. Deferred: B1 Animage graph semantics — programme item (Phase 1/4). |
| B2 dual-track facial conductor | LANDED (2026-12-25) | lumen-face-conductor over lumen-viseme + lumen-facestate: phoneme/emotion tracks with independent set/cache generations + atomic combined set, clip-form and frame-form authoring, shape-manager combined channels, eye keys + eye control, blink track, phoneme markers with dialogue timing, baked-sequence artefact + hash-verified player; 8/8 tests, twin-bake byte-identity. Deferred: B2 phoneme inventory/viseme map/shape layout — programme item (Phase 4). |
| B3 PBD deform core | LANDED (2026-12-25) | lumen-pbd: ribbon/rectangle mesh generation, fixed-step deterministic PBD solver (distance, fix, volume, angle-limit, angle-motor, joint), sphere/capsule/box colliders, generated-bone handoff, freeze/bake; 8/8 tests, twin-run bake byte-identity. Deferred: B3 solver integration model + garment robustness — programme item (Phase 7). |
| B4 crowd foundation | LANDED (2026-12-25) | lumen-crowd over lumen-batch-sampler: clip-texture baker (vertical atlas, frames x bone channels), OneState-class CPU graph sampler, prioritised montage data model + deterministic evaluator; 6/6 tests, twin-bake byte-identity. Deferred: B4 full three-path crowd runtime + LookAt-IK job pass — programme item. |
| B5 cine vocabulary | LANDED (2026-12-25) | lumen-cine: six-kind timeline track catalogue with typed clip payloads, camera-sequence model (sequences/collections/composites) + state-event vocabulary, time-effect tracks (freeze/slow) with deterministic evaluator; 7/7 tests. Deferred: B5 camera ECS internals + recorder semantics — programme item. Study items named, not built: B6 AnimatorZone; B7 Nap leg-solver deltas. |
