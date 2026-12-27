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
