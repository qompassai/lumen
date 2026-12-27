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
| 2 — By-hand authoring: the editor (FIRST LANDING) | **LANDED (2026-12-25); grill (§11.2) PASS WITH CURES; cures C-1 + F-1 + F-2 LANDED 2026-12-25** — closure completes with the coordinator's closure addendum to the Phase 2 RECORD (forthcoming, same date), per the grill's pre-approval of the C-1 gate. New crate `crates/lumen-phase2` (lumen's own implementation; no code shared with torogao): editor document over the Phase 1 core (its blend layer IS a Phase 1 `BlendSpec`), gizmo transforms / weight painting / corrective-shape authoring / IK-constraint authoring as NAMED COMMANDS on the one command stack (census of 8: the six authoring commands + undo + redo). Full undo/redo with CROSS-PROCESS op-log continuity: the whole editor state (document + undo/redo stacks + op-log) is one state file; battery 6/6 incl. two further real process invocations resuming, undoing and redoing the first process's work. Four faces + MCP over the one stack (code, CLI, TUI, GUI at viewport-MODEL level, MCP line-JSON tools); MCP tool census == command census (proven in-process and as a spawned process). Four-task authoring battery (rig variant, shoulder weight repaint, corrective for the named pose `reach`, blend retime) byte-identical through code/CLI/TUI/GUI/MCP. Register bound into `lumen-cel-spec/1` AND `lumen-cel-scene/1`: `register` REQUIRED in both, cel-only, refusals by name (`MissingRegister`, `CelSpecRegisterMismatch` LMN-CEL-011; `MissingRegister`, `SceneRegisterMismatch` LMN-CEL-111); the two cel fixtures carry `register: cel`. G-1 double-compile discharged at corpus scale: 64-spec deterministic corpus, double-compile byte-identical, max boundary step 30 milli. The landing's contact wording ("max contact error vs per-clip baselines 0 milli") was VACUOUS BY CONSTRUCTION (grill finding F-1: constant normal contact channel, identically-zero additive contact channel, specs varying only in `arm.l`, error sampled at a single index) — corrected here and cured in the Phase 2 continuation below; the generated corpus was likewise a substitution for the frozen clip corpus of the DESIGN gate words (grill finding F-2), cured by the freeze below. G-4 discharged: measured `boundary_max_step_milli` = **30** (bound 500, positive assert in the measure leg). G-2: lumen's subject-primary reference vector produced (see the Phase 2 note below). FALSIFIER LEG FIRED in part: editor command throughput on a factory-scale document (2,002 bones, 30,000 weights) measured at **97 ops/s release (102 s for 10,000 ops; an earlier release run read 112) / 21 ops/s debug** on primo — below the 10,000 ops/s interactive bar set for the leg; per-command cost is O(document) (snapshot undo + full-document hash per command). Recorded as a finding, not papered over; Phase 2 residual 2 below. CURED 2026-12-25 by cure C-1 (delta undo records + incremental per-section digest): re-measured at **589,693 ops/s release** (16 ms for 10,000 ops, `falsifier_interactive_reached: true`) — see the C-1 landing note under Phase 2 notes. |
| 3 — Mesh authoring (Step 1: mesh command core) | **LANDED (2026-12-25)** — confirmation leg PASS on primo (fixed-topology replay 5/5 at all three sizes; dyntopo 0/5 working, degenerate 5/5 stress); new crate crates/lumen-phase3: mesh document/section, stroke data model, delta undo records, per-section incremental digest under lumens ruled identity, seven brushes at ONE level, census of 9 on code/CLI/TUI/GUI(viewport-model)/MCP faces. Gates: replay 5/5 at 17,954 / 33,930 / 249,571 verts; interactive 493.6 us/cmd at 33,930 (bar 16,667 us); scoped suites 16/16; broker full-workspace 266 suites, 1,732 passed / 1 failed (the known pre-existing lumen-engine SPIR-V freeze failure, stash-verified on unmodified HEAD) / 12 ignored. Full entry in the Phase 3 Step 1 notes section below. |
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
(7) G-1 corpus-scale blend gate — double-compile LANDED (above); the contact leg was found vacuous at the Phase 2 grill (F-1) and the corpus was generated rather than frozen (F-2) — both cured in the Phase 2 continuation below;
(8) G-2 segmentation reconciliation — lumen vector produced
(above); torogao-side reconciliation is torogao's act;
(9) G-4 continuity reporting — LANDED (value 30 milli, above).

**Phase 2 residuals — by name:**
1. **Rasterised GUI viewport**: the GUI face is the editor
   surface at viewport-model level (gizmo/bone model as data);
   no rasterised viewport, no pointer-driven gizmo drag.
   Disposition: Phase 2 continuation (viewport infrastructure
   is the DESIGN §11.6 named capability gap).
2. **Editor throughput falsifier finding** — CURED
   2026-12-25 by cure C-1 (landing note below): delta undo
   records + an incremental per-section digest replaced
   snapshot undo + full-document hashing; re-measured at
   589,693 ops/s release against the leg's 10,000 ops/s bar
   (`falsifier_interactive_reached: true`), with the full
   battery + continuity suites re-run green.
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
6. **Shared two-subject G-2 fixture of record** (grill
   finding F-3): a shared fixture with at least 9 distinct
   values per subject, spatially masked, run through both
   trees' censuses. Disposition: next fixture revision —
   carried, not landed with the C-1 continuation.

**C-1 + F-1 + F-2 landing (2026-12-25, Phase 2
continuation).** Landed on `main` from the Phase 2 seat
(branch `pax/phase2-lumen-20261225`); gate evidence in the
seat's `evidence/measure-release.json` (post-cure) and
`evidence/c1-precure/` (pre-cure snapshot + post-cure probe).

- **C-1(a) Delta undo records.** Each command now stores the
  minimal before/after image of the fields it touches
  (`Delta`: appended bone/corrective/IK entry, bone offset,
  one weight entry, one track start); undo applies the
  before-image, redo the after-image. No command clones the
  document. `MAX_UNDO = 128` stands, now bounding delta
  records. The editor state file's history serialisation
  changed accordingly (it stores deltas); the document's
  canonical serialisation did not change.
- **C-1(b) Incremental digest.** Per-section digests (rig /
  weights / correctives / IK / blend layer) are maintained
  as commands dirty sections and recomposed into the
  document hash: a section digest is a wrapping (LtHash-style)
  sum of per-entry SHA-256 digests over the section's
  canonical fragments (the blend layer, a single value,
  carries the SHA-256 of its canonical fragment), and the
  document hash is the SHA-256 of the five section digests
  in canonical field order, prefixed by the format digest.
  Only the entries a command touches are recomputed.
  **Recorded plainly:** the pre-cure document hash was a
  monolithic SHA-256 over the canonical bytes, and its
  absolute values do NOT reproduce under the recomposed
  digest (Step 0 snapshot vs post-cure probe, hash-by-hash,
  in the seat evidence `c1-precure/`). The canonical bytes
  themselves are byte-identical, and every relational hash
  property in the landed battery, continuity and op-log
  evidence reproduces exactly: all faces agree on every
  hash, cross-process undo restores the pre-retime hash,
  redo restores the battery hash. The value change is
  forced by the gate itself: a monolithic SHA-256 over the
  828,334-byte factory document measures 450 µs/op on primo
  (a ~2,200 ops/s ceiling for the hash alone, before any
  editing work), so no implementation of the monolithic
  digest can reach the falsifier leg's 10,000 ops/s bar;
  the recomposition above is the cure the grill specified.
- **C-1(c) Re-measurement (grill pre-approved gate).** The
  same falsifier leg (factory-scale document, 2,002 bones /
  30,000 weights, 10,000 ops, release build on primo) reads
  **589,693 ops/s** (16 ms elapsed;
  `falsifier_interactive_reached: true`) against the
  10,000 ops/s bar — the cured path clears it ~59x. The
  full battery + continuity suites re-ran green with
  byte-identical artefacts across faces (the document
  canonical bytes are unchanged; see C-1(b) for the digest
  composition note).
- **F-1 code cure (G-1 contact leg).** The corpus was
  rebuilt to the torogao standard in `lumen_phase2::corpus`:
  contact curves vary per spec AND per clip (three clips —
  walk/wave/step — each with its own varying `foot.contact`
  curve), the baseline is the dominant normal clip (walk)
  compiled alone, and the error is sampled at EVERY blend
  boundary (50,000 µs and 120,000 µs; 128 samples over the
  corpus). Cured measured values over the frozen files:
  double-compile byte-identical 64/64, max contact error
  **50 milli**, mean **15.797 milli**, max boundary step
  106 milli, G-4 value (spec 0) **64 milli** (bound 500).
  Planted control: a spec whose contact deliberately slides
  reads **720 milli** — nonzero, asserted in the measure leg
  and in `tests/corpus.rs`, excluded from the gate
  statistics. These values replace the vacuous 0 milli.
- **F-2 freeze.** The clip corpus of record is frozen as
  files at `crates/lumen-phase2/fixtures/clip-corpus/`:
  64 spec files (`spec-00.json` … `spec-63.json`) +
  `MANIFEST.sha256` + `FREEZE.md`. Freeze hash (SHA-256 of
  the manifest):
  `f23a9ec1fd90b1a6c5004a0b06d074e34603a754f0ede825bf2a6b5f888723c7`.
  The G-1 measure leg runs over the files (file-driven mode
  is the gate run, `g1_corpus_mode: files`); a provenance
  test asserts the generator still reproduces the frozen
  bytes exactly. The earlier generated-corpus substitution
  wording is struck by this entry.
- **F-3 G-2 cross-tree comparison (run at the grill,
  recorded here).** The rule parameters are identical in
  both trees (per-segment top-8, bar 0.95, band floor 0.01,
  melt global zero-tolerance) and the statistic is the same
  (sum of the 8 largest value counts / segment pixels);
  subject-primary segmentation holds in both trees and the
  split-material divergence is measured and pinned in
  torogao. The vectors are not commensurable as vectors —
  different fixtures. Vector-strength asymmetry: lumen's
  vector saturates top-8 (at most 8 distinct values per
  segment — A 6, B 6), so it proves segment accounting but
  cannot detect a top-8 cutoff error; torogao's 9-value
  fixture exercises the cutoff and pins the split-material
  divergence. Fixture-construction difference: lumen
  segments subjects by colour value (a segment is a set of
  materials), torogao by spatial mask + label; lumen's
  fixture buffer holds 11,200 px in a frame declared
  100x100 (the census reads the buffer, so the numbers are
  consistent, but the fixture is not a geometrically
  coherent frame). The shared two-subject fixture of
  record (at least 9 distinct values per subject,
  spatially masked, run through both censuses) is assigned
  to the next fixture revision — Phase 2 residual 6 above,
  carried, not landed here.
- **Phase 2 entry.** This landing plus the re-measurement
  above complete cure C-1 and the F-1/F-2/F-3 naming cures
  for this tree under the grill's pre-approval (on landing
  with the gate green, Phase 2 closes without a second
  grill). The formal closure is the coordinator's closure
  addendum to the Phase 2 RECORD (hatch
  `~/workspace/engine-programme-phase2-20261225/RECORD.md`),
  forthcoming the same date; this entry cites it, it does
  not declare closure itself.


**Torogao-parity follow-on (2026-12-25, Owner commission
"get lumen faster to the level of torogao using ponytail").**
The bar was defined before anything was measured: torogao's
level is three guarantees held simultaneously — (G1)
definition-preserving document identity (the hash is the
original monolithic SHA-256 over the canonical bytes;
incremental maintenance pinned byte-equal to the cold
definition after every command class), (G2) bounded delta
undo (256 records), (G3) cross-process op-log continuity —
at 3,176 µs/cmd on its falsifier leg (256 bones / 16,384
vertices, region strokes touching 4,096 entries; re-measured
this session at 3,660 µs/cmd by its bench bin and
3,804 µs/cmd by the cross-run harness, 0.93 µs per touched
entry, against its 16,667 µs frame bar).

- **Cross-runs (same accounting, release on primo).**
  Lumen's falsifier shape through torogao: 2,002 bones /
  30,000 vertices, canonical 2,622,146 B → 7,177 µs/cmd
  (0.96 µs/entry) — torogao's per-command cost is
  O(document bytes) and stays under its frame bar even at
  lumen's shape. Torogao's shape through lumen: 257 bones /
  16,384 weight entries, canonical 315,420 B → single-entry
  paint 1.00 µs/op; a stroke-equivalent (4,096 single
  paints) costs 4,220–4,340 µs against torogao's
  3,660–3,804 µs per stroke command (1.03–1.06 vs
  0.93 µs/entry) — torogao's one-command batching wins the
  stroke; lumen has no stroke command, and adding one is an
  authoring-surface question, not a speed cure (named, not
  built). On single touches lumen sits at ~1.0 µs/op where
  torogao's cheapest command is a full stroke. Lumen's own
  leg re-measured at 986,318–1,024,366 ops/s against its
  10,000 ops/s bar.
- **Profile (factory document, per-op, post-C-1).** A
  single-entry paint costs 1.01 µs with the named bone
  early in the rig — and 4.21 µs with the bone last (index
  2,001): the linear bone-existence scan added ~3.2 µs and
  was the profile's one dominant avoidable cost. Gizmo
  transform on the last bone: 3.82 µs (same scan). Blend
  retime 1.36 µs, undo/redo 0.88 µs — no other component
  justified a change (Ponytail: the rest of the op is
  ~1 µs against a 100 µs/op budget).
