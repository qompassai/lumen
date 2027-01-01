# lumen Compute & Simulation Guide

The deep reference behind `dev-vulkan-lumen-compute-simulation`.
SKILL.md is the operational core; this guide carries the reasoning,
the tables, and the patterns. Sources for API facts: Vulkan 1.4
specification (docs.vulkan.org, build 1.4.372, 2026-12-22), the
Khronos 1.4 press release (2024-12-02), and the grill intake at
hatch `~/workspace/vulkan-skills-intake-20261225/RECORD.md`.

## Contents

1. Why compute is its own discipline in lumen
2. The placement table (fragment vs compute vs CPU)
3. Dispatch contracts and workgroup shapes
4. Memory: scalar block layout and buffer discipline
5. Simulation architecture: fixed timestep, double buffering, timeline semaphores
6. Deterministic compute: reductions, atomics, fixed-order patterns
7. Proof: CPU-reference twins and the noise floor
8. Async queues: when overlap is real
9. Subgroups
10. Worked shapes: particles, springs, bakes, synthesis
11. Failure catalogue

## 1. Why compute is its own discipline in lumen

Lumen's rendering rules grew up around draws: a render pass, a
pipeline, fragments. Compute breaks every assumption in that
shape — no rasteriser, no implicit ordering between invocations,
writes that scatter, and work that often *is* the frame's state
(a simulation) rather than a picture of it. The estate's only
landed compute before this skill was a single ray-query AO
estimator in torogao-render3d: excellent, and recorded as one
estimator's mechanism rather than a discipline. This guide is
the discipline, written for lumen's production: particle
systems for scenes, spring/cloth secondary motion for factory
characters, fluid-style effects, compute bakes feeding the cel
pipeline, and texture synthesis.

## 2. The placement table

Placement is decided per kernel, in writing, before code:

| Signal | Points to |
|---|---|
| Reads only its own fragment's inputs; writes only its colour/depth | Fragment |
| Reads neighbours, fields, or other elements' results | Compute |
| Writes are scatter/gather over a buffer, not a framebuffer | Compute |
| Needs more than one pass over the same data with a barrier between | Compute (or multi-pass fragment with a graph — see the scene-tooling skill) |
| Element count small (< ~10⁴) and logic branchy/sequential | CPU |
| Result must be bit-stable for a frozen-spec gate | Compute with a §6 pattern, or CPU |
| Work is a bake: run once, consumed many times | Compute, output frozen + hashed |

The CPU line is deliberate: a 2,000-element spring set with
sequential solver iterations is often *faster and always more
deterministic* on the host. GPU placement is earned by element
count and parallelism shape, not by fashion. Measure before
moving a working CPU step to the GPU; record the measurement.

## 3. Dispatch contracts and workgroup shapes

A dispatch contract names: shader + entry point, pipeline,
workgroup size `(x, y, z)` and total invocations, dispatch
dimensions in problem units, every buffer/image bound with its
owner and layout, the queue, and the sync partners.

Workgroup shape heuristics (starting points, measured per
kernel, never cargo-culted):

- 1D element work (particles, springs): `(256, 1, 1)` under a
  1.4 contract — 1.4 guarantees `maxComputeWorkGroupInvocations`
  ≥ 256 (spec versions appendix). Under the 1.2/1.3 floor,
  query `maxComputeWorkGroupInvocations` and name the value in
  the contract; 128 is the floor-era portable assumption.
- 2D image work (bakes, synthesis): `(16, 16, 1)` or `(8, 8, 1)`
  matched to the tile the algorithm touches; state the tile.
- 3D field work: `(8, 8, 8)` = 512 exceeds the 1.4 guarantee —
  `(8, 8, 4)` = 256 is the contract-safe default.

Dispatch bounds are computed host-side from problem counts and
recorded; a dispatch whose grid is "big enough, probably" is a
defect. Every kernel guards `global_id >= count` before access.

