# Lumen surface map — MCP / CLI / A2A

One record mapping every verb across lumen's three faces, with the
reason for any single-face or dual-face posture. This map is the
ruling of record for the asymmetries it names (build-out item T4,
from drift-audit D2 §3 D4 / §4 T4, 2026-12-01): a posture stated
here is a ruled posture, not an accident of history.

**Base ref:** this map was first landed at `f5497903` (origin/main,
2026-12-01) and regenerated at the F8 landing, after F7 landed. The tables between the GENERATED markers below are
produced mechanically by `scripts/surface_map.py` from the three
registries — the MCP `#[tool]` functions and the clap enums in
`src/main.rs`, and the `SKILLS` registry in
`src/a2a/registry.rs` — plus the standalone CLI binaries
(`lumen-garment-build` subcommands in its crate's `main.rs`, and
the `lumen-factory` bins in `crates/lumen-factory/src/bin/`).
Do not hand-edit the generated tables; regenerate:

```
python3 scripts/surface_map.py --write
```

The census test `tests/surface_map.rs` re-derives the same tables
from the live registries and fails when a registry changes
without the map changing. A new verb also needs a posture
classification, in the generator and the test together, or the
census fails by construction.

**F7 faces landed:** the four CLI faces commissioned under
the 2026-12-01 build-out (lane F7) -- `engine_session_replay`
(T2), `sprite_info`, `validate_atlas`, and `hf_dataset_upload`
(T3) -- have landed on main. At the F8 landing the census test
failed exactly as designed (the intended tripwire), the tables
were regenerated, and those four rows are reclassified as
dual-face (sprite_info and validate_atlas triple-face with
their A2A registration).

## The three faces

- **MCP** — the stdio MCP server (default invocation, no
  subcommand): 32 tools. The surface MCP clients reach.
- **CLI** — the same `lumen` binary's clap subcommands: the
  pre-parity pipeline commands plus the rewrite-#5 parity faces
  (`canon`, `ingest`, `gen`, `discover`) and the build-out F7
  faces (`engine replay`, `sprite info`, `atlas validate`,
  `hf upload`). Two standalone CLI
  binaries ship in workspace crates and are mapped in the same
  table, labelled with their binary: `lumen-garment-build`
  (4 verbs) and the `lumen-factory` bins (3 verbs).
- **A2A** — the loopback HTTP A2A registry
  (`src/a2a/registry.rs`, off unless `LUMEN_A2A_PORT` is set):
  58 skills. It carries sprite-op verbs with no MCP counterpart,
  dual-registers a small set of MCP verbs, and carries no
  `canon_*`, no generation `lumen_*`, no `engine_*`, and no
  ingest skill.

## Posture summary (prose; the generated table is normative)

