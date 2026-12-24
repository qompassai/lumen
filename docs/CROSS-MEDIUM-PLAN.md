# Lumen cross-medium plan — with fathom and the fleet (D-1252)

**Status: DRAFT for gate review. Nothing here is built, merged,
released or published by this plan.** Written 2026-11-10; amended
2026-11-11 under D-1295 (D-1271, D-1276, D-1283 to D-1288), planning
only. Every gate number
is a proposal until ratified at the module's first gate. A plan
may propose gates; it never declares a keeper. This file is
Markdown: not-LSP-validated.

**Scope fence.** Lumen's 2.0.0 release lane (D-1243) is not this
document's business. Nothing below fetches, merges, tags or
publishes lumen.

**The goal lumen is measured against.** Take input as text,
audio, video or image and convert accurately between every medium
the studio works in — 2D rig, sprites and pixel art, 3D skeletal,
cel, GIF, composite — up to a fully animatable, fully controllable
3D character on a complete rig, at keeper quality.

**The quality target is singular (D-1258): the estate's animation
bar library**, primo `~/.local/share/pax/animation-bar-20261110/`
(index `BAR-LIBRARY.md`, per-file specs and SHA-256 in
`manifest.json`): 16 clips in seven artist-family directories, all
60 fps, 720p to 4K. The whole library is the bar for style,
aesthetic and effects; its flagship two-body set (D-196) is the
standard for the universal stress test, a believable two-body
scene. The library's `unattributed/` folder is quarantine and is
not bar. The library is analysis material only: it is measured,
never used as training input, never shipped, and its characters
are never recreated — estate-original characters perform.
"Average" is reported as *not reached*.

**Sibling documents.** The renderer's M2 gate plan — `torogao`
repo, `docs/render3d/m2/M2-GATE-PLAN.md`. The NTRanch-lane style
and effects plan — `torogao` repo,
`docs/render3d/NTRANCH-STYLE-EFFECTS-PLAN.md` (D-1257: anything
specific to adult content is planned there; this document carries
pointers only). The fathom capability plan — `fathom` repo,
`docs/CAPABILITY-PLAN.md`, whose §6 specifies the motion-study
instrument this plan's quality gates measure with.

---

## 1. Evaluation — lumen as it is

### 1.1 Surfaces (every claim below names one)

| Tag | Surface | What it is | How read |
|---|---|---|---|
| **[C]** | Checkout tree | primo `~/.GH/Qompass/lumen`, branch `pax/pmx-import-1`, `89d036a` (5 ahead / 41 behind its local `origin/main` ref); 25 dirty entries, untouched | files |
| **[M]** | Local `origin/main` ref | `bd19045` — read with `git show`, **not fetched**, so it may itself be behind GitHub | git objects |
| **[D]** | Deployed binary | `~/.local/bin/lumen`, reports **2.0.0**; the server this session talks to | `lumen_status`, `--version`, session tool list |
| **[P]** | Published release | `server.json` in [C] names 1.0.0 | **not examined** (no remote operation) |

These differ in ways that matter: [M] has 139 changed files and
≈33,700 added lines that [C] lacks — including the whole
`lumen-engine` workspace (deterministic core runtime, Bevy host,
TUI, packaging backend), `lumen-gl-oracle`, and the two-body lift
scene record. [C] has the PMX import and GLB→ingest records that
[M] lacks.

### 1.2 Capability census by pipeline stage

| Stage | What exists | Surface | Gap |
|---|---|---|---|
| Intake — image / sprite | sprite ops, Aseprite, palette, pack, upscale, inspect (`src/*.rs`); `sprite_info`, `validate_atlas` | [C], [D] | three live interop failures still listed in `.ai/memory/current.md` |
| Intake — text | generation broker (`lumen_txt2img`, `lumen_img2img`), anchored by canon records; ComfyUI backend (**being exited, D-1268 — a migration source, see §2.6**), engine **stopped**, models admitted: `iris`, `wai` | [D] | text→image only; no text→motion, no text→rig |
| Intake — video | none in lumen | — | lives in fathom (`ingest_youtube_video`, media capture) and the grammar-atlas tooling; no contract between them and lumen |
| Intake — audio | none (only a motion-format `audio reference` field, not emitted) | [C] | whole modality absent |
| Identity lock | `canon_resolve` / `canon_gate` / `canon_generate` / `canon_convert`; register bands; provenance receipts | [C], [D] | 2D identity only; no check that a 3D build still *is* the character beyond the G-L2 metric |
| Parametric factory | `crates/lumen-factory`: procedural base, identity record, parameter record, GLB writer, validator, VRM wrap; byte-identical-GLB gate; Blender render proof | [C] | base is stylized ("mannequin risk" pre-registered); face is painted texture + morph fields; separate eye geometry is a v2 candidate |
| Rig + morph completeness | Mixamo-compatible skeleton; amplitude table for 28 targets + 52 channels (roadmap R-611) | [C] | **not measured against the cast contract** (54 joints; 37 + 1 + 1 = 39 morph target sets, `Fac_*` names). No parity test exists |
| Retargeting | PMX import → GLB, MMD mapping profile, `Fac_` channels; GLB → ingest record | [C] only | not on [M]; no retarget *quality* gate |
| Emitters — 2D rig | `lumen-rig-core`: motion parser, evaluator, fade law; conformance fixtures; GL same-route oracle | [C] (93 tests at 1.0.0, per `MOTION-EVALUATOR.md`), oracle on [M] | model format-token divergence still open |
| Emitters — 3D | GLB, VRM | [C], [D] (`vrm_grade`, `vrm_inspect`) | FBX / USD adapters not built |
| Emitters — cel, GIF, composite | sprite/tag animation export in `src/export.rs`, `src/animation.rs`; the cel core (`vendor/lumen-cel`) behind `cel_render` / `cel_census` | [C] | `export_tag_animations` not registered as a tool; no 3D→sprite emitter; ~~no 3D→cel emitter~~ — the 3D→cel emitter LANDED 2026-12-24 (lumen 0.6.0; see the Cel row in §2.4) |
| Audio stack | none | — | see family A |
| Torogao consumption contract | motion-format hand-off closed (G-L1); **no** contract for GLB + clip + skeleton def + channels, which is what the renderer actually loads | [C] | see family X |

### 1.3 The other two hats

- **2D puppet evaluator of record (D-869).** Evaluator and
  conformance suite are in [C]; the GL same-route oracle that
  backs it is in [M] only. So the *evaluator* is in the checkout
  and its *witness* is not — a reader of [C] alone cannot
  re-prove the hat.
- **TUI as Torogao's Stage 0 surface (D-895).**
  `lumen-engine-tui` exists on [M] (commit `78da1fa`). It is
  **absent from [C]** and **not observable in [D]** from this
  session (the server exposes 16 tools; a TUI is not a tool).
  Whether the 2.0.0 binary contains it: not established here.

### 1.4 Measured against the estate's reference points

| Reference | Its numbers | Lumen today |
|---|---|---|
| Torogao cast programme | six GLBs; 54 joints, 59 nodes; 39 weighted target sets; per-character replay hashes; twin renders 360/360 (renderer M1 evidence, see sibling plan §1) | the factory has **never produced a GLB that passed those gates**. No factory output has been loaded by `render3d-cast` |
| Strobe fleet | painted atlases 4 × 2048², 36 Body targets (37 keys in Blender), blink occlusion 1.0000 (D-1206 pack) | factory textures are procedural palette paint; no atlas pipeline of that class |
| Animation-grammar atlas | per-clip motion / camera / face-state measurements; E1–E8 battery | lumen has no hook to it |
| Renderer rung 1 / rung 2 | deterministic skinning, GPU-vs-CPU ≤ 1e-4 m, replay hashes | lumen's own determinism gate is byte-identical GLB — compatible in spirit, never joined in practice |

