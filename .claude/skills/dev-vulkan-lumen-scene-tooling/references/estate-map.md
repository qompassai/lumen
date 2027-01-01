# Estate Map — lumen scene tooling

Tools, MCPs, and paths this skill touches (Owner rule
2026-12-20).

## Engine of record

- **lumen** (Qompass engine): repo `qompassai/lumen`; primo mirror
  `~/.GH/Qompass/lumen` (primo); deployed primo `/opt/lumen/bin`
  (0.6.0 + cel capability, record hatch
  `~/workspace/lumen-cel-capability-20261224/RECORD.md`).
- Drive skill: `ai-mcp-mcp-skill-over-mcp-async-drive-lumen`;
  pipes: `ai-mcp-mcp-skill-over-mcp-async-drive-lumen-pipes`;
  factory: `ai-mcp-mcp-skill-over-mcp-async-drive-lumen-sprite-to-3d`.

## Sibling skills

- `dev-cpp-vulkan-apply-tiger-style` — code form, validation,
  lifetime, swapchain discipline.
- `dev-vulkan-lumen-compute-simulation` — compute passes that
  join this skill's graph; bake patterns and twin proof.
- `dev-glsl-tiger-style-apply-tiger-style`,
  `dev-spirv-tiger-style-apply-tiger-style` — shader contracts
  and frozen `.spv` artefacts the pipelines consume.
- NSFW-side equivalents (separate tree, bloch lane law):
  `dev-vulkan-torogao-scene-tooling`,
  `dev-vulkan-torogao-compute-simulation`.

## Toolchain (primo, verified 2026-12-25)

- Vulkan SDK packages 1.4.370.0-1 (`pacman -Q`, primo);
  `vulkaninfo --summary` — loader 1.4.363, NVIDIA device API
  1.4.357, Intel Mesa 1.4.363.
- Captures: RenderDoc and apitrace present on primo.
- Gates: `VK_LAYER_KHRONOS_validation` + synchronisation
  validation; `spirv-val` on shipped modules (SPIR-V skill).

## Records

- Grill intake: hatch
  `~/workspace/vulkan-skills-intake-20261225/RECORD.md`
  (findings G1, G3, G4, G5; strike X2 on the render-pass idiom).
- Bake UV precedent (torogao B3): hatch
  `~/workspace/vulkan-top3-20261201/B3-RECORD.md`.
