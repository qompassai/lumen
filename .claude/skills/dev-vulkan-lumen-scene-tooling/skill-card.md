# Skill Card: dev-vulkan-lumen-scene-tooling

## Description: Build or review Vulkan scene tooling for lumen, the estate's game engine — render graphs with derived barriers, the four-rung descriptor ladder, determinism-safe pipeline strategy, budgeted streaming, and import conditioning (lightmap UVs included).

This skill is ready for use within the Owner's estate.

## Owner — the Owner

### License/Terms of Use: Apache-2.0

## Use Case: lumen scene production: structuring frames as graphs, choosing binding models and pipeline strategies per renderer generation, streaming assets inside a budget, and refusing under-conditioned assets at import instead of at render.

## Requirements / Dependencies:

- The estate Vulkan toolchain on primo (Vulkan SDK 1.4.370 packages); RenderDoc/apitrace for capture work
- Sibling skills: dev-cpp-vulkan-apply-tiger-style (code form), dev-vulkan-lumen-compute-simulation (compute passes and bakes), dev-spirv-tiger-style-apply-tiger-style (frozen shader artefacts)
- references/SCENE_TOOLING_GUIDE.md and references/estate-map.md in this skill

**Requires API Key or External Credential:** No

**Credential Type(s):** [None identified]

## Known Risks and Mitigations:

**Risk:** Hand-inserted barriers silently falsify the render graph's declarations

**Mitigation:** Barriers are graph-derived only; an out-of-graph barrier is a defect by rule, and synchronisation validation is the adversarial check

**Risk:** Building production on feedback-stage extensions (descriptor heap, shader objects) whose final form is not frozen

**Mitigation:** Both are evaluate-only — named-seat spikes behind device contracts; production waits for the KHR and a generation decision

**Risk:** Under-conditioned assets (missing lightmap UVs, incomplete mips) surface as render or bake failures mid-production

**Mitigation:** Import conditioning verifies per asset class and refuses by name before a scene may reference the asset

## Reference(s):

- Grill intake of record: hatch `~/workspace/vulkan-skills-intake-20261225/RECORD.md` (findings G1, G3, G4, G5)
- Khronos: Vulkan 1.4 release (2024-12-02); Roadmap 2026 and VK_EXT_descriptor_heap announcements (2026-01-23)

## Evaluation Summary:

Evals authored in `evals/evals.json` (4 scenarios: 2 application, 2 adversarial). Graded runs are not yet recorded; under D-1068 the skill is unrated until reviewer/independent records exist. No benchmark verdict is claimed.

## Skill Version: sha256:c3f0dd81e19c (content hash of SKILL.md at the authoring gate, 2026-12-25)

## Signature Status: UNSIGNED — no signature is attached. Estate skill signing waits for the estate root ceremony; this card records status only and asserts no signature.
