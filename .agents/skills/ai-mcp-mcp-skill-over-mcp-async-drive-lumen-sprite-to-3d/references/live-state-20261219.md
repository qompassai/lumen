# Live state of record — lumen sprite-to-3d refresh, 2026-12-19

GQ-05 wave-3 refresh. Read firsthand on primo in this act
(via `primo-ssh`, read-only) or on hatch. Defect list of
record: hatch
`~/workspace/fleet-grill-evaluation-20261219/L04-lumen.md`;
factory census of record: hatch
`~/workspace/character-builder-torogao-lumen-20261219/PHASE1-CENSUS.md`.

## Foundry kit (primo ~/.GH/Qompass/lumen)

- Branch `pax/foundry-builder-20261219` @ `0cb3ac8`
  ("foundry: land the parametric character factory kit
  (Phase 2)"), based on main `18b74dd`, NOT in main, pushed
  (`git ls-remote` shows `0cb3ac8…` at the branch ref).
- `tools/foundry/` on the branch: README.md,
  build_character.py, build_template.py,
  deltas/template-female-165.json,
  deltas/template-male-178.json, foundry_build.py, gate.py,
  measure_factory.py, proportion-template-female.json,
  proportion-template-male.json, reference/prima_spec.json,
  template_to_spec.py.
- Kit README: `build_character.py` provenance = the batch-1
  builder of record, sha256 `b50faeb219afea…` (full hash in
  the README), sourced from primo torogao
  `estate-records/torogao-models-20261104/build/`. "The
  batch-2 builder is lost (its seat was cleaned in the
  2026-12-17 consolidation…)". Template gate of record
  stated as 27/27 landmarks, both sexes — NOT re-run in
  this refresh.
- PHASE1-CENSUS §3: batch-2 builder `70d2e685…` — lane seat
  removed at lane close, exact byte stream not found on
  either machine; hatch copy now hashes `250fbef5…`.

## Physics Atelier

- Branch `pax/physics-atelier-lumen-20261219` @ `38602ba`
  ("foundry: R-6 named spring profiles (Physics Atelier,
  lumen)"), stacked directly on `0cb3ac8`, NOT in main,
  pushed (`38602ba…` at the branch ref).
- Diff vs the foundry branch: tools/foundry/derive_springs.py,
  probe_springs.py, spring_profiles.json,
  reference/springs_named_profile_spec.json, README +
  foundry_build.py updates (+481 lines).
- README: `spring_profiles.json` is
  `foundry-spring-profiles/1` — per-part presets (arm /
  thigh / belly / hip) × feel tiers (soft / very_soft /
  standard / firm); specs bind via
  `physics.spring_profile_ref.named_profiles` entries
  `atelier:<preset>/<feel>`; `derive_springs.py` resolves by
  reference, never copies values into the spec.

## Other 2026-12-19 lumen branches (all pushed, none in main)

- `pax/avatar-transfer-adapter-20261219` @ `c712718` —
  crates/lumen-avatar-transfer (Cargo.toml, Cargo.lock,
  README, src/{humanoid,lib,matching,model,transfer}.rs,
  tests/gate.rs).
- `pax/sprite-motion-fold-lumen-20261219` @ `e54faa5` —
  crates/sprite-motion-core + crates/lumen-sprite-motion;
  pushed per live `git ls-remote` (supersedes L04).
- `pax/dfec-lumen-equivalent-20261219` @ `e99cfc9` —
  crates/lumen-facestate DFEC tests + vendor modules;
  commit of record cites battery 23/23, mask oracle
  bit-exact, freeze hash `34c3fe68fdde1529` (not re-run in
  this refresh).

## lumen-factory (main)

`crates/lumen-factory` on main carries src/{identity,params,
base,blend,face_uv,fidelity,gltf,head_census,project,toon,
validate,vrm}.rs + bins gltf_ingest / gltf_rig / pmx_census /
pmx_convert — the code-first character factory of
PHASE1-CENSUS §1, not a conversion-only crate. Installed
binary: `/opt/lumen/tools/lumen-factory` sha256 `c4986360…`.