- **Landed (no identity change).** (i) The scan is replaced
  by a name->index cache on the document (`bone_lookup`,
  never serialised): bones are only appended/popped at the
  rig's end, so the cache is maintained at exactly those
  points and rebuilt by `refresh_digest` (the cold path);
  a miss falls back to the scan, so a stale cache could
  cost speed, never correctness. Post-cure: paint on the
  last bone 1.07 µs/op, gizmo 0.96 µs/op — flat across rig
  position; the falsifier leg is unchanged (986,318 ops/s;
  its bone sits at index 1). Canonical bytes byte-identical
  (the battery's cross-face byte comparisons stand), the
  document hash definition untouched, Phase 1 artefact
  hashes unchanged. (ii) The equivalence pin torogao
  carries for its digest now exists for lumen's: new
  `tests/digest_equivalence.rs` (3 tests) asserts after
  every command in a mixed sequence (all six authoring
  commands + undo/redo + a state save/load) that the
  maintained digest equals the from-content recomputation,
  and that the bone cache tracks append/undo/redo with
  refusals by name.
- **NOT landed — the G1 gap, stated for an Owner ruling.**
  Lumen still does not hold G1: its identity is the C-1
  recomposition the Owner accepted at Phase 2 closure, not
  the original monolithic definition torogao kept.
  Restoring the monolithic definition was re-measured end
  to end this session: SHA-256 over the factory document's
  828,334 canonical bytes costs ~450 µs (318 µs measured
  over 588,334 B, linear), and the strongest incremental
  variant (resume the hash at the dirtied section's
  boundary — a weight paint still pays the suffix from the
  weights section, ~380 µs at factory scale) ceilings at
  ~2,200–2,600 ops/s against the leg's 10,000 ops/s bar.
  Definition-preserving identity and lumen's falsifier bar
  are jointly unsatisfiable, exactly as C-1 measured; the
  trade is between the identity definition and the bar, and
  both are ruling-grade. No part of this entry redefines
  either. The case is brought back to the Owner with these
  numbers; until ruled, lumen's position is: G2 + G3 held,
  per-command speed at or beyond torogao's level on every
  comparable axis, G1 held in the recomposed form the
  closure accepted.

- **Gate (this landing).** Full workspace via the primo
  heavy broker (gate script byte-verified, sha256
  `0dfcd60f…`): 256 suites, **1,716 passed / 1 failed /
  12 ignored** — the delta against the C-1 baseline
  (255 suites, 1,714 / 0 / 12) is exactly this entry's
  +1 suite (+3 tests, passing) plus one failure in
  `lumen-engine`'s `clip_shader_naga`
  (`torogao_frozen_shader_clip_validates_and_its_hashes_reproduce`,
  SPIR-V freeze reproduction), a crate this change does
  not touch. The failure reproduces identically on
  unmodified HEAD in this seat (stash-verified), so it is
  not a regression of this landing; it passed at the C-1
  gate, so an environment delta since then is implicated
  (the visible candidate is today's `/opt` Slang install
  changing the shader toolchain the freeze reproduction
  compiles with — named, unproven, outside this
  commission). Scoped gates: lumen-phase2 battery 6/6,
  corpus 3/3, digest_equivalence 3/3; clippy introduces no
  new findings in the touched files; the package fmt-diff
  count is unchanged vs HEAD (102, pre-existing drift —
  none folded).

- **G1 ruling (Owner, 2026-12-25 14:36 PT) — option 1:
  the recomposition is permanent.** The Owner ruled on the
  case above: the C-1 recomposition is lumen's PERMANENT
  identity definition. Measured basis, as recorded above:
  restoring the monolithic definition ceilings at
  ~2,200–2,600 ops/s against the leg's 10,000 ops/s bar —
  definition-preserving monolithic identity and lumen's
  falsifier bar are jointly unsatisfiable. Consequence:
  G1 is held for lumen in the recomposed form permanently;
  the identity-definition difference against torogao
  (monolithic SHA-256) is a named permanent fact, not an
  open gap. No further identity work is commissioned; the
  "NOT landed — the G1 gap" case above is closed by this
  ruling.


## Phase 3 — Step 1 (mesh command core, lumen landing, 2026-12-25)

New crate `crates/lumen-phase3` (lumen's own implementation of
the Phase 3 SPEC behaviour; no code shared with torogao).
Methodology: Ponytail minimal change (one new crate on the
Phase 2 command-stack pattern; nothing else touched except
the workspace member line), Tiger Style (bounded work,
refusals by name, `unsafe_code = "forbid"`), Rust edition
2024. Theodolite zeros are UNTESTED for this landing (no
planted control was registered this session); cargo gates
are the verification of record.

- **Confirmation leg (SPEC §8, primo).** The spike binary was
  re-run on primo from a hash-verified transfer
  (`src/main.rs` sha256 `f755048c…`, 8,897 B, asserted before
  the build). Replay-identity rows confirmed exactly as
  SPIKE §2 recorded: fixed-topology **5/5** byte-identical at
  17,954 / 33,930 / 249,571 verts; dyntopo **0/5** at both
  working sizes and degenerate **5/5** at 249,571 (hash
  `cce672ee790b3df5`, identical to the spike's). The topology
  decision (multiresolution / fixed topology) stands.
- **Landed.** Mesh document/section on the command stack
  (SPEC §2.3: ordered vertex buffer, face buffer with quads
  preserved, per-vertex UV, per-vertex mask, skin
  bones/weights carried and never invalidated by sculpt
  commands — pinned by test); the stroke command data model
  (§3.1: tool, samples ≤ 4,096, radius/strength
  piecewise-linear curves, §3.2 exact falloff formulas,
  seed, symmetry, level); delta undo records (§2.2.1:
  before-image of the touched set only; redo re-executes the
  pure command); per-section incremental digest (§2.2.3)
  under lumen's ruled identity definition (canonical-byte
  identity + relational reproduction — positions / topology
  / UV / mask / weights section digests recomposed, updated
  only for touched entries); the seven brushes of
  §3.4–§3.10 (Draw, Smooth, Grab, Pinch, Inflate, Scrape,
  Mask) at ONE level (level ≠ 0 refused by name
  `StrokeUnsupportedLevel`), pure functions of (mesh state,
  stroke data) under §3.3 (index-order iteration, touched
  sets sorted to index order, displacements computed for the
  whole touched set from pre-stroke state before any is
  applied, no hash-map influence on geometry/ordering/
  accumulation, mask interaction `(1 − mask[v])`); the cost
  law (§2.2.2) is structural — touched-set discovery via a
  uniform spatial grid maintained incrementally for touched
  vertices, digest/normal updates only for touched entries
  and their face-sharing neighbours; bounded-work refusals
  by name (§2.2.4: `StrokeTooManySamples`,
  `StrokeTouchedSetTooLarge`, `StrokeEmpty`,
  `StrokeNonFiniteSample`, `StrokeNonPositiveRadius`,
  malformed-mesh refusals `MeshSectionLengthMismatch`,
  `MeshFaceIndexOutOfRange`, `MeshNonFinitePosition`,
  `MeshMaskOutOfRange`, `MeshDegenerateFaceIndices`).
  Command census of 9 (seven brushes + `mesh.undo` +
  `mesh.redo`) on four faces over the one stack: code,
  headless CLI (`lumen-phase3-cli`), TUI
  (`lumen-phase3-tui`), GUI (`lumen-phase3-gui`) at the
  Phase 2 viewport-MODEL level, plus MCP
  (`lumen-phase3-mcp`, line-JSON; tool census == command
  census, proven against a spawned process). Cross-process
  continuity: the state file carries document + delta
  undo/redo stacks + op-log; a separate TUI process resumes
  a CLI process's state and undoes its stroke, restoring the
  pre-stroke hash (battery-pinned).
- **Gate battery (artefact: `crates/lumen-phase3/measure-step1.json`,
  produced by `lumen-phase3-measure` on primo).** (i) Replay:
  stroke-log replay byte-identical **5/5 at 17,954, 33,930
  and 249,571 verts** (the 249,836-class stress fixture as
  generated). (ii) Interactive rate at 33,930 verts: mean
  **475.1 µs/command (2,104.6 commands/s)** over 120 Draw
    commands against the 16,667 µs (≥ 60/s) bar — PASS.
  (First run on the pre-rebase tip read 493.6 µs /
  2,025.9 cmd/s; the figure above is the rebased tip
  34e1739s artefact, of record in measure-step1.json. The
  landing was rebased onto main 4fbe1cc — four unrelated
  commits landed by other lanes during the build — and the
  targeted batteries re-ran green on the rebased tip
  before the push.)
  (iii) Delta bound: one Draw stroke (radius 0.35) records
  6,960 delta bytes / 348 touched at 17,954 verts and
  97,260 B / 4,863 touched at 249,571 verts — delta tracks
  the touched set, a small fraction of either document.
  (iv) Surface census parity: identical 9 command names on
  headless/TUI/GUI/MCP; the cross-face script produces
  byte-identical output on all scripted faces. (v) Digest
  equivalence: `tests/digest_equivalence.rs` (2 tests) pins
  incremental == cold recomputation after every command in a
  mixed sequence incl. undo/redo and state save/load, in the
  pattern of the Phase 2 pin. (vi) Half validation / half
  adversarial: scoped suites **16 passed / 0 failed**
  (battery 9, adversarial 5, digest_equivalence 2) — the
  adversarial half covers oversize strokes (> 4,096 refused
  by name), malformed meshes, non-finite samples, and
  determinism attacks (interleaved editors, repeated replay).
  (vii) Broker full-workspace gate: full workspace via the primo heavy broker (gate script
  byte-verified before submission: final script 422 B,
  sha256 `6fc12f26…`; an earlier 410 B script, sha256
  `220b9b88…`, ran the root package only — 33 suites,
  765/0 — and was superseded for exactly that reason, the
  `--workspace` form being the full-workspace gate of
  record): **266 suites, 1,732 passed / 1 failed /
  12 ignored**, exit 101 on the one failure —
  `lumen-engine`'s `clip_shader_naga`
  (`torogao_frozen_shader_clip_validates_and_its_hashes_reproduce`,
  SPIR-V freeze reproduction), the known pre-existing
  failure: it reproduces identically on unmodified HEAD
  `080a4da` in this seat (stash-verified this landing), it
  is in a crate this change does not touch, and it passed
  at the Phase 2 C-1 gate, so an environment delta since
  then is implicated (today's /opt Slang install the
  visible candidate, as recorded at the Phase 2 follow-on).
  It is NOT a regression of this landing and no fix for it
  is folded into this step. The delta against the Phase 2
  follow-on gate (1,716 passed / 1 failed / 12 ignored) is
  exactly this entry's +16 tests..
- **Found and cured in-landing (recorded, Rule 13 spirit):**
  the first redo implementation diverged from stroke 2
  (Inflate) — root cause reproduced and confirmed: the
  normal-refresh expansion used edge neighbours only, so a
  quad face's diagonal vertex (which shares the face, hence
  its normal depends on the touched vertex) kept a stale
  normal. Cure: refresh expansion is by face
  (`vert_faces` → face vertices). The battery's
  undo/redo relational test is the pin.
- **Residual line (Step 1).** NOT DONE, by name: Step 2
  (multiresolution stack + `mesh.sculpt.set_level`; Step 1
  lands one level only), Step 3 (retopo §5, UV §6, bounded
  repair §6), Step 4 (rasterised viewport + pointer stroke
  path — the GUI here is viewport-model level only, as in
  Phase 2); the §8(a) 40-stroke keeper battery and its
  Owner's-eye still (not part of Step 1's gate); Phase 2
  carried residuals NOT absorbed (root `lumen-mcp` census
  fold-in — the mesh MCP face is the `lumen-phase3-mcp`
  binary over the same stack; timeline/dope-sheet/graph
  visual surfaces). No /opt deploy was in this commission.

## Phase 3 — Step 2 (multiresolution stack, lumen landing, 2026-12-25)

- **What landed.** In `crates/lumen-phase3` only (lumen's own
  implementation; no code shared with torogao): the
  multiresolution stack over Step 1's mesh command core
  (SPEC §4, §9 step 2). The document carries a base mesh
  (level 0) and subdivision levels above it, bounded at
  `MAX_LEVEL = 4`. `mesh.sculpt.set_level` is a named command
  on the Phase 2 command stack (execute/undo/redo via the
  global stack, op-log, cross-face continuity), added
  identically on every face — the Step 1 census of 9 grows to
  **10** (set_level + seven brushes + `mesh.undo` +
  `mesh.redo`) on code, headless CLI (`lumen-phase3-cli`),
  TUI (`lumen-phase3-tui`), GUI (`lumen-phase3-gui`,
  viewport-MODEL level), and MCP (`lumen-phase3-mcp`,
  line-JSON; `mesh.sculpt.set_level` takes
  `arguments.level`, verified against a spawned process).
