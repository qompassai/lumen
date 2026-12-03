# posed-envelope/3 — format specification

**Status:** format of record for pose-dependent garment
displacement (design of record:
`~/workspace/posed-envelope-pose-dependent-20261203/DESIGN.md`
§1.2, §4.2). A `/3` artefact is a *sidecar* to an adopted
garment: it adds a pose-evaluated correction field on top of
the garment's baked posed-envelope/2 static field. The garment
GLB is never modified by this format; a garment with no `/3`
artefact, or a `/3` artefact evaluated at the rest pose,
behaves exactly as the `/2` base.

An artefact is a directory of three files. Derivation never
exists at runtime: the artefact is a *frozen function* — pose
features → per-vertex bind-space delta field over a declared
region, factored as an SVD basis of delta fields × a tiny MLP
that predicts basis weights from the pose (the
deformer-approx/1 factorisation and artefact discipline,
adopted wholesale; the formats stay separate per DESIGN §4.2).

| file | content |
|---|---|
| `artefact.json` | canonical-JSON manifest: format id, garment GLB pin (sha256), base-field pin (`posed-envelope/2` `delta_sha256`), region (explicit vertex indices into the garment's vertex array), driving joint chain + input names, `fitted_states`, fitting scenes (name + freeze sha256), model metadata (k, hidden, feature dim, W1 seed, ridge λ, per-input fitted ranges), fit evidence (demands, ladder, weight ranges, max \|δ\|), payload hashes, and the declared G4-P envelope (null until set by the held-out tranche) |
| `basis.f64le` | k × R × 3 float64 little-endian delta fields (metres, bind frame), SVD order, region order = manifest region order. SVD sign convention: the largest-\|component\| entry of each basis vector is positive |
| `model.bin` | evaluator payload (layout below); embeds the **basis sha256** — the evaluator verifies the basis against this pin on every load and refuses (`PEN3-HASH`) on mismatch |

## Payload PEN3

```
magic "PEN3" | u32 version (=1) | u32 region_verts R | u32 basis k
u32 hidden H | u32 n_inputs (=9) | u32 feature_dim F (=27)
f64 in_lo[9] | f64 in_hi[9] | f64 in_scale[9]
f64 W1[F*H] | f64 W2[H*k]
u8 basis_sha256[32]
```

**Inputs** are rest-relative rotation-vector components of the
driving chain's joints, in chain order, axes (x, y, z) per
joint: `x_i = rotvec(q_i · conj(rest_i))_axis`. The chain is
declared in the manifest; for the Prima witness it is the left
arm (`mixamorig:LeftShoulder`, `mixamorig:LeftArm`,
`mixamorig:LeftForeArm`).

**Features.** Per input: `u = x / in_scale` with
`in_scale = max(|in_lo|, |in_hi|)` over the fitting frames;
expansion `φ = [u, u³, sin(πu)]` per input, concatenated in
input order (F = 3 × n_inputs = 27). Every expansion component
vanishes at `u = 0`.

**Network.** `h = tanh(φ · W1)`, `w = h · W2`. There are **no
bias terms anywhere** (b1 ≡ 0, b2 ≡ 0, structurally absent
from the payload). Combined with the vanishing expansion:
at the rest pose every input is 0, so `w(rest) ≡ 0`
identically and the evaluated field is exactly zero — bind
behaviour is untouched by construction (DESIGN §1.2).

**Fitted ranges.** `in_lo`/`in_hi` are the per-input min/max
over the fitting scenes' frames. A pose with any input outside
its fitted range, or non-finite, is refused (`PEN3-RANGE`,
naming the input). The evaluator never extrapolates; range
enforcement at clip binding is the consumer's venue for the
same refusal (DESIGN §1.2).

**Output.** The delta field `δ = Σ_k w_k · B_k` over the
region (R × 3 f64, metres, bind frame), added to bind
positions before skinning, on top of the baked `/2` field.

## Refusals (fail-closed, by name)

| code | condition |
|---|---|
| `PEN3-HASH` | `basis.f64le` sha256 ≠ the pin embedded in `model.bin`, or a payload hash ≠ the manifest pin |
| `PEN3-RANGE` | pose input outside its fitted range (naming the input), or non-finite |
| `PEN3-FORMAT` | unreadable/short payload, magic or version mismatch, basis size inconsistent with the declared layout, feature-dimension mismatch, manifest malformed |
| `PEN3-PIN` | garment GLB sha256 or base-field `delta_sha256` ≠ the manifest pins (consumer-side verification) |
| `PEN3-IO` | output write failure |

Refusals print `CODE: message` to stderr and exit 2 from the
CLI. Usage errors exit 64.

## Derivation (pinned algorithm; the artefact is the product)

Derivation is build-time lane tooling (`tools/derive_pen3.py`),
never runtime. Demands are collected on the `/2` successor
with the envelope/2 demand model (exit demands through blended
skin matrices, +1.0 mm bar, both arm shells); per-(vertex,
frame) oracle fields come from stacked least-squares solves;
the basis is the SVD of the oracle field matrix over grazing
frames with the sign convention above. The head is fitted as:
W1 drawn from splitmix64(seed = 20261203) uniforms via
Box-Muller, scaled 1/√F; W2 the ridge least-squares solution
over **all** fitting frames (projected weights, zero on
demand-free frames) with λ = 1e-6 · trace(ΦᵀΦ)/H. The k ladder
is recorded in the manifest; a k whose predicted max |δ|
exceeds 1.5× the oracle max |δ| is disqualified (tail
discipline, DESIGN §3 amendment).

## Determinism

The evaluator is dependency-free Rust (the manifest reader
uses serde_json), pure f64, single-threaded. Identical
artefact bytes + identical pose give byte-identical field
bytes on every host. The replay hash — SHA-256 over the
per-frame weight vectors' little-endian bits, in frame order —
is the parity instrument between bundled copies of the
evaluator.

## CLI

```
pen3-eval info    <artefact-dir>
pen3-eval eval    <artefact-dir> <x0>..<x8> <out.f64le>   one pose -> field
pen3-eval sweep   <artefact-dir> <grid.txt> <out.f64le>   one pose per line
                                                          (9 floats); prints
                                                          replay_sha256
pen3-eval verify  <artefact-dir> <garment.glb> <delta_sha256>
                                                          manifest pins vs
                                                          garment (PEN3-PIN)
```

## Admission discipline

An artefact is admitted only when the G4-P gate (DESIGN §2)
passes on its declared scene set with the correction inside
the evaluation, all six planted controls trip by name, and
the declared envelope is set from held-out numbers (the
held-out tranche), not from the in-sample fit. Bind G4 is
unchanged and runs first; a `/3` garment's bind census must
be line-identical to its base's.
