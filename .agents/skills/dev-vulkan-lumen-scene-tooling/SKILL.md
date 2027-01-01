---
name: dev-vulkan-lumen-scene-tooling
description: "Build or review Vulkan scene tooling for lumen, the estate's game engine: render-graph construction, descriptor strategy, pipeline acquisition, GPU-driven submission, streaming, and renderer-side asset conditioning. Use when lumen work needs a render graph or pass structure, a binding-model decision (descriptor sets, push descriptors, descriptor buffers, descriptor heap), indirect draws or GPU culling, mesh shaders, texture or geometry streaming, lightmap UV conditioning for bakes, offline frame rendering, or renderer profiling with timestamps or RenderDoc. Covers the descriptor ladder on Vulkan 1.4-era facts, graph-derived barriers, and determinism-safe pipeline strategy. Trigger keywords: lumen render graph, descriptor heap, push descriptors, descriptor buffer, indirect draw, mesh shader, host image copy, streaming, lightmap UV, RenderDoc, vkCmdDrawIndirect."
license: Apache-2.0
compatibility: >
  Requires the estate Vulkan toolchain on primo (Vulkan SDK 1.4.370
  packages: vulkan-headers, validation layers, glslang, SPIRV-Tools)
  and RenderDoc/apitrace for capture work; usable by any coding
  agent that can read the guide and invoke the toolchain. Host code
  is Rust/ash under Tiger Style Rust.
metadata:
  content_label: sfw
  engine: lumen
  family: vulkan-capability
allowed-tools: Read Edit Bash
---

# Vulkan Scene Tooling — lumen

## Purpose

Give lumen the tooling layer between "Vulkan code that compiles"
and "scenes that ship": how a frame is structured as a render
graph, how resources are bound, how pipelines are acquired, how
the GPU feeds itself, and how scene assets are conditioned before
the renderer trusts them. The Tiger Style Vulkan skill
(`dev-cpp-vulkan-apply-tiger-style`) governs code form; this
skill governs scene architecture and its proof. The full guide
lives in
[references/SCENE_TOOLING_GUIDE.md](references/SCENE_TOOLING_GUIDE.md);
the estate map is [references/estate-map.md](references/estate-map.md).

Facts of record (grill intake, hatch
`~/workspace/vulkan-skills-intake-20261225/RECORD.md` §1):
Vulkan 1.4 is the current core (spec build 1.4.372, 2026-12-22);
push descriptors and dynamic rendering local read are 1.4 core;
descriptor heap (`VK_EXT_descriptor_heap`, 2026-01-23) is the
Working Group's stated replacement direction for descriptor
sets, shipping as EXT for feedback ahead of a KHR; a
pipeline-object replacement built on `VK_EXT_shader_object` is
in active development. The estate floor contract remains
1.2/1.3; 1.4-era mechanisms enter per device contract.

## Workflow

1. **Declare the frame as a graph first**: passes with named
   inputs/outputs, transient vs imported resources, and the
   queue each pass runs on — before any command recording
   (guide §2). A frame that exists only as recorded commands
   has no structure to review.
2. **Choose the binding model from the ladder** (guide §3) and
   record the rung in the device contract. One rung per
   renderer generation; mixing rungs inside a generation is a
   defect.
3. **Choose the pipeline strategy** (guide §4): classic
   pipelines with a cache, pipeline binaries, or shader
   objects — one strategy per generation, recorded with its
   determinism story.
4. **Condition assets at import**: geometry, textures, and UV
   sets are verified against the renderer's stated requirements
   (guide §6) before a scene may reference them; conditioning
   failures refuse by name at import, not as black frames at
   render.
5. **Stream explicitly**: uploads ride the streaming path
   (guide §5) with budgets per frame; a hitch is a budget
   breach with a record, not a surprise.
6. **Profile with evidence**: timestamp queries bracket the
   passes the contract names; captures (RenderDoc/apitrace)
   are taken on the device under test, and findings are
   recorded against pass names from the graph.

## Operating Rules

- **The graph derives the barriers.** Pipeline barriers and
  layout transitions are computed from the graph's declared
  reads/writes, then emitted with the style skill's naming
  discipline (each barrier's comment states the write→read
  dependency it establishes). A hand-inserted barrier the
  graph did not derive is a defect — it means the graph is
  lying about the frame.
