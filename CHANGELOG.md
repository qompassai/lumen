# Changelog — lumen

## Unreleased

- **Cel capability (SK-0702's designated SFW route,
  2026-12-24)** — lumen's native cel shading lands as the
  cel core: sources under `vendor/lumen-cel/src/`, compiled
  into this package as `cel_core` and standalone as the
  `lumen-cel` workspace crate (vendoring terms of the
  2026-12-02 ruling). The frozen `lumen-cel-spec/1`
  (banded toon law: 2/3/4 steps, hard terminators, gain
  pinned to the measured sub-light maximum, single key,
  ambient floor, one hard spec/rim band at most) and
  `lumen-cel-scene/1` (a posed mesh as data) documents; a
  deterministic CPU rasterizer (orthographic fit, light-
  depth shadow pass with the inverted hull excluded from
  it by construction, hull outline, per-pixel law); and
  the §9 value census as the gate (≤40 distinct subject
  values, top-8 ≥95 %, ≥2 band colours per material, zero
  intermediates). Surfaces: the crate API, the
  `lumen-cel-still` binary over the same documents, and
  two FULL-profile tools — `cel_render` (render + census
  verdict in the result) and `cel_census` — for a full
  surface of 35 tools; the CORE profile is byte-unchanged
  (11 tools). Proof: the three-subject fixture censuses
  at exactly 10 distinct values with all bands present,
  twin renders byte-identical, and the hull-shadow trap
  test with its planted control, in
  `crates/lumen-cel/tests/proof.rs`. Version 0.5.0 →
  0.6.0. Record: lumen-cel-capability-20261224/RECORD.md
  (lane seat).

- **Clip-validator Naga gate (shader programme Addendum B
  cure, 2026-12-20)** — lumen's side of the shared
  `torogao-motion-clip/2` contract now validates shader
  modules at torogao parity: `clip::naga_validate` runs a
  full Naga parse + validation (`ValidationFlags::all()`
  minus bindings/struct-layouts, `Capabilities::all()`,
  naga 30.0.2 `wgsl-in`/`spv-out`, pin-matched to
  torogao-format) as the last step of shader-module
  validation, refusing as `TG-CLIP-SHADER-NAGA`; freeze
  records the SPIR-V word-stream SHA-256 as `shader_spirv`
  and validation holds a recorded value to exact
  reproduction (`TG-CLIP-FREEZE-SPIRV-MISMATCH`); freezes
  without the field (pre-gate) still validate. The prior
  substring contract scan stays as the earlier,
  cheaper refusal layer. The root package compiles the
  same `vendor/` sources as modules, so the naga pin is
  declared in the root manifest too. Fixtures:
  `crates/lumen-engine/tests/clip_shader_naga.rs` — five
  miss classes the substring scan passes (undeclared
  identifier, syntax error, type mismatch, duplicate
  definition, assignment to a uniform) refuse at the new
  gate, each proven a miss by a replica of the old scan;
  torogao's frozen shader golden (embedded inline, per
  the segments-census precedent) validates with its
  freeze hash and SPIR-V hash reproducing exactly, and
  torogao's naga-invalid fixture refuses with the same
  code. Record: shader-capability-20261220/RECORD.md,
  Addendum B landing section. Branch
  `pax/lumen-naga-gate-20261220`.

- Fleet shape cure (2026-12-11): identity stamps in `server.json` and `.well-known/agent-card.json` refreshed to the current main tip (`27da6c0`). No code or tool-surface change.
- **Visual evaluator bundle (veval)** — lumen bundles
  the visual-evaluator shared core as `lumen-veval`
  (lifted from `visual-evaluator-core`, 2026-12-07,
  surface unchanged; Owner commission + landing
  ruling, 2026-12-07): 11 deterministic
  standard-conformance checks over `eval-input/1`
  measured-fact documents, emitting `verdict-pack/1`
  packs; the look verdict is never carried. The
  golden suite in `crates/lumen-veval/tests/`
  re-proves the verdict packs over the same fixture
  bytes torogao-land's bundle gates on. Record:
  visual-evaluator-20261207/DESIGN.md + landing
  section. Branch `pax/veval-landing-20261207`.

