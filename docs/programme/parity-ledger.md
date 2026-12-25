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
| 0 — Foundations & baselines | **CLOSED (2026-12-25)** | Phase 0 CLOSED by Pax declaration 2026-12-25 08:39 PT (Phase 0 RECORD §12): all five grill cures landed (census restated at 16 with the lumen-factory addendum; both ledgers in-tree; lumen probe artefact banked `efd1182d…`; falsifier wording cured; stand-in fixture built and frozen `a976a235…` and the suite run once at task level, baselines.md §6), R1 landed, R2 ratified. This closure entry is entered in-tree as Phase 1's first act, per §12. |
| 1 — Three-surface retrofit + blending core (FIRST LANDING) | **CLOSED (2026-12-25)** — grill (§11.2, Grill family) PASSED with cures; account in the Phase 1 RECORD (hatch `~/workspace/engine-programme-phase1-20261225/RECORD.md`, grill section). Both halves landed and verified at the grill (batteries re-run firsthand: lumen-phase1 18/18, lumen-cel 24/24; torogao-phase1 18/18); the Phase 1 falsifier did not fire (double-compile byte-identical in both trees). Closure carries the named residuals below (items 1–6 from the landing, 7–9 named by the grill) — closure with residuals carried is the Phase 0 precedent, not a claim that they are done. | New crate `crates/lumen-phase1` (lumen's own implementation of the shared behaviour spec; no code shared with torogao). LANDED: (i) register election enforced in `lumen-production-spec/1` — `register` REQUIRED, part of the spec hash, `MissingRegister` refusal by name, contamination refusals (a)–(f) each naming register + key + law, per-scene overrides recorded in the compilation record, declared composites gated as composites; battery 11/11 (valid spec per register + one planted refusal per rule). (ii) Blending core (D-1397): clips / weight curves / normal+additive / transition windows / NLA tracks as data, two-bone analytic + chain fixed-iteration IK as spec-level constraints solved by the compiler; compile is a pure function to a frozen hashed output; battery 5/5 incl. double-compile byte-identical on the multi-clip multi-track fixture and the boundary continuity metric bounded by the named threshold `CONTINUITY_MAX_STEP_MILLI = 500`. (iii) Capability core + three faces over ONE command stack for the Phase 1 set (`spec.validate`, `blend.compile`, `ik.solve`, `register.check`): headless CLI (`lumen-phase1-cli`), TUI (`lumen-phase1-tui`, line-drivable), GUI face seeded as the Phase 2 editor foundation in the form of a MINIMAL command-stack shell (`lumen-phase1-gui`) — a shell, not the full editor. Surface-parity battery 2/2: the same scripted task through all three faces is byte-identical and the capability census is identical per face. (iv) Cel census adjudication — see the Phase 1 capability rows and the adjudication note below. Phase 1 stays OPEN pending its grill (§11.2); residuals by name below. |
| 2 — By-hand authoring: the editor (FIRST LANDING) | **LANDED (2026-12-25), grill outstanding** — Phase 2 does NOT close with this landing; closure is the grill's. New crate `crates/lumen-phase2` (lumen's own implementation; no code shared with torogao): editor document over the Phase 1 core (its blend layer IS a Phase 1 `BlendSpec`), gizmo transforms / weight painting / corrective-shape authoring / IK-constraint authoring as NAMED COMMANDS on the one command stack (census of 8: the six authoring commands + undo + redo). Full undo/redo with CROSS-PROCESS op-log continuity: the whole editor state (document + undo/redo stacks + op-log) is one state file; battery 6/6 incl. two further real process invocations resuming, undoing and redoing the first process's work. Four faces + MCP over the one stack (code, CLI, TUI, GUI at viewport-MODEL level, MCP line-JSON tools); MCP tool census == command census (proven in-process and as a spawned process). Four-task authoring battery (rig variant, shoulder weight repaint, corrective for the named pose `reach`, blend retime) byte-identical through code/CLI/TUI/GUI/MCP. Register bound into `lumen-cel-spec/1` AND `lumen-cel-scene/1`: `register` REQUIRED in both, cel-only, refusals by name (`MissingRegister`, `CelSpecRegisterMismatch` LMN-CEL-011; `MissingRegister`, `SceneRegisterMismatch` LMN-CEL-111); the two cel fixtures carry `register: cel`. G-1 discharged at corpus scale: 64-spec deterministic corpus, double-compile byte-identical, max boundary step 30 milli, max contact error vs per-clip baselines 0 milli. G-4 discharged: measured `boundary_max_step_milli` = **30** (bound 500, positive assert in the measure leg). G-2: lumen's subject-primary reference vector produced (see the Phase 2 note below). FALSIFIER LEG FIRED in part: editor command throughput on a factory-scale document (2,002 bones, 30,000 weights) measured at **97 ops/s release (102 s for 10,000 ops; an earlier release run read 112) / 21 ops/s debug** on primo — below the 10,000 ops/s interactive bar set for the leg; per-command cost is O(document) (snapshot undo + full-document hash per command). Recorded as a finding, not papered over; Phase 2 residual 2 below. |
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
| Production spec + register election (Phase 1, `lumen-phase1`) | **H/T/G-shell** | **cel / stylised-real / photoreal: election + laws enforced** (spec layer only; renderers for stylised-real/photoreal are Phase 6) | spec hash over canonical bytes; changing only the register changes the hash | `lumen-cel-spec/1` does not yet carry `register` — the election landed in `lumen-production-spec/1`; retrofitting the cel spec (and scene spec) is a named Phase 1 residual |
| Blending core + IK (Phase 1, `lumen-phase1`) | **H/T/G-shell** | register-independent | double-compile byte-identical; fixed-iteration IK | No editor timeline/dope-sheet surface over the blend data (Phase 2) |
| Animation (blending layer) | H/T/G-shell for the Phase 1 set | cel | frozen blended specs, byte-identical | Pre-Phase-1 animation surface unchanged; timeline surface is Phase 2 |
| Materials — cel | H only | **cel: LANDED** (0.6.0; 762/762 root suite) | twin renders byte-identical; exactly 10 subject values, top-8 share 0.9793 | No node-graph authoring, no general PBR (Phase 6). **Cel census adjudicated in Phase 1** — see note below the table |
| Renderer | H only | cel landed; stylised-real ABSENT as a register (no render3d-depth programme on record); photoreal ABSENT | deterministic cel surface | Renderer breadth is Phase 6, built in lumen's own tree |
| Secondary motion (R-6 springs, own tree) | H only | cel | derived per-spec, probed | Character-local only; no cloth solver (Phase 7) |
| Game runtime | H only | — | per-title runtime pattern | No general physics, no runtime UI toolkit, no networking (Phases 8–9) |
| Editor | **G-shell seeded (Phase 1)** | — | command-stack shell only | Still PARTIAL by dual-usability law: the Phase 1 GUI face is a minimal command-stack shell (no viewport/gizmos/inspectors); the full editor is Phase 2 |
| Pipeline (GLB-first, adapters) | H only | — | gated conversions | No LOD chain, no in-tree baking (Phase 5); console targets absent (Phase 5/10, R7 business gates) |