- **Split + propagation rule (stated per SPEC §4).**
  Subdivision is the deterministic 1-to-4 split, a pure
  function of the source level's current buffers. New vertex
  buffer = source vertices first (indices preserved,
  attributes copied verbatim), then one edge-midpoint vertex
  per undirected edge in first-encounter order (faces scanned
  in index order, edges in cyclic order; the edge map is
  lookup-only, never iterated), then one centre vertex per
  quad face in face order. A quad [a,b,c,d] becomes
  [a,mab,ctr,mda], [mab,b,mbc,ctr], [ctr,mbc,c,mcd],
  [mda,ctr,mcd,d]; a tri [a,b,c] becomes [a,mab,mca],
  [mab,b,mbc], [mca,mbc,c], [mab,mbc,mca]. Midpoint/centre
  attributes are the linear average of their parents:
  positions, UV and mask averaged; skin weights slot-wise
  averaged then renormalised to sum 1, bone indices from the
  first (lowest-index) parent. Skin weights are carried,
  never orphaned: every level's section lengths equal its
  vertex count by construction, and the correspondence of
  every new vertex to its parents is defined by the scan
  order above (counted in the gate, not asserted).
- **Per-level semantics.** A stroke applies at its recorded
  level (§3.1) to that level's vertex buffer only;
  displacements are stored per level and a higher-level
  stroke does not rewrite lower-level buffers (level
  position-hash isolation pinned by test). A stroke naming
  an unbuilt level is refused by name (`StrokeUnbuiltLevel`);
  `set_level` past the bound refuses by name
  (`SetLevelExceedsBound`), and skipping a level refuses by
  name (`SetLevelUnbuilt`). Undo of a stroke at level L
  restores exactly L's buffer (delta records now carry their
  level); strokes at other levels stay intact; undo order
  remains the stack's global order. All seven brushes work
  at every built level under §3.3 determinism (index order,
  no hash-map influence — the split's edge map and the
  spatial grid are lookup-only). The §2.2.2 cost law binds
  at every level (delta records per level; stroke cost
  O(k + s) in that level's touched set). Bake-down is
  Phase 5 — NOT here.
- **Digest (lumen's ruled identity, Owner 2026-12-25
  13:31 PT, G1 14:36 PT).** Per-section incremental digests
  extend per level: the document hash recomposes from every
  level's per-section accumulators in level order plus the
  active level index, under canonical-byte identity +
  relational reproduction. `tests/digest_equivalence.rs`
  (3 tests) pins incremental == cold after every command
  incl. set_level, cross-level strokes, undo/redo and
  save/load. Switching levels swaps buffers + accumulators
  (O(level) cache rebuild on a switch; strokes pay it only
  when they address a non-active level).
- **Gate battery (artefact: `crates/lumen-phase3/measure-step2.json`,
  produced by `lumen-phase3-measure` on primo; scoped suites
  25 passed / 0 failed — battery 9, adversarial 5,
  digest_equivalence 3, step2 8).** (i) Split determinism:
  subdividing the 33,930-vert base reproduces level 1
  (135,198 verts) byte-identically **5/5**. (ii) Replay:
  cross-level stroke logs (strokes at levels 0 and 1,
  set_level commands, all seven brushes at level 1) replay
  byte-identically **5/5 at 17,954 (L1 71,434) and 33,930
  (L1 135,198)**, and **5/5 at the subdivided stress case**:
  a 61,952-vert base subdivided to a **247,104-vert level 1**
  (the 249,836-class envelope at the level, as stated in
  the artefact). Step 1 flat replay also re-verified 5/5 at
  17,954 / 33,930 / 249,571. (iii) Level isolation: a
  level-L stroke leaves every other level's position hash
  unchanged, and undo at L leaves other levels' strokes
  intact (test-pinned both directions). (iv) Attribute
  correspondence: after subdivision the new vertex count
  equals the counted expectation (corners + unique edges +
  quad centres) and UV/mask/bones/weights exist for every
  new vertex with zero orphans (counted); every weight set
  sums to 1. (v) Interactive bar: Draw commands at level 1
  on the 34k-class fixture (135,198-vert level) — mean
  **2,254.3 µs/command (443.6 commands/s)** over 120
  commands against the 16,667 µs / ≥ 60/s bar — PASS;
  level-0 rate re-measured 481.8 µs (2,075.8/s). (vi)
  Surface census: 10 command names identical on
  headless/TUI/GUI/MCP; cross-process continuity across a
  level switch IS supported by the Step 1 harness and is
  pinned (CLI process builds level 1 + strokes at level 1,
  a separate TUI process resumes the state file and undoes
  the stroke, restoring the pre-stroke hash). (vii) Half
  validation / half adversarial (§11.5): set_level past
  the bound and level-skipping refused by name, strokes at
  unbuilt levels refused by name, determinism attacks
  across level switches (switch-history independence of
  per-level buffers, test-pinned), plus the Step 1
  adversarial suite unchanged in shape (its level refusal
  is now `StrokeUnbuiltLevel`, the Step 2 name for the
  same refusal). (viii) Broker full-workspace gate: primo heavy broker
  (one job at a time, 12 GiB floor, job-id
  `engine-phase3-lumen-step2-fullgate-20261225`; gate
  script byte-verified before submission: 552 B, sha256
  `f422e6f315fcaad488ce7d0c8bfac7225ea71e5332edd9c4af1f2db7bc27294b`,
  the `--workspace` form with CARGO_TARGET_DIR + TMPDIR on
  bulk2 because primo root was 100% full): **269 suites,
  1,759 passed / 1 failed / 12 ignored**, exit 101 on the
  one failure - `lumen-engine` clip_shader_naga
  (`torogao_frozen_shader_clip_validates_and_its_hashes_reproduce`,
  SPIR-V freeze reproduction), the known pre-existing
  failure: **proven pre-existing this landing** by
  reproducing it identically on unmodified base `67d8ec8`
  in a bulk2 worktree, in a crate this step does not touch.
  It is reported as pre-existing, not a regression, and no
  fix for it was folded into this step.
- **Environment note (recorded, not a code defect).** Primo
  root was 100% full during this landing (43 MB free); all
  cargo artefacts and test temp state were placed on bulk2
  (`CARGO_TARGET_DIR`, `TMPDIR`). Two early scoped runs saw
  a cross-process test fail when its state file wrote to
  the full root filesystem; with temp state on bulk2 the
  scoped suites pass repeatedly (4/4 full runs). No code
  change was made for this; it is named here so a future
  reader does not chase it as a regression.
- **Residual line (Step 2).** NOT DONE, by name: Step 3
  (retopo §5, UV §6, bounded repair §6), Step 4
  (rasterised viewport + pointer stroke path — the GUI
  here is viewport-model level only); Phase 5 bake-down of
  multiresolution detail; the §8(a) 40-stroke keeper
  battery and its Owner's-eye still (not part of this
  step's gate; no keeper verdict claimed); Phase 2 carried
  residuals NOT absorbed (root `lumen-mcp` census fold-in;
  timeline/dope-sheet/graph visual surfaces). No /opt
  deploy was in this commission.

## Phase 3 — Step 3 (retopo §5, UV §6, bounded repair §6, lumen landing, 2026-12-25)

- **Landed.** Census 10 → 27 commands: the six bounded repair
  commands (`mesh.repair.{merge_duplicates, weld, fill_holes,
  remove_degenerate, fix_normals, make_manifold}`), six retopo
  commands (`mesh.retopo.{begin, project, quad_patch,
  quad_extend, relax, commit}`), five UV commands
  (`mesh.uv.{seam_mark, seam_clear, unwrap, pack, repair}`),
  all on the Phase 2 command stack (execute/undo/redo, op-log,
  cross-face continuity). Undo generalised:
  `UndoEntry::{Stroke, Generic}`, redo re-executes the pure
  command. Census identical on all faces (headless/CLI, TUI,
  GUI viewport-model, MCP), incl. a live MCP Step 3 call.
  Scoped suites: battery 9, adversarial 5, digest_equivalence 3,
  step2 8, step3 25 — 50 passed, 0 failed.
- **quad_extend formula (of record).** For boundary vertex v,
  boundary tangent t(v) = normalised sum of the two
  boundary-edge directions at v; extension direction
  e(v) = normalise(cross(N(v), t(v))) with N(v) the
  area-weighted vertex normal, flipped when
  e(v)·(v − loop_centroid) < 0 so it points away from the
  patch interior; new vertex = project(v + e(v)·step),
  step = mean boundary edge length. Extends the
  first-discovered boundary loop.
- **Project.** Deterministic closest point (Ericson triangle
  algorithm), faces in index order, quads as tris (0,1,2)
  then (0,2,3); strictly-smaller distance wins, so ties keep
  the lowest face index. Pinned by a doubled-source tie test.
- **Commit checks.** Refusal `RetopoCommitRefused: failing
  checks: …` listing `NonManifoldEdges(n)`,
  `DegenerateFaces(n)`, `QuadRatioBelow95(x)`,
  `VertexCountAbove8000(n)`.
- **Cure landed in-step (reproduced first).** Commit counted
  boundary edges as non-manifold: a 4×6 partial patch
  (census non-manifold 0, boundary 16) refused as
  `NonManifoldEdges(16)`, which made every open patch
  uncommittable and quad_patch/quad_extend dead commands.
  Commit now refuses on edges with >2 faces only — boundary
  is manifold-with-boundary, the same ruling make_manifold
  records. Gate (b) is a closed target (boundary 0), so its
  numbers are unchanged by the cure.
- **Cure landed in-step (reproduced first).** Unwrap undo
  restored only prior UVs onto the seam-split topology;
  post-undo hash diverged from the pre-unwrap hash. Unwrap
  is a whole-document command (§2.2.2) and its delta now
  carries the whole prior document, like make_manifold.
- **Repair notes.** merge_duplicates and weld share one
  implementation (quantised-position grouping, eps = 0 is
  exact bits, survivor = lowest index, buffers compacted in
  index order, collapsed faces dropped, seams cleared): in
  this document model weld ≡ merge + re-index. fix_normals
  is SPEC-pinned to recompute area-weighted vertex normals
  in face-index order and refuse non-manifold input
  (`FixNormalsNonManifoldInput`); winding unification is
  NOT part of it. make_manifold splits >2-face edges and
  disconnected vertex fans by duplication in index order;
  boundary edges are left as manifold-with-boundary.
- **Travelling fixtures (hash-frozen).** The factory base is
  frozen as a JSON dump at
  `crates/lumen-phase3/fixtures/factory-base.json`,
  sha256 `0f53e318c06f54f72a85e4e2ad1d968f1d93d0df3877b388d115a187fed46aa5`
  (lumen-factory cannot be a path dependency — its own
  `[workspace]` makes two workspace roots; the dump was
  produced by a temporary example in the factory tree,
  run once and deleted, factory tree untouched). Head cage
  1,044 verts, 72 boundary edges (two 36-vert coincident
  pole rings) → estate weld (eps 0) → 974 verts →
  spherical resample (65×130 + 2 poles = 8,452) →
  set_level 1. **Deviation, named:** subdivision brackets
  the 34,000-vert working size (16,094 / ~64,376), so the
  fixture is built by resample and measures **33,802
  verts** at level 1, not 34,000. Fixture hash
  `233d74364af03148d04618813775ef4b2918f7c5b2e49d63f26e404d0c0e4b9f`.
  40-stroke script (all seven brushes, MirrorX, at level 1)
  replay 5/5; sculpt hash
  `d0d8671963fcd1f13be41560e59103edff9ff22cc24654e751e1bac8b4bcd5c1`;
  post-sculpt census: non-manifold 0, boundary 0,
  degenerate 0, verts unchanged. Symmetry error under
  MirrorX measured 0.457 of head width over 28,578 paired
  verts — recorded as measured, pairing method = nearest
  mirrored vertex; no numeric budget for this leg was
  confirmed in §8(a). The judged-size still (320×320 BMP,
  307,254 B) is filed fixture-class in the seat artefacts;
  the §8(a) keeper verdict is the Owner's eye and is NOT
  claimed here.
- **Gate (b) retopo — PASS.** Travelling retopo script only
  (begin → quad_patch rows 44 cols 80 full spans → relax 2
  → project → commit): quad ratio **0.9556** (3,440/3,600)
  ≥ 0.95; verts **3,522** ≤ 8,000; non-manifold edges **0**;
  degenerate faces **0**; replay **5/5**; hash
  `99c2ef363244b281a47aad70e9d458681a20f79edcac59a99d5ca0c59da393ac`.
- **A10 (lumen's own factory implementations, own rigging
  path).** Legs run on the gate (b) output: joint count
  **67**; A10.2 census diff **0** (two independent parses
  compared elementwise); leak **0.0 %** (every vert assigned
  to Head at weight 1 per the factory skull-pinning rule;
  non-Head weight mass summed); A10.1 head articulation
  (LBS yaw about the Head joint at +20°/−15°/+30°) angle
  errors **[3.05e-5, 3.05e-5, 7.6e-6] degrees**. **Residual
  by name:** the full-body A10.1 legs (elbow/knee/hip/
  shoulder/spine angles and the arm→belly leak form)
  cannot run on a head fixture — named, not claimed, not
  silently skipped.
- **Gate (c) UV, head — PASS, all legs.** Density
  convention (of record): each chart is measured against
  its own 2048² region atlas — the ZZZ Class A per-region
  painting convention the budgets were derived from; a
  single shared atlas cannot reach 8 px/mm on a real-size
  head. Combined-pack legs (occupancy, overlaps) are
  measured on the document as packed. **[Rule-13 strike,
  2026-12-26: the own-atlas density convention in this
  bullet is STRUCK as the gate leg by the Owner ruling of
  2026-12-26 (closing grill, density item). The coded
  figure prices chart size, not texel density
  (approximately 2007 / (chart long axis in mm); on the
  reference it moved 2.84 to 1.90 when only the pack
  order changed). The gate leg is now the per-region
  density - see the density addendum after the gate (c)
  cure addendum below. The coded fields stay in the
  measure output for continuity of record. On the
  current tree the head's density legs read face 1.90
  against the 8 budget and ratio 12.63 against 4:1 -
  they do NOT pass; the head gate's other legs stand as
  written.]** 12 charts (index
  seams on the retopo grid: wrap meridian + meridians at
  columns 27/53 with pole fans, latitude rings at rows
  15/22/29). Face chart density **13.73 px/mm** ≥ 8;
  densities 13.30–18.74 across charts, ratio **1.41** ≤ 4;
  distortion mean |log2| **0.145** ≤ 0.25, p95 **0.641**
  ≤ 1.0; flipped **0**; overlaps **0**; occupancy **0.770**
  ≥ 0.70 at margin 0.01; replay **5/5**. Per-chart honesty:
  the two relief charts carry the distortion (chart 7 mean
  0.670 / p95 1.979; chart 10 mean 0.449 / p95 1.192); the
  aggregate passes because they are a minority of faces.
- **Gate (c) UV, ZZZ Class A reference — PARTIAL, legs
  reported as measured.** The reference is a **proxy**,
  named: no official ZZZ model file exists in the lumen
  tree (verified by tree search); the reference is the
  frozen factory base concatenated in factory order,
  welded, winding-unified, subdivided once: **15,774
  verts / 31,248 faces — below the Class A band
  17,673–33,673**, a second named deviation. Winding
  unification is fixture data preparation, not a repair
  command: the factory base ships whole segments wound
  backwards (BFS unification flips exactly 2,000 of
  31,248 faces; a mis-wound face has negative signed UV
  area under every embedding, so the zero-flip budget is
  only meaningful on the unified reference; SPEC pins
  fix_normals to normal recomputation, so the cure could
  not live there). Its authored per-part UVs are not
  usable (24,506/31,784 faces flipped in our convention,
  mean |log2| 1.173), so the leg genuinely exercises the
  estate unwrap. Seams: tiered cutting (diameter path for
  components ≤150 faces; vertex-disjoint quartering above;
  recursion on charts >250 faces, depth cap 8; sliver
  merge <4 faces) → 5,949 seam edges, 430 charts.
  Results: flipped **0** ✓; overlaps **0** ✓; distortion
  mean **0.227** ≤ 0.25 ✓; p95 **1.068** vs 1.0 ✗;
  occupancy **0.375** vs 0.70 ✗; body/garment minimum
  density **1.198 px/mm** vs 2 ✗; density ratio **3,100**
  vs 4 ✗. The ratio is structurally driven under the
  pooled convention: mm-scale accessory charts (world
  area 3e-6 m², near-perfect embeddings) measure density
  ~840 px/mm against body charts at 0.27–1.2, because the
  recorded density divides by the chart's own packed long
  axis — chart size, not embedding quality, sets the
  extremes. Occupancy is bounded by fill × embedding
  efficiency over 430 charts; shelf packing measured
  0.21–0.24, skyline + PCA orientation 0.375. These three
  legs (and p95) are NOT claimed; they are the measured
  state of the estate solver on the proxy reference.
- **Unwrap solver (of record).** Per chart, candidates
  compete under one lexicographic comparator — fewer
  flipped faces, then fewer intra-chart overlapping
  pairs, then lower area-normalised distortion: greedy
  hinge unfolding; cotangent-harmonic relaxation over the
  greedy boundary; Tutte rectangle; circle-boundary
  harmonic; LSCM (2-pin, conjugate gradient on the normal
  equations, fixed iteration count, no convergence test);
  area relaxation. Any candidate with flips first passes a
  flip-monotone relaxation. The overlap term is load
  bearing: a folded LSCM sheet preserves areas and scores
  deceptively well (synthetic cap: score 0.39 with 35
  overlapping pairs; the circle candidate wins the cap
  cleanly at 0.629). Pack: PCA orientation per chart,
  one common scale (per-chart normalisation measured
  worse on the head gate — face density 11.48 → 4.96 —
  because the recorded per-axis fit is anisotropic),
  skyline placement in chart-index order, width from a
  fixed candidate list by best fill.
- **Refusals by name (pinned by tests).** RetopoNoSession,
  RetopoSessionAlreadyOpen, RetopoTargetEmpty,
  RetopoBadPatchDensity/Span/Seed/ExtendRows/
  RelaxIterations, RetopoCommitRefused (listing checks);
  UvSeamVertexOutOfRange, UvSeamEdgeNotInMesh,
  UvSeamNotMarked, UvSeamBadEdgeList,
  UvUnwrapClosedMeshNoSeams, UvPackBadMargin,
  UvPackBadResolution, UvRepairUnknownDefectClass,
  UvRepairEmptyDefectList; RepairBadEpsilon,
  FillHolesBadBound, FillHolesLoopTooLarge,
  FixNormalsNonManifoldInput.
- **Broker full-workspace gate.** Primo heavy broker,
  job-id `engine-phase3-lumen-step3-fullgate-20261225`,
  12 GiB floor, admitted attempt 1. Gate script
  byte-verified before submission (289 B, sha256
  `01bdf92ebf0d0b4dab0f0a2ddb34c351dfe5febf346991367198457dbeb886e2`;
  `--workspace` form; CARGO_TARGET_DIR + TMPDIR on bulk2):
  **271 suites, 1,784 passed / 1 failed / 12 ignored**,
  exit 101 on the one failure — `lumen-engine`
  `clip_shader_naga`
  `torogao_frozen_shader_clip_validates_and_its_hashes_reproduce`,
  the known pre-existing SPIR-V freeze failure, **proven
  pre-existing this landing** by reproducing it
  identically on unmodified `a8507b3` (the main tip this
  landing rebased onto) in a bulk2 worktree, in a crate
  this step does not touch. No fix folded in.
- **Artefacts.** In-tree: `crates/lumen-phase3/measure-step3.json`.
  Seat artefacts (primo
  `~/.local/share/pax/engine-phase3-lumen-step1-20261225/step3-artefacts/`):
  `measure-step3-raw.json` (full per-chart census),
  `measure-step3-head.json`, the fixture-class still.
  Theodolite: zeros UNTESTED — no same-session planted
  control was run; the claim is not made.
- **Residual line (Step 3).** NOT DONE, by name: Step 4
  (later commission, untouched); §8(a) keeper still =
  Owner's eye, not claimed; Phase 2 carried residuals NOT
  absorbed; gate (c) ZZZ legs p95 / occupancy /
  body-density / density-ratio NOT met on the proxy
  reference (numbers above, not hidden); full-body A10.1
  legs not run (head fixture, reason above); the known
  pre-existing `lumen-engine` SPIR-V freeze failure is
  reported at the workspace gate as pre-existing if it
  fires — no fix folded in.

- **Gate (c) cure addendum (gap item 9, 2026-12-26).**
  The ZZZ leg above was measured on a proxy below the
  Class A band. This addendum re-runs gate (c) on a true
  Class A reference and lands the one cure the
  measurement supported.
  - **True Class A reference.** Nicole 1.0, official
    HoYoverse MMD distribution PMX (primo
    `/mnt/bulk2/zzz-mmd-corpus/extracted/1.0_2cpVKF3qcV/妮可.pmx`,
    sha256 `fbadad097240e732c60210bf2e380993679dda5f9ffdab89e1e6f6913088f5fc`):
    **29,106 verts / 42,075 tris** — inside the Class A
    band (17,673–33,673 verts) the proxy missed. Parsed
    with a lane-written PMX reader; the parse reproduces
    the census figures for this model exactly (face
    region 1,636 tris, hair 5,147, body 15,609). Fixture:
    one part per material, positions converted at
    0.08 m per PMX unit (the mmd_tools default import
    scale; Nicole stands 1.66 m), no weld, no winding
    unification, no subdivision: primo
    `/mnt/bulk2/pax-cache/gap09-gate-c-uv-20261225/nicole-ref.json`,
    sha256 `a63f3c7bac33f4d31bd78aedd39508b57f923bcd8e8d20f190cf69dc3f72bcbf`.
    Not committed (HoYoverse geometry; hash-pinned
    here). One finding in the file as shipped: the
    hair+ material is a geometrically identical
    duplicate of the hair material (all 5,147 tris,
    identical positions) — a coincident shine shell;
    it is kept, and the overlap reading below is
    stated with it in mind. The measure binary gained
    a reference leg (`fixtures::reference_from_fixture_json`)
    running the identical unwrap, pack, repair, metrics
    pipeline as the proxy leg; full output in-tree:
    `crates/lumen-phase3/measure-gate-c-reference.json`.
  - **Gate (c) on the true reference — NOT PASS, legs
    as measured.** Seams: 8,244 edges, **1,814 charts**
    (median 6 faces; the tiered cutting over-segments a
    production mesh). Raw unwrap+pack: flipped **2**,
    intra-chart overlaps **512**, occupancy **0.405**,
    distortion mean **0.356**, p95 **1.807**. Repair
    then fails by name —
    `UvRepairFlippedUnfixable: face 17418` (body chart,
    144 faces) — leaving flipped **1**, overlaps
    **511**. Against the budgets: flipped ✗, overlaps
    ✗, mean ✗ (0.356 vs 0.25), p95 ✗ (1.807 vs 1.0),
    occupancy ✗ (0.414 after the pack cure below, vs
    0.70).
  - **Density legs — the convention is the finding.**
    Coded (own-atlas) readings: face-region minimum
    **11.37 px/mm** ✓ (bar 8); body/garment minimum
    **1.90** ✗ (bar 2); ratio **751** ✗ (bar 4). Pooled
    (one shared 2048² atlas): body/garment minimum
    **0.0108 px/mm**, ratio **13,404**. Neither
    convention measures a texel density the machinery
    can act on: the coded figure is approximately
    2007 / (chart long axis in mm) — it prices chart
    size, and it moves when only the packing order
    changes (same unwrap, two pack orders: body/garment
    minimum 2.84 → 1.90); the pooled figure is capped
    near 1.2 px/mm for any 3.94 m² mesh in one 2048²
    atlas. The SPEC budgets cohere only under the
    per-region 2048² derivation they were taken from.
    Budgets unchanged; the convention question is
    named for the closing grill.
  - **Diagnosis (measured, not inferred).** (i) The
    rectangle-boundary Tutte candidate is structurally
    degenerate on ribbon charts: boundary verts placed
    along one straight rectangle side are collinear, so
    faces among them have exactly zero area — on **827
    of 1,799 charts** (up to 21 faces on one chart).
    3,000 sweeps change nothing (structural, not
    convergence), and an exact sparse solve reproduces
    it (65 zero faces on one 498-face shell, all on one
    rectangle edge). Zero-area faces are invisible to
    the flip test (signed area < 0) and to the SAT
    overlap test, and their score is infinite, so the
    degenerate candidate displaced healthy candidates
    on the overlaps rank: on the worst charts the
    shipped winner was the circle candidate at
    distortion ≈ 3.0 while a fold-free harmonic
    candidate sat at 0.73–1.06. (ii) Ranking is
    nevertheless not where the gate is lost. Measured
    alternatives — zero-area counted as flips; a
    (negative, zero) pair rank; score-before-overlaps;
    flip-relaxed greedy as a candidate (500 and 2,000
    sweeps); relaxation of the harmonic winner; guarded
    pre-relaxation at 200 iterations; Tutte at 3,000
    sweeps — move the reference totals by at most 0.005
    mean and 3 overlaps; the pair rank regresses the
    proxy (overlaps 0 → 5) and the zero-as-flip form
    promotes a real flip the proxy repair cannot fix.
    Both comparator changes were reverted on that
    evidence; the comparator of record above stands.
    (iii) The overlaps are intrinsic to the charts as
    cut: on the ~185 charts with p95 > 1, every solver
    family tried (greedy, harmonic, Tutte, circle,
    LSCM, area-relaxed) ships overlaps or flips —
    curved shells and ribbons that no tried embedding
    flattens cleanly. The missing machinery is an
    unwrap-to-seam feedback: split a chart whose best
    candidate still flips or overlaps, and re-embed.
    That is the named next cure, scoped for the closing
    grill; it is not folded into this landing.
  - **Cure landed: pack order.** Skyline placement now
    runs in descending scaled-height order (ties:
    descending width, then chart index — total and
    deterministic), replacing chart-index order.
    Measured effect, same unwrap: head occupancy
    0.770 → **0.862** (head gate still PASS, all legs:
    face density 10.61 ≥ 8, ratio 1.82 ≤ 4, mean
    0.147, p95 0.652, flipped 0, overlaps 0; head
    figures are the rebased-tree reading — gap item
    10's MirrorX cure moved the head fixture between
    the first cure run, occupancy 0.879 there, and
    this one); proxy
    occupancy 0.375 → **0.473**, ratio 3,100 → 1,655,
    body/garment minimum 1.198 → 1.568, overlaps stay
    0; reference occupancy 0.405 → 0.414. The "skyline
    placement in chart-index order" line in the solver
    paragraph above is superseded by this addendum.
  - **Torogao parity leg — not run, named.** Torogao
    Phase 3 Step 3 has not landed (its tree has no
    step3.rs or UV commands; seat at the Step 2 tip
    527aa81a), so there is no torogao UV machinery to
    re-run gate (c) against. Blocked on the separate
    torogao Steps 3–4 lane; the parity re-run belongs
    to that landing.
  - **Broker full-workspace gate (this addendum).**
    Primo heavy broker, job-id
    `gap09-gate-c-uv-20261225`, 12 GiB floor. Final
    gate script byte-verified before submission
    (758 B, sha256
    `64b6440192cf5a113b9ee9090da7d467d1d94bfd49ceb6004ecbb93aad17a85d`;
    CARGO_TARGET_DIR + TMPDIR on bulk2), run on the
    rebased tree (this addendum rebased onto the
    sibling gap landings, f3208ca): phase3 suites
    green, the measure reproduced the proxy and
    reference legs exactly, and `cargo test --release
    --workspace --no-fail-fast`: **286 suites, 1,851
    passed / 0 failed / 12 ignored**, exit 0. (The
    pre-rebase run on f4c7127 read 274 suites, 1,800
    passed / 1 failed — the one failure was the
    `lumen-engine` SPIR-V freeze test, cured upstream
    by gap item 12's landing 69ca521 before this
    addendum rebased onto it.)
  - **Residual line (gate (c) cure).** NOT DONE, by
    name: gate (c) on the true Class A reference does
    not pass (flipped 1 post-repair, overlaps 511,
    mean 0.356, p95 1.807, occupancy 0.414, density
    legs convention-bound as above); the
    unwrap-to-seam feedback cure is designed in the
    diagnosis but not built; the density-convention
    and per-region packing questions go to the Phase 3
    closing grill; the torogao gate (c) leg awaits
    torogao Step 3.
  - **Density leg re-derived per-region (Owner ruling
    2026-12-26; the closing grill's density item,
    answering the question the cure addendum carried
    up).** The budgets are untouched; the leg now
    measures what their derivation specifies.
    Derivation: the SPEC S8(c) budgets come from the
    ZZZ Class A painting convention - one 2048x2048
    atlas PER REGION (face/hair/body/skin): the face
    budget 8 px/mm sits under Maren's measured
    face-atlas density of 11, the body budget 2 is a
    roughly 3x lift over her body strip's ~0.7, and the
    4:1 cap forbids her 15.7:1 spread. Neither coded
    candidate measures that quantity: the own-atlas
    figure is ~2007 / (chart long axis in mm), chart
    size rather than density (the cure addendum's
    2.84 -> 1.90 flip on pack order alone), and a
    single pooled atlas is structurally capped near
    1.2 px/mm for a 3.94 m2 character. The re-derived
    measure: for region R with total embedded UV area
    A_R = sum a_i, chart i reads d_i = 2048(1 - 2m) /
    sqrt(A_R) x sqrt(a_i / A_i_world) / mm_per_unit -
    its texel density if R's charts were re-homed to
    their own 2048x2048 atlas at the recorded margin,
    relative sizes preserved. It is a function of
    areas and region membership only, hence invariant
    under re-placement, re-ordering, rotation and
    common rescaling of the pack - the pack-order
    falsifier the old leg fails by construction.
    Regions on the reference come from each chart's
    dominant material (the fixture's material names
    carry the region); the head and proxy subjects
    carry no materials and form a single region each,
    named as such. Sanity check in the derivation's
    own terms: Nicole's face region, painted on its
    own atlas, sits at an isometric 10.08 px/mm - the
    same shape as Maren's 11.
  - **Falsifier (battery).** Two tests in
    crates/lumen-phase3/tests/step3.rs:
    region_density_matches_the_per_region_derivation
    (hand-computed region values on a synthetic
    three-chart / two-region document; a 1 mm fragment
    reads its region's density while its coded figure
    reads ~70x higher) and
    region_density_is_invariant_under_replacement_and_rotation
    (rotate one chart 45 degrees, translate another,
    rescale all UVs x2.5: region readings identical to
    1e-3 relative; the rotated chart's coded figure
    moves > 5%). Both pass.
  - **Re-run, old vs new.** This landing's tree is
    3e36079a + this change; the seam-feedback lane had
    NOT landed, and the flipped/overlap legs below
    still read as they do for that reason. Every
    non-density leg and every coded density reproduces
    the cure addendum exactly. Head (bars: face >= 8,
    ratio <= 4): face density coded 10.61 -> region
    **1.90 FAIL**; ratio coded 1.82 -> region
    **12.63 FAIL**. Driver, measured: chart 7 - one of
    the two relief charts the Step 3 entry already
    flags for distortion - holds 0.783 of the head's
    0.862 total UV area at area stretch q = 9.44
    against its siblings' ~0.87, so in the packed
    texture the face chart genuinely receives
    1.90 px/mm at 2048x2048; the own-atlas PASS was a
    convention artefact. The head gate's remaining
    legs stand (flipped 0, overlaps 0, mean 0.147,
    p95 0.652, occupancy 0.862): gate (c) head is NOT
    PASS on its density legs under the re-derived leg.
    Proxy (single region; bars: body/garment >= 2,
    ratio <= 4): body/garment minimum coded 1.568 ->
    region **0.173 FAIL**; ratio coded 1,655 -> region
    **551 FAIL**; the PARTIAL status stands, as named
    in the cure addendum. True reference (bars: face
    >= 8, body/garment >= 2, ratio <= 4): face-region
    minimum coded 11.37 -> region **7.97 FAIL** - the
    face region is near-uniform (worst chart q 0.096
    vs region mean 0.121), a near miss, not a fiction;
    body/garment minimum (the same major-chart class
    as the coded leg, area_world >= 0.02) coded 1.90
    -> region **0.077 FAIL** - the drivers are major
    body/skin charts whose embeddings collapse (charts
    629/1262/1266 carry ~zero UV area over 64-77
    faces; their coded figures read 13.08-14.27 by
    bounding-box size), and the body region's
    isometric level is itself 1.54, under the bar
    before any spread; ratio coded 751 -> region
    **54,243 FAIL** (max: a 1-face skin fragment of
    2e-6 m2 at 1,031; min: collapsed chart 629 at
    0.019). The reference stays NOT PASS; each density
    failure is now a located statement about the
    unwrap - the collapsed charts are the same
    population behind the distortion and overlap
    failures - where the coded legs reported a face
    PASS and hid the collapses entirely.
  - **Torogao parity.** Torogao's bench coded the
    same own-atlas metric; the same re-derived leg is
    implemented there as its own code (its subjects
    carry no material regions: one region per subject,
    named). Head subject: face 12.55 -> **5.04 FAIL**
    (bar 8), min 12.55 -> 4.92 pass, ratio 1.94 ->
    1.17 pass. Proxy subject: face 10.58 -> **4.61
    FAIL**, min 10.58 -> 4.53 pass, ratio 1.67 -> 1.20
    pass. Its ledger carries the matching strike and
    addendum.
  - **Broker full-workspace gate (this addendum).**
    Primo heavy broker, job-id
    gap09-density-lumen-20261226, 12 GiB floor; gate
    script byte-verified before submission (427 B,
    sha256
    ddd743ed6b3b5de82d8c2a3b593fee48ba1c73fd1f7b3f82d8750c6ea8c8095d).
    cargo test --release --workspace --no-fail-fast
    on the landed tree (this change rebased onto
    f1f6bd0, the S8(a) re-derivation landing): **286
    suites, 1,854 passed / 0 failed / 12 ignored**,
    exit 0 (the pre-rebase run read 1,853; the
    S8(a) landing's added test accounts for the
    difference). Clippy: no diagnostics on any added
    line.
    Sequencing deviation, named: the gate ran against
    a lane-private CARGO_TARGET_DIR after the shared
    per-repo target was shown to mix artefacts between
    concurrent lanes (a test binary linked a foreign
    rlib lacking the new field); the deviation changes
    no source or test content.
  - **Residual line (density re-derivation).** NOT
    DONE, by name: gate (c) still does not pass - on
    the reference every leg fails under at least one
    honest measure, and the head's density legs now
    fail with their driver named (chart 7's area
    share) for the seam-feedback cure to answer; the
    per-region PACKING question (whether the pack
    itself should home each region to its own atlas,
    as the painting convention the budgets assume)
    remains an Owner question for the closing grill -
    this addendum re-derived the MEASURE only.

## Phase 3 Step 4 — rasterised viewport + pointer stroke path (2026-12-25)

Step 4 of SPEC SS9, the phase's last step: the GUI face lands
after the commands it issues exist. Gate (d) is the phase
exit proof. Artefacts: in-tree
`crates/lumen-phase3/measure-step4.json`; seat artefacts
(primo `~/.local/share/pax/engine-phase3-lumen-step1-20261225/step4-artefacts/`):
the two viewport frames below.

- **What landed (crates/lumen-phase3 only).** New module
  `viewport`: (1) the rasterised viewport — the tree's own
  software rasteriser (`fixtures::render_still_bmp`,
  orthographic front view, z-buffered, flat-shaded, BMP
  out), exposed as `render_frame` over the CURRENT document
  state on every call; the viewport holds no model of its
  own, so execute/undo/redo are reflected by construction
  (pinned: frame changes by one stroke, undo restores the
  prior frame byte-identically, redo restores the stroked
  frame). (2) The pointer stroke path (SS3.1):
  `capture_pointer_stroke` unprojects viewport pixels at
  capture time onto the mesh's view sphere — centre = the
  document frame centre (`fixtures::head_frame`, the same
  frame the rasteriser projects with), radius =
  max(rad.x, rad.y), front hemisphere — or, outside the
  sphere, onto the view plane through the centre. The
  recorded Stroke is issued as the ordinary sculpt command
  for its tool: identical command path to headless/TUI/MCP,
  no direct mesh mutation from the pointer, ever. The GUI
  binary (`lumen-phase3-gui`) gains `--render <bmp>` /
  `--render-size`; the shared script language gains
  `render` / `render-to`, `pointer`, `pointer-capture`
  (recorded stroke as JSON, no issuance) and `stroke-json`
  (issue from recorded data alone) — identical lines on
  every face. **The census does not grow: 27 commands**,
  identical on headless, TUI, GUI and MCP (pointer capture
  is a face-local input method producing command data, not
  a command). Raster path choice, of record: the smallest
  honest route (Ponytail) — the software rasteriser already
  in the tree; no GPU path is required by any gate.
- **Gate (d) — PASS, every leg.** (i) The gate-(a)
  40-stroke script + retopo script + UV task (the travelling
  chain of Steps 1-3) run per face over fresh head fixtures:
  doc hash `d9b35cd1d4b958cfe0496f22ef79600bbd4d928927c6cec98240e6f5cd68a78a`
  and canonical-bytes sha256
  `170bc6fefce7f92bfc086b02dd08b0fad35e0cba8091d8c5a007ebbd063d7d06`
  identical on headless, TUI and GUI; op-logs identical.
  Per-face binary parity on a mixed script (sculpt +
  pointer + retopo + UV + render) is pinned in
  `tests/step4.rs` through the actual cli/tui/gui binaries,
  including the GUI's `--render` frame agreeing with the
  script's own render line. (ii) Census 27 on every face
  including MCP (the MCP census is the same CAPABILITIES
  constant, re-pinned this step). (iii) **Op-log continuity
  across a face switch mid-script** (measure form): strokes
  1-20 headless, stroke 21 applied **by pointer** in the
  GUI segment (8 samples, captured on that exact state),
  strokes 22-40 after, then TUI-segment undo x2 / redo x1:
  final hash
  `63178a547f8bad193a205664f4de6e113b1920ccfa76eace428b44f81552fd49`
  byte-identical to the single-face run carrying the same
  recorded stroke data at position 21, one continuous
  op-log (46 entries, identical). The binary form of the
  same leg (three processes, one state file) is pinned in
  `tests/step4.rs`. This discharges the SS1 enabling cure.
  (iv) **Pointer determinism:** capture twice on the same
  state -> identical Stroke; the recorded samples replayed
  alone (JSON round-trip, no pointer) reproduce the live
  pointer stroke byte-identically. (v) **Viewport
  honesty:** frames of the sculpted head before/after one
  pointer stroke, filed fixture-class in the seat
  artefacts: before sha256
  `15c848bb48625a86c2a0065a33d371c0642ad9ec6bd31e046a09a5f3309a45eb`
  (307,254 B, 64,378 covered px), after sha256
  `353e499db52ff29c9cd6782b0111476a79996d66b3850eb305e18d706302d923`
  (307,254 B, 57,959 covered px) — the frames differ, as
  they must. Independent readback: a known single-quad
  document renders centre-covered / corner-background with
  covered count 3,364 vs the analytic ~3,318 (pixel-centre
  rounding), pinned in tests.
- **Half validation / half adversarial (SS11.5).** Scoped
  suites 60 passed / 0 failed (battery 9, adversarial 5,
  digest_equivalence 3, step2 8, step3 25, step4 10).
  Adversarial legs: out-of-viewport pointer samples
  (x = width, x = -1) refused `PointerOutOfViewport`; NaN
  coordinate refused `PointerNonFiniteCoordinate`; NaN
  radius refused `PointerNonFiniteParameter`; zero-sample
  stream refused `PointerEmptyStroke`; every refusal
  leaves the document hash and the op-log untouched, no
  panic. Face-switch storm: 6 pointer strokes alternated
  across cli/gui/tui processes over one state file — final
  hash and op-log identical to the single-face run.
  `render 0 320` refused `RenderBadSize`.
- **Broker full-workspace gate.** Primo heavy broker,
  job-id `engine-phase3-lumen-step4-fullgate-20261225`,
  12 GiB floor, admitted attempt 1. Gate script
  byte-verified before submission (289 B, sha256
  `bafe6c72a50e500a18c710475aec1d1954577f57a91d0df793c79837204a067b`;
  `--workspace` form; CARGO_TARGET_DIR + TMPDIR on bulk2):
  **274 suites, 1,800 passed / 1 failed / 12 ignored**,
  exit 101 on the one failure — `lumen-engine`
  `clip_shader_naga`
  `torogao_frozen_shader_clip_validates_and_its_hashes_reproduce`
  (TG-CLIP-FREEZE-SPIRV-MISMATCH), the known pre-existing
  SPIR-V freeze failure, **proven pre-existing this
  landing** by reproducing it identically (3 passed /
  1 failed, same code) on unmodified `109d8377` in a
  bulk2 worktree, in a crate this step does not touch.
  No fix folded in.
- **Owner's-editor rule.** The GUI proof ran only as the
  lane's own isolated `lumen-phase3-gui` processes on
  primo; no live editor or terminal session was attached,
  and no driver process was left running (verified at
  landing).
- **Residual line (Step 4).** NOT DONE, by name: the
  phase's closing grill and torogao's Step 3/4 are outside
  this lane; SS8(a) keeper still = Owner's eye, not
  claimed; Phase 2 carried residuals NOT absorbed (pointer
  gizmo drag for rigs, node canvases, timeline surfaces
  stay named residuals per SPEC SS1); gate (c) ZZZ partial
  legs and full-body A10.1 legs stand as recorded in
  Step 3; the pre-existing `lumen-engine` SPIR-V freeze
  failure is reported at the workspace gate as
  pre-existing if it fires — no fix folded in.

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

## Phase 3 — item-10 amendment: §8(a) symmetry figure settled (2026-12-25)

Commission: capability-gap item 10 (Owner, 2026-12-25). Record of record: hatch `~/workspace/gap-commissions-20261225/item10-symmetry.md`.

**Corrections to the Step 3 entry above (struck under Rule 13).** Two statements in the Step 3 landing entry are wrong and are struck: (1) "no numeric budget for this leg was confirmed in §8(a)" — SPEC §8(a) sets the budget explicitly: max mirrored-pair displacement divergence ≤ 0.1% of head width; (2) "pairing method = nearest mirrored vertex" — the measure bin pairs by exact quantised-position mirror lookup (20,000 units/unit about x = cen[0] = 0). The recorded figure 0.4570257067680359 reproduces exactly and is a real measurement of a real divergence; it was never a measurement artefact.

**Confirmed cause — two parts.**

- (A) Machinery defect (the headline term). `apply_stroke` implemented MirrorX by concatenating mirrored samples into one sample list. For the two path brushes this is wrong: Grab (§3.6) anchored on samples[0] but dragged by samples[last] − samples[0] taken over the joined list — a sideways leap of ≈2·|anchor x| — and gathered its touched set around the original anchor only, so the mirrored side was never dragged (final attaining pair: one side displaced (−0.0778, −0.0101, −0.0044), its mirror partner ≈ 0). A single-sample MirrorX Grab dragged by mirror(a) − a ≠ 0 instead of zero. Pinch (§3.7) built one polyline across the mirror join (a spurious cross-plane segment) and its first-in-radius search could bind to the mirrored path. Growth localised it: divergence flat through the Draw battery, jumping at the three jaw Grab strokes (0.107 → 0.360 → 0.449 → 0.466). On a position-symmetric control sphere the full battery read 0.4848, Grab-only 0.5116, Pinch-only 0.0189.
- (B) Fixture property (the residual term). The hash-frozen head fixture is a real asymmetric sculpt: mirrored-pair normal mismatch max 0.2475 on the cage, 0.9090 on the level-1 fixture. Draw/Inflate (§3.4/§3.5) displace along the per-vertex normal, and normals refresh from current positions each stroke, so a normal-field asymmetry seeds a divergence that compounds geometrically across strokes. Measured on the control sphere (positions exactly mirrored; normals mismatched ≤ 0.00104 from triangulation): Draw-only battery 0.1134, Inflate-only 0.0539, while Scrape (0.000007) and Smooth (0.000001) — whose maths does not read per-vertex normals the same way — are mirror-exact to float noise; the figure is identical at pairing quantisations 20,000 and 200,000 per unit. No spec-conformant implementation reaches 0.1% on this fixture.

**Cure (machinery).** Per-path MirrorX semantics in `apply_stroke` (crates/lumen-phase3/src/mesh.rs): the mirrored samples form a second path; Grab gathers around each path's anchor and sums per-path anchor/cumulative-delta contributions; Pinch computes closest-point and first-in-radius per path. Non-symmetry behaviour is arithmetically unchanged (single path). Three regression tests added (tests/battery.rs): MirrorX Grab drags both sides by the recorded drag; single-sample MirrorX Grab is zero-drag; MirrorX Pinch pulls each side toward its own path. Gate: lumen-phase3 suites 63 passed / 0 failed; clippy introduces no new warnings; the changed files are rustfmt-clean (the crate carries pre-existing fmt drift elsewhere, untouched).

**Before / after (§8(a) figure, head fixture, 28,578 pairs).** 0.4570257067680359 → 0.08569648116827011. The Grab strokes now add zero divergence (flat through strokes 14–18). Control sphere: Grab-only 0.5116 → 0.000001; Pinch-only 0.0189 → 0.000001. Regenerated artefacts: sculpt hash d0d86719… → 2aeb326c…; retopo hash 99c2ef36… → c6210ca3…; measure-step3.json and measure-step4.json regenerated (gate (b) PASS and gate (c) head PASS unchanged; gate (c) ZZZ legs unchanged — the ZZZ body does not pass through the sculpt battery).

**Named item returned to the Owner (not re-barred by this lane).** §8(a)'s ≤0.1% leg cannot be met on the current hash-frozen head fixture by any implementation that follows §3.4/§3.5, because the fixture's normal field is mirror-asymmetric (max 0.9090). The residual after the machinery cure is 0.0857 (85.7× the leg), all of it cause (B). Owner/spec decision needed: either symmetrise the fixture (positions and triangulation mirrored by construction) for the §8(a) leg, or re-derive the leg for normal-following brushes on real sculpts. The bar stands as written until the Owner rules.

**Residual line.** The machinery defect is cured and regression-pinned in lumen. Torogao carries the same §8(a) gate and the same apply_stroke design; whether its tree carries the same Grab/Pinch defect is for the torogao lane / closing grill to confirm — not inspected by this lane. §8(a) closure on the head fixture awaits the Owner's ruling on the named item above.

## Phase 3 — closing reconciliation (2026-12-26)

Commission: closing-grill item 5, option 5A (Owner ruling
2026-12-26 11:33 PT) — one reconciliation lane as the phase's
closing act. Method: every Phase 3 entry in both trees' ledgers
checked against the trees as they stand — lumen main
`3e36079a`, torogao main `b1fd14a1`, each read back from GitHub
(ls-remote == origin/main) at this pass. The four Phase 3 tail
lanes commissioned the same morning (the unwrap→seam feedback
cure for gate (c); the A10.1 transfer-rule leak cure; the §8(a)
symmetry-leg re-derivation; the full-body A10.1 battery) had
NOT landed at this pass — their seats stand at the two tips
above with no commits and their records unfiled — so every
entry they touch is marked PROVISIONAL on its lane by name
below, reconciled on the pre-tail state of record. No bar or
budget was moved by this pass; entries found misstating a bar
are flagged in the closing account, not edited.

### Command census — resolved: 27 vs 30 is three torogao-only commands, plus a naming split

Enumerated from code at the tips above: lumen
`CAPABILITIES: [&str; 27]` (`crates/lumen-phase3/src/mesh.rs`),
torogao `CAPABILITIES: [&str; 30]`
(`crates/torogao-phase3/src/core.rs`). The functional core is
identical in both trees — 7 brushes, `mesh.sculpt.set_level`,
6 repair, 6 retopo, 5 UV, `mesh.undo`, `mesh.redo` = 27
functions. Torogao's +3 are surface commands with no lumen
census counterpart: `mesh.new` (document creation on-stack),
`mesh.export`, `mesh.viewport.describe` — carried from its
Phase 2 editor lineage, where `viewport.describe` was already
a census command. Lumen performs the same acts off-census:
document creation is face/fixture-side, and its Step 4
render/pointer verbs are script verbs, explicitly not
commands. Parity of capability holds; parity of census does
not, by construction rather than omission — a named
divergence with its reason. Inside the shared core there is
also a naming split: lumen names the brushes
`mesh.sculpt.{draw, smooth, grab, pinch, inflate, scrape,
mask}`; torogao names them `mesh.{…}` (both trees keep the
`mesh.sculpt.` prefix on `set_level`). Seven of the 27 shared
names differ by that prefix — functionally equivalent,
nominally divergent, recorded so no future census diff
mistakes it for missing commands. Unifying the census
definition or the naming is a spec question for the Owner,
not settled here.

### Fixture classes — verified; divergent by construction; each named in its own entries

- §8(a) / gate-(a) head fixture. Lumen: the factory base
  head, resampled, 33,802 verts at level 1, hash-frozen
  in-tree (`crates/lumen-phase3/fixtures/factory-base.json`,
  fixture hash `233d7436…`) — a real-head sculpt whose normal
  field is mirror-asymmetric. Torogao: no factory base-head
  artefact in-tree (named deviation of record) — a parametric
  head cage generated in-crate (2,102 verts / 2,150 faces,
  hash `eeb671d5…`), set_level 2 → 34,102 verts,
  mirror-symmetric by construction.
- Consequence, stated once for both trees: the two §8(a)
  numbers are not the same measurement. Torogao's 0.000411
  against its 0.001595 budget is measured on a fixture with
  no normal-field asymmetry; lumen's post-cure 0.085696
  against the 0.1%-of-head-width leg is measured on a real
  asymmetric sculpt, where the item-10 amendment proves no
  spec-conformant implementation reaches the leg. Neither
  number refutes the other.
- Gate-(c) references. Lumen's ZZZ proxy is 15,774 verts —
  below the Class A band (17,673–33,673), a named deviation;
  its true Class A reference (Nicole, 29,106 verts) is
  hash-pinned out-of-tree (primo
  `/mnt/bulk2/pax-cache/gap09-gate-c-uv-20261225/nicole-ref.json`,
  sha256 `a63f3c7b…`). Torogao's ZZZ proxy is a 17,954-vert
  in-crate sphere — inside the band by vertex count, a sphere
  by shape, named a proxy plainly in its entry.

### Gate figures, side by side (state of record at this pass)

| Gate | Lumen | Torogao |
|---|---|---|
| (a) sculpt / §8(a) | Machinery cured (item-10 amendment): divergence 0.457026 → 0.085696 on the real-head fixture; the 0.1% leg is NOT met there — the residual is the fixture's own normal asymmetry, proven, not a machinery term | PASS, every leg: symmetry 0.000411 ≤ 0.001595 on the symmetric cage; replay 5/5 |
| (b) retopo + A10 head legs | PASS: quad ratio 0.9556, 3,522 verts; A10.2 census diff 0; leak 0.0 %; articulation errors ≤ 3.05e-5° | PASS on the SPEC legs: quad ratio 0.95556, 3,522 verts; census diff 0; articulation 0.000404°; **leak 0.011663 vs 0.0 — FAIL, named deviation** |
| (c) UV, head | PASS, all legs; occupancy 0.770 → 0.862 after the item-9 pack-order cure | 7 of 8: occupancy 0.5275 vs 0.70 FAIL (fixture-class ceiling ≈ 0.714, measured) |
| (c) UV, proxy / reference | Proxy PARTIAL (p95 1.068 ✗; occupancy 0.473 after the pack cure ✗; body density 1.568 ✗; ratio 1,655 ✗). True Class A reference NOT PASS (flipped 1, overlaps 511, mean 0.356, p95 1.807, occupancy 0.414) | Proxy 7 of 8: p95 0.3943 ✓; occupancy 0.5254 ✗ (same fixture-class ceiling) |
| (d) viewport + pointer | PASS, every leg; census stays 27 | PASS, every leg; census stays 30 |

Both trees' travelling retopo scripts land on 3,522 verts and
quad ratio ≈ 0.9556 on their own fixtures — the scripts and
the bars are the SPEC's; the fixtures differ, as recorded
above.

### SPIR-V cross-tree contract — cured in both trees, in opposite directions; the goldens differ

The defect (naga's SPIR-V writer adds `WriterFlags::DEBUG`
only under debug assertions, so the frozen hash depended on
the build profile) is cured at both tips, verified in code:
lumen pins the flag ON in every profile
(`vendor/lumen-engine/src/clip.rs`:
`options.flags |= WriterFlags::DEBUG`; cure `69ca521`, an
ancestor of the lumen tip) and torogao removes it in every
profile (`crates/torogao-format/src/motion_clip.rs`:
`options.flags.remove(…)`; cure `c20abe9d`, an ancestor of
the torogao tip). Each tree carries the regression test, and
lumen's full gate at the item-9 landing ran 1,851 / 0 with
the cured test in it. The goldens are NOT the same stream:
lumen's frozen golden is the 301-word DEBUG stream (sha256
`0ce49337…` — torogao-format's originally recorded hash);
torogao's is the 262-word plain stream (`d030b3ae…`). Each
tree froze the profile output its golden was recorded under
and pinned that output. The contract that matters — profile
independence — holds in both trees; byte identity of the
streams across trees does not, and never did once the
goldens were recorded under different profiles. Flagged for
the Owner: unifying the golden is a re-freeze decision, not
taken here.

### Density convention — the same convention in both trees, verified side by side

Both trees state the identical gate-(c) convention: each
chart is measured against its own 2048² region atlas, and
the combined-pack legs are measured on the document as
packed. Lumen's Step 3 entry states it of record; torogao
reached it as its Step 3 cure §4 (its first pooled reading
3.23 corrected to the per-chart 12.55) and its Step 3 row
states it as this ledger's convention. Verified identical in
substance at this pass. Flagged, not resolved: the item-9
addendum measures the coded density as ≈ 2007 / (chart long
axis in mm) — it prices chart size and moves when only the
pack order changes (2.84 → 1.90 on the same unwrap), and the
pooled reading is structurally capped near 1.2 px/mm for a
3.94 m² mesh in one 2048² atlas. The convention is
consistent across the trees; whether it measures what the
SPEC budgets intend is an open Owner question, carried by
the closing grill. No budget was touched by this pass.

### Ledger defects found and cured by this pass

1. **Torogao ledger — the Step 3 row was deleted by the
   Step 4 landing, and no Step 4 row was ever added.** The
   Step 3 row entered this ledger in the Step 3 landing
   commit `13e4d172`; the Step 4 landing commit `59c2d9e4`
   removed exactly that one line (its ledger diff is a
   single deletion) and added no row of its own — while
   both landing accounts name the ledger rows as the rule
   of record. Cured here: the Step 3 row is restored
   verbatim from `13e4d172`, and a Step 4 row is added from
   its landing account.
2. **Torogao ledger — the capability row's stale residual.**
   The `torogao-phase3` capability row read "Retopo/UV/
   repair (Step 3), rasterised viewport + pointer stroke
   path (Step 4) NOT landed" — false since the evening of
   2026-12-25. Corrected in place by this pass.
3. **Lumen ledger — the gate-(c) addendum's stale torogao
   premise.** Its "Torogao parity leg — not run, named"
   bullet rests on "Torogao Phase 3 Step 3 has not landed
   (seat at the Step 2 tip `527aa81a`)". That was already
   superseded when the addendum landed: torogao Steps 3–4
   landed 2026-12-25 (`13e4d172` / `59c2d9e4`, both
   ancestors of the torogao tip above). The torogao
   gate-(c) re-run is unblocked and sits inside the
   seam-feedback tail lane's scope; the leg's entry is
   PROVISIONAL on that lane (below). The addendum text
   stands as written; this section is its dated
   correction.

### Provisional entries — the four tail lanes (none landed at this pass)

Seats verified at the two tips with no commits (lumen:
`gap09b-lumen-seamfb-20261226`, `item10-sym-rederive-20261226`,
`phase3-a10full-lumen-20261226`; torogao:
`gap09b-torogao-seamfb-20261226`, `a10-leak-cure-20261226`,
`phase3-a10full-torogao-20261226`), and no tail account
filed in the Phase 3 or gap-item records. Until each lane
lands, these entries stand on the pre-tail state of record:

- **Gate (c) on the true Class A reference (lumen) and the
  torogao gate-(c) re-run — PROVISIONAL on the seam-feedback
  lane (both trees).** Current state: lumen NOT PASS
  (figures above); the torogao re-run not yet run.
  **Cleared 2026-12-27 by the reconciliation addendum
  (below):** the seam-feedback lane landed — lumen
  `3c195b1`, torogao `e6a20985`, both verified ancestors
  of the current GitHub mains. On the true Class A
  reference the four defect legs are cured (flipped 0,
  overlaps 0, distortion mean 0.1900, p95 0.9858, repair
  OK) and the head gate stays PASS; torogao's loop is a
  byte-exact no-op on its fixtures. The occupancy leg
  stands as the lane's named residual: 0.4054 against
  the 0.4138 one-pass reading (a miss of 0.0084, no
  budget moved); torogao's occupancy legs stand against
  its fixtures' measured ceiling. The later gate-(c)
  landings (density re-derivation, per-region packing,
  collapsed-chart cure) carry their own entries and the
  gap item 9 record.
- **Torogao gate (b) leak leg, 0.011663 vs 0.0 —
  PROVISIONAL on the A10 leak-cure lane.** The named
  deviation stands until that lane's cure and re-run
  replace it.
  **Cleared 2026-12-27 by the reconciliation addendum
  (below):** the provenance machinery landed — torogao
  `4f2e2e7a`, lumen `6d8c0b9`, both verified ancestors
  of the current GitHub mains — and the leg runs in
  provenance form: transfer-introduced reads exactly
  0.0 on the gate (b) chain, the whole positional
  0.011663 is source-carried (donor-below 0.009540,
  donor-above 0.002122), and the output paint is
  verbatim donor paint. The same clearance stands in
  torogao's ledger as the provenance lane's own note
  at its landing. The positional reading stands as
  recorded; the leg's 0.0 bar binds the
  transfer-introduced part.
- **Lumen §8(a) leg — PROVISIONAL on the §8(a)
  re-derivation lane** (Owner ruling 2026-12-26: re-derive
  the leg for real heads). The residual stands at 0.085696
  against the leg as written; the bar stands as written
  until that lane lands.
  **Cleared 2026-12-27 by the reconciliation addendum
  (below):** the re-derivation landed — lumen
  `f1f6bd0`, verified ancestor of the current GitHub
  main. The real-head leg now stands at ≤ 0.107 of head
  width (measured floor 0.0857 + 25% margin); the cured
  reading 0.085696 passes it, and the planted pre-cure
  defect fails it at 0.457026. The ≤0.1% leg stands
  unchanged for mirror-true fixtures. Full derivation
  in this ledger's item-10 follow-on amendment section,
  below.
- **Full-body A10.1 legs in both trees (elbow / knee / hip
  / shoulder / spine angles, the arm→belly leak form) —
  PROVISIONAL on the full-body battery lane.** Both trees'
  entries record these as not run on a head fixture; that
  remains true at this pass.
  **Cleared 2026-12-27 by the reconciliation addendum
  (below):** the battery ran (record of record: the
  Phase 3 hatch record `fullbody-a10-battery-20261226.md`)
  and its follow-on commissions landed — the
  articulation leg re-derived source-relative (lumen
  `365e653`, torogao `c7317402`), both charged
  articulation defects cured (lumen `e504ead`, torogao
  `ce741ab1`), and the three full-body commit blockers
  cured (lumen `c569c19`, torogao `4f525bc8`; all
  verified ancestors of the current GitHub mains). On
  the cured trees the battery re-run reads: both trees
  COMMIT, degenerate faces 0, census diff 0 in both
  trees (lumen 54/54), quad ratios 0.9710 / 0.9646,
  verts in band, replay 5/5, planted controls pass.
  One charge is NOT cleared by this addendum: the
  merged-main re-read of the articulation leg shows
  lumen spine +30 at excess +1.052 against the 1.000
  floor margin (was +0.923 before the blockers cure),
  pinned with its reason in lumen's battery — it
  stands for the Owner's ruling (grill item 4c).

### Intended asymmetries (parity is equivalent tooling, not identical trees)

- Per-tree implementations throughout; no code is shared
  between the trees — the programme's standing rule.
- Document identity definitions differ by tree (lumen:
  canonical-byte identity + relational reproduction;
  torogao: definition-preserving direct-writer fragments),
  each pinned by its own digest-equality gates. Artefact
  hashes are comparable within a tree, not across trees.
- The census +3 and the brush naming split (above).
- The fixture classes (above): each tree's gates run on its
  own travelling fixtures; the SPEC's scripts and bars are
  the shared element.

### Residual line (reconciliation)

NOT DONE by this pass, by name: Phase 3 closure itself is
the Owner's ruling (closing-grill item 6), not this pass's;
the four provisional entries above await their lanes; the
§8(a) keeper verdict is the Owner's eye; /opt deploys of the
Phase 3 builds are untouched; the density-convention
question and the SPIR-V golden unification are flagged for
the Owner, not settled; theodolite zero-error readings
remain UNTESTED across the Phase 3 landings (no same-session
planted controls), as the grill pack already states.

## Phase 3 — item-10 follow-on amendment: §8(a) real-head leg re-derived (2026-12-26)

Commission: Phase 3 closing-grill item 3, option 3B (Owner ruling 2026-12-26). Record of record: hatch `~/workspace/gap-commissions-20261225/item10-symmetry.md` (re-derivation section). Lumen only — the torogao addendum in the item-10 record already settled torogao's side (machinery clean by construction; its leg stands on its mirror-true cage).

**The ruling.** The item-10 amendment above returned the §8(a) bar question to the Owner: the ≤0.1% leg cannot be met on the hash-frozen real-head fixture by any implementation that follows §3.4/§3.5. The Owner ruled 3B: keep the 0.1% leg for mirror-true fixtures, and set a second, stated budget for the real-head fixture, derived from the cured machinery's measured residual on that fixture. This amendment is that derivation, executed and pinned.

**Derivation (measured 2026-12-26, brokered on primo, seat at lumen main `3e36079a`).** A temporary in-crate diagnostic (deleted after use) stepped the 40-stroke battery on the fixture while blending each paired vertex's read normal toward its mirror-symmetrised value before every stroke; λ = the fraction of the fixture's measured normal asymmetry retained. Fixture census re-measured: normal mismatch over the 28,578 pairs max **0.909008** / mean **0.001583** (the item-10 census: 0.9090 / 0.0016). Control λ = 1.00 reproduced the cured figure exactly: **0.085696481**. Dose-response (final divergence vs λ): 1.00 → **0.085696**, 0.75 → **0.065175**, 0.50 → **0.056906**, 0.25 → **0.040481**, 0.00 → **0.024350** — monotone: the figure is a function of the fixture's normal asymmetry. The λ = 0 intercept is itself fixture-carried, decomposed by the λ = 0 per-stroke trace: divergence holds ≤ **0.004368** through stroke 28 (per-pair mask differences and quantised pairing, through the shared Draw/Inflate arm — fixture data, not machinery), then the Smooth pass (strokes 28–33) raises it to 0.024350: Smooth averages neighbour positions (§3, mesh.rs), and the fixture's triangulation does not mirror, so a pair's neighbour sets are not mirrors — a connectivity property no spec-conformant implementation can remove. Machinery bound: on symmetric inputs the machinery is mirror-exact (item-10 sphere controls: Grab 0.000001, Pinch 0.000001, Scrape 0.000007, Smooth 0.000001), and on this fixture at λ = 0 the Draw strokes hold divergence ≤ **0.000036** — ε ≤ 3.6e-5. **Floor** = measured − ε ≥ 0.085696 − 0.000036 = **0.085660**, stated **0.0857**: the divergence a provably-perfect mirror implementation produces on this head; ≥ 99.96% of the measured figure is fixture-caused.

**The re-derived leg.** Budget = floor + margin, margin = 25% of floor = **0.0214** (≈600× ε; sized to the statistic — a max over 28,578 pairs of a quantity compounded over 40 strokes — while the defect class it guards against signs at 0.457026, 4.3× the budget). **Real-head fixture: max mirrored-pair displacement divergence ≤ 0.107 of head width.** The §8(a) ≤0.1% leg stands unchanged for mirror-true fixtures. Pinned in `crates/lumen-phase3/tests/battery.rs` (`symmetry_real_head_fixture_within_rederived_budget`, the measure bin's pairing and formula verbatim, derivation in the comment).

**Both-way proof.** Cured tree: the pinned test passes (0.085696 ≤ 0.107). Plant: `crates/lumen-phase3/src/mesh.rs` replaced with the pre-cure file (`449b66c^`, differing from the cured file by exactly the cure's 133 lines) — the same test fails: "§8(a) real-head divergence 0.4570257 exceeds the re-derived budget 0.107". Plant removed; mesh.rs restored and hash-verified (sha256 `7a476d17…`, the cured file). The three item-10 regression tests continue to pin the per-path semantics exactly.

**Gate.** Brokered, primo: `cargo test -p lumen-phase3` **72 passed / 0 failed** across the crate's suites (71 at the item-10 gate + this leg), clippy rc 0 with no new warnings (none in the changed file; the crate's pre-existing warnings in untouched files stand). Changed file rustfmt-clean.

**Residual line.** §8(a) on the real-head fixture is now closed under the re-derived leg: the machinery is cured and the fixture floor is measured, budgeted and pinned. The original ≤0.1% leg is not met on this fixture and never will be by a spec-conformant implementation — that is now a stated property of the leg's scope (mirror-true fixtures), not an open deviation. The §8(a) keeper verdict on the sculpt remains the Owner's eye, untouched by this amendment.

## Phase 3 — A10.1 articulation leg re-derived source-relative (2026-12-26)

Commission: Phase 3 closing-grill item 4b / addendum ruling 8 (Owner ruling 2026-12-26). Record of record: hatch `~/workspace/engine-programme-phase3-20261225/fullbody-a10-battery-20261226.md` (articulation appendix). The original ±2° leg text carries a dated Rule-13 strike in SPEC §5 pointing at this ruling — changed openly, never silently. The absolute ±2° readings stay reported alongside the relative verdicts.

**Why.** The battery's attribution control showed the absolute leg measures, in part, a property the sources never had: under LBS a segment under-rotates by roughly the share of its weight outside the joint's subtree, and each tree's source weights fail many of the same legs the outputs fail (lumen factory weights 21/27 on the source measure). The re-derived leg charges a transfer only for the error it adds.

**The re-derived leg.** Per joint j and target t: excess = err_out − err_src (dominant-child centroid measure, both documents). Budget: excess ≤ margin(j), **margin(j) = max(1.0°, 2 × A(j))**, where A(j) is the measure's set-composition amplitude at j: the dominant sets of both documents are split into halves ranked by polar angle about the joint axis and the centroid measure is re-read on each half; A(j) is the largest half-vs-full deviation across both documents. (Document-order halves were rejected on evidence during derivation: they read the centroid's near-axis degeneracy on ring-ordered geometry, not composition noise.) Pinned as `a10_fullbody_articulation_source_relative_leg` in `crates/lumen-phase3/tests/battery.rs`, derivation in the comment.

**Measured (seat at lumen main `3c195b1`).** A(j) ≤ 0.269° at all nine joints, so every margin sits at the 1.0° floor. **Exactly the six knee leg-targets fail** — excess +2.902° … +6.071° (2.9×–6.1× the margin): the wrap genuinely under-resolves the shin (dominant share 0.333 output vs 0.691 source), and the re-derived leg still catches it. Every other target passes; the largest benign excess is spine +0.706°. The absolute ±2° readings reproduce the battery of record exactly (knees 13.364 / 10.013 / 20.104) and stay reported.

**Teeth.** (a) The knees fail — above. (b) Planted degrading transfer (0.75 of every non-root bone's weight smeared to its parent): the leg fails it at the planted joints — elbow excess +10.669°, hip +1.388°, and the knee dominant set collapses 36 → 0 vertices. (c) Exact-copy control (the source rigged onto itself by nearest vertex = identity, asserted in the test): excess exactly 0.0° at every joint and target.

**Gate.** Brokered, primo (job `a10-artic-lumen-gate-20261226`, admitted 2026-12-26, exit 0): `cargo test -p lumen-phase3` 78 passed / 0 failed across the package's binaries; `cargo test --workspace` rc 0, every binary ok, 0 failed. Changed file rustfmt-clean; clippy clean on the changed code (the crate lib's 24 pre-existing warnings in untouched files stand).

**Residual line.** The re-derived leg closes the articulation question of attribution: lumen's only transfer-caused articulation defect is the knees, and it stands charged at +2.9° … +6.1° excess. Curing the knee wrap is separate work, not this re-derivation, and no bar was moved to hide it: the source-relative budget is derived from the measure's own noise, and the failing excesses exceed it by 2.9×–6.1×.

## Phase 3 — gate (c) collapsed-chart cure: world-scale restoration (2026-12-26)

Commission: gap item 9 follow-on (Phase 3 closing-grill item 6 tail). Record of record: hatch `~/workspace/gap-commissions-20261225/item09-gate-c-uv.md` §8.

**The defect, located.** The per-region density legs isolated a chart population the unwrap emitted at scales far from world scale: on the Nicole reference's one-pass unwrap, 77 of 1,814 charts sat at q = sqrt(UV/world) < 0.5 (14 below 0.1, worst 0.041) and 61 above 2 (36 above 8, worst 544). Two mechanisms, both measured on traced candidates: (1) LSCM collapse — this tree's LSCM pins are chosen by graph-hop BFS diameter; on folded and seam-duplicated charts the diameter endpoints sit centimetres apart in 3D (one chart's pins were coincident, distance exactly 0) while the chart spans half a metre, and the scale-invariant conformal solve rescales the whole chart by pin/intrinsic (down to 1/284 of true area); (2) Tutte inflation — the rectangle candidate's frame is unit-area whatever the chart's 3D size (a 2-face chart left at UV area 1.0, q = 215). Every acceptance term in the candidate comparator is scale-invariant (flips, overlaps, and a score normalised by the chart's own area totals), so neither failure could be seen, let alone rejected, at acceptance; the pack's one common scale per atlas priced the spread into the density legs.

**The cure.** In `unwrap_impl`, each chart's winning embedding is rescaled about its UV centroid by sqrt(world_area / uv_area), so every chart leaves at q = 1 whatever solver produced its shape; a winner at zero UV area over real world area falls back to the chart's greedy embedding. Acceptance order, budgets and measures untouched. Planted controls: a seam-duplicated cut tube (BFS-diameter endpoints are the seam copies, 0.01 apart against 0.251 intrinsic) left the unwrap at q = 0.0399 pre-cure and at q = 1 post-cure; a mixed tube+grid document reads both charts in band. Post-cure one-pass census: all 1,814 charts at q = 1.0000 (q < 0.5: 0; q > 2: 0).

**Gate (c) re-run (measure-step3 on the cured tree; packing-lane readings in brackets).** Reference, seam loop + per-region pack: flipped 0 [0], overlaps 0 [0], mean 0.1902 [0.1904], p95 0.9863 [0.9857]. Density legs, budgets untouched: face-region min 3.5547 → **10.078 — PASSES the 8 bar**; body/garment min 0.0767 → **1.5366** (still under the 8 bar; the figure is exactly the body region's isometric level, 1.54 as measured in the density addendum — the unwrap now delivers all the density the region's area carries at 2048², and the remainder is atlas size vs region area, not machinery); ratio 53,993.8 → **6.559** (still over the 2 bar; exactly the spread of the regions' isometric levels — with every chart at q = 1 the leg no longer measures the unwrap). Head fixture: face density (region) 1.899 → **5.978**, ratio 12.63 → **1.0000004** (the relief chart's spread is gone; the head reads its one isometric level, under the 8 bar for the same atlas-vs-area reason). ZZZ proxy: ratio (region) 551 → **1.028**; body/garment (region) 0.173 → **1.135**.

**The leg that moved against, stated plainly.** Occupancy: head 0.8620 → 0.5711 (crosses under the 0.70 bar); reference per-region mean 0.3648 → 0.3076. The earlier occupancies were taken on documents whose area distribution was the defect itself — collapsed charts cost no layout and one inflated chart packs trivially. At true scales the pack must hold each region's full real surface, and the skyline fill on the true box populations is lower. Occupancy at world scale is a packing-efficiency question (the packer's fill on true boxes), named here as the follow-on; it is not folded into this cure and no budget was moved.