- **Facestate in-engine hookup (F4)** — lumen bundles the
  facestate shared core as `lumen-facestate` (lifted from
  torogao-format 2026-12-07, surface unchanged; the
  golden suite re-proves the fixture hashes of record),
  and the evaluator gains a facestate seat
  (`lumen_engine::faceseat::FacestateSeat`, installed via
  `Evaluator::set_facestate`): baked lip-sync lines play
  through the shared dumb player into the face
  composition, recipes apply through the protocol path,
  and the surface's refusals surface with their own codes
  and messages. Gates in
  `crates/lumen-engine/tests/facestate_hookup.rs`
  (frame-for-frame against the player over the Wrenna
  fixture). Record:
  character-method-census-20261206/F4-HOOKUP.md.
  Branch `pax/facestate-hookup-20261207`; not yet landed.

- **DFEC mechanisms, lumen equivalent** — lumen-facestate
  gains lumen's own implementations of the two DFEC
  mechanisms (gesture-matrix generation and the
  affected-vertex thumbnail mask) from the DFEC lane's
  spec of record (Owner ruling D14, 2026-12-19), under
  the engine separation doctrine (2026-12-19):
  equivalent tooling in both engines, each org's tree
  self-contained, no dependency on any NTRanch tree.
  Gates in `crates/lumen-facestate/tests/dfec_*`: the
  23-test battery equivalents (13 gesture-matrix, 9
  affected-mask, 1 oracle cross-check), the mask oracle
  gate bit-exact (max |diff| 0.0, zero composite byte
  mismatches) on the 441-vertex/800-triangle fixture of
  record, and the matrix canonical-text freeze hash
  `34c3fe68fdde1529`, identical to the torogao-side
  build's twin-run hash. Branch
  `pax/dfec-lumen-equivalent-20261219`.

## 2.0.2 — 2026-11-15

- **Regional img2img + device-preserving face/eye unify (L7).**
  The generation lane gains the regional workflow
  (`assets/workflows/iris_regional_img2img.v1.json`, spec in
  `docs/generation/REGIONAL.md`): unify passes at hold 0.35/0.6 now
  preserve device regions instead of redrawing them away, with the
  policy knobs in `lumen-policy.toml`. Proof gate (D-1511): Domi 2
  IoU 0.937 @0.6, Lush 4 IoU 0.976.
  **Retired 2026-11-30 (recorded 2026-12-01):** the regional tool
  did not survive the engine-replace landing. Merge b96fa80 took
  the engine line's `src/main.rs` (that line forked 2026-10-29,
  before L7, and never carried the registration), and reconcile
  commit 86f9225 ("regional excision") deliberately deleted the
  orphaned remains - `src/generation/regional.rs`, the
  `iris_regional_img2img` template, the workflow JSON above, and
  `docs/generation/REGIONAL.md`. `lumen_img2img_regional` is not
  a registered tool; the agent card's generation skill named it
  until 2026-12-01, when the claim was struck and a mechanical
  card/registry census (`tests/agent_card_census.rs`) was added
  so a phantom cannot recur.
- **`hf_dataset_upload` tool (D-1323).** Generated-media backup —
  finished media to a Hugging Face dataset, labelled candidate — as
  lane-neutral lumen machinery, replacing the per-programme Python
  uploaders. The manifest is asserted by sha256 locally before any
  token is read.

## 2.0.1 — 2026-11-11

- **Union skeleton lands in the factory (D-1282, D-1290; D-1293).**
  One skeleton contract shared with torogao: 54 articulation skin
  joints (52 shared plus LeftEye/RightEye) and 13 `*_End` landmark
  nodes, node-only in the skin. The factory head now builds rigid
  eyeballs (396 vertices per eye) weighted exactly 1.000 on their
  eye joints, and hands with palm loft, pre-formed webbing and five
  12-segment fingers per hand; all 54 articulation joints carry
  weight and no `*_End` node is skinned. Body, legs and outfits are
  unchanged from 2.0.0.
- `server.json` records the published 2.0.1 release package.

## 2.0.0 — 2026-11-05