## Phase 1 — cel census adjudication (owed from Phase 0 cure 5)

**Question.** Phase 0's fixture run failed lumen's cel census at
scene scale: global `cel_census_top8_share` 0.863–0.873 vs the 0.95
gate on a 9-material two-character frame, and `cel_census_band_missing`
on `eye`. Gate wrong, or fixture wrong?

**Evidence (re-run 2026-12-25 on the Phase 0 fixture, worktree
renderer — contact frame byte-identical to Phase 0's, sha256
`e518afa3…`).** Global census reproduces Phase 0 exactly (contact
0.8670 / 23 distinct, three-quarter 0.8634 / 24, approach 0.8730 /
23; zero melts in every frame). Per-material attribution of the
contact frame: skin 5,195 px, head 1,383, eye **12 px (0.0004 of
subject)**, hair_a 616, hair_b 622, torso_a 4,322, torso_b 4,344,
legs_a 5,793, legs_b 5,793. With 9 materials × 3 lawful bands +
ink, a lawful frame carries up to 28 expected values; no lawful
multi-material frame can place 95 % of its pixels in 8 values —
the gate is single-subject-shaped. `eye` at 12 px cannot exhibit
a terminator in any frame. `hair_b` in the approach frame is
different: 546 px (1.9 % of subject) with 1 band — above any
micro-material floor; that finding is the fixture pose's content
(hair uniformly lit in that pose), not the gate's shape.

