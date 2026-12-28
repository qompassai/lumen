# web/kit — the estate WebGPU runtime + packager, in-tree

Vendored copy of the estate WebGPU kit — the runtime closure
(runtime.js, glb.js, mat4.js, webgpu.js, shaders.js),
package-game.mjs, and the game-proof harness
(verify/game-proof.mjs) — folded into lumen under the
Owner's 2026-12-27 ruling: each engine tree carries its own
copy; there is no shared kit repo. Provenance: the kit of
record at hatch `~/workspace/webgpu-capability-20261226/kit/`
(historical record). The copies here were byte-identical to
it at fold time and are now lumen's own to evolve.

`lumen web build` drives package-game.mjs from here by
default (`--kit` overrides). This tree's proof:

    node web/kit/verify/game-proof.mjs --bundle <bundle-dir>

Hardware presentation on primo (Wayland, NVIDIA): pass
`--route wayland-hw` to the harness. The compositor must run
on ANGLE-Vulkan
(`--enable-features=Vulkan,VulkanFromANGLE,DefaultANGLEVulkan`,
carried in the harness's route set); under the default GL
compositor the NVIDIA driver rejects Dawn's Vulkan canvas
image at presentation and the device is lost in under a
second. Diagnosis and proof of record:
`GT10-PRESENT-ACCOUNT.md` in the corpus-build-gaps programme
home on hatch.