Specialisation constants carry the workgroup-adjacent tunables
(tile sizes, iteration caps) with stated ranges — the Slang/
GLSL skills' specialisation discipline applies unchanged.

## 4. Memory: scalar block layout and buffer discipline

Vulkan 1.4 makes scalar block layout mandatory (Khronos 1.4
release notes): SSBO members are laid out at their natural
sizes and alignments instead of std430's vec4-strided arrays.
Estate rule: **every compute SSBO is scalar-layout**, declared
in the shader, and the host struct mirrors it field-for-field
with offsets in a comment. std140 remains for small uniforms
that genuinely want it, padding written out.

Buffer rules:

- One owner per buffer (style skill lifetime rule), sized from
  the contract's element counts — never grown silently; a
  capacity exceed is a typed error.
- Double-buffered state lives in two named buffers (or one
  buffer, two named regions) with the currency carried by
  timeline values, §5 — never by "the one we wrote last frame"
  host memory.
- Buffer device address (`VK_KHR_buffer_device_address`, 1.2
  core) may be used for pointer-chasing structures (grids,
  BVHs) when the contract names it; raw addresses never cross
  a save/replay boundary — frozen artefacts store indices,
  not addresses.
- Descriptor strategy for compute buffers follows the engine's
  binding model of record (see the lumen scene-tooling skill's
  descriptor ladder); compute does not invent a private model.

## 5. Simulation architecture

The estate simulation shape, for springs, cloth, particles,
and fields:

1. **Fixed timestep.** The simulation advances in steps of a
   named duration (`SIM_STEP_SECONDS`, e.g. 1/120 s). Frame
   time is accumulated host-side; the number of steps per
   frame is bounded by a named cap, and leftover time is
   carried, not dropped. Step count is a function of simulated
   time only — this is what makes a simulation replayable
   under D-1397.
2. **Double buffering.** Step *n* reads buffer A, writes
   buffer B; step *n+1* swaps. No in-place update of state
   other invocations are still reading.
3. **Timeline semaphore currency.** Completion of step *n*
   signals timeline value *n*; consumers (the next step, the
   render pass that draws the result) wait on value *n*.
   Timeline semaphores are Vulkan 1.2 core; they are the
   estate's sync currency for everything that is not frame
   presentation (intake finding G7).
4. **Bounded waits.** Every wait carries the style skill's
   named deadline; a timed-out simulation step is a typed
   error, not a skipped frame.
5. **Loud instability.** NaN detection per step (a cheap
   reduction over a validity flag) fails the step with the
   step index and first offending element. Solvers state
   their stability envelope (max dt, max stiffness) in the
   contract; outside the envelope is a contract breach, not
   a tuning opportunity.

Integration choices: semi-implicit (symplectic) Euler is the
default for springs/particles (stable at production stiffness,
one force evaluation); Verlet where position history is the
state (cloth); RK or substeps only with a recorded reason.
Constraint iteration counts are named constants.

## 6. Deterministic compute

The determinism law (style skill, H3 in the intake): results
are compared per device + driver under a measured noise
floor; cross-device byte-identity is never claimed. Within
that law, kernels choose one of three recorded patterns:

- **Elementwise**: output *i* is a pure function of input *i*
  (and read-only shared data). Deterministic by construction.
- **Fixed-order reduction**: fan-in follows a fixed tree
  (workgroup tree + fixed cross-workgroup order), independent
  of scheduling. Where an estimator needs many samples, the
  sample set is a fixed table generated host-side in f64 and
  shared verbatim by the CPU reference — the contact-AO
  pattern from torogao-render3d (`src/contactao.rs` +
  `shaders/contact_ao.comp`), generalised here.
- **Named nondeterminism**: atomics or order-dependent
  accumulation, accepted in writing in the contract with the
  bound it can move the result by, and excluded from any
  gated comparison. A gated result may not ride on this
  pattern.

Float discipline: contraction and float-controls behaviour
follow the GLSL/SPIR-V skills; `VK_KHR_shader_float_controls2`
(1.4 core) lets a 1.4 contract pin denotation/rounding modes
explicitly — name the modes in the contract when the kernel's
output is gated.