**Residual line.** The collapsed-chart class is cured at the source in both trees (torogao addendum in its own ledger: its plant read q = 0.689 pre-cure, 1 post-cure, same restoration in its own form). What remains on gate (c) is budget-vs-geometry, located exactly: body/garment and head face densities sit at their regions' isometric levels under the 8 px/mm bar at 2048² per region, the ratio leg reads the isometric spread 6.559 against a 2 bar, and occupancy at true scale awaits a packing-efficiency cure. Those are closing-grill questions (atlas size, region splits, budget form), not unwrap defects. In-tree `measure-gate-c-reference.json` regenerated from the cured binary (its stale pre-seam `ref_repair_error` is gone; repair reads ok).

## Phase 3 — closing reconciliation addendum (2026-12-27)

Commission: the addendum the closing reconciliation
(above) owed — its residual line named it: the four
provisional entries awaited their tail lanes, and a
short addendum would clear them when the last landed.
Every tail lane has now landed. Method: the GitHub
mains were read back by ls-remote at this pass —
lumen `c569c190…`, torogao `4f525bc8…` — and every
commit cited below was verified an ancestor of its
tree's main (merge-base check in fresh worktree seats
reset to those tips). Docs only; no bar, budget, or
leg definition was moved by this addendum.

### The four provisional entries — cleared