- **Generation lane renamed to lumen terminology (D-1041, breaking).**
  The four generation tools served since the atelier fold (D-143) are
  renamed: `atelier_status` → `lumen_status`, `atelier_models` →
  `lumen_models`, `atelier_txt2img` → `lumen_txt2img`,
  `atelier_img2img` → `lumen_img2img`. Input schemas, annotations,
  and behaviour are unchanged. Served values follow: the status
  payload's `server.name` and `lifecycle_owner` now read `lumen`,
  output filename prefixes are `lumen-<job_id>`, and the lane's log
  files are `lumen-<profile>.jsonl`. Client registrations
  (rose, Diver) were updated names-only in the same programme.
- **Config path migrated.** The lane reads `$LUMEN_CONFIG`, else
  `~/.config/lumen/lumen.toml`. The pre-rename `$ATELIER_CONFIG` and
  `~/.config/atelier/atelier.toml` are honoured as fallbacks (the
  legacy default only when the lumen default is absent), so an
  unmigrated install keeps working.
- `server.json` still records the published 1.0.0 release package;
  the registry record is updated at the next release cut (D-646).

## 1.0.0 — 2026-10-29

The fleet-to-1.0 close-out (roadmap R-604..R-608).

- **Server package renamed** `lumen` → `lumen-mcp-server`
  (D-298); `license = "Apache-2.0"` added to the manifest. The
  library crate keeps the name `lumen` (explicit `[lib] name`),
  so `lumen::` consumers are untouched. The server binary is
  now `lumen-mcp-server`. `server.json` (`ai.qompass/lumen`)
  moves to version 1.0.0 with the renamed package identifier.
- **`canon_convert` landed (R-607)** — the canon SPEC §6 fourth
  tool: handled conversion only. A project PNG is remapped
  under the record's fingerprint palette (nearest palette
  colour within its tolerance; pixels outside every tolerance
  keep their colour and are counted) and the converted
  artifact is gated against the record's proportion + register
  bands before anything is written. Lane law, hash pin, and
  adopted-anchor lineage are the same typed refusals as
  `canon_gate`. Tools/list: 14 → 15 tools.
- **G-L1 closed (R-604)** — the Torogao Phase F motion handoff
  is verified landed: §4 parser, §4.2 evaluator, §4.3 fade law,
  model–motion binding, and the six cast-repertoire conformance
  fixtures are green in lumen-rig-core (see
  `MOTION-EVALUATOR.md`).
- **G-L2 closed (R-605)** — sprite→3D fidelity metric
  (silhouette IoU + landmark Δ) implemented in lumen-factory
  (`fidelity` module + CLI subcommand) with the first
  measurement on record (Seraphine: IoU 0.2456, landmark mean
  Δ 0.00685; see `crates/lumen-factory/FIDELITY.md`). PARITY
  leg 2c moves UNMEASURED → measured.
- **G-L3 closed (R-606)** — EFLO re-measured with a real
  tokenizer (cl100k_base): see `EFLO.md` for the number and
  its disposition against the ≤2,500-token budget.
- **Utilization evidence (D-116)** — a scripted stdio session
  against the 1.0.0 binary exercising `canon_resolve` /
  `canon_gate` on the B1 fixtures (admit + refusal paths):
  `UTILIZATION.md`.
- Subcrate versions: `lumen-canon` 0.1.0 → **1.0.0** (new
  crate, first publish line, absorbed at B2); `lumen-factory`
  0.1.0 → **0.2.0** (the fidelity module is a new feature);
  `lumen-rig-core` stays **0.2.0** (no code change in this
  close-out; its R2 content is verified, not modified).

## 0.3.0 — 2026-10-28

- Canon machinery (B2, D-292/D-312): `canon-record/1` absorbed
  as workspace member `crates/lumen-canon`; `canon_resolve`,
  `canon_gate` (proportion + register bands), and the anchored
  `canon_generate` broker with workflow-JSON provenance
  receipts. 14 tools total.
- lumen-rig-core R2 landed in-tree: §4 motion parser, §4.2
  evaluator, §4.3 fade law, cast-repertoire conformance
  fixtures.

## 0.2.0 / 0.3.0 (fold) — 2026-10-27

- rmcp 3.8.0 migration, modern-era only (2026-07-28), era
  guard; atelier generation lane folded in (D-143): 11 tools,
  surfaces byte-identical to the standalone baselines.