### 1.5 Fleet census (connected servers, from the client config: 19 entries)

Capability claims cite this session's tool list or a status probe.
"Named, not found" means the commission named it and the client
config does not carry it — so it could not be probed.

| Server | Evidence | Can hold a place today? |
|---|---|---|
| fathom | 185 tools live; source `main` 191 (fathom plan §1.1) | yes for measurement and census; no cross-check runner yet |
| torogao | 57 tools live (rig, GLB info, expression checks, viseme, video, fluid-sim, session, events) | yes as consumer-side validator |
| lumen | 16 tools live, 2.0.0, profile `ntranch`, engine stopped | yes |
| torori | status probe: version 1.0.0; **0 catalogue entries, 0 voice identities**; lanes `dsp_sfx` available, `route_c_comp` available, **`qwen_tts` driver-unconfigured**; silence rule enforced in code ("no playback path exists") | SFX lane yes; **voice lane no** — and its TTS lane is not one of the two engines the commission names (see §5) |
| eigenstyle | 6 tools (profile, corpus, draft check) | it is a *writing-style* profile, not a voice-audio tool — holds a place for script text, not for sound |
| theodolite | 13 tools; used today: planted control seen, zeros still marked `server_not_quiescent` | yes with the residual stated |
| phlow | status probe: workspace **untrusted**, 0 checks configured, model connectivity unverified | not yet — "missing checks never verify" is its own rule |
| bloch | 11 tools (lessons, memory, roadmap, tracker) | yes for labelled lessons |
| ardor | 46 tools (project state, canon, safety surfaces, playtests) | yes for canon and safety gates on content |
| periscope, rustgraph, slipway, lupin, phaedrus, neemu, zotero, agentmemory, nvidia-cuda-docs | tool lists only | supporting roles; none is on the main chain |
| broadside | in the config; no tools visible this session | not established |
| **atelier, rose, seahawk, and the device-sync server** | **named, not found** in the client config (repos `atelier` and `rose` exist on disk; lumen's state root is under `atelier/`). *Since ruled (D-1268, D-1269): atelier is folded into lumen; seahawk exists (D-171) but is not deployed on this machine.* | cannot be claimed |

### 1.6 Headline gaps

1. **The factory has never met the consumer.** No lumen-built
   character has gone through the renderer's cast gates. [C]
2. **No audio at all** in lumen, and the fleet's voice lane is
   empty and unconfigured. [C], torori probe
3. **Three of five intake modalities are missing or elsewhere**
   (audio none; video in fathom; text is image-only). [C], [D]
4. **No action or reaction data model.** Motion exists as 2D
   parameter curves; 3D clips come from a show generator outside
   lumen. [C]
5. **The bar is not a gate anywhere** — it is a sentence, and the
   instrument that would measure it is not built (fathom plan §6).
6. **The surfaces disagree**: the TUI and the oracle are on [M],
   the PMX route on [C], and [D] is ahead of both in version.
7. **Orchestration and several named servers are not there to
   lean on** (phlow untrusted; four servers not configured).

---

## 2. Doctrine

Sections 2.1–2.6 of the fathom capability plan
(`fathom` repo, `docs/CAPABILITY-PLAN.md`) apply here unchanged
and are not repeated: **Accuracy Loop** (census before claims;
every value a ledger row with evidence; graduation only on an
independent cross-check; zero unexplained mismatches),
**Self-Correction** (measure → compare → discrepancy → hypothesis
→ re-measure; 3 rounds per discrepancy, 8 per session; then stop
and report as measured), **Clarification Stop**, **Token
Economy**, and the **Governing Protocols** (MATE ladder, OPST as
commissioned, timeout discipline, OpenAPPA lane law). Three
additions are specific to lumen:

### 2.1 DETERMINISM

Neural authoring *proposes*. Anything that ships is **frozen to
deterministic rig and curve data**: keyframes, channel tracks,
morph weights, proxy shapes. Video is reference only — it is
measured, never played back as content. Runtime determinism
(D-197 / D-212) is never traded: the same evaluated state gives a
bit-identical frame, witnessed by per-frame SHA-256. Mechanism:
every authoring module ends in a *freeze* step whose output is a
data file with a hash, and the gate re-runs the freeze twice and
compares hashes.

### 2.2 LICENCE POSTURE

No estate game is monetized (D-1134), so non-commercial tools and
models are usable under the standing fence: **authoring only,
frozen output, no redistribution of the tool or weights,
attribution kept**. Each module below carries a `Licence:` line
saying where its tooling sits: `own` (estate code), `permissive`,
or `NC-fenced` (inside the fence above). A module whose shipped
output would embed NC material is a stop.

### 2.3 Lane and register

Lumen is a qompassai repository. Modules marked **ntranch**
describe *contracts and gates* only; title content, scripts,
reference material and evidence live in NTRanch-lane trees and
never enter this repo. Every record a module emits carries
`origin_lane` + `content_label` + `evidence` from birth;
unclassified defaults to the restrictive label. The content law
those modules inherit is stated in the NTRanch-lane document and
is not repeated here. Two laws bind every lane: the **Audio
Silence Rule**, and clean-room law — techniques and measured specs
transfer; assets, curves, code, characters, likenesses and voice
performances never do.

### 2.4 COMBINED GENERATION — who proposes, what freezes

*In one line:* a neural model may sketch; only frozen, hashed rig
and curve data is ever the record, and only the deterministic
renderer makes the final picture.

A **freeze point** is the step where a proposal becomes a data
file with a SHA-256, produced twice and compared (module G1). After
it, nothing neural touches the artifact. Per medium in scope:

| Medium | Neural stages (proposals only) | Deterministic stages (of record) | Freeze point → artifact | Gate shape | State |
|---|---|---|---|---|---|
| 2D rig (puppet) | pose and in-between candidates; texture drafts | rig model, parameter curves, fade law, evaluation (`lumen-rig-core`) | curve fit → motion file; texture accept → atlas | conformance suite + same-route oracle; bar comparison by the instrument's timing chart | evaluator gated; **bar comparison unverified** |
| Sprite / pixel | palette and frame drafts (`lumen_txt2img` / `img2img`) | palette, sheet layout, tag timing, emitter (M3) | palette + sheet accept → PNG sheet + tag table | twin-run byte-identical PNGs; frame timing exact against the clip | emitter not built — **unverified** |
| 3D skeletal | motion proposals from text or reference measurements (M2); texture and material drafts | skeleton, skin weights, morph targets, keyframes, channel tracks, timing of record | retarget + curve fit → clip + channels (X4); texture accept → atlas (F4) | renderer cast gates (X1); replay hash twice; bar instruments (family L) | cast gates exist renderer-side; **bar comparison unverified** |
| Cel | line and fill drafts | 3D pose of record, toon ramp, outline rule, render | shading parameters accept → parameter file | twin-run identical frames; expected-vs-seen against the bar family cited | ~~**no gate shape yet — unverified**~~ **gate shape landed 2026-12-24** (lumen 0.6.0): the §9 value census over the delivered frame (SK-0702 §9) — ≤40 distinct subject values, top-8 share ≥95 %, ≥2 band colours per material, zero intermediates — plus twin-run byte-identical renders and the hull-shadow trap test, all in the cel core's proof suite (`crates/lumen-cel/tests/proof.rs`) |
| GIF | none | frame selection, palette quantization, timing table | quantization → GIF bytes | twin-run identical bytes; timing exact | emitter not built — **unverified** |
| Composite | background and effects-plate drafts | layer manifest, blend order, final composite | layer accept → manifest with per-layer hashes | layers recompose to the reference frame bit-exactly (M6) | not built — **unverified** |
| Audio | line reads, vocal and effects drafts (engine per A2) | cue table, timing against frames, loudness targets | take accept → audio file + metrics record | file metrics; event-to-frame error (A6); silent QC only | engine route unruled — **unverified** |
| Effects (particles, fluids, secondary motion) | parameter proposals fitted from bar measurements | renderer simulation (its M4, M5) from authored parameters | parameter accept → parameter file | the instrument's spring-fit and layer stages run on reference and on output | instrument not built — **unverified** |

Video is reference only in every row: it enters as measurements
(a motion record), never as frames or audio.

**Every quality claim carries its verification (D-221).** A claim
that an output "meets the bar" has this shape and no other: the
bar family named by directory; the measured quantities from the
motion-study instrument on the reference clip and on the output;
expected-vs-seen crops at viewing size with an honest FAIL
exemplar; the two-body scene as the stress case; the verdict left
to the Owner's eye. A row above marked **unverified** has no such
shape today and is not planned-and-assumed.

### 2.5 ARDOR — the fourth system

Fathom extracts, lumen builds and evaluates puppets, torogao is
the build and runtime engine, **ardor is the authoring state**:
the project graph, canon and safety gates. Claims below cite
ardor's tool names from this session's tool list; **none was
exercised here — behaviour is unprobed**.

| Direction | What crosses | Ardor tools named |
|---|---|---|
| Pipeline → ardor | frozen characters and their identity records | `upsert_character`, `get_character` |
| | frozen assets with hashes and lane labels | `register_asset`, `record_asset_handoff`, `list_assets` |
| | reaction tables | `set_reaction_profile`, `preview_reaction` |
| | defects found by gates | `record_defect`, `list_defects` |
| Ardor → pipeline | canon decisions on proposed content | `check_canon`, `list_canon` |
| | safety-surface state and audits | `get_safety`, `audit_safety`, `set_safety_surface` |
| | the authored scene graph: which actions, in what order, under which flags | `list_nodes`, `get_node`, `validate_story` |
| | deterministic playtests under a seed, as regression input | `generate_playtest`, `run_playtest`, `verify_replay` |
| | release hand-off records | `prepare_handoff`, `publish_preflight` |

The seam: ardor never renders and never evaluates motion; the
pipeline never writes canon. Modules X7 and X8 make the two
directions testable.

---

### 2.6 GENERATION BACKEND — the ComfyUI exit (D-1268)

*In one line:* lumen is the estate's only owner of generated
proposals, and it stops driving a node-graph backend; it runs
generation from the terminal instead.

- **Ownership.** Atelier is folded into lumen. There is no second
  owner of image proposals, and none of video or animation
  proposals.
- **ComfyUI duties are migration sources, not foundations.** No
  module in this plan may be designed on top of the ComfyUI
  backend. Whatever it did is censused as a duty and given a
  terminal route, or listed as unmigrated.
- **Target.** A terminal-based image / video / animation creation
  stack, on par with or better than ComfyUI. "On par or better" is
  a per-duty expected-versus-seen judgement for the Owner; this
  plan proposes the gate and never declares the result.
- **Starting evidence, not a separate programme:** the diffusers
  pipelines, the sd.cpp spike, and the Wan lane — evidence
  directories on the bench machine, named in module M7. Their
  results have not been evaluated by this plan: REVIEW.
- **What does not change.** §2.4 stands: neural stages propose,
  deterministic stages freeze. A terminal route is still a
  proposer. Nothing it emits is an artifact of record until it
  passes the freeze step (G1).

### 2.7 PERFORMANCE CHANNELS — one frozen record, every medium (D-1283 to D-1288)

*In one line:* a performance is stored once, as a small set of
curves over time ("channels"); every medium — 3D, sprite, and the
graphic-symbolic register — draws those same curves in its own
way, and each channel is measured on the finished file.

**Lane note (D-1257; confirmed by Owner ruling 2026-11-11).** This
document is in the spec register, so it carries the *mechanism*:
channel schema, staging, signatures as data, gates, the rendering
targets. Everything specific to adult content — channel 4's
content, the progressive mode's reference case, the per-character
signature tables, the device catalogue, the per-title scenes — is
planned in the NTRanch-lane document under the same ids, and is
only pointed to here.

**The seven channels** (D-1285 one to six; D-1287 adds the
seventh). Each gets the treatment `PARITY.md` already gives the
eyes: a bar-library curve, an authoring control, a deterministic
freeze form, and a measurement gate on the final artifact.

| # | Channel | Curves | Control today | Freeze form |
|---|---|---|---|---|
| 1 | Eyes (**lead**, D-1284) | visible-iris fraction, per-eye aperture, gaze / roll angle | lids by morph; **gaze by eye joints** on the union skeleton | joint rotation tracks + morph weight tracks |
| 2 | Mouth | aperture, shape, lip and tongue state | morph targets | morph weight tracks |
| 3 | Blush | intensity, coverage | texture-side; estate datum: on-surface cap about 0.14 (D-1164, as stated in D-1285 — not re-read here) | scalar track into a material parameter |
| 4 | Chest | secondary-motion amplitude and phase lag; event tracks | spring parameters (NTRanch-lane R5); events **no control yet** | parameter set + event list |
| 5 | Full body | tremor amplitude and frequency band; pelvic and postural response | **no tremor control yet**; posture by joints | joint tracks + a tremor descriptor |
| 6 | Staging | named thresholds, each a beat with a channel bundle; the peak as a simultaneous multi-channel event; decay curves | beat vocabulary (grammar atlas) | beat list with per-channel targets |
| 7 | Voice | pitch, breath pattern, coherence, vocalization class | authored cue data; synthesis downstream under the per-character voice locks | cue table (sound-server format) |

Rules that follow:

- **Freeze stays medium-neutral.** No channel is authored for one
  medium first. A renderer is a function of the frozen record.
- **A reaction is data:** `reaction = base channels × character
  profile × stimulus class`. A profile ("signature") is a
  parameter set in the freeze format, never prose.
- **Indistinguishable is a defect.** Two characters whose
  signatures cannot be told apart by measurement, or two registers
  whose renderings cannot, fail a gate (C6, M8).
- **Every number is the bar's or is labelled estate-authored.**
  Where the bar library has no source for a parameter, the record
  says so; the distinction is never blurred.
- **Measurement first.** Whether eye fidelity — or any channel —
  is what separates bar from sub-bar is a claim to confirm or
  refute (U4); package priorities follow that result.

### 2.8 ENGINE INTERCHANGE — both directions (D-1271)

Engines are export target profiles (D-1263) **and** import
sources of equal standing. Lumen and torogao import, work with
and export files of Unity, Unreal, Ren'Py, RPG Maker and Godot,
with glTF canonical in between; fathom reads the engine formats,
lumen converts, torogao builds. Independence is not refusal:
round-trips with the real engines stay supported and tested where
the estate uses them; the estate's own stack is never blocked on
one. The terminal stack of §2.6 likewise aims **past** ComfyUI,
not at it: any capability gap is a build item (M7), never an
accepted limit, and node-graph workflows become deterministic
code pipelines in Rust under the TUI.

## 3. Modules

One agent session each. Fields: **Purpose · In · Out (evidence) ·
Gates · Needs · Lane · Licence · Stop.**

### Family S — settle the ground

**S1 — One table of surfaces.** Purpose: state which capability
is on which surface ([C] / [M] / [D] / [P]). Out: the table,
with a live `tools/list` for [D]. Gates: every row cites a file,
a commit or a probe. Needs: none. Lane: sfw. Licence: own.
Stop: a contradiction with the D-1243 lane — report, do not fix.

**S2 — Close the three live interop failures** (Aseprite
truncation, Bevy malformed-query, registry crate filter). One
session each; gate = a failing fixture turned passing plus its
adversarial twin. Lane: sfw.

### Family X — cross-MCP integration (the contracts)

**X1 — Factory output meets the renderer.** *The first real
test.* Purpose: a lumen-built GLB passes the renderer's cast
gates. In: one factory character; `render3d-cast`. Out: census,
crosscheck and twin-render artifacts in the renderer's own shape.
Gates (the renderer's, unchanged): census exact; GPU-vs-CPU
positions ≤ 1e-4 m, normals ≤ 1e-3; twins 100% frame-identical.
Needs: sibling plan's loader. Lane: sfw for a neutral test
character. Licence: own. Stop: any gate red — the discrepancy is
the deliverable.

**X2 — Character contract `lumen → torogao`.** Purpose: write
down what a character hand-off *is*: GLB (54-joint skeleton names
and order, target names, attribute set), skeleton def, channel
vocabulary, hashes. Out: a versioned contract + a validator that
refuses a non-conforming GLB. Gates: all six cast GLBs accepted;
6 planted violations refused (missing joint, renamed target,
wrong attribute type, extra skin, NaN weight, wrong order).
Needs: X1. Lane: sfw (contract) / ntranch (cast fixtures stay in
their tree).

**X3 — Spec contract `fathom → lumen`.** Purpose: a measured,
cross-checked spec from fathom (rig proportions, motion timing,
constants) becomes a factory or action input. Out: a mapping from
`fathom-spec/1` rows to `ParameterRecord` / action fields; rows
not in state `cross-checked` are refused. Gates: one worked spec
end to end; a quarantined row refused. Needs: fathom plan C1, C4.
Lane: sfw. Stop: a spec value with no field to land in —
clarification stop, not a guess.

**X4 — Action-data contract `lumen → torogao`.** Purpose: the
shape of an action: clip (the motion-clip format the renderer's
evaluator already consumes), scalar channel tracks, contact
annotations, an outfit plan, and the freeze hash. Gates: replay
hash reproduced by `torogao-motion-clip` twice; unknown field
refused. Needs: X2.

**X5 — Hand-off verification harness.** Purpose: one runner that
checks each hand-off (X2, X3, X4) by hash and schema and writes a
state file + verdict. Gates: kill and re-run gives identical
digests. Needs: X2–X4.

**X6 — Fleet seats, earned.** One session per seat; each ends in
"holds" or "does not hold yet", with the probe:
*validation* — theodolite (holds, with the quiescence residual
stated); *lessons* — bloch under OpenAPPA labels (probe: a
labelled lesson round-trip); *canon and safety* — ardor
(`check_canon`, `audit_safety` on one project); *orchestration* —
phlow (today: untrusted workspace, zero checks → does not hold;
the session's job is to define the named checks);
*voice / style text* — eigenstyle for script register only;
*sound* — torori (SFX lane holds; voice lane does not);
*Unreal route, device sync, rose* — **not configured**: the
session's output is a request to connect them, not a claim.

**X7 — Hand-off `pipeline → ardor`.** Purpose: a frozen asset
(character, clip, audio file) is registered in an ardor project
with its hash and lane label. Gates: one asset of each kind
registered and read back with identical hash; an asset with no
label refused. Needs: X5. Lane: per asset. Stop: ardor's record
has no field for the hash or the label — report, do not work
around.

**X8 — Hand-off `ardor → pipeline`.** Purpose: an ardor playtest
under a seed names the action sequence the renderer replays.
Gates: the same seed gives the same sequence twice
(`verify_replay`); the sequence resolves to X4 actions with
recorded hashes. Needs: X4, X7.

### Family F — the factory, to a complete controllable character

**F1 — Rig parity audit.** Compare the factory skeleton and
target set against the cast contract (X2): names, order, counts.
Gates: a diff with zero unexplained rows. Lane: sfw.

**F2 — Expression set as morph targets, complete.** The canonical
set present, named to contract, each with a non-zero measured
displacement and no cross-talk above a stated bound (proposal:
≤ 1e-5 m outside its region mask). Needs: F1.

**F3 — Separate eye geometry** (the pre-registered v2 face
item). Gates: blink occlusion measured the way the Strobe pack
measures it (target 1.0000, 0 px of white), gaze targets
reachable. Needs: F2.

**F4 — Texture pipeline to atlas class.** Painted atlases with
recorded island ownership; atlas identity by SHA-256 of file and
of decoded pixels (the sibling plan's G2/G3). Needs: F1.

**F5 — Body parameter completeness.** Every identity variable
round-trips record → GLB → measured mesh within a stated bound
(proposal: 1 mm), fail-closed at range edges.

**F6 — Whole-body expression rig.** Controls for posture, hands,
stance and weight shift exposed as channels — expression is the
whole body, never the face alone. Gates: each control moves its
measured quantity monotonically; none moves the face targets.
Needs: F1.

**F7 — Second validation gate after Blender**: the renderer
itself (X1) becomes a standing factory gate.

### Family M — media in, media out

**M1 — Video as measured reference.** Contract with fathom's
video intake and the grammar-atlas tooling: a clip becomes
measurements (cycle, camera class, face-state beats), quarantined
until cross-checked. Lumen stores measurements, never frames.
Lane: ntranch for Tier A reference material (analysis only).
Licence: NC-fenced where the measuring model is NC.

**M2 — Text to action proposal.** A text brief becomes a
*proposed* action in the X4 shape; it is a proposal until frozen
and gated. Gates: schema-valid; freeze hash stable twice.

**M3 — 3D → sprite / pixel emitter.** Deterministic render of a
rigged character to sprite sheets. Gates: twin runs byte-identical
PNGs; palette within the identity record.

**M4 — 3D → cel and GIF emitters**, and registering
`export_tag_animations` (a tool shape that already exists in
code; if registration counts as new surface, it stops at a design
note). Gates: frame count and timing exact against the clip.
Cel half LANDED 2026-12-24 (lumen 0.6.0): the 3D → cel emitter
is the cel core (`vendor/lumen-cel`) behind the `cel_render` /
`cel_census` tools, gated by the §9 value census. The GIF
emitter and the `export_tag_animations` registration remain
open.

**M5 — 2D rig ↔ 3D correspondence.** One character, both forms,
with a measured correspondence table (which 2D parameter is which
3D channel). Gates: every parameter mapped or listed as
unmappable with the reason. Needs: F1.

**M6 — Composite emitter.** Layered output with a manifest;
gates: layers recompose to the reference frame bit-exactly.

**M8 — The graphic-symbolic register (D-1288).** Purpose: a
third rendering target beside 3D and sprite — the doujin
register — consuming the same frozen channel record. 3D draws
channels physically; sprites in pixel grammar; this register
draws them as a conventional sign system: every mark is an
*effect with parameters driven by channel data and fired by
channel thresholds — never decoration*. Device classes at spec
level: drawn blush (hatch density and spread from channel 3),
sweat marks (count and size from exertion), breath marks
(channel 7), pupil devices and highlight states (channel 1 and
the face state), peak-band bursts (frequency from peak
intensity; from cycle count in progressive mode), emphasis and
tremor lines (channel 5), drawn tears, and effect glyphs
(shipped text in English, D-472). The catalogue, its
calibration against the bar and the per-character device
priorities are NTRanch-lane (DJ1 to DJ3). Out: a deterministic
emitter from channel record to device layers over a line-art
base. Gates: twin runs byte-identical; **register separation** —
the same scene in this register and in 3D must differ
measurably in device usage (device-layer coverage and event
counts are non-zero here and absent there, per device class);
if the pass is the 3D pass with a filter, the register has
failed; **channel-driven** — zeroing a channel removes its
devices and nothing else; no device fires without a threshold
crossing in the record. Needs: C1, C3, G1; a line-art base
(emitter M4's lineage). Law unchanged: bar material is
measurement and grammar only.

**M7 — Terminal generation stack (D-1268).** In the
animation-conversion priority. (a) Duty census: every job the
broker — and the folded atelier — sent to ComfyUI, as a table.
(b) One terminal route per duty, each a bounded child process
with a deadline, a done-marker and a reaped process group.
(c) Retire the ComfyUI path duty by duty; the broker's tool
shapes (`lumen_txt2img`, `lumen_img2img`) do not change.
Starting evidence on the bench machine: `gen-takeover-20261103/`
and `wai-diffusers/` (diffusers), `sd-cpp-spike-20261110/`,
`wan5b-rerun-20261110/`, all under the estate's `pax` data home.
Gates: every censused duty has a route or is listed unmigrated;
same request, seed and model hash give the same output hash
twice, or the route is labelled non-reproducible; every output is
labelled a proposal and reaches a pack only through G1; a
generated video is reference-only; no model download without a
disk confirmation. Needs: G1 for anything that ships. Licence:
each route's model licences recorded per §2.2 before first use.

### Family A — audio development and synthesis

**The Audio Silence Rule binds every module here: generation and
QC are silent; audio exists as files only; nothing on primo
plays sound; the Owner's ear is the ship gate.** QC is therefore
done on files — measurements, spectrograms as images, transcripts.

**A1 — Voice identity record (Aria discipline).** Per character:
a locked reference, versioned; a swap is a re-approval. Out: the
record schema + a refusal test for an unversioned swap. Lane:
ntranch. Licence: own.

**A2 — Engine route.** The commission names Kokoro and Dia-1.6B
as the publish-clear engines, with Chatterbox on the
vendored/frozen route. The fleet's voice server reports a
`qwen_tts` lane, unconfigured. This module's first output is that
discrepancy as a question (§5); it builds nothing until answered.
Licence: per engine, stated in the answer.

**A3 — Line synthesis to files.** Text + voice record → audio
file + metrics (duration, loudness, a transcript round-trip for
intelligibility). Gates: transcript match rate proposed ≥ 0.98 on
a fixed line set; twin generation behaviour recorded (identical
or not — measured, not assumed). Needs: A1, A2.

**A4 — moved (D-1257).** Planned in the NTRanch-lane document
under the same id.

**A5 — SFX synthesis.** Through torori's DSP lane (probe: lane
`available`). Gates: file + metrics; no playback path.

**A6 — Rhythm sync.** Audio events ↔ animation frames ↔ optional
device pattern, from the cpal/PipeWire evidence (D-1221). Out: a
timing table. Gates: event-to-frame error ≤ 1 frame at 60 Hz
(16.7 ms), measured from files. Device sync is a design note
until the device server is connected. Needs: X4.

**A7 — Lipsync.** Visemes from the line audio onto the F2 targets
(torogao exposes `lipsync-analyze`, `viseme-*`). Gates: viseme
track validates; mouth-open channel correlates with the audio
envelope above a stated bound (proposal: r ≥ 0.8).

**A8 — moved (D-1257).** Planned in the NTRanch-lane document
under the same id.

### Family R — actions, reactions and effects (moved, D-1257)

R1–R7 are planned in the NTRanch-lane document under the same ids.
What stays here is the seam they obey: lumen supplies **authored,
frozen data** (characters X2, actions X4, tables, proxy shapes,
material and simulation parameters); the renderer **evaluates**
(contact and IK, soft body, cloth, hair, fluids, particles).
Lumen never bakes simulation.

### Family L — the bar, operationalized

**Thresholds exist for the flagship set (D-1264).** Their canonical
home is `~/.local/share/ntranch/assets/animation-laplace-parity-20261027/PARITY.md` (sha256 `a37645bd…e532e7`):
the bar characterized, per-leg verdicts, and quality criteria with the
instrument behind each number. This family starts from that document;
it invents no threshold, and it adds thresholds for the other six bar
families only from measurement. The measuring tool going forward is the
motion-study instrument (fathom plan §6), run on the bar library
and on estate output alike. **Every module in this family is
blocked until that instrument is validated**; until then only the
interim sketch exists (fathom plan §5.1), which measures loop
period and a camera class and nothing else. The bar artists'
production techniques are not public and no module may claim
technique parity (renderer brief Appendix B item 1).

**L1 — Criteria extraction.** Start from PARITY.md §3 for the
flagship set; extend per family from the instrument's motion
records of the bar library: a list of measurable criteria in three
groups — **motion quality** (cycle regularity, velocity and
acceleration continuity, foot and contact stability), **contact
believability** (penetration depth and duration, contact
persistence, relative sliding), **reaction legibility** (latency
from stimulus to response, amplitude separation between levels,
whole-body participation). Out: each criterion with its
instrument stage and the measured range per bar family. Gates:
every criterion maps to an instrument stage that runs on a frame
sequence; none has a number not traceable to a motion record.
Needs: fathom S13.

**L2 — Instruments.** Implement the measurements over rendered
frames and evaluated pose data. Gates: self-test on synthetic
sequences with planted defects (a planted 3-frame penetration is
found; a planted latency is measured within 1 frame).

**L3 — Calibration.** Run the instruments on the reference and
on a deliberately poor sequence. Gates: the instruments separate
the two on every criterion; one that does not is dropped and
named.

**L4 — The visual gate shape.** For each item: expected-vs-seen,
crops from the final artifact at viewing size, an honest FAIL
exemplar beside it, measurements listed. Prepared for the Owner's
eye. The agent's read is an input; the verdict is not the
agent's.

**L5 — Standing gate.** L2 + L4 run on every two-body beat;
"below the reference range" is reported as *not reached*.

### Family H — the two hats

**H1 — Evaluator of record, re-provable from one tree.** Bring
evaluator and oracle witness onto one surface (a statement of
which, not a merge). Gates: conformance suite and oracle both run
from that surface.

**H2 — TUI as Stage 0.** Establish, with evidence, whether the
deployed binary carries the TUI; then a Stage-0 walkthrough
recorded as text frames. Gates: every operation the Stage-0
contract names is reachable or listed missing.

**H3 — Close the format-token divergence**
(`torogao-rig-model` vs `lumen-rig-model`): a ruling request with
both readings, then the change.

### Family G — governance as checks

**G1 — Freeze step library** (§2.1): hash-stable twice or
refused. **G2 — Lane labels at birth** on every lumen record
type. **G3 — Licence line audit**: every module's tooling
classified; NC material in shipped output refused by a scan.
**G4 — Silence audit**: a test that no code path in the audio
modules opens a playback device. **G5 — Shadow-before-trust**
for any model-written step (M2, A3 transcripts, L-instrument
reads), per the MATE ladder: verified every time before anyone
relies on it; one factual failure demotes.

### Family U — the union skeleton, adopted and used (D-1282, D-1283, D-1284)

**State of record (not re-derived here).** The union skeleton is
built and landed: **54 articulation joints + 13 landmark nodes**
(67 nodes); `*_End` markers are nodes only, never in the skin;
`LeftEye` / `RightEye` are skin joints. Lumen `main` `15d3440`
(factory: 396-vertex eyeballs at weight 1.000 on the eye joints,
skull pinned off them; five 12-segment fingers per hand; all 54
joints carry weight; suite 281/0 per its commit message) and
torogao `main` `aaeb666` (`UNION_SKIN_JOINTS` 54,
`UNION_LANDMARK_NODES` 13), landed per D-1293. The lane's
`UNION-TABLE.md` is the count's source of record; it was **not
found on this machine**, so the numbers above are from the two
commit messages and the factory test file — if the table differs,
the table governs. The 65-versus-54 escalation (D-1278) is
**closed: resolved by union**. No bridge between the two older
joint sets will be built; X2's "54-joint skeleton" now means the
union table.

**U1 — Adoption.** Purpose: the union skeleton is the estate
standard in every contract. In: the union table; the two landed
commits. Out: X2 (character contract) and F1 (rig parity audit)
restated against the union table; the factory export census and
the torogao load proof cited as evidence by hash. Gates: one
factory character loads in the renderer's cast loader with zero
unmapped joints and zero skin weight on any landmark; the six
cast GLBs are censused against the same table and every
difference is listed. Staged prerequisite: the export census and
load proof as *artifacts* (this plan has read commit messages,
not the artifacts). Needs: nothing. Stop: any count that
disagrees with the union table.

**U2 — Gaze as skeletal articulation (the lead item).** Purpose:
eye roll and gaze become rotation tracks on the eye joints;
blink and lid shape stay morph-driven. Stages that change:
*authoring* (gaze is a joint channel with a roll angle, not a
texture offset or mask); *freeze-to-rig* (the freeze step writes
eye joint rotation tracks, and the lid follows the roll through
the coupling table — aperture 0.85 → 0.52 over roll 0 → 1 in
`PARITY.md` — as a **derived** morph track, so the coupling is
one table, not two hand-keyed curves); *evaluator* (eye joints
are evaluated with the rest of the pose by the motion-clip
evaluator; the renderer adds nothing). What the beat evaluator
measures differently: roll timing is read from joint angle
(exact, in the record) **and** from the rendered frame (U3) —
the two must agree, which the texture route could never offer.
Gates, on one factory character and one cast character: both
eyes ganged within the `PARITY.md` bound (0.05); rise 10–90 %,
hold and return inside the L1 tolerances (±0.3 s on onset and
recovery) against the bar envelope (1.9 s / 6.4 s / 2.0 s);
recovery lands on the afterglow aperture, not baseline; twin
evaluations byte-identical. Needs: U1.

**U3 — Eye channels measured on the final artifact.** Purpose:
iris fraction, per-eye aperture and roll timing measured on the
rendered video, gated against the L1 tolerances with the same
curves the bar was measured with. In: finding F-1 of `PARITY.md`
(an estate eye assembly reached 0.103 visible-iris fraction
against the 0.20–0.35 band; plate proportions, not effort, were
the limit; the characterized fix was lid re-anchor plus iris
disc ×1.45, reaching 0.149 on paper). Out: a per-frame eye
record for our output. Gates: at hold, visible-iris fraction
inside 0.20–0.35 and sclera field 0.63–0.73; aperture nodes
within ±0.05; the frame-measured roll onset within one frame of
the joint-angle onset. **Instrument gap, named:** the
motion-study instrument (fathom S1–S14) has no eye-state stage —
its stages are census, cuts, loop period, flow, layers, timing
chart, spring fit, audio timing. A *region-channel stage*
(tracked face region → iris fraction, aperture; the same stage
serves mouth aperture and blush chroma) is a build item to
propose to the fathom plan as S15; until it exists the eye
numbers come from the parity workspace's existing tooling and
manual grid reads, and are labelled so. Needs: U2; renderer M2
for a textured face.

**U4 — Is eye fidelity the differentiator? (verification of the
Owner's hypothesis; widened to all channels by D-1285).**
Purpose: measure the channels across the bar library and across
sub-bar material and report which channels' fidelity separates
them. This is a claim to confirm **or refute**. Design: per clip,
per channel, envelope error against that family's own reference
envelope; then rank channels by separation between the bar set
and a stated sub-bar set (the library's quarantine folder is one
candidate comparison set; using it for measurement only is
consistent with its status, but that choice is the gate's to
ratify). Out: a table, channels by separation, with clip counts
and the cases where a channel could not be measured. Gates: every
cell is a number with its clip count or the word *unmeasured*;
the result is reported whichever way it falls. The run itself is
NTRanch-lane analysis material and lives in the sibling document
(module HV1). Needs: fathom S13 and the region-channel stage.
**Consequence:** U2/U3 lead *now* on the Owner's stated goal; if
U4 refutes it, the order of C2's rows follows the measurement.

**U5 — Finger chains in authoring and in contact.** Purpose: use
the fully weighted finger joints. *Authoring:* hand poses become
a small named library (rest fan, grip, splay, point, per-finger
curl) stored as joint tracks; retargeting between factory and
cast hands is by joint name over the union table. *Contact:* the
two-body contact annotations (NTRanch-lane R2) gain
finger-level geometry — the evaluator samples, per distal
phalanx, the distance from the fingertip landmark and from the
pad midpoint to the partner's collision proxy, per frame.
Gates: contact persistence — a contact declared held stays
within a stated distance band on every frame of its interval,
with **zero** frames of penetration beyond the proxy tolerance
and zero frames of visible gap; per-finger curl reaches its
authored angle within tolerance; a hand pose applied to two
different characters lands every fingertip within a stated
distance of its target. Tolerances are proposals for the gate.
Needs: U1; renderer M2 scene system for two bodies.

**U6 — Other union-only articulation.** Purpose: whatever else
the union table's Stage 1 weight evidence surfaces gets the same
treatment — which stage uses it, what is measured, what gate
proves it. Entry: **blocked on reading the union table**; this
plan will not guess the list. Known from the commit record only:
toe and head-top ends are landmarks, not articulation.

**U7 — Factory eye and hand geometry: recommendation of record
(answers the union-fixes inquiry).** The fix landed before this
answer (D-1290, D-1293), so this is a review against the landed
approach, not a gate on it. **I concur with the
measured-evidence approach; nothing below contradicts it.**

- *Eyeball construction.* A separate sphere per eye, rigid on
  the eye joint, in a socket — as landed (396 vertices, weight
  1.000, radius 17.2 mm asserted in the factory test, socket
  funnel at ball + 0.7 mm). The alternative, a morph- or
  mask-driven painted eye on the head surface, cannot roll
  rigidly and was the cause of the 0.7985 maximum weight; it is
  rightly dropped.
- *Painted look.* The landed route is a ball-local paint chart
  at flat-face proportions. This is the right first form, with
  one named risk: **finding F-1 repeats on a sphere.** A flat
  painted iris wrapped on a ball foreshortens as it rolls, and
  the flat-face proportion is the one that measured 0.103. So
  the iris disc's size on the chart must be set from the *rolled*
  measurement (U3's band), not from the neutral face — expect the
  ×1.45 lineage to apply. Residual gate: neutral-pose face render
  matches the pre-fix painted face within a stated image
  tolerance (the look survived), **and** U3's hold-band gate
  passes (the look works where it matters).
- *Pivot.* Joint at the sphere centre — as landed. Gate: under a
  pure joint rotation every eyeball vertex keeps its distance to
  the joint (rigid), the silhouette of the ball in the socket
  does not change, and no head vertex moves (the landed tests
  assert the weights; a posed-frame version of the same check
  belongs in U1's export census).
- *Lids.* Not part of the geometry fix and still the open half:
  lids stay morph-driven and must follow the roll (U2's derived
  coupling). A socket funnel with a rigid ball and a lid that
  does not track it will show sclera gaps at high roll — check
  this at the hold frame, both eyes.
- *Fingers.* D-643's adopted construction is the route, and the
  landed hands read as that method (palm loft, pre-formed
  webbing, 12-segment fingers, one weight scheme taken from a
  cast character). Weight scheme per phalanx: each phalanx owns
  its mid-segment outright (weight 1.000), with a two-joint
  blend only across the ring of vertices at each knuckle; the
  landed test asserts each distal joint owns at least one vertex
  outright, which is weaker — tighten it to *a stated fraction of
  the segment*. Composition with the parametric build: finger
  length and thickness must be functions of the same body
  parameters as the palm, so a parameter sweep cannot open the
  bridge loops — gate: sweep the hand-affecting parameters to
  both extremes, assert the mesh stays closed and no weight
  falls on a landmark.
- *Sequencing.* Geometry belonged with the adoption, as done:
  U2, U3 and U5 are meaningless on a mitten hand and a painted
  eye. Downstream dependants: U2/U3 on the eyeballs; U5 and the
  two-body contact test on the fingers; C2 rows 1 and 5.
- *Not verified by this lane:* nothing was built or run; the
  claims about the landed fix are from its commit message and its
  test file's assertions.

### Family C — performance channels (D-1285, D-1286, D-1287)

**C1 — Channel record schema.** Purpose: the seven channels of
§2.7 as one versioned, content-addressed record with canonical
serialization, beside the action contract (X4). Fields per
channel: curve samples on the fixed clock, units, source label
(*bar-measured* with the motion-record hash, or
*estate-authored*), and the control it drives. Gates: freeze
hash stable twice; a channel with no source label does not
construct; a record round-trips byte-identically. Needs: G1.

**C2 — The parity treatment, per channel.** One row per channel,
each a session: (a) the bar curve — what the library's clips
actually do, from motion records; (b) the authoring control;
(c) the freeze form; (d) the final-artifact measurement and its
gate. State today: channel 1 has (a) and tolerances
(`PARITY.md`); channels 2 to 7 have **no bar curve** — (a) is
blocked on the instrument and its region-channel stage; channel
6's beat vocabulary exists in the grammar atlas. Gates: a
channel is *planned* only when all four parts are written; a
channel with no measurement gate is listed unverified in §5.

**C3 — Threshold staging.** Purpose: the build as beats.
Thresholds are named beats carrying a channel bundle — which
channels move, how fast, in what order; the peak is one beat in
which all channels hit their peak targets inside a stated
window; decay is a curve per channel to an *afterglow* value,
not to baseline (the bar's recovery to aperture ≈ 0.80 is the
precedent). The estate's sheet vocabulary (BUILD → BUILD II →
PEAK → AFTERGLOW) is the starting ladder. Gates: every
threshold names its bundle; simultaneity at the peak measured
as the spread of per-channel peak times (tolerance a proposal);
order of channel onsets measured against the authored order.
Needs: C1.

**C4 — Progressive mode (D-1286).** An authoring option per
scene; the default stays C3's single build. Named parameters,
all in the frozen record: per-cycle threshold drift, per-channel
baseline ratchet (the afterglow of peak N is the floor of build
N+1), peak growth factor, recovery fraction between peaks, and
the held channel values of the terminal regime (held, not
spiked). Each parameter is **bar-measured where the library has
multi-peak scenes, otherwise labelled estate-authored** —
whether the library has any is not known to this plan (the
flagship envelope reads sparse → train → collapse → climax
cluster → decay, one scene); finding out is part of U4's run.
Gates: with the mode off, C3's output is unchanged bit for bit;
with it on, successive baselines are non-decreasing and
successive peak amplitudes non-decreasing, by measurement on the
rendered artifact; the terminal regime holds its values within
tolerance for its whole interval. First consumer and reference
case: NTRanch-lane module PG1. Needs: C3.

**C5 — Signatures as data (D-1287).** Purpose: `reaction = base
× profile × stimulus class` as a function over C1 records. A
signature is a set of named modifiers per channel — gain, onset
shift, envelope shape, gating by named events, step responses to
named cues, suppression with release — in the freeze format. A
stimulus class is an enumerated input with its own modifier row.
Derivation rule for a cell with no worked example: the
character's modifiers apply first, then the stimulus class's,
and any cell so derived is marked *derived* until reviewed.
Composition with C4: a signature may set the progressive
parameters (ratchet, or waves instead of a ratchet) and nothing
else of C4. Gates: every modifier row cites its canon source;
the function is pure — same three inputs, same record hash.
Tables: NTRanch-lane modules K1 to K3. Needs: C1, C3.

**C6 — Signature separation gate.** The same stimulus applied to
two characters must give measurably different channel curves.
Measure: per channel, a distance between the two frozen curves
and between the two *rendered* curves; a pair below the floor on
every channel is a defect in the signature data, fixed there.
Gates: the full pair matrix for the characters sharing a
stimulus class; the floor is a proposal for the gate; a planted
pair of identical signatures must fail (positive control).
Needs: C5; U3-class measurement for the rendered half.

**C7 — Voice as channel 7.** Purpose: voice curves are authored
channel data in the same record and leave lumen as a cue table
for the sound server (X-family seam; plans TR-2, NE-1). The
standing audio rules are unchanged: per-character voice locks
govern any synthesis; nothing here plays audio; cues never cross
projects detached from their record (D-1265). Gates: cue-to-frame
error at most one frame at 60 Hz, measured from files; a cue
without a voice lock does not construct. Waiting on: the voice
route ruling.

**C8 — Controls that do not exist yet.** A census, then one
build item each: tremor (a descriptor — amplitude, band — that
the evaluator turns into deterministic joint offsets from a
seeded, fixed-step generator; never wall-clock noise); event
tracks on channel 4 (NTRanch-lane CH1); blush as a material
scalar reaching the renderer; pelvic and postural response as
named joint groups. Gates: each control has an authoring input,
a freeze form and a twin-run byte-identical evaluation before
any channel that needs it is called planned. Staged
prerequisite for C2 rows 4 and 5.

### Family V — one new video per title (D-1273, D-1274; order D-1276)

**The package.** One proof-length video per title, from that
title's own art, in the estate's style, at the `PARITY.md` bar,
by the deterministic lumen + torogao route. Diffusion
image-to-video is reference-class only and carries none of it.
Order as ruled: **Strobe, then MoonDeep, then Hands-On.** All
three titles are NTRanch-lane: art sources, the proposed scene
and the per-title gaps are in the sibling document (VS1 to VS3).
A fourth entry there, VS4, plans the Prima scenes ordered
2026-11-10; it uses the same route, stages (V0) and gate.
The lane plans; it does not build these and does not rule on art.

**V0 — Shared stages the three need (build items, in order).**
(1) the renderer's M2 scene system — textured cast, more than
one body, camera, background; (2) the channel record and
staging (C1, C3) so the scene is authored once; (3) U2 for the
eyes; (4) a 60 fps video export gate — every frame distinct,
frame step 16.7 ms, twin exports byte-identical (the estate's
shipped loops run at 10–14.3 fps; `PARITY.md` ranks that gap);
(5) the verdict-pack assembler (plan TG-4); (6) the region
channel measurement (U3) so the pack has numbers.

**V1 — Strobe (first).** Staged prerequisite stated plainly: the
ten keepers exist as built, cured and textured 3D characters,
but **none has been through the renderer's cast intake** — the
M2 gate plan takes one of them first for exactly that reason.
So V1 starts after that intake passes. Needs: V0 (1)–(4).

**V2 — MoonDeep (second).** Staged prerequisite: its art is 2D
plates registered as candidates, not rigs. Two honest routes,
costs differ: (a) the 2D-rig route — plates → layered puppet →
lumen's 2D evaluator → frames; cheaper, but it is **not** the
route the bar was measured on and its two-body depth is
unproven; (b) the sprite-to-3D factory route — plates as
identity reference → factory character on the union skeleton →
renderer; dearer, and "identity held" then needs its own gate
(F-family). Recommendation: (b) for the bar claim, with (a) as
the fallback only if identity cannot be held. Needs: F-family
identity gate; V0.

**V3 — Hands-On (third).** Staged prerequisite: its identity is
a terminal interface and a cast-of-record document whose every
verdict reads *pending — Owner play*; this plan found **no
finished character art of record** for it. Until there is, V3
is a prerequisite, not a scene. Needs: an art source of record.

**Gate, all three.** A verdict pack against `PARITY.md`:
expected-versus-seen per criterion, an honest FAIL exemplar
beside each item, the measured channel table, the replay hash.
The Owner's eye is the verdict; the plan never declares it.

### Family I — engine intake (D-1271)

**I1 — Import direction, per engine.** Purpose: the mirror of
the export profiles. Per engine: what fathom reads today (Unity
bundles and serialized files, Ren'Py archives, RPG Maker
archives and data, Unreal pak / uasset, Godot pck inspection),
what lumen must convert it to (glTF canonical: mesh, skeleton
mapped to the union table, clips, materials), and what round
trip is tested. Gates: per engine, one estate-authored fixture
exported to the profile and imported back with an equal census
(joints, clips, frame counts) — a real-engine round trip where
the estate has that engine installed, otherwise marked
unproven. Lane: an import of third-party material stays
analysis-only under the standing clean-room law; this module's
fixtures are estate-authored. Needs: plans FA-7, LU-6.

**Module count: 64 named ids planned here** (S 2 · X 8 · F 7 ·
M 8 · A 6 · L 5 · H 3 · G 5 · U 7 · C 8 · V 4 · I 1); nine more
(R1–R7, A4, A8) moved earlier and thirteen new ones (CH, PG, K,
DJ, HV, VS) are planned in the NTRanch-lane document. S2 and X6 each stand for
several sessions.

---

## 4. Pick-up order

**Unblocked today:** S1, S2, F1, F2, F5, X2 (against the six cast
GLBs), M3, A1, A5, G1, G2, G4, H2 (the evidence half).

**Waiting on the renderer's M2 build:** X1 for a *textured*
character (an untextured one can be attempted with
today's cast loader, which also needs a clip and skeleton def), F4,
F7. **Waiting on the instrument (fathom S-family):** all of
family L, and every "bar comparison" in §2.4.

**Waiting on the fathom programme:** X3 (fathom C1, C4), M1,
L1 (fathom S13).

**Waiting on a ruling:** A2 (engine route), H1 and H3 (which
surface, which token), M4's tool registration if it counts as new
surface, X6's unconfigured seats, and anything S1 finds against
the D-1243 lane.

**Waiting on nothing but a session:** M7 step (a), the duty
census — text work. Steps (b) and (c) wait on a disk
confirmation and on the D-1243 lane not being disturbed.

**Added by D-1295 (planning only — nothing here is a build
commission):** *unblocked as text or measurement design:* U1
(restating X2 and F1 against the union table), U7's two residual
gates, C1's schema, C5's modifier vocabulary. *Waiting on the
instrument and a region-channel stage:* U3, U4, C2 (a), C6's
rendered half, M8's calibration. *Waiting on the renderer's M2:*
U2 on a textured face, U5's contact half, all of family V.
*Waiting on a ruling:* C7 (voice route) and V3 (an art source
of record).

**First three, and why:**

1. **X1 — factory output through the renderer's gates.** It is
   the cheapest real test of the whole premise, it needs nothing
   new, and whatever fails is the true backlog.
2. **F1 — rig parity audit.** X1's failures will mostly be rig
   and target-name mismatches; F1 turns them into a diff instead
   of a debugging session.
3. **S1 — one table of surfaces.** Until it exists, every lumen
   capability claim has to be asked "on which lumen?", and the
   TUI and oracle hats cannot be re-proved from a single tree.

---

## 5. Contradictions and questions for the gate

- **D-1243 lane premises** (deployed 2.0.0 rename build; newest
  public release 1.0.0; surfaces being reconciled): **no
  contradiction found** in what was read — [D] reports 2.0.0,
  `server.json` in [C] names 1.0.0. The published release itself
  was not examined.
- **Voice engines.** The commission names Kokoro and Dia-1.6B;
  the fleet voice server's only TTS lane is `qwen_tts`,
  unconfigured, with zero voice identities. Which is the route of
  record? (A2 waits on this.)
- **Named servers not connected**: rose and the device-sync
  server remain open. *Answered (D-1268, D-1269):* atelier is
  folded into lumen — no seat; seahawk exists (D-171) and is not
  deployed on this machine.
- **eigenstyle's seat.** It is a writing-style profile; the
  commission lists it under voice. Is its seat script register
  only?
- **Lane — resolved by D-1257.** The actions / reactions / effects
  family and two audio modules have moved to the NTRanch-lane
  document; this plan keeps pointers and the seam.
- **Stages with no gate shape** (§2.4): ~~cel has none at all~~
  cel's gate shape landed 2026-12-24 (the §9 value census; see
  §2.4); the sprite, GIF, composite and audio rows have shapes
  on paper and no emitter to run them on. All are reported
  unverified.
- **The union table** was not found on this machine; counts here
  are from commit messages. Where is it?
- **Sub-bar comparison set for U4.** Which material is the
  "sub-bar" the bar is separated from?
- **Face-state bands.** The per-state record the eye work is
  gated against was not located; the per-state table in the
  sibling document is drafted from the two states the addendum
  describes and is otherwise staged.
- **Ardor** (§2.5): every claim is from tool names. Should a
  probe session on a scratch project come before X7?