## 7. Proof: CPU-reference twins and the noise floor

Every compute kernel that ships carries:

1. A **CPU reference**: the same algorithm in host code,
   written from the contract (not transliterated from the
   shader — an independent reading, so the pair can disagree).
2. A **planted control**: an input whose correct output is
   known exactly (uniform field, single spring at rest,
   impulse at a known element), run before the general case.
3. A **twin run**: GPU vs CPU over the production-shaped
   input; the difference is reported as a count/max against
   the recorded noise floor for that device + driver.
4. The record: device name, driver version, kernel hash,
   input hash, difference summary — in the feature's record,
   beside the render manifests.

A kernel whose twin disagrees beyond the floor does not ship
with the disagreement "noted"; it ships when the disagreement
is explained (a named pattern from §6) or fixed.

## 8. Async queues: when overlap is real

A queue earns its place by overlapping *named* work: the
transfer queue streams the next scene's buffers while the
graphics queue renders (1.4's streaming mandate assumes
exactly this shape), or the compute queue steps the next
simulation while the current one is drawn. Rules:

- The contract names the two work streams and the timeline
  chain joining them; an overlap that exists only in a diagram
  is not an overlap.
- Queue family indices are queried and selected by rule
  (dedicated transfer family preferred for streaming), never
  hard-coded from the dev machine.
- If removing the second queue changes no measured frame
  time, the second queue is removed. Complexity is a cost
  the contract must repay.

## 9. Subgroups

Subgroup operations (shuffle, ballot, inclusive scan,
arithmetic) are the right tool for workgroup-local reductions
and compaction — under contract:

- Query `subgroupSize` and the supported operations mask;
  name both in the contract. Never assume 32 or 64.
- `VK_KHR_shader_subgroup_rotate` is 1.4 core; under the
  floor contract it is an extension to name, not a given.
- Subgroup-partitioned operations (`VK_EXT_shader_subgroup_partitioned`,
  SDK 1.4.341) are evaluate-only.
- A kernel whose correctness depends on subgroup behaviour
  states its fallback for devices outside the contract —
  refuse by name (the B1 shape), never silently degrade.

## 10. Worked shapes

- **Particles (scene effects)**: elementwise emission +
  fixed-order field sampling; state double-buffered per §5;
  dead-particle compaction by fixed-order scan, not atomics,
  when the buffer feeds a gate.
- **Springs (factory character secondary motion)**: the
  lumen factory's R-6 spring discipline is the CPU-side
  authoring of record; the GPU step mirrors it — same
  constants, same step, twin-proven — before any production
  trusts the GPU copy.
- **Cloth**: Verlet + named constraint iterations; collision
  against named primitives only (capsules/spheres from the
  character rig); no self-collision until a contract prices it.
- **Bakes (AO, lightmaps, fields)**: compute bakes follow the
  torogao B3 pattern — fixed sample patterns, deterministic
  seeds, twin-bake hash equality, planted control exact —
  and require a bakeable UV set to exist before a production
  bake is claimed.
- **Texture synthesis**: tile-bounded dispatches (§3), output
  frozen + hashed when it feeds the cel pipeline.

## 11. Failure catalogue

| Failure | Cause class | Cure |
|---|---|---|
| Kernel correct on dev GPU, wrong elsewhere | Assumed subgroup size / workgroup limit | §3, §9 contract queries |
| Simulation drifts between runs | Wall-clock stepping | §5 fixed timestep |
| Twin mismatch "only in low bits, sometimes" | Atomic accumulation in a gated result | §6 pattern change |
| NaN appears minutes into a scene | Silent clamp hid an unstable step | §5 loud instability |
| Async queue added, frame time unchanged | Overlap never existed | §8 removal rule |
| SSBO reads garbage at odd indices | std430 stride assumed, scalar shipped | §4 mirrored host struct |
