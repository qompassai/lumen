# Engine-era lumen — reference annex

Moved verbatim from SKILL.md (2026-12-24, maintenance-suite SKILL_TOO_LONG cure). The section below is the original text, unedited.
## Engine-era lumen (added 2026-12-01, skill-card audit U4)

The Nov-3 pipes above are the content layer. Lumen is also an
engine, and the engine era is now the larger surface. **Lumen's
version of record is 0.4.0** — the installed binary's live
probe (2026-12-16; binary sha256 `80613b68…`, unchanged since;
`--version` re-read as 0.4.0 on 2026-12-19). ~~The 0.2.0
"dev register" figure this section previously carried~~ is
struck 2026-12-19 (rule 13): it contradicted the sibling
drive-lumen skill and the live binary. The installed
`/opt/lumen/specs/server.json` still splits internally
(top-level 0.4.0 / package entry 0.3.0); the repo cured that
at lumen main `29b0174` — the /opt reinstall that closes it
has not run. Serve state, 2026-12-19: a fresh stdio probe of
the installed binary was refused at startup by the live
config (`ProfileRootInvalid` — the profile roots in
primo `~/.config/lumen/lumen.toml` were migrated 2026-12-16
from `~/.local/share/atelier/…` to `~/.local/share/lumen/…`,
a tree that does not exist); the binary itself starts and
answers under a clean config. Tool counts below therefore
rest on the 2026-12-16 probe of record, not a fresh probe.

### Lumen is torogao's sibling — and independent of it

- **Sibling (Owner ruling, 2026-11-29):** lumen is the
  estate's game engine, torogao's sibling — the shared
  animation core (deterministic evaluator semantics,
  motion-clip/2 freeze format, rig/constraint model, facestate)
  is carried into lumen as mechanism under Bloch law;
  torogao's NSFW-pure content, assets, and worked examples
  never cross. The lane wall in "Lane law" above is this
  ruling's intake face and is unchanged.
- **Independence (Owner ruling, 2026-12-01):** lumen and
  torogao must each be usable independently of the other —
  both are published as free desktop/phone apps. Shared
  mechanisms therefore land as **self-contained shared-core
  crates that each app bundles and consumes on its own;
  neither engine may become a runtime dependency of the
  other.** A design that makes lumen call torogao at runtime
  (or the reverse) violates the ruling, however convenient.

### `engine-session/1` — freeze / replay (29 tools)

Lumen's in-process `engine_*` tools (host
`lumen_engine::eval::EngineSession`) log every call against
its session as it executes. Two tools, added 2026-12-01,
took the registered surface **27 → 29 tools**:

- **`engine_session_freeze`** `{session_id, path}` — freezes
  the session log to a project-relative `.json` record in
  format **`engine-session/1`**: session id, rig path +
  document SHA-256, the rig document and every loaded clip
  document embedded (each with canonical SHA-256 and freeze
  hashes), the ordered `calls[]` (gapless `seq` from 1, full
  args, outcome evidence — frame, pose hash, delivery
  provenance receipts), `final_state` (frame, pose hash,
  canonical pose body), the named determinism `residue[]`,
  and `record_sha256` over the canonical record. Freezing
  neither closes nor alters the session.
- **`engine_session_replay`** `{path}` — read-only, opens no
  live session. Verifies in order: format tag → record hash
  → embedded document hashes → rig parse → per-call
  re-application with outcome comparison → residue equality
  → final state. Divergence is a typed refusal
  (`LMN-REPLAY-DIVERGED`, `LMN-RECORD-HASH`, …), never a
  partial success.
- **Residue, named per record:** exactly one call class is
  non-replayable — `engine_deliver_asset`, whose canon-gate
  verdict and `engine/deliveries.jsonl` ledger append are
  external state. It is provenance-logged, not replayed
  (counted in `calls_skipped`); everything else replays
  deterministically — evaluation is a pure function of
  (rig, clips in load order, frame).
- Freeze and replay are themselves not logged
  (self-reference exclusion). Bounds are typed refusals:
  100 000 calls, 128 clip documents, 64 MiB record size.
- Record of record:
  `~/workspace/dual-usability-rewrites-20261201/SESSION-RECORDS-RECORD.md`
  (landed lumen main `9755650`; gates incl. tamper and
  removed-call controls TRIPPED both directions).

### The G-1 bridge — GLB → `lumen-rig/1` (`gltf_rig`)