- **Gate (c) / seam-feedback lane — CLEARED.**
  Landed lumen `3c195b1`, torogao `e6a20985`. True
  Class A reference defect legs cured (flipped 0,
  overlaps 0, distortion mean 0.1900, p95 0.9858);
  head gate PASS; the occupancy residual 0.4054 vs
  0.4138 stands named.
- **Gate (b) leak / A10 leak-cure lane — CLEARED.**
  The Owner's ruling replaced the rule cure with
  provenance machinery (grill item 2, option 3):
  landed torogao `4f2e2e7a`, lumen `6d8c0b9`;
  transfer-introduced reads exactly 0.0 on the gate
  (b) chain. Torogao's ledger carried the provenance
  lane's own clearance note from its landing; this
  addendum clears the same bullet in lumen's ledger.
- **§8(a) / re-derivation lane — CLEARED.** Landed
  lumen `f1f6bd0`. The real-head leg re-derived to
  ≤ 0.107 of head width; the cured reading 0.085696
  passes; the planted pre-cure defect fails at
  0.457026; the ≤0.1% leg stands for mirror-true
  fixtures.
- **Full-body A10.1 / battery lane — CLEARED.**
  The battery ran; its follow-ons landed
  (articulation re-derivation lumen `365e653` /
  torogao `c7317402`; articulation cures lumen
  `e504ead` / torogao `ce741ab1`; commit blockers
  lumen `c569c19` / torogao `4f525bc8`). The
  cured-tree re-run: both trees COMMIT, degenerate
  faces 0, census diff 0 in both trees, replay 5/5.

