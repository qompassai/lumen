---
name: ai-mcp-mcp-skill-over-mcp-async-drive-lumen-pipes
description: Drive the Qompass lane's content pipelines homed in lumen — genesis, canon census, content graphs, keeper chains, determinism+ship — on the Describe→Propose→Freeze→Emit→Prove spine, with lane stamping and typed refusals; plus the engine-era lumen — engine-session/1 freeze/replay, generation-record/1 provenance, CLI/MCP parity faces, and lumen as torogao's sibling under the independence ruling. Use when producing or gating Qompass game content (Niflheim, Versemend, future Qompass titles) through the lumen pipes, running a pipe gate, checking a run's conformance, freezing or replaying an engine session, or checking a generation record's provenance.
compatibility: Requires the lumen tree on primo (mirror ~/.GH/Qompass/lumen, main) carrying docs/pipes/PIPES.md and the gate scripts under scripts/pipes/, and a lane-stamped run context (lane=qompass, origin_lane=qompass, content_label=sfw).
metadata:
  content_label: sfw
---

# Lumen Pipes

The Qompass lane's content pipelines, homed in lumen as tooling
(definitions + gate scripts), driven by this skill. Definitions
of record: `docs/pipes/PIPES.md` in the lumen tree (commission
deliverable at `~/workspace/content-factory-20261103/sfw/PIPES.md`).
Gate scripts: `scripts/pipes/` in the lumen tree. Work on primo
in the mirror (`~/.GH/Qompass/lumen`) on **main**: the pipe
scripts and `docs/pipes/PIPES.md` are on main (verified
2026-12-19, `git ls-tree main scripts/pipes/ docs/pipes/`).
~~The old placement — branch `pax/lumen-sfw-pipes`, worktree
`~/.local/share/pax/sfw-pipes-20261103/lumen-wt` — is gone:~~
struck 2026-12-19 (rule 13); the branch survives only as
`origin/pax/lumen-sfw-pipes` @ `ead24cb` and the worktree no
longer exists.

## The spine

Every pipe is Describe → Propose → Freeze → Emit → Prove applied
to one kind of state. Generation against an unwritten record is
forbidden; a proposal is not an asset; canon is adopted or
changed only by the Owner's ruling on a numbered D-629 verdict
pack; emitters are named, versioned, deterministic; every stage
leaves a conformance run record or it did not happen.

## Lane law (never soften)

- Every run stamps `lane: qompass`, `origin_lane: qompass`,
  `content_label: sfw`.
- Intake accepts only `content_label: sfw`. `nsfw` →
  `lane_mismatch`; missing/other → `lane_unclassified`
  (unclassified defaults to the NSFW side, fail closed).
  Refusals are typed, name the offending ids, and happen before
  any mutation — a refused run leaves inputs byte-identical.
- Nothing NSFW is authored, stored, or processed in a Qompass
  tree. Content questions that arrive unclassified are refused,
  never investigated by processing them.
- No pipe declares a visual PASS: measurements are floors, the
  Owner's eye is the verdict (D-221/D-629).

## Running the gates

All scripts are Python 3, stdlib only, run from the lumen tree.

- Lane gate: `python3 scripts/pipes/check_lane.py <file.json>...`
  — exit 0 accepted, 3 refused (typed code per file).
- Canon census (`lumen-canon-census 1.0`):
  `python3 scripts/pipes/canon_census.py <manifest.json> --out <census.json> --record-out <run-record.json>`
  — exit 0 iff canon verifies. Staleness:
  `canon_census.py --check-stale <census.json> <manifest.json>`.
- Conformance: `python3 scripts/pipes/run_record.py verify <run-record.json>`
  — CONFORMS (exit 0) or REVIEW (exit 4). REVIEW means
  unverified, not failed; downstream gates treat it as
  not-yet-run.
