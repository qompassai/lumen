# Skill Card: dev-vulkan-lumen-compute-simulation

## Description: Build or review Vulkan compute and simulation pipelines for lumen, the estate's game engine — dispatch contracts, scalar-layout memory, fixed-timestep simulation behind timeline semaphores, deterministic reduction patterns, and CPU-reference twin proof for particles, springs, cloth, bakes, and synthesis.

This skill is ready for use within the Owner's estate.

## Owner — the Owner

### License/Terms of Use: Apache-2.0

## Use Case: lumen production work that leaves the render pass: particle systems, spring/cloth secondary motion for factory characters, fluid-style effects, compute bakes for the cel pipeline, texture synthesis — placed, contracted, and proven under the estate determinism law.

## Requirements / Dependencies:

- The estate Vulkan toolchain on primo (Vulkan SDK 1.4.370 packages) and a Vulkan 1.4-reporting device for the 1.4 contract tier
- Sibling skills: dev-cpp-vulkan-apply-tiger-style (code form), dev-glsl-tiger-style-apply-tiger-style and dev-spirv-tiger-style-apply-tiger-style (shader contracts and frozen artefacts), dev-vulkan-lumen-scene-tooling (render graph the dispatches join)
- references/COMPUTE_SIMULATION_GUIDE.md and references/estate-map.md in this skill

**Requires API Key or External Credential:** No

**Credential Type(s):** [None identified]

## Known Risks and Mitigations:

**Risk:** A simulation stepped on wall-clock time diverges between replays of the same frozen spec

**Mitigation:** Fixed-timestep stepping decoupled from frame rate, double-buffered state, timeline-semaphore step currency, and a CPU-reference twin gate

**Risk:** Atomic float accumulation makes a bake or reduction scheduling-dependent while looking correct on one machine

**Mitigation:** Bare atomic accumulation into a gated result is refused by name; fixed-order reduction patterns and the noise-floor twin are the only gated routes

**Risk:** Workgroup or subgroup assumptions from the dev machine break other devices

**Mitigation:** Contract queries for invocation limits and subgroup size, named in the device contract; refusal by name outside the contract

## Reference(s):

- Grill intake of record: hatch `~/workspace/vulkan-skills-intake-20261225/RECORD.md` (findings G2, G7, G8)
- Vulkan 1.4 specification and Khronos 1.4 release materials (docs.vulkan.org)

## Evaluation Summary:

Evals authored in `evals/evals.json` (4 scenarios: 3 application, 1 adversarial). Graded runs are not yet recorded; under D-1068 the skill is unrated until reviewer/independent records exist. No benchmark verdict is claimed.

## Skill Version: sha256:d337782cac3f (content hash of SKILL.md at the authoring gate, 2026-12-25)

## Signature Status: UNSIGNED — no signature is attached. Estate skill signing waits for the estate root ceremony; this card records status only and asserts no signature.
