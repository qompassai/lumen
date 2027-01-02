# lumen-avatar-transfer

Avatar-to-avatar transfer for lumen, implemented in-tree: the transfer
model and pipeline (path matching with unique-name fallback, structural
reconciliation with rig protection, component copy with target-binding
preservation, blendshape weight copy by name, animation controller
adaptation, humanoid autofix, armature scale diagnosis) are lumen's own
implementation of the recovered specification (SPEC.md in the programme
record `dayzuke-dat-adapt-20261219`), bound to lumen's GLB/VRM avatars
by the host adapter in this crate.

## The lumen surface

Lumen's 3D avatars are factory GLBs (`lumen-factory`): a glTF scene
graph (nodes with name/children/local transform), one skinned mesh
whose primitives are the character parts (one material per part), a
skin (joints + skeleton root bone), and morph targets named in
`extras.targetNames` with weights in `mesh.weights` — the panel the
`lumen-facestate` census reads. The VRM layer adds the
`VRMC_vrm.humanoid.humanBones` map; glTF animations are the controller
surface.

The adapter imports that document into the core model, runs the core
transfer, and writes the target back as a GLB: transforms, renderer
bindings (preserved), materials (source materials appended into the
output file's own asset space), blendshape weights by name, created
nodes with transplanted external geometry, deleted unprotected nodes,
`_ADT` adapted animations with binding paths remapped, and the
autofixed VRM humanoid map.

Lumen's 2D rig format (`lumen-rig-core`: part forest, deformers,
keyform lattices) is a different artefact class — it has no 3D scene
graph, skinned renderers, or blendshape panel, and is out of this
adapter's scope.

## Home and doctrine

Per the Owner's engine-separation doctrine (2026-12-19), equivalent
tooling is built into each engine's own tree with no cross-org
shared-core dependency: this crate depends only on lumen's own
`lumen-factory` (and, in the gate, `lumen-facestate`). An earlier
draft of this lane path-depended on the standalone transfer core;
it was reworked to the in-tree shape the same day under that ruling.

## Gate

`cargo test` in this crate: a hand-built fixture pair exercising every
assertion class of the recovered specification in host form, a
standalone humanoid-autofix check, and a real factory-built character
pair transferred end to end.
