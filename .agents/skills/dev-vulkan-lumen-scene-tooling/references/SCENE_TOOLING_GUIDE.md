# lumen Scene Tooling Guide

The deep reference behind `dev-vulkan-lumen-scene-tooling`.
SKILL.md is the operational core; this guide carries the
reasoning and the decision tables. API facts cite the Vulkan
1.4 specification (docs.vulkan.org, build 1.4.372, 2026-12-22),
the Khronos 1.4 release (2024-12-02), the Roadmap 2026 /
descriptor heap announcements (Khronos blogs, 2026-01-23 and
"Simplifying Vulkan One Subsystem at a Time", 2026), and the
SIGGRAPH 2026 Vulkan BOF deck; the grill intake is hatch
`~/workspace/vulkan-skills-intake-20261225/RECORD.md`.

## Contents

1. Why scene tooling is a separate layer
2. The render graph: declaration, transients, derived barriers
3. The descriptor ladder
4. Pipeline acquisition strategies
5. Streaming and residency
6. Asset conditioning at import
7. GPU-driven submission and mesh shaders
8. Offline frames through the same graph
9. Profiling discipline
10. Failure catalogue

## 1. Why scene tooling is a separate layer

The Vulkan style skill answers "is this call sequence safe
and explicit?" Scene tooling answers the prior questions:
what passes exist, what each reads and writes, how anything
is bound, and what the GPU is fed. Those decisions were the
estate's largest Vulkan silence (intake findings G1, G3, G4,
G5): the family had pool-sizing rules and barrier-naming
rules but no model of a frame. This guide is that model, for
lumen's cel renderer and scene production.

## 2. The render graph