The engine session opens **only** a `lumen-rig/1` JSON
document (`engine_session_open` refuses a GLB by name,
`LMN-PATH`). A factory GLB enters through the bridge:
**`gltf_rig <file.glb> [out.json]`** (lumen-factory bin,
beside `gltf_ingest`; exit 0/1/2 as there). The lowering
follows the Owner's G-1 rulings (2026-12-01, adopting the
F20 proposal in
`~/workspace/skill-card-audit-20261201/buildout/F20.md`):
nodes are the **skin joints only**, rest transforms
re-expressed relative to the nearest joint ancestor;
per-mesh morph target names flatten to unique rig ids
(collisions qualified `<mesh>#<name>`, empties synthesised,
ids capped at 64 B); **`Fac_`-prefixed morphs are declared
face channels**; **one parameter is synthesised per
morph** (id = morph id, default `[0, 0]`, bound to the
morph) — drive bridged morphs through parameter channels
in clips, since the parameter apply pass overrides
face-composed morph weights in the pose (the composed
values still land in `engine_face_state`); a GLB over the
**64-morph ceiling is refused whole**, naming cap and
count; the rig's name is the GLB's **file stem**.
Admission of record: the X2a hop-4 re-run on the Cordelia
GLB (54 joints / 36 morphs) — open → clip → step → pose /
face → freeze → replay `matches_record: true`, with the
GLB-refusal and record-tamper controls tripped.

### `generation-record/1` — provenance on every generation

Every generated artefact's output record carries one uniform
`provenance` block in format **`generation-record/1`**,
written by the broker/service that ran the generation —
never by the caller: seat, models (id, role, version,
sha256 — the hash is the identity of record), workflow
(id + sha256), resolved seed, the full effective parameter
set, a reproducibility class with its named residue
(`byte_exact` reserved / `same_seat` / `external_engine` /
`unclassified`), lane stamps, and the artefacts' hashes and
byte counts. Lumen's seat stamps the block into every
generation manifest (txt2-img and img2-img share the one
manifest path); `verify_manifest` re-checks a manifest's
provenance against the admitted checkpoint hash, template
hash, resolved seed, and output bytes on disk, refusing by
field name. Lumen's ComfyUI backend class is
`external_engine` — byte equality of a re-run is bounded to
the same engine build and device, and the residue says so
on the artefact. Record of record:
`~/workspace/dual-usability-rewrites-20261201/GEN-REPRO-RECORD.md`.

### CLI / MCP parity faces

One shared face function per operation serves both the MCP
tool method and the CLI subcommand — same library calls,
same request structs, same rendered result string; the CLI
prints the same string and maps `Err` to exit 1 (argument-
syntax failures are usage errors, exit 2). CLI faces:
`lumen canon resolve|gate|generate|convert`,
`lumen ingest clip`, `lumen gen status|models|txt2-img|img2-img`,
`lumen discover`. **Single-face ruling:** there are **12**
`engine_*` tools, and they split by state, not by blanket.
The **11 stateful verbs** (`engine_session_open`,
`engine_session_close`, `engine_session_status`,
`engine_session_freeze`, `engine_clip_load`, `engine_seek`,
`engine_step`, `engine_pose`, `engine_face_state`,
`engine_capture`, `engine_deliver_asset`) stay MCP-only by
design — a session id names state inside one server
process and a fresh-process CLI cannot honour the
open → step → capture conversation; parity for that domain
lives in the shared `lumen-engine` evaluator core, which
code callers drive directly. **`engine_session_replay` is
the stateless exception:** it takes only `{path}`, is
read-only, and opens no live session, so the session-state
rationale does not cover it — a CLI face for it has
since landed under this build-out (lane F7):
`lumen engine replay <path>`, on branch
`pax/buildout-f7-parity-20261201` @ `7359318`,
pending merge to main — still pending when re-checked
2026-12-19 (`merge-base --is-ancestor` against current main
fails; 18 days unmerged, no landing record). Record
of record:
`~/workspace/dual-usability-rewrites-20261201/LUMEN-PARITY-RECORD.md`
(parity suite 8/8, incl. four adversarial identical-refusal
cases).

### Lumen's own faces — and the torogao toolbench is not one

Lumen's surfaces are its own, and are censused as such
(D2, `~/workspace/skill-card-audit-20261201/buildout/D2.md`
§1): the **MCP registry** (29 tools at the D2 census;
**32 tools** on the /opt binary — the count of record is
the 2026-12-16 live probe, with the installed agent card's
32 tool names agreeing; the binary is unchanged since
(sha256 `80613b68…`) but a fresh probe on 2026-12-19 was
blocked by the live config's missing profile roots — see
the engine-era note above), the
**CLI faces** in the same binary (the pipeline commands
plus the parity faces above), the **A2A registry** (next
section), and the standalone crate binaries (garment
surface, below). Do not describe lumen through torogao's
surfaces: torogao has its own hand surface — the Slint
**toolbench** crate (`crates/torogao-toolbench`), a generic
form renderer over torogao's registry — and it is **not**
a lumen dependency, a lumen surface, or evidence about
lumen's registry shape. The two engines' benches are
separate artefacts under the independence ruling above.
Record of record for the torogao side only:
`~/workspace/dual-usability-rewrites-20261201/TOROGAO-TOOLBENCH-RECORD.md`.

### The A2A face — 58 skills, loopback, off by default