- **Transient resources are graph-owned.** Attachments and
  intermediates that live inside one frame are allocated from
  the graph's transient pool with aliasing the graph proves
  safe; a transient that escapes the frame is promoted to an
  imported resource, explicitly, in the graph.
- **Dynamic rendering is the default frame shape** for new
  lumen work where the device contract names 1.3+; render
  passes/framebuffers are the floor-era shape, kept where a
  floor contract requires them and named as such. (Intake
  finding S2: the style skill's core still speaks the old
  idiom; this skill states the current one. The style-skill
  cure is a separate follow-on.)
- **The descriptor ladder, in order**: (1) classic sets +
  pools; (2) push descriptors (1.4 core) for per-draw churn;
  (3) descriptor buffers (`VK_EXT_descriptor_buffer`) for
  bindless-scale scenes; (4) descriptor heap — **evaluate-only**:
  spike behind a device contract in a named seat, never a
  production baseline until its KHR lands and a contract
  adopts it. Moving up a rung is a generation decision,
  recorded; a scene may not straddle rungs.
- **Pipeline strategy is a determinism decision.** Classic
  pipelines + a serialised pipeline cache is the estate
  default (reproducible, freezable under D-1397). Pipeline
  binaries (`VK_KHR_pipeline_binary`) are admissible when a
  contract names the cache-invalidation story. Shader objects
  (`VK_EXT_shader_object`) are evaluate-only, same discipline
  as descriptor heap: the Working Group's direction is noted,
  the estate does not build production on an EXT whose
  replacement is still in development.
- **GPU-driven submission is earned by counts.** Indirect
  draws/dispatches and GPU culling enter when the contract
  names the draw/dispatch count that makes CPU submission the
  bottleneck, measured. Mesh shaders (`VK_EXT_mesh_shader`)
  are capability-gated with refusal by name, never a silent
  fallback to vertex pipelines mid-scene.
- **Streaming has a budget.** Per-frame upload bytes and
  residency set are named constants; host image copy
  (`VK_EXT_host_image_copy`, 1.4 core) or the dedicated
  transfer queue carries them (1.4's streaming mandate);
  eviction is LRU over named residency classes, and a forced
  synchronous upload outside the budget is a typed error
  with the asset named.
- **A bakeable UV set is an import requirement.** Any mesh a
  production bake (AO/lightmap, per the compute skill's §10)
  will touch must carry a non-overlapping lightmap UV set;
  the importer verifies and refuses by name when absent —
  the B3 record's named follow-on, given a home here.
- **Offline frames render through the same graph.** The
  frozen-spec frame pipeline (offscreen, fixed extent/format/
  device, manifest with device + driver) consumes the same
  graph the interactive path uses; a second, divergent
  offline path is a defect.
- **Profiling claims cite captures.** "The pass is cheap" is
  a claim a timestamp bracket or a RenderDoc capture makes,
  on named hardware — or it is not made.

## Output Contract

Scene tooling you produce for lumen must: declare every frame
as a reviewable graph with graph-derived barriers, record one
descriptor rung and one pipeline strategy per renderer
generation in the device contract, condition assets at import
with by-name refusals (lightmap UVs included), stream inside a
named per-frame budget, and route offline renders through the
same graph — or it is not done.

## Review Checklist

- [ ] Frame declared as a graph (passes, resources, queues) before recording.
- [ ] Every barrier graph-derived and dependency-named; no hand-inserted extras.
- [ ] Transients graph-owned; escapes promoted explicitly.
- [ ] Frame shape matches contract (dynamic rendering on 1.3+ contracts; render-pass shape named as floor-era where kept).
- [ ] Descriptor rung chosen from the ladder and recorded; no straddling; heap (if present) is a named-seat spike only.
- [ ] Pipeline strategy recorded with its determinism/cache story; shader objects not in any production path.
- [ ] Indirect/mesh-shader use names the measured count or capability gate that earns it.
- [ ] Streaming budget named; uploads inside it; forced sync upload is a typed error.
- [ ] Import conditioning verified per asset class; lightmap UV presence checked for bake targets.
- [ ] Offline renders consume the same graph; manifest records device + driver.
- [ ] Performance claims backed by timestamp brackets or captures on named hardware.