No provisional entry remains in this ledger. The one
charge the tail produced that this addendum does NOT
clear: lumen spine +30, excess +1.052 against the
1.000 floor margin on the merged-main re-read of the
source-relative articulation leg — pinned with its
reason in lumen's `tests/battery.rs`; accepting it or
commissioning the groove-fold follow-on is the
Owner's ruling (grill item 4c).

**Groove-fold follow-on — the charge is CURED**
(2026-12-27; Owner ruled COMMISSION at grill item
4c). Replay attribution corrected the mechanism:
61 of the 63 spine-set members the contraction
cleanup removed were coincidence-cluster members
(near-zero edges, skinning identical to their
survivors), and their removal re-weighted the set
(+0.129 at +30). Lumen's projection cleanup now
excises a degenerate face carrying a near-zero
edge (the face is removed, every vertex stays)
and contracts only true slivers
(`clean_degenerates` in `crates/lumen-phase3/src/step3.rs`).
The leg re-reads spine +30 at excess **+0.923**,
inside the 1.000 margin; the battery pin is
regenerated to an empty failures list with its
reason updated. The full-body battery re-run:
COMMITTED, degenerate 0, census diff 0,
non-manifold 0, replay 5/5, quad ratio 0.9869,
leak 0.028022%. The cure's named cost: boundary
edges 0 -> 746 (617 with a coincident twin within
1e-4 — the fold seam, geometrically closed;
account in the battery record).