- Variant sweep (Stage 1): `scripts/pipes/sweep_variants.py`.
  Full form:
  `python3 scripts/pipes/sweep_variants.py <rig.inx> <import-dir> <out.json> --render-bin <puppet_render> --record-out <run-record.json>`.
  **Prerequisites — all three, in this order (undocumented
  before 2026-12-01, V1 lane F2; skipping any one fails with
  an unhandled traceback, not a typed refusal):**
  1. **Build the two rig-core example binaries** — the sweep's
     renderer and its importer are examples of the
     `lumen-rig-core` crate, not workspace binaries.
     `lumen-rig-core` carries its own `[workspace]`, so a
     root-level `-p lumen-rig-core` matches nothing; build by
     manifest path from the lumen tree root:
     `cargo build --manifest-path crates/lumen-rig-core/Cargo.toml --example puppet_import --example puppet_render`
     (binaries land in
     `crates/lumen-rig-core/target/debug/examples/`).
  2. **Author the `.inx` fixture** (the Stage-1 fixtures are
     generated, not checked in):
     `python3 scripts/pipes/author_fixtures.py <fixture-dir>`
     writes `props-stratum1.inx` and `outfit-pupil.inx` into
     `<fixture-dir>`.
  3. **Import the `.inx` first** — the sweep's `<import-dir>`
     argument is NOT the fixture directory; it is the
     imported-puppet directory (`model.json` + `puppet.json` +
     textures) produced by the importer over the same `.inx`:
     `crates/lumen-rig-core/target/debug/examples/puppet_import <rig.inx> <import-dir>`.
     Only then run the sweep, pointing `--render-bin` at the
     `puppet_render` binary built in step 1.
  Driven in that order the sweep passes 5/5 parameters with
  the rest-frame double-bake byte-identical (V1 evidence,
  re-validated cold in F19).
- Effects (Stage 2): `scripts/pipes/fx_eval.py` over
  `lumen-fx/1` records (format: `docs/pipes/FX-FORMAT.md`) —
  replay hash + photosafety flash gate.
- Enemy genesis (Stage 3): `scripts/pipes/enemy_genesis.py`
  over a family record — canonical variant table + pinned
  genesis hash.
- Asset records: `scripts/pipes/asset_record_check.py stamp
  <sidecar.json> [--lane qompass|ntranch]` enforces the D-865
  metadata law (status born candidate, auditable history,
  keeper only with its gate ref; made_by in the girl-name
  roster in all three layers — an unnamed model is refused)
  and `chain <chain.json> [--asset <file>]` enforces
  keeper-chain completeness (art bible §1.1): an asset without
  a complete chain is not a keeper.

## Hard lessons (codified 2026-11-03, mcp-codify pass)

- **A parameter sweep cannot see layering.** The evaluator
  paints descending zsort (smallest = frontmost); the first
  outfit sweep "passed" with the cloak in front of the body.
  Every visual gate carries centre-pixel / layering probes
  alongside its sweep — a sweep alone is not evidence about
  what covers what.
- **Malformed input is a typed refusal, never a traceback.**
  Local models author the records these pipes eat: missing
  fields, zero weights, float seeds, NaN-adjacent shapes are
  the normal case, not an edge case. Every pipe validates
  structure before it computes (`genesis_family_invalid`,
  `fx_record_invalid`, `fx_unbounded`, `fx_unreadable`), and
  the conformance verifier returns REVIEW on structural
  anomalies — a verifier that crashes converts unverifiable
  into unhandled, and D-713 routes unverifiable to REVIEW.
- **Bounded work is part of the format.** Variant counts,
  duration steps, emitter counts, and total particle-steps
  carry named caps; oversized is refused (`fx_unbounded`),
  never run. A data file must not be able to exhaust the host.
- **Refusals are pre-mutation, including checks.** The
  genesis pin is compared before the variant table is
  written, so a refused run leaves no artifact a downstream
  step could consume by mistake.

## Tutorial-derived technique transfer (2026-11-30)