Lumen carries a third face the MCP/CLI parity story does
not cover: the **A2A registry** in `src/a2a/registry.rs` —
**58 skills**, served over loopback HTTP, **off unless
`LUMEN_A2A_PORT` is set**.

- **Dual-registered with MCP (7):** `sprite_info`,
  `validate_atlas`, `style_apply`, `style_list`,
  `vrm_grade`, `vrm_inspect`, `bevy_discover`.
- **A2A-only beside those:** `bevy_call` and `bevy_status`.
- **Not carried on A2A:** the `canon_*` domain, the
  `lumen_*` generation domain, the `engine_*` domain, and
  ingest — none of them has an A2A skill.
- The remaining **~49 skills are sprite-op verbs**
  (`new_sprite`, `crop`, `draw_*`, `dream_*`, `export_*`, …)
  with **no MCP counterpart** — the sprite pipeline's
  CLI-only commands (`split`, `pack`, `clean`, `watch`,
  `upscale`, `split-tags`, `policy`) are their nearest
  relatives, not faces of the same verbs.

### The garment surface — standalone binaries, no MCP face

Landed on lumen main `f549790` (2026-12-01); none of it is
a subcommand of the `lumen` binary and none has an MCP face.

- **`lumen-garment-build`** (crate
  `crates/lumen-garment-build`, standalone binary,
  CLI-only): the G-W1 clothing foundry builder, lumen side.
  Four subcommands — **`draft | build | verify | hash`** —
  over `--resolved / --resolved-freeze / --body /
  --body-glb / --anchors [--anchors-freeze] / --out |
  --out-dir / --station-bar (default 0.040) / --candidates`.
  `draft` emits a `garment-draft/1` document; `build` emits
  the garment GLB + draft + `garment-fit-report/1`;
  `verify` checks a built GLB against its fit report;
  `hash` freezes a JSON document. It is pinned to the
  torogao-side `garment-build` CLI (same four verbs) by the
  **T-G6 byte-agreement gate, PASS of record** — a
  source-level counterpart under the independence ruling,
  not a runtime dependency.
- **`lumen-garment` catalogue** (crate
  `crates/lumen-garment`): parametric garment and hair
  templates (`garment-template/1`, `hair-template/1`) with
  catalogue verbs **list / get / validate / freeze-census /
  resolve**, driven by the crate's `garment-cat` CLI
  (`garment-cat <catalogue-dir> list|get <id>|validate|census|resolve <id> <body.json> [assignment.json]`,
  plus `hash <document.json>`).
- **`lumen-factory` bins** (crate `crates/lumen-factory`,
  its own workspace): the crate's headline contract is a
  **code-first character factory** — one identity record +
  `lumen.factory-params` v1 parameter record emitted
  deterministically as 2D and 3D (canonical skeleton,
  procedural base mesh, skin weights, blendshape
  composition, byte-identical GLB), per the Phase 1 census
  of record (hatch
  `~/workspace/character-builder-torogao-lumen-20261219/PHASE1-CENSUS.md`
  §1). The bins **`gltf_ingest`, `gltf_rig`, `pmx_census`,
  `pmx_convert`** are its attached conversion tooling;
  `gltf_rig` is the G-1 bridge (below). The installed
  factory binary is `/opt/lumen/tools/lumen-factory`
  (sha256 `c4986360…`, verified 2026-12-19).
  This is **not** the D-654 parametric character builder
  (`build_character.py`); the two factories share only the
  word. The D-654 builder's invocation lives in
  `game-nsfw-character-build-fleet-parametric` and
  `ai-mcp-mcp-skill-over-mcp-async-drive-lumen-sprite-to-3d`.

### Bundled canon-core parity (added 2026-12-02, parity-update lane)

Lumen bundles `canon-core` as a workspace member + root
dev-dependency at `crates/canon-core/` — the mechanism is shared,
the canon **data** never is: the bundled registry
(`canon/demo-canon.json`, sha256 `1eb12e7f…`) carries exactly one
synthetic fixture entry, and that hash must not move in a parity
update. Current pin (strengthened statistic — palette presence +
histogram distance beside coverage): tree hash `e64fa2bd…`,
superseding `d83a5c1a…` (kept visible as superseded in
`canon/README.md`). The parity gate is `tests/canon_parity.rs`
(7 tests: pin, fixture hash, strengthened witness terms through
the bundled copy). A parity update touches exactly the vendored
`PARITY.md` / `src/lib.rs` / `src/main.rs`, the gate, and
`canon/README.md`; verify from a pristine export of the landed
main (tree hash, `--locked` suite, CLI battery through the
bundled copy — amend without `--ruling` refuses, exit 3).
Record of record:
`~/workspace/canon-lock-fleet-20261202/PARITY-UPDATE-RECORD.md`
(lumen landing `3abdc363`; suite at that head 1170/0/8 — re-measure
before citing, main has since advanced). Meister carries the same
bundled copy under the same pin — see `ai-mcp-mcp-skill-async-develop-meister`.