**Declaration.** A frame is a list of passes. Each pass
declares: name; reads (resources + the state it needs them
in); writes; the queue it records on; whether it is graphics,
compute, or transfer; and its attachments with load/store
intent (`VK_ATTACHMENT_LOAD_OP_*`; note
`VK_KHR_load_store_op_none` is 1.4 core for passes that
provably don't care). Compute dispatches from the compute
skill join the same graph as passes — one frame, one graph.

**Resources.** *Imported* resources outlive the frame (scene
textures, simulation buffers, the swapchain image). *Transient*
resources are born and die inside it (G-buffers, intermediates,
history buffers the graph can prove single-frame). Transients
are allocated from a graph-owned pool; two transients whose
lifetimes don't overlap alias the same memory — the graph
proves the non-overlap from the pass order, which is the only
place that proof exists.

**Derived barriers.** From the declarations, the graph
computes, for each resource, the chain of states across
passes and emits the barriers/layout transitions between
consecutive uses. Emission follows the style skill's naming
rule: each barrier's comment states which write it makes
visible to which read. The synchronisation-validation layer
is the adversarial check on the derivation (style skill gate,
inherited): a derivation bug should trip it in dev.

**Local reads.** Passes that read their own framebuffer
neighbourhood (tile-style post, cel banding reads) use
dynamic rendering local read (`VK_KHR_dynamic_rendering_local_read`,
1.4 core) when the contract names 1.4 — declared as a pass
property in the graph, never as an ad-hoc subpass dependency.

## 3. The descriptor ladder

Four binding models exist in current Vulkan. The estate
climbs them deliberately, one rung per renderer generation:

| Rung | Mechanism | Status in current Vulkan | Estate posture |
|---|---|---|---|
| 1 | Descriptor sets + pools | Core since 1.0 | Floor default |
| 2 | Push descriptors | Core in 1.4 (was `VK_KHR_push_descriptor`) | Adopt on 1.4 contracts for per-draw churn |
| 3 | Descriptor buffers (`VK_EXT_descriptor_buffer`) | EXT, widely shipped | Adopt by generation decision for bindless-scale scenes |
| 4 | Descriptor heap (`VK_EXT_descriptor_heap`) | EXT, 2026-01-23, feedback stage; KHR targeted at a future Roadmap milestone | **Evaluate-only** |

Why the caution at rung 4: Khronos describes the heap as a
complete replacement that "does not interact with the
previous descriptor set API … in any way" and is explicitly
seeking feedback before finalising the KHR (Khronos blogs,
2026-01). The direction is not in doubt; the final shape is
not frozen. An estate spike — one scene, heap-bound, behind a
device contract, in a named seat — is how the estate learns
it; a production baseline waits for the KHR and a contract.

Buffer device address and descriptor indexing (both 1.2
core, intake G5) are the bindless basics rungs 1–3 stand on:
indexing for texture/material arrays, BDA for GPU-side
structure traversal (culling lists, instance tables). Both
are named in the device contract when used; neither is
assumed from the dev machine.

## 4. Pipeline acquisition strategies

| Strategy | Mechanism | Determinism story | Estate posture |
|---|---|---|---|
| Classic pipelines + cache | `VkPipeline`, serialised `VkPipelineCache` | Cache is freezable; pipeline state is explicit in code | **Default** |
| Pipeline binaries | `VK_KHR_pipeline_binary` | Binary blobs keyed by the implementation; invalidation story must be named | Admissible per contract |
| Shader objects | `VK_EXT_shader_object` | No pipeline object to freeze; state is call-site | Evaluate-only |

The Working Group is developing a full pipeline-object
replacement on top of shader objects + descriptor heap
(SIGGRAPH 2026 BOF: "IN PROGRESS … BUILDS ON
EXT_shader_object"). The estate's D-1397 law — a frozen spec
must reproduce its frames — prices stability over novelty:
production stays on classic pipelines until the replacement
reaches KHR and a generation decision moves it. Pipeline
*creation* cost is managed with the cache and with
`VK_KHR_pipeline_library` / graphics pipeline libraries
where a contract names them, not by reaching for EXT state.

## 5. Streaming and residency

Vulkan 1.4 imposes streaming-transfer requirements: an
implementation must let an application stream large data
while rendering at full performance, via host image copy
(`VK_EXT_host_image_copy`, 1.4 core) or a mandatory async
transfer queue (Khronos 1.4 release). The estate shape:

- A named per-frame upload budget (bytes) and a named
  residency budget (bytes per class: textures, geometry,
  simulation state).
- Uploads queue through the streaming path in budget order;
  priority is a property of the asset's residency class.
- Eviction is LRU within class; a class may pin (hero assets)
  by name in the scene contract.
- Anything that would force a synchronous stall upload
  outside the budget fails as a typed error naming the
  asset — the scene is under-conditioned (§6), and the cure
  is at import, not at frame time.

## 6. Asset conditioning at import

The importer is the renderer's contract enforcement point.
Per asset class, verified before a scene may reference it:

- **Geometry**: index type named (uint8 indices are 1.4 core
  for small meshes), attribute set complete for the material
  model, bounds computed and stored.
- **Textures**: format + colour space named; mip chain
  complete or generated at import; size within the
  contract's per-class cap.
- **UV sets**: TEXCOORD_0 for paint/material; **a
  non-overlapping lightmap UV set is required on any mesh a
  production bake will touch** — the torogao B3 record's
  named gap ("the estate GLBs carry no bakeable atlas UV"),
  enforced here at import for lumen assets so the bake
  pipeline never discovers it mid-bake.
- **Materials**: every parameter the cel model reads is
  present or defaulted *in the asset record*, not patched
  at load.

A conditioning failure refuses the asset by name with the
failed check. Scenes never discover conditioning problems
as rendering artefacts.

## 7. GPU-driven submission and mesh shaders

Indirect drawing (`vkCmdDrawIndirect` /
`vkCmdDrawIndexedIndirect`, dispatch indirect for compute)
moves submission decisions on-GPU: culling kernels write
draw lists; the CPU records a bounded number of indirect
calls. Estate rules:

- The draw/dispatch *capacity* is a named constant; the
  GPU-written count is clamped by the API's count-buffer
  form where the contract names it.
- The culling kernel is a compute citizen (compute skill
  rules: contract, twin, determinism pattern — a culling
  decision that feeds a frozen frame is elementwise or
  fixed-order).
- Mesh shaders (`VK_EXT_mesh_shader`, task + mesh) are a
  capability-gated alternative pipeline shape, adopted per
  scene class by measured need, with refusal by name on
  unsupported devices — never a mid-scene silent fallback.

## 8. Offline frames through the same graph

Lumen's frozen-spec renders (D-1397) execute the *same*
graph as interactive frames, against offscreen targets at
fixed extent/format on a named device, with the render
manifest the style skill requires (device + driver). Any
pass that exists only in one of the two paths is a defect:
offline-only passes hide cost from interactive budgets;
interactive-only passes hide divergence from the gate.

## 9. Profiling discipline

- Timestamp queries bracket named passes (query pool sized
  from the graph's pass count — a named constant), read back
  two frames later, never synchronously.
- `VK_KHR_performance_query` is an evidence tool where
  available, not a contract dependency.
- RenderDoc and apitrace are present on primo (per the
  OpenGL skill's toolchain note); a capture is the evidence
  for any claim about what the GPU actually did, taken on
  the device the claim is about.
- Numbers enter records with device + driver attached, or
  they don't enter records.

## 10. Failure catalogue

| Failure | Cause class | Cure |
|---|---|---|
| Barrier "fixes" sprinkled after validation errors | Graph declarations incomplete | §2 — fix the declaration, re-derive |
| Frame hitches on scene entry | Unbudgeted synchronous uploads | §5 budget + §6 conditioning |
| Bake discovers missing lightmap UVs mid-run | Import never checked | §6 import refusal |
| Renderer straddles two binding models | Rung changed mid-generation | §3 generation rule |
| Offline render differs from interactive | Divergent second path | §8 same-graph rule |
| "GPU is slow" with no pass named | No timestamp brackets | §9 profiling discipline |