Adapted by tutorial-adaptation lane D from the estate's YouTube
Blender-tutorial extraction corpus (public tutorials;
technique only). Sources of record:
`~/workspace/tutorial-extraction-20261125/youtube/DISTILLED.md`
and the build-out map in
`~/workspace/tutorial-value-buildout-20261125/PLAN.md` (whose
items target torogao-side hosts; this section is the lumen-side
transfer of the same techniques — grammar transfers, assets
never do). These are codified design/spec guidance for lumen
and Qompass game work, **not implemented code**; implementation
status is stated per item and owed as named follow-on work.

- **Cadence transform (adopts-as-data).** Held keys with
  Constant interpolation as a pure curve transform over a spec
  field {hold: N, channel ranges} — the held-cel / drawn-pose
  cadence skills' authoring counterpart on the data side.
  Twin-provable by construction. Not yet implemented in
  lumen-rig-core; highest determinism-per-effort in the corpus.
- **Three-chain FK/IK/deform contract (cross-reference).**
  When lumen exports a character to the canonical rig, the
  compiler-facing contract is: FK curves, IK targets + poles,
  a per-limb `fk_ik` channel, deform chain resolved at compile
  time. Verified 2026-11-30: no `fk_ik`/three-chain surface
  exists in the lumen tree yet — this section is the standing
  pointer so the contract is not re-derived when the export
  work is scoped.
- **Toon/render grammar for Qompass titles.** Parameterised
  inverted-hull outlines (thickness, noise scale/strength) with
  the outline as a separate pass so lines are independently
  tintable downstream; channel-keyed multi-ramp lighting (each
  light routed to its own ramp in one material); Bayer-matrix
  dither as the standing cure for banding in quantised light;
  two-Kuwahara mix (~50/50 anisotropic + broad) as the
  painterly-post candidate. Design guidance for lumen
  rendering decisions; no shader code is claimed landed.
- **Garment convention (adopt now, no build).** Garments in this lane
  are authored as named pieces with piece-shaped UVs from the
  start — this keeps both the pattern route and the extrusion
  route open for later garment work.
- **Retopo protocol (checklist).** Landmarks first → fill →
  Shrinkwrap Project/Negative apply cycles → Slide Relax.
  Complements the `lumen.retopo-bench` discipline recorded in
  `game-3d-rigify-blender`.
- **Curve-chunk hair as data.** Hair chunks generated from
  curve data (spine + per-point radius/tilt + shared circle
  profile) — deterministic, no bespoke geometry-nodes hair
  system (the corpus's ~44 h + flicker cautionary case is the
  counter-evidence).
- **Timing-law parameters.** Per-part timing offsets (+1–2 f
  settle) and head-lag (the head's extreme lands on the body's
  largest-spacing frame) as first-class scene-spec parameters;
  squash deforms shape, never pivot scale. Pairs with
  `game-2d-direct-sprite-acting` and `game-motion-add-game-feel-juice` (hit-stop
  and impact grammar already live there).

## Placement discipline

Procedures start as this skill + scripts. The three graduation
candidates (genesis ledger, canon census, keeper-chain
registry) move server-side only on demonstrated enforcement
need, recorded in PIPES.md §0 — never preemptively, and never
as a new MCP server without an Owner ruling.

## Engine-era lumen (added 2026-12-01, skill-card audit U4)

The engine-era lumen surface (version of record, installed-binary state, and the engine-side history) lives in `references/engine-era-lumen.md` — moved there 2026-12-24 to keep this file under the spec’s 500-line guide; load it when working the engine side rather than the content pipes above.

Tools and surfaces the annex covers: `bevy_call`, `bevy_discover`, `bevy_status`, `engine_capture`, `engine_clip_load`, `engine_deliver_asset`, `engine_face_state`, `engine_pose`, `engine_seek`, `engine_session_close`, `engine_session_freeze`, `engine_session_open`, `engine_session_replay`, `engine_session_status`, `engine_step`, `gltf_ingest`, `gltf_rig`, `new_sprite`, `pmx_census`, `pmx_convert`, `sprite_info`, `style_apply`, `style_list`, `validate_atlas`, `verify_manifest`, `vrm_grade`, `vrm_inspect` — plus its recorded fields and states (`byte_exact`, `calls_skipped`, `external_engine`, `final_state`, `record_sha256`, `same_seat`).