- **Ruled dual-face (rewrite #5):** canon (4), ingest (1),
  generation (4), and `bevy_discover` run through one shared face
  function per operation, so MCP and CLI cannot drift. The F7
  faces (`engine replay`, `sprite info`, `atlas validate`,
  `hf upload`) follow the same shared-face discipline, as do
  the run/wave economy declarations (3, M-41 lumen mirror,
  2026-12-07: `run-wave declare-config|declare-wave-table|
  declare-card-offer`).
  `bevy_discover` is additionally A2A-registered (triple-face).
- **Ruled A2A-dual (2026-10-18):** `style_apply`, `style_list`,
  `vrm_grade`, `vrm_inspect` are MCP + A2A, with no CLI face.
  `sprite_info` and `validate_atlas` shared that A2A-dual
  posture at the base ref; their F7 CLI faces have since landed,
  making them triple-face (above).
- **Ruled single-face, stateful:** the 11 stateful `engine_*`
  session verbs are MCP-only — a session id names state inside
  one server process and a CLI invocation is a fresh process per
  command (LUMEN-PARITY-RECORD). `engine_session_replay` is the
  exception that has landed: it is stateless and read-only,
  the ruling's cause does not cover it, and its CLI face
  (`engine replay`) landed under F7.
- **CLI-pipeline legacy:** `policy` (2 leaves), `split`, `pack`,
  `clean`, `watch`, `upscale`, `split-tags` are CLI-only commands
  from before the parity rewrite; their sprite-op cousins live
  on A2A instead. This map rules that asymmetry (T4): no MCP
  face is owed for them.
- **A2A-only:** the remaining A2A skills (sprite ops, pipeline,
  fidelity, dream, export, and Bevy-bridge verbs) have no MCP
  counterpart. This map rules that posture (T4): they are the
  A2A face's own surface, not missing MCP tools.
- **Standalone CLI binaries:** `lumen-garment-build` and the
  `lumen-factory` bins are CLI-only by construction — separate
  binaries in their own crates, with no MCP or A2A face.

## canon_generate representation note

For `canon_generate` ↔ `canon generate` the parity claim is:
field-set identical; representation differs (MCP nested required
params object vs CLI flat optional flags; typed arrays vs
JSON-text/@path). The rendered result and the refusals are
identical (proven by `tests/cli_parity.rs`); the divergence is
serialization-only, and the estate ruling (D2 T5) is
document-don't-rebuild. The same wording stands in the comment
at the `CanonAction` face in `src/main.rs` and in the workspace
parity record (`LUMEN-PARITY-RECORD.md`, in
`~/workspace/dual-usability-rewrites-20261201/` — a workspace
record referenced from `src/main.rs`, not an in-tree file).

`lumen_ingest_clip` ↔ `ingest clip` carries a second, deliberate
representation divergence, documented since the parity record:
the MCP tool takes the four documents as raw JSON text; the CLI
face takes file paths and reads them.

## Generated tables

<!-- BEGIN GENERATED SURFACE TABLES (scripts/surface_map.py; do not hand-edit) -->

Counts: MCP tools 57; CLI leaf faces of the `lumen` binary 42; standalone CLI verbs 9; A2A skills 58; distinct verbs in this map 131.

| Verb | MCP | CLI | A2A | Posture -- reason |
|---|---|---|---|---|
| `add_frame` | -- | -- | yes | A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4) |
| `add_layer` | -- | -- | yes | A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4) |
| `add_tag` | -- | -- | yes | A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4) |
| `atlas` | -- | `atlas` | -- | CLI-pipeline legacy: pre-parity CLI-first command; no MCP face; sprite-op cousins live on A2A -- ruled by this map (T4) |
| `audit_animation` | -- | -- | yes | A2A-only pipeline verb: no MCP counterpart -- ruled by this map (T4) |
| `bevy_call` | -- | -- | yes | A2A-only Bevy-bridge verb: no MCP counterpart -- ruled by this map (T4) |
| `bevy_discover` | yes | `discover` | yes | triple-face: ruled dual-face (rewrite #5, shared face function); also A2A-registered |
| `bevy_status` | -- | -- | yes | A2A-only Bevy-bridge verb: no MCP counterpart -- ruled by this map (T4) |
| `build_fullbody_sheet` | -- | -- | yes | A2A-only pipeline verb: no MCP counterpart -- ruled by this map (T4) |
| `canon_convert` | yes | `canon convert` | -- | ruled dual-face (rewrite #5, shared face function) |
| `canon_gate` | yes | `canon gate` | -- | ruled dual-face (rewrite #5, shared face function) |
| `canon_generate` | yes | `canon generate` | -- | ruled dual-face (rewrite #5, shared face function); field-set identical, representation differs (MCP nested required params object vs CLI flat optional flags; typed arrays vs JSON-text/@path) |
| `canon_resolve` | yes | `canon resolve` | -- | ruled dual-face (rewrite #5, shared face function) |
| `cel_census` | yes | `cel census` | -- | ruled dual-face (rewrite #5, shared face function) |
| `cel_render` | yes | `cel render` | -- | ruled dual-face (rewrite #5, shared face function) |
| `clean` | -- | `clean` | -- | CLI-pipeline legacy: pre-parity CLI-first command; no MCP face; sprite-op cousins live on A2A -- ruled by this map (T4) |
| `color_usage` | -- | -- | yes | A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4) |
| `compare_frames` | -- | -- | yes | A2A-only pipeline verb: no MCP counterpart -- ruled by this map (T4) |
| `contact_sheet` | -- | -- | yes | A2A-only pipeline verb: no MCP counterpart -- ruled by this map (T4) |
| `crop` | -- | -- | yes | A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4) |
| `delete_frame` | -- | -- | yes | A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4) |
| `delete_layer` | -- | -- | yes | A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4) |
| `delete_tag` | -- | -- | yes | A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4) |
| `draw_circle` | -- | -- | yes | A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4) |
| `draw_line` | -- | -- | yes | A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4) |
| `dream_act` | -- | -- | yes | A2A-only dream-automation verb: no MCP counterpart -- ruled by this map (T4) |
| `dream_ambient` | -- | -- | yes | A2A-only dream-automation verb: no MCP counterpart -- ruled by this map (T4) |
| `dream_text` | -- | -- | yes | A2A-only dream-automation verb: no MCP counterpart -- ruled by this map (T4) |
| `dream_transition` | -- | -- | yes | A2A-only dream-automation verb: no MCP counterpart -- ruled by this map (T4) |
| `editor_call` | yes | -- | -- | ruled single-face (stateful command-stack fold-in, 2026-12-25): the Phase 1/2/3 command stacks' state lives inside one server process; the stacks' by-hand faces are their own CLI/TUI/GUI binaries in their crates (LUMEN-PARITY-RECORD) |
| `engine` | -- | `engine` | -- | CLI-pipeline legacy: pre-parity CLI-first command; no MCP face; sprite-op cousins live on A2A -- ruled by this map (T4) |
| `engine_capture` | yes | -- | -- | ruled single-face (stateful): a session id names state inside one server process; a CLI invocation is a fresh process per command (LUMEN-PARITY-RECORD) |
| `engine_clip_load` | yes | -- | -- | ruled single-face (stateful): a session id names state inside one server process; a CLI invocation is a fresh process per command (LUMEN-PARITY-RECORD) |
| `engine_deliver_asset` | yes | -- | -- | ruled single-face (stateful): a session id names state inside one server process; a CLI invocation is a fresh process per command (LUMEN-PARITY-RECORD) |
| `engine_face_state` | yes | -- | -- | ruled single-face (stateful): a session id names state inside one server process; a CLI invocation is a fresh process per command (LUMEN-PARITY-RECORD) |
| `engine_pose` | yes | -- | -- | ruled single-face (stateful): a session id names state inside one server process; a CLI invocation is a fresh process per command (LUMEN-PARITY-RECORD) |
| `engine_seek` | yes | -- | -- | ruled single-face (stateful): a session id names state inside one server process; a CLI invocation is a fresh process per command (LUMEN-PARITY-RECORD) |
| `engine_session_close` | yes | -- | -- | ruled single-face (stateful): a session id names state inside one server process; a CLI invocation is a fresh process per command (LUMEN-PARITY-RECORD) |
| `engine_session_freeze` | yes | -- | -- | ruled single-face (stateful): a session id names state inside one server process; a CLI invocation is a fresh process per command (LUMEN-PARITY-RECORD) |
| `engine_session_open` | yes | -- | -- | ruled single-face (stateful): a session id names state inside one server process; a CLI invocation is a fresh process per command (LUMEN-PARITY-RECORD) |
| `engine_session_replay` | yes | `engine replay` | -- | ruled dual-face (rewrite #5, shared face function) |
| `engine_session_status` | yes | -- | -- | ruled single-face (stateful): a session id names state inside one server process; a CLI invocation is a fresh process per command (LUMEN-PARITY-RECORD) |
| `engine_step` | yes | -- | -- | ruled single-face (stateful): a session id names state inside one server process; a CLI invocation is a fresh process per command (LUMEN-PARITY-RECORD) |
| `export_godot_spriteframes` | yes | `forge spriteframes` | -- | ruled dual-face (rewrite #5, shared face function) |
| `export_sheet` | -- | -- | yes | A2A-only export verb: no MCP counterpart -- ruled by this map (T4) |
| `export_sheet_paperzd` | -- | -- | yes | A2A-only export verb: no MCP counterpart -- ruled by this map (T4) |
| `export_sprite` | -- | -- | yes | A2A-only export verb: no MCP counterpart -- ruled by this map (T4) |
| `export_tag` | -- | -- | yes | A2A-only export verb: no MCP counterpart -- ruled by this map (T4) |
| `fidelity_set` | -- | -- | yes | A2A-only fidelity verb: no MCP counterpart -- ruled by this map (T4) |
| `fill_rect` | -- | -- | yes | A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4) |
| `flip` | -- | -- | yes | A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4) |
| `flood_fill` | -- | -- | yes | A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4) |
| `generate_mature_variant` | -- | -- | yes | A2A-only pipeline verb: no MCP counterpart -- ruled by this map (T4) |
| `gltf_ingest` | -- | `gltf_ingest` | -- | standalone CLI binary in `crates/lumen-factory` (own workspace); no MCP or A2A face -- CLI-only by construction |
| `gltf_rig` | -- | `gltf_rig` | -- | standalone CLI binary in `crates/lumen-factory` (own workspace); no MCP or A2A face -- CLI-only by construction |
| `hf` | -- | `hf` | -- | CLI-pipeline legacy: pre-parity CLI-first command; no MCP face; sprite-op cousins live on A2A -- ruled by this map (T4) |
| `hf_dataset_upload` | yes | `hf upload` | -- | ruled dual-face (rewrite #5, shared face function) |
| `histogram` | -- | -- | yes | A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4) |
| `import_layer` | -- | -- | yes | A2A-only export verb: no MCP counterpart -- ruled by this map (T4) |
| `inspect_layer` | -- | -- | yes | A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4) |
| `inspect_sprite` | -- | -- | yes | A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4) |
| `lumen-garment-build build` | -- | `lumen-garment-build build` | -- | standalone CLI binary `lumen-garment-build` (separate crate); no MCP or A2A face -- CLI-only by construction (G-W1 landing) |
| `lumen-garment-build check` | -- | `lumen-garment-build check` | -- | standalone CLI binary `lumen-garment-build` (separate crate); no MCP or A2A face -- CLI-only by construction (G-W1 landing) |
| `lumen-garment-build draft` | -- | `lumen-garment-build draft` | -- | standalone CLI binary `lumen-garment-build` (separate crate); no MCP or A2A face -- CLI-only by construction (G-W1 landing) |
| `lumen-garment-build hash` | -- | `lumen-garment-build hash` | -- | standalone CLI binary `lumen-garment-build` (separate crate); no MCP or A2A face -- CLI-only by construction (G-W1 landing) |
| `lumen-garment-build verify` | -- | `lumen-garment-build verify` | -- | standalone CLI binary `lumen-garment-build` (separate crate); no MCP or A2A face -- CLI-only by construction (G-W1 landing) |
| `lumen_img2img` | yes | `gen img2-img` | -- | ruled dual-face (rewrite #5, shared face function) |
| `lumen_ingest_clip` | yes | `ingest clip` | -- | ruled dual-face (rewrite #5, shared face function); deliberate representation divergence: MCP takes the four documents as raw JSON text, CLI takes file paths |
| `lumen_models` | yes | `gen models` | -- | ruled dual-face (rewrite #5, shared face function) |
| `lumen_rig_auto_from_layers` | yes | -- | -- | ruled single-face (MCP): the estate-rig/1 surface is a stateless document surface whose by-hand face is the lumen-rig crate API; no CLI face at this ref (VTuber grill item 7, 2026-12-28) |
| `lumen_rig_describe` | yes | -- | -- | ruled single-face (MCP): the estate-rig/1 surface is a stateless document surface whose by-hand face is the lumen-rig crate API; no CLI face at this ref (VTuber grill item 7, 2026-12-28) |
| `lumen_rig_measure_layers` | yes | -- | -- | ruled single-face (MCP): the estate-rig/1 surface is a stateless document surface whose by-hand face is the lumen-rig crate API; no CLI face at this ref (VTuber grill item 7, 2026-12-28) |
| `lumen_rig_probe` | yes | -- | -- | ruled single-face (MCP): the estate-rig/1 surface is a stateless document surface whose by-hand face is the lumen-rig crate API; no CLI face at this ref (VTuber grill item 7, 2026-12-28) |
| `lumen_rig_render_poses` | yes | -- | -- | ruled single-face (MCP): the estate-rig/1 surface is a stateless document surface whose by-hand face is the lumen-rig crate API; no CLI face at this ref (VTuber grill item 7, 2026-12-28) |
| `lumen_rig_validate` | yes | -- | -- | ruled single-face (MCP): the estate-rig/1 surface is a stateless document surface whose by-hand face is the lumen-rig crate API; no CLI face at this ref (VTuber grill item 7, 2026-12-28) |
| `lumen_status` | yes | `gen status` | -- | ruled dual-face (rewrite #5, shared face function) |
| `lumen_txt2img` | yes | `gen txt2-img` | -- | ruled dual-face (rewrite #5, shared face function) |
| `mesh_call` | yes | -- | -- | ruled single-face (stateful command-stack fold-in, 2026-12-25): the Phase 1/2/3 command stacks' state lives inside one server process; the stacks' by-hand faces are their own CLI/TUI/GUI binaries in their crates (LUMEN-PARITY-RECORD) |
| `new_sprite` | -- | -- | yes | A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4) |
| `pack` | -- | `pack` | -- | CLI-pipeline legacy: pre-parity CLI-first command; no MCP face; sprite-op cousins live on A2A -- ruled by this map (T4) |
| `palette_apply` | -- | -- | yes | A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4) |
| `palette_convert` | yes | `forge palette-convert` | -- | ruled dual-face (rewrite #5, shared face function) |
| `palette_extract` | -- | -- | yes | A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4) |
| `palette_lock_to_master` | yes | `forge palette-lock` | -- | ruled dual-face (rewrite #5, shared face function) |
| `palette_presets` | -- | -- | yes | A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4) |
| `palette_ramp` | -- | -- | yes | A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4) |
| `phase1_call` | yes | -- | -- | ruled single-face (stateful command-stack fold-in, 2026-12-25): the Phase 1/2/3 command stacks' state lives inside one server process; the stacks' by-hand faces are their own CLI/TUI/GUI binaries in their crates (LUMEN-PARITY-RECORD) |
| `pmx_census` | -- | `pmx_census` | -- | standalone CLI binary in `crates/lumen-factory` (own workspace); no MCP or A2A face -- CLI-only by construction |
| `pmx_convert` | -- | `pmx_convert` | -- | standalone CLI binary in `crates/lumen-factory` (own workspace); no MCP or A2A face -- CLI-only by construction |
| `policy check` | -- | `policy check` | -- | CLI-pipeline legacy: pre-parity CLI-first command; no MCP face; sprite-op cousins live on A2A -- ruled by this map (T4) |
| `policy replay` | -- | `policy replay` | -- | CLI-pipeline legacy: pre-parity CLI-first command; no MCP face; sprite-op cousins live on A2A -- ruled by this map (T4) |
| `qa_edit_locality` | yes | `forge edit-locality` | -- | ruled dual-face (rewrite #5, shared face function) |
| `qa_sheet_generation` | yes | `forge sheet-qc` | -- | ruled dual-face (rewrite #5, shared face function) |
| `quantize` | -- | -- | yes | A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4) |
| `rename_layer` | -- | -- | yes | A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4) |
| `reorder_layer` | -- | -- | yes | A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4) |
| `resize_canvas` | -- | -- | yes | A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4) |
| `rotate` | -- | -- | yes | A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4) |
| `run_wave_declare_card_offer` | yes | `run-wave declare-card-offer` | -- | ruled dual-face (rewrite #5, shared face function) |
| `run_wave_declare_config` | yes | `run-wave declare-config` | -- | ruled dual-face (rewrite #5, shared face function) |
| `run_wave_declare_wave_table` | yes | `run-wave declare-wave-table` | -- | ruled dual-face (rewrite #5, shared face function) |
| `set_frame_duration` | -- | -- | yes | A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4) |
| `set_frame_mod` | -- | -- | yes | A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4) |
| `set_layer_props` | -- | -- | yes | A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4) |
| `set_pixel` | -- | -- | yes | A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4) |
| `shot_execute` | yes | `shot-execute run` | -- | ruled dual-face (rewrite #5, shared face function) |
| `shot_timing_check` | yes | `shot-timing check` | -- | ruled dual-face (rewrite #5, shared face function) |
| `shot_timing_preset` | yes | `shot-timing preset` | -- | ruled dual-face (rewrite #5, shared face function) |
| `split` | -- | `split` | -- | CLI-pipeline legacy: pre-parity CLI-first command; no MCP face; sprite-op cousins live on A2A -- ruled by this map (T4) |
| `split-tags` | -- | `split-tags` | -- | CLI-pipeline legacy: pre-parity CLI-first command; no MCP face; sprite-op cousins live on A2A -- ruled by this map (T4) |
| `sprite` | -- | `sprite` | -- | CLI-pipeline legacy: pre-parity CLI-first command; no MCP face; sprite-op cousins live on A2A -- ruled by this map (T4) |
| `sprite-motion` | -- | `sprite-motion` | -- | CLI-pipeline legacy: pre-parity CLI-first command; no MCP face; sprite-op cousins live on A2A -- ruled by this map (T4) |
| `sprite_grid_recover` | yes | `forge grid-recover` | -- | ruled dual-face (rewrite #5, shared face function) |
| `sprite_hibit_finish` | yes | `forge hibit-finish` | -- | ruled dual-face (rewrite #5, shared face function) |
| `sprite_info` | yes | `sprite info` | yes | triple-face: ruled dual-face (rewrite #5, shared face function); also A2A-registered |
| `sprite_loop_select` | yes | `forge loop-select` | -- | ruled dual-face (rewrite #5, shared face function) |
| `sprite_matte` | yes | `forge matte` | -- | ruled dual-face (rewrite #5, shared face function) |
| `sprite_motion_run` | yes | `sprite-motion run` | -- | ruled dual-face (rewrite #5, shared face function) |
| `sprite_register_clip` | yes | `forge register-clip` | -- | ruled dual-face (rewrite #5, shared face function) |
| `style_apply` | yes | -- | yes | ruled A2A-dual (2026-10-18 decision); no CLI face |
| `style_list` | yes | -- | yes | ruled A2A-dual (2026-10-18 decision); no CLI face |
| `text_measure` | -- | -- | yes | A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4) |
| `text_rasterize` | -- | -- | yes | A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4) |
| `tween_frames` | -- | -- | yes | A2A-only sprite-op verb: no MCP counterpart -- ruled by this map (T4) |
| `upscale` | -- | `upscale` | -- | CLI-pipeline legacy: pre-parity CLI-first command; no MCP face; sprite-op cousins live on A2A -- ruled by this map (T4) |
| `validate_atlas` | yes | `atlas validate` | yes | triple-face: ruled dual-face (rewrite #5, shared face function); also A2A-registered |
| `validate_scene` | -- | -- | yes | A2A-only pipeline verb: no MCP counterpart -- ruled by this map (T4) |
| `vrm_grade` | yes | -- | yes | ruled A2A-dual (2026-10-18 decision); no CLI face |
| `vrm_inspect` | yes | -- | yes | ruled A2A-dual (2026-10-18 decision); no CLI face |
| `watch` | -- | `watch` | -- | CLI-pipeline legacy: pre-parity CLI-first command; no MCP face; sprite-op cousins live on A2A -- ruled by this map (T4) |
| `web build` | -- | `web build` | -- | CLI-only by construction: the web-bundle packager hook (estate-web-bundle/1) over the in-tree web/kit -- a build step over files, no server state; no MCP or A2A face (G-T10; the kit folded in-tree 2026-12-27) |

<!-- END GENERATED SURFACE TABLES -->
