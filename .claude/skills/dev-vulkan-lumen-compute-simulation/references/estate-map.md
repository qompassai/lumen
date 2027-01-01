# Estate Map — lumen compute & simulation

Tools, MCPs, and paths this skill touches (Owner rule
2026-12-20: every skill carries its references map).

## Engine of record

- **lumen** (Qompass engine): repo `qompassai/lumen`; primo mirror
  `~/.GH/Qompass/lumen` (primo); deployed primo `/opt/lumen/bin`
  (lumen 0.6.0, cel capability landed 2026-12-24, record hatch
  `~/workspace/lumen-cel-capability-20261224/RECORD.md`).
- Drive skill: `ai-mcp-mcp-skill-over-mcp-async-drive-lumen`;
  pipes: `ai-mcp-mcp-skill-over-mcp-async-drive-lumen-pipes`;
  character factory:
  `ai-mcp-mcp-skill-over-mcp-async-drive-lumen-sprite-to-3d`
  (the factory's R-6 spring discipline is the CPU-side spring
  authoring this skill's GPU steps twin against).

## Sibling skills (the family)

- `dev-cpp-vulkan-apply-tiger-style` — Vulkan code form,
  contracts, validation, lifetime, determinism law.
- `dev-vulkan-lumen-scene-tooling` — render graph, descriptor
  ladder, streaming; compute dispatches join the graph there.
- `dev-glsl-tiger-style-apply-tiger-style` — shader contracts,
  layout, precision.
- `dev-spirv-tiger-style-apply-tiger-style` — frozen shader
  artefacts, provenance, toolchain pins.
- `dev-slang-tiger-style-apply-tiger-style`,
  `dev-wgsl-tiger-style-apply-tiger-style` — adjacent authoring
  languages.
- NSFW-side equivalents (separate tree, bloch lane law):
  `dev-vulkan-torogao-compute-simulation`,
  `dev-vulkan-torogao-scene-tooling`.

## Toolchain (primo, verified 2026-12-25)

- Vulkan SDK packages 1.4.370.0-1: `vulkan-headers`,
  `vulkan-validation-layers`, `spirv-tools`, `glslang`
  (`pacman -Q`, primo).
- Devices: loader 1.4.363; NVIDIA RTX 4070 Laptop + RTX A6000
  (device API 1.4.357, driver 620.73.04); Intel RPL-P Mesa
  26.3.x (device API 1.4.363) — `vulkaninfo --summary`.
- Gates: `VK_LAYER_KHRONOS_validation` + synchronisation
  validation; `glslangValidator`, `spirv-val` (SPIR-V skill);
  RenderDoc / apitrace present on primo for frame inspection.

## Records

- Grill intake behind this skill: hatch
  `~/workspace/vulkan-skills-intake-20261225/RECORD.md`
  (findings G2, G7, G8).
- Landed compute precedent (torogao side, read for the
  pattern): hatch `~/workspace/vulkan-top3-20261201/`
  (B1 contact AO, B3 AO bake) and
  `~/workspace/vulkan-video-rt-review-20261201/REVIEW.md`.