**Ruling: the GATE is redesigned; the fixture stands.**
Implemented in `vendor/lumen-cel/src/census.rs`
(`census_frame_segmented`, `lumen-cel-still --segments`):
(1) the top-8 share is scoped PER SEGMENT (subject or material
segment) with the 0.95 bar intact — one segment spanning every
material reproduces the original gate exactly (whole frame = one
segment); (2) the melt gate (exact expected-value set) stays
global and zero-tolerance — it, not the top-8 share, is the
law's concentration instrument; (3) band presence is gated only
for materials at or above `BAND_GATE_MIN_SHARE = 0.01` of
subject pixels; below the floor a missing band is a NOTE.
**Proofs.** Single-subject behaviour unchanged: the in-tree
single-subject fixture still censuses at exactly 10 subject
values, top-8 share 0.9793, PASS, under the original census, and
the whole-frame-segment segmented census agrees. Scene scale
under the adjudicated rule (subject segments A / B / shared):
contact PASS, three-quarter PASS (every segment top-8 ≥ 0.9999),
approach **still FAILS** on `hair_b` band_missing — recorded as
a standing finding against the fixture's approach pose, not
cured by the redesign. Segmented battery in the crate's tests:
lawful multi-material frame the global gate fails passes per
segment; a melt inside a segment still fails both censuses.

## Phase 1 residuals — by name, with scheduled disposition

Phase 1 is NOT fully landed by this first landing. The named
Phase 1 set above is landed; the remainder is:

1. **Three-surface retrofit of pre-existing capabilities**
   (character factory, ingest/convert, rig authoring, cel
   materials/renderer, R-6 springs, pipeline): still H-only.
   Disposition: Phase 1 continuation, highest-use first; the
   editor-dependent parts fall to Phase 2.
2. **MCP face for the Phase 1 capability set**: not added — the
   root lumen MCP server is a separate package and this landing
   did not touch it. The CLI is the headless face of record.
   Disposition: Phase 1 continuation (MCP tools over the same
   command stack in the root package).
3. **Register field in `lumen-cel-spec/1` / scene spec**: the
   election landed in `lumen-production-spec/1` only.
   Disposition: Phase 1 continuation.
4. **GUI face depth**: minimal command-stack shell only; the
   full editor (viewport, gizmos, inspectors, timeline) is
   Phase 2 by design.
5. **Undo/redo + op-log continuity across a face switch
   mid-task** (DESIGN §3.2, third bullet): the op-log is shared
   by construction within a process (one `CommandStack`); a
   cross-process/cross-face session handoff is not landed.
   Disposition: Phase 2 (editor session model).
6. **Approach-frame `hair_b` band finding** (adjudication
   above): stands against the Phase 0 fixture; disposition is
   a fixture-pose or lighting question for the next fixture
   revision, not a gate change.
7. **Blend gate at corpus scale** (grill-named, 2026-12-25):
   the DESIGN §6 Phase 1 gate words double-compile over the
   full frozen clip corpus and contact error at blend
   boundaries against per-clip baselines; the landing
   discharged both at fixture scale only (one multi-clip
   multi-track fixture; a bounded max-step continuity metric,
   no contact-error leg). Neither leg was claimed by the
   landing; the grill names the shortfall here because the
   landing's residual list did not. Disposition: Phase 1
   continuation — a corpus of blend specs over the frozen
   clip corpus plus a contact-error baseline leg, before any
   production claim rests on the blending core at scale.