## 2026-12-19 surfaces (branch state, verified 2026-12-19)

Five surfaces landed in lumen today. **None is on main and
none is in the /opt install** — all are branch work in the
primo mirror, each pushed to the remote, each based on main
`18b74dd` (geofunc T4). Landing any of them to main is the
Owner's act. Torogao carries its own equivalent of each
under the engine separation doctrine; no cross-org dependency.

- **Foundry kit** — branch `pax/foundry-builder-20261219`
  @ `0cb3ac8`: `tools/foundry/` (the D-654 builder kit —
  builder, proportion templates, converter, `gate.py`,
  driver). The sprite-to-3d skill carries the detail.
- **Physics Atelier** — branch
  `pax/physics-atelier-lumen-20261219` @ `38602ba`, stacked
  on the foundry branch: R-6 named spring profiles inside
  `tools/foundry/` (`spring_profiles.json`,
  `derive_springs.py`, `probe_springs.py`).
- **Avatar-transfer adapter** — branch
  `pax/avatar-transfer-adapter-20261219` @ `c712718`:
  `crates/lumen-avatar-transfer` (own Cargo.toml/lock, gate
  test) — in-tree avatar-to-avatar transfer for factory
  GLB/VRM avatars.
- **Sprite-motion fold** — branch
  `pax/sprite-motion-fold-lumen-20261219` @ `e54faa5`:
  in-tree `crates/sprite-motion-core` +
  `crates/lumen-sprite-motion`. (The L04 grill recorded this
  branch as unpushed; live `git ls-remote` on 2026-12-19
  shows it pushed — the grill line is superseded.)
- **DFEC lumen equivalent** — branch
  `pax/dfec-lumen-equivalent-20261219` @ `e99cfc9`: DFEC
  mechanisms (gesture-matrix generation; affected-vertex
  thumbnail mask) in `crates/lumen-facestate` (modules in
  `vendor/lumen-facestate/src`), built from the DFEC SPEC in
  lumen's own tree; battery 23/23 and matrix freeze hash
  `34c3fe68fdde1529` identical to the torogao-side build, per
  the branch commit of record (not re-run in this refresh).
  The primo mirror checkout currently sits on this branch,
  with uncommitted working-tree edits to `server.json` and
  `.well-known/agent-card.json` — not this skill's to touch.

## Guardrails

- Preconditions: the pipe's record is written before generation begins (Describe precedes Propose — generation against an unwritten record is forbidden), and intake has accepted the run's content as content_label: sfw.
- Forbidden: softening lane law: accepting nsfw intake (lane_mismatch), or unclassified intake (lane_unclassified — unclassified defaults to the NSFW side, fail closed); authoring, storing, or processing anything NSFW in a Qompass tree; treating a proposal as an asset; declaring a visual PASS — measurements are floors and visual verdicts are the Owner's eye; changing canon without the Owner's ruling on a numbered D-629 verdict pack.
- Stop conditions: a gate refuses (typed refusal naming the offending ids, before any mutation — a refused run leaves inputs byte-identical), or a stage leaves no conformance run record — stop: a stage without its record did not happen.
- Owner-escalation acts: canon adoption or change is the Owner's ruling on a D-629 verdict pack only; no pipe run adopts canon on its own.

## Outputs

- Artefacts: the pipe run's outputs: the frozen record, the emitted artefacts, and the conformance run record proving the run — on the Describe→Propose→Freeze→Emit→Prove spine, with engine-session/1 freeze/replay and generation-record/1 provenance where the engine-era surface is used.
- Homes: the lumen tree's pipe homes and the calling lane's record home; nothing lands outside the named run's homes.
- Formats: the pipes' own record shapes (pipe records, engine-session/1, generation-record/1), deterministic and replayable.
- Verification: emitters are named, versioned, deterministic: a replay of a frozen session reproduces the run, and the conformance record is the proof — no record, no run.
- Failure output: the typed refusal verbatim, naming the offending ids; inputs left byte-identical.
