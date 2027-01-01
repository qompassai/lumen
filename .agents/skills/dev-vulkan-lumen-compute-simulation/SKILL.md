---
name: dev-vulkan-lumen-compute-simulation
description: "Build or review Vulkan compute and simulation pipelines for lumen, the estate's game engine: GPGPU work that is not drawing — particle systems, spring and cloth secondary motion, fluid-style effects, compute bakes for the cel pipeline, texture synthesis. Use when a lumen feature needs a compute shader, a simulation step, an async compute or transfer queue, a deterministic GPU reduction, subgroup operations, or a fragment-vs-compute-vs-CPU placement decision. Covers dispatch and workgroup contracts on Vulkan 1.4-era limits, scalar block layout, timeline-semaphore double buffering, fixed-timestep simulation under the frozen-spec determinism law, and CPU-reference twin gates. Trigger keywords: lumen compute, vkCmdDispatch, workgroup, simulation, particles, async compute, timeline semaphore, subgroup, SPIR-V compute."
license: Apache-2.0
compatibility: >
  Requires the estate Vulkan toolchain on primo (Vulkan SDK 1.4.370
  packages: vulkan-headers, validation layers, glslang, SPIRV-Tools)
  and a Vulkan 1.4-reporting device for the 1.4 contract tier;
  usable by any coding agent that can read the guide and invoke the
  toolchain. Host code is Rust/ash under Tiger Style Rust.
metadata:
  content_label: sfw
  engine: lumen
  family: vulkan-capability
allowed-tools: Read Edit Bash
---

# Vulkan Compute & Simulation — lumen

## Purpose

Give lumen a compute discipline equal to its rendering discipline.
The Tiger Style Vulkan skill (`dev-cpp-vulkan-apply-tiger-style`)
governs how Vulkan code is written; this skill governs what lumen
*does* with compute: which work is placed on the GPU as compute,
how dispatches are contracted, how simulations step deterministically,
and how a compute result is proven before it ships. The full guide
lives in
[references/COMPUTE_SIMULATION_GUIDE.md](references/COMPUTE_SIMULATION_GUIDE.md);
the estate map (tools, MCPs, paths) is
[references/estate-map.md](references/estate-map.md). When this
skill and the Vulkan style skill disagree, the style skill wins on
code form and this skill wins on compute placement and proof.

Facts of record this skill is written against (grill intake,
hatch `~/workspace/vulkan-skills-intake-20261225/RECORD.md` §1):
Vulkan 1.4 is the current core (spec build 1.4.372, 2026-12-22);
1.4 guarantees `maxComputeWorkGroupInvocations` ≥ 256 and makes
scalar block layout mandatory; the estate floor contract remains
Vulkan 1.2/1.3 for shipped targets, with 1.4 features entering
only when the device contract names them.

## Workflow

1. **Place the work first.** Decide fragment vs compute vs CPU
   with the placement table in the guide (§2) and record the
   decision in the feature's contract. "It felt GPU-shaped" is
   not a placement decision.
2. **Write the dispatch contract**: pipeline and shader, workgroup
   size (x·y·z and total invocations), dispatch bounds in problem
   units (particles, texels, springs), buffers with owner and
   layout, the queue it runs on, and the synchronisation it
   participates in.
3. **Lay out memory under scalar block layout** for every SSBO
   the kernel touches; host struct matches field-for-field, offsets
   written in a comment (the GLSL skill's layout discipline,
   applied to compute).
4. **Step simulations on a fixed timestep** decoupled from frame
   rate, double-buffered, with timeline semaphores carrying the
   step currency (guide §5). A simulation whose step count depends
   on wall-clock is a defect under the determinism law.
5. **Prove it against a CPU reference**: the same kernel logic in
   host code over a planted input, compared under the per-device
   noise-floor twin criterion — never a cross-device byte claim
   (guide §7).
6. **Review against the checklist** before calling it done.

## Operating Rules

- **Contracts first.** Every compute pipeline answers: problem
  domain and units, workgroup shape and why, dispatch bound,
  buffer set with owners and layouts, queue assignment, sync
  partners (which render pass or dispatch waits on it, by
  timeline value), failure behaviour, and the CPU reference it
  was proven against.
- **Workgroup size is a contract, not a tuning knob.** Total
  invocations ≤ the *contracted* limit: 256 under a 1.4 contract,
  the device-queried limit under the 1.2/1.3 floor — queried and
  named, never assumed from the dev machine. Excess invocations
  return before any access; group-size rounding makes excess
  threads the normal case (the Slang skill's bounds rule, applied
  estate-wide).