8. **Cel segmentation definition divergence** (grill-named):
   the adjudicated rule's parameters are identical in both
   trees (per-segment top-8 at 0.95, melt global
   zero-tolerance, band floor 0.01), but the segmentation
   unit differs — subject segments here (A / B / shared),
   per-material segments in torogao's `census`. Equivalence
   holds at the level of law, not of instrument.
   Disposition: reconcile to one segmentation definition
   (subject segments primary) at the next fixture revision /
   Phase 2; torogao has no multi-subject frame of record to
   run subject segmentation against yet.
9. **Continuity evidence reporting** (grill-named): the
   measured `boundary_max_step_milli` value is asserted
   against its bound in tests but was not carried into the
   landing evidence in either tree, and this tree's
   continuity test does not assert the value is positive
   (torogao's does). Disposition: Phase 1 continuation
   battery touch-up — report the measured value in the
   landing evidence and add the positivity assert.

## Phase 2 — notes and residuals

**G-2 reference vector (lumen, subject-primary segmentation).**
Two-subject fixture of record (measure leg
`lumen-phase2-measure`, deterministic synthetic frame over the
law-default 4-material spec cloth/skin/hair/torso): segments
`A:6000:6:1.000000`, `B:5200:6:1.000000` (name:pixels:distinct:
top8_share), subject pixels 11,200, segmented census PASS.
Torogao reconciles its subject segmentation against this
vector. An empty `shared` segment is a named finding
(`cel_census_segment_empty`), so the vector carries the two
subject segments only.

**Phase 1 residuals — disposition after Phase 2:**
(1) retrofit of pre-existing capabilities — still open, the
Phase 2 editor covers the Phase 1 set + editor commands only;
(2) MCP face — LANDED for the Phase 2 editor census (the root
lumen MCP server package remains untouched; the editor MCP
face is `lumen-phase2-mcp` over the same stack);
(3) register in cel/scene specs — LANDED (above);
(4) GUI depth — viewport-MODEL level landed; the rasterised
viewport remains open by name;
(5) cross-process undo/op-log continuity — LANDED (state-file
route, proven by separate process invocations);
(6) approach-frame `hair_b` — untouched, stands;
(7) G-1 corpus-scale blend gate — LANDED (above);
(8) G-2 segmentation reconciliation — lumen vector produced
(above); torogao-side reconciliation is torogao's act;
(9) G-4 continuity reporting — LANDED (value 30 milli, above).

**Phase 2 residuals — by name:**
1. **Rasterised GUI viewport**: the GUI face is the editor
   surface at viewport-model level (gizmo/bone model as data);
   no rasterised viewport, no pointer-driven gizmo drag.
   Disposition: Phase 2 continuation (viewport infrastructure
   is the DESIGN §11.6 named capability gap).
2. **Editor throughput falsifier finding**: 97 ops/s release
   on the factory-scale document vs the leg's 10,000 ops/s
   bar — snapshot undo + full-document hashing make each
   command O(document). Disposition: Phase 2 continuation —
   inverse-command undo records + incremental artefact
   hashing; the measurement stands until a cure re-measures.
3. **Pre-existing capability retrofit** (Phase 1 residual 1)
   remains open beyond the editor/Phase 1 set.
4. **Root MCP server integration**: the editor MCP face is a
   standalone binary in `lumen-phase2`; folding the editor
   census into the root `lumen-mcp` server's tool list is not
   landed. Disposition: Phase 2 continuation.
5. **Timeline/dope-sheet/graph surfaces** over the blend
   data: the blend layer is edited by the named
   `editor.blend-retime` command on every face, but no
   dope-sheet/graph VISUAL surface exists. Disposition:
   Phase 2 continuation, with the rasterised viewport (1).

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
