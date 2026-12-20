# tools/foundry — the parametric character factory

One self-contained kit, landed byte-identical in both engine trees
(lumen / Qompass AI, torogao / NTRanch) under the engine separation
doctrine: equivalent tooling in each org's own tree, no cross-org
dependency. Commissioned by the Owner 2026-12-19 ("Yes — process the
primo worktree content for the character-builder programme.") on the
Phase 1 census of record.

## What is here

| file | what |
|---|---|
| `build_character.py` | The D-654 parametric character builder (Blender). Provenance: the batch-1 builder of record, primo torogao `estate-records/torogao-models-20261104/build/build_character.py`, sha256 `b50faeb219afea966d7d94ea143254c61653fa3c58e88f761e2940bb0a026fbd`. The batch-2 builder is lost (its seat was cleaned in the 2026-12-17 consolidation; recovery of record names the loss) — batch-1 is the newest surviving builder and the one both production characters were built with. |
| `proportion-template-female.json`, `proportion-template-male.json` | `proportion-template/1` — the stature-normalized proportion system measured from the Stylised Base Mesh oracle pair (ADAPT, Owner ruling 2026-12-19). The template gate of record: 27/27 landmarks, both sexes. |
| `build_template.py` | The template builder: builds the template's own part kit from a proportion-template spec (the template system's factory route). |
| `template_to_spec.py` | The converter: proportion-template/1 + a `foundry-delta/1` character delta → a foundry spec for `build_character.py`. Pure function of its inputs (byte-identical output across runs and trees). |
| `measure_factory.py` | The factory-route landmark instrument: reads a factory GLB (merged body + skeleton; parts recovered from skin weights) and emits the 27-landmark set in stature fractions. One instrument measures control and candidates alike. |
| `gate.py` | The factory-route gate (below). |
| `foundry_build.py` | The hand-runnable driver: convert + build one character. |
| `deltas/` | Reference deltas: `template-female-165.json` (♀ at 1.65 m), `template-male-178.json` (♂ at 1.78 m). |
| `reference/prima_spec.json` | The canonical reference spec (Prima, batch-1 production character) — the gate's control input and the canonical frame's spec of record. |

## The two frames, honestly

The D-654 builder authors in a **canonical frame**: its skeleton
(`bone_table`), weight bands, face sculpt and hair are constants of a
1.68 m frame, scaled only by `(radial_scale, z_scale)`. The arm chain
and finger joints are the only skeleton elements a spec can move.

`proportion-template/1` is a different, fully jointed proportion
system. The converter therefore transfers exactly the
spec-addressable surface — torso/pelvis/head/leg section radii
(resampled at the canonical stations in fraction space), the arm
chain and arm radii (girth-equivalent circles; the factory arm is a
circular tube), the hand (per-finger, with phalange lengths solved so
the curled tip lands on the template's `tip_dist`), and bust
placement/amp — and records the rest, per landmark, in the derived
spec's `proportion_projection` block. Nothing is silently dropped:

- **17 landmarks are template-derived** and gated against the
  template (tolerances inherited from the template gate: ±0.015
  stature absolute for heights/breadths/stations, ±3% relative for
  segment lengths, ±5% for girths). The converter also anchors the
  loft to the template's station girths and warps the section
  table's z axis so its girth extrema land on the template's
  stations — the template carries both the table and the landmarks
  as first-class quantities and they are not perfectly consistent;
  every anchor factor and warp point is recorded in the
  projection.
- **10 landmarks are factory-fixed** (head_height, hip_height,
  hip_breadth, knee_height, ankle_height, crotch_y, thigh_len,
  shank_len, foot_len, foot_height): the canonical skeleton and
  foot govern them (hip_breadth is the canonical UpLeg bone
  literal — the spec's `hip_x` moves only the loft centre). They
  are gated against the control build (Prima's own spec through
  the same route and instrument), and the template delta is named
  in the projection. The largest is the foot: the template's foot
  is a longer proportion system (♀ length fraction 0.1239) than the
  factory foot (≈0.0905) — forcing it through the leg loft's bottom
  rows would slab the foot, so the factory keeps its foot and the
  delta stands in the record.
- **Breadth definitions differ**: the template ratios'
  shoulder/hip breadth are part-centroid distances of the oracle kit;
  the factory gate uses joint breadths (bone-head distance), the
  quantity the converter transfers. Both figures are carried in the
  projection's `definition_notes`.

## Use

```sh
# one character, by hand
python3 foundry_build.py --template proportion-template-female.json \
    --delta deltas/template-female-165.json --out build/female165

# the gate: control + both references, 27 landmarks each
python3 gate.py --out build/gate
```

Blender is resolved via `$FOUNDRY_BLENDER`, else
`/opt/Blender/bin/blender`, else PATH. The builder's own contract is
unchanged: `blender -b --python build_character.py -- <workdir>
<spec.json>`; the spec's `morphs` list must carry the builder's full
Fac_ name set (the converter emits the canonical 36), and materials
referenced by body faces must be palette keys (the converter emits
the canonical palette; deltas may override entries).

## The gate

`gate.py` builds the canonical control and both reference templates
through the full factory route **in this tree**, measures all three
with the same instrument, and compares: template-derived rows against
the template, factory-fixed rows against the control. Cross-tree
equivalence = both trees' gates PASS and the derived specs are
byte-identical across trees (the converter is a pure function; the
gate asserts determinism by converting twice).

## Residual

Host wiring is not part of this landing: neither engine's character
pipeline calls the kit yet (no lumen `LumenSpriteTo3D` / torogao
foundry integration) — that integration is a follow-on commission in
each tree. The kit's own route (converter → builder → instrument →
gate) is complete and gated here.