### Named spec question for the Owner — census naming

Still unresolved, and recorded here by name so the
closure record carries it as a question, not a
footnote: **should the shared core's brush commands
be unified to one prefix — lumen's
`mesh.sculpt.{brushes}` or torogao's
`mesh.{brushes}`?** Seven of the 27 shared names
differ by that prefix (both trees keep
`mesh.sculpt.` on `set_level`). Capability parity
holds either way, and the census counts (27 vs 30)
differ by torogao's three editor-lineage surface
commands — a separate, already-explained divergence.
Nothing was renamed by this addendum; unification is
a spec decision for the Owner.

### Also verified in the window

The Charakuru fold cure (torogao `fae56898`) and the
genstudio landings (torogao `33cd0ae6`, lumen
`44195f64`) are ancestors of the mains above. Neither
carries a provisional entry in this ledger, so there
was nothing to clear for them; they are named here so
the window's landings reconcile completely.

### Residual line (addendum)

NOT DONE by this addendum, by name: Phase 3 closure
itself is the Owner's ruling (closing-grill item 6,
walk ruling 7) — this addendum prepares it and does
not declare it. Carried into closure, named: the
§8(a) keeper verdicts (the Owner's eye); /opt deploys
of the Phase 3 builds (separate act); the lumen spine
+1.052 charge (the Owner's ruling, above); the gate
(c) atlas-size question (body/garment and head
densities sit at their regions' isometric levels
under the 8 px/mm bar at 2048² per region — atlas
size vs region area, not machinery); the occupancy
restatements (the per-region baseline of the packing
landing, and occupancy at true scale as a
packing-fill follow-on); the SPIR-V golden split
(lumen's 301-word DEBUG stream `0ce49337…` vs
torogao's 262-word plain stream `d030b3ae…` — profile
independence holds in both trees; unification is a
re-freeze decision); the census naming question
(above); theodolite zero-error readings remain
UNTESTED across the phase (no same-session planted
controls).