- **Scalar block layout is the SSBO default.** std430-with-scalar
  for storage buffers; std140 only where a uniform genuinely
  needs it, with the padding written out. A layout the host
  struct does not mirror field-for-field is a defect the twin
  gate is expected to catch — and the contract says so.
- **Determinism is designed, not hoped for.** Reductions and
  accumulations are either order-independent by construction
  (element *i* depends only on input *i*) or use a fixed-order
  pattern (fixed fan-in tree, f64 host-generated tables where the
  estimator needs them — the contact-AO pattern from
  torogao-render3d, generalised in guide §6). Bare atomic float
  accumulation into a gated result is refused by name.
- **Atomics are a named exception.** Any atomic in a kernel is
  listed in the contract with its contention bound and its
  determinism story. An unlisted atomic is a review failure.
- **Async queues are earned.** Work moves to an async compute or
  transfer queue only when the contract names the overlap it
  buys and the timeline-semaphore chain that orders it. The
  1.4 streaming-transfer mandate (host image copy or a dedicated
  transfer queue) is the floor's business; a second queue added
  "for performance" without a measured overlap is removed.
- **Timeline semaphores carry step currency.** Simulation
  double-buffering signals and waits on named timeline values
  (step *n* complete before step *n+1* reads); binary semaphores
  and fences are for frame presentation, not for simulation
  state. Waits carry named deadlines (the style skill's
  no-unbounded-waits rule).
- **Subgroups are capability-gated.** Subgroup operations
  (shuffle, ballot, arithmetic) and 1.4-core subgroup rotate
  enter only when the device contract names the subgroup size
  and the feature; a kernel that assumes a subgroup size of 32
  or 64 without querying is a defect. `VK_EXT_shader_subgroup_partitioned`
  is SDK-current (1.4.341) and stays out of baselines until a
  contract names it.
- **ML-adjacent compute is experiment-only.** Cooperative
  matrix (`VK_KHR_cooperative_matrix`), tensor extensions
  (`VK_ARM_tensors`), and float8 (`VK_EXT_shader_float8`) are
  never a lumen baseline; a spike runs capability-gated, in a
  named seat, with its result recorded before any adoption
  conversation (intake finding G8).
- **Simulations refuse silent instability.** A spring/cloth/
  particle step that detects NaN or energy blow-up fails the
  step loudly with the step index and the offending element —
  it never clamps quietly and continues; a quietly clamped
  simulation is an unrecorded lie in every frame after it.
- **Compute output that feeds a gate is frozen like a render.**
  Bake and synthesis results consumed by a deterministic
  pipeline are hashed with device + driver recorded (the style
  skill's render-manifest rule, applied to compute outputs).

## Placement summary (guide §2 is the full table)

| Work shape | Default placement |
|---|---|
| Per-pixel, already in the render pass, no cross-pixel reads | Fragment |
| Cross-element interaction (neighbours, springs, fields) | Compute |
| Irregular/scatter writes, atomics by design | Compute, atomics named |
| Small, latency-bound, branchy, under ~10⁴ elements | CPU, measured |
| Anything feeding a frozen-spec gate | Compute or CPU — never fragment-side improvisation |

## Output Contract

Compute work you produce for lumen must: carry a written dispatch
contract (workgroup, bounds, buffers, queue, sync), place every
SSBO under scalar block layout with a mirrored host struct, step
simulations on a fixed timestep behind timeline semaphores,
name every atomic with its determinism story, and ship with a
CPU-reference twin result recorded per device — or it is not done.

## Review Checklist

- [ ] Placement decision recorded (fragment / compute / CPU) with the guide §2 reason.
- [ ] Dispatch contract written: workgroup shape, invocation total vs contracted limit, dispatch bounds in problem units.
- [ ] Every SSBO scalar-layout; host struct mirrors field-for-field; offsets commented.
- [ ] Excess-invocation guard before any access.
- [ ] Simulation: fixed timestep, double buffer, timeline values named; NaN/blow-up fails loudly.
- [ ] Every atomic listed with contention bound + determinism story; no bare atomic float accumulation into a gated result.
- [ ] Async queue use names the overlap bought and the semaphore chain; otherwise single queue.
- [ ] Subgroup use: size queried, feature named in the device contract.
- [ ] CPU-reference twin run recorded (device + driver named); comparison under the noise-floor criterion.
- [ ] No cooperative-matrix / tensor / float8 in any baseline path.
- [ ] Validation clean with synchronisation validation (style skill gate, inherited).
