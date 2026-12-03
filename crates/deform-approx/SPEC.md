# deformer-approx/1 — format specification (bundled copy)

**Status:** format of record for the estate ML-Deformer analogue (clean-room:
offline training of a neural approximation to expensive deformation from
sample poses + ground-truth deformed geometry; runtime inference drives
vertex deltas as a corrective over skinning). The mechanism is rebuilt from
published documentation in Rust, outside any engine; no engine code is
copied or carried.

An artefact is a directory of three files. Training never exists at
runtime: the artefact is a *frozen function* — pose parameters → per-vertex
delta field, factored as an SVD basis of delta morphs × a tiny MLP that
predicts morph weights from the pose.

| file | content |
|---|---|
| `artefact.json` | canonical-JSON manifest: format id, character artefact pin (sha256 of the source GLB), region rule + explicit vertex indices, input spec (joints, axes, ROM ranges, source), model metadata (basis count, hidden size), teacher id, training provenance (sample counts, seed, chosen-k ladder result), physiology fields carried, gate thresholds, payload hashes |
| `basis.f64le` | k × R × 3 float64 little-endian delta morphs (metres, bind frame), SVD order; DFA2: per-region blocks concatenated in region order |
| `model.bin` | evaluator payload (layouts below); embeds the **basis sha256** — the evaluator verifies the basis against this pin on every load and refuses (`DEFORM-HASH`) on mismatch |

## Payload DFA1 (single input, single region)

```
magic "DFA1" | u32 version (=1) | u32 region_verts R | u32 basis k | u32 hidden
f64 theta_min | f64 theta_max
f64 coeff_mean[k] | f64 coeff_std[k]
f64 W1[3*hidden] | f64 b1[hidden] | f64 W2[hidden*k] | f64 b2[k]
u8 basis_sha256[32]
```

Features for input θ: `x = (θ − min)/(max − min)`, features
`[x, sin(πx), x²]`; hidden layer is tanh; output coefficients are
de-standardised (`c·std + mean`) and blend the basis linearly.

## Payload DFA2 (two inputs, per-region bases)

```
magic "DFA2" | u32 version (=2) | u32 n_inputs (=2)
f64 theta_min | f64 theta_max | f64 phi_min | f64 phi_max
f64 ext_knee | f64 ext_slope | f64 flex_knee | f64 flex_slope
u32 feature_dim F (=8) | u32 hidden | u32 n_regions
per region: u32 R | u32 k | f64 cmean[k] | f64 cstd[k]
            f64 W1[F*hidden] | f64 b1[hidden] | f64 W2[hidden*k] | f64 b2[k]
u8 basis_sha256[32]   (over basis.f64le: per-region blocks concatenated)
```

Features: normalised `x1` (θ), `x2` (φ) →
`[x1, sin(πx1), x1², x2, sin(πx2), x2², x1·x2, sin(πx1)·x2]`. Each region
has its own MLP and basis; where regions overlap on a vertex the consumer
contract sums the fields.

**Coupled admissible envelope.** The θ limit depends on φ:
`lim = theta_max − ext_slope·max(0, −φ − ext_knee) − flex_slope·max(0, φ − flex_knee)`.
Poses inside both per-joint ranges but above the coupled limit are refused
(biarticular envelope); poses exactly on the limit evaluate.

## Refusals (fail-closed, by name)

| code | condition |
|---|---|
| `DEFORM-HASH` | `basis.f64le` sha256 ≠ the pin embedded in `model.bin` |
| `DEFORM-RANGE` | input outside the trained range — per-joint (naming the joint), or beyond the DFA2 coupled envelope, or non-finite. **The evaluator never extrapolates silently** — a deliberate estate strengthening over the reference mechanism's known failure shape |
| `DEFORM-FORMAT` | unreadable/short payload, magic or version mismatch, basis size inconsistent with the declared layout, feature-dimension mismatch |
| `DEFORM-IO` | output write failure |

Refusals print `CODE: message` to stderr and exit 2. Usage errors exit 64.

## Determinism

The evaluator is dependency-free Rust, pure f64, single-threaded.
Identical artefact bytes + identical input give byte-identical output
bytes, on every host that builds this source (the parity contract in
PARITY.md exists to prove exactly that, continuously).

## CLI

```
deform-eval info   <artefact-dir>                          DFA1 summary
deform-eval eval   <artefact-dir> <theta> <out.f64le>      DFA1 single pose
deform-eval sweep  <artefact-dir> <grid.txt> <out.f64le>   DFA1 pose list (one theta per line)
deform-eval info2  <artefact-dir>                          DFA2 summary
deform-eval eval2  <artefact-dir> <theta> <phi> <out.f64le>
deform-eval sweep2 <artefact-dir> <grid.txt> <out.f64le>   DFA2 pose list ("theta phi" per line)
```

## Admission discipline (programme-level, stated for consumers)

An artefact is admitted only when an independent harness — not the
trainer — measures held-out error against its named teacher under the
gate bars stated in its manifest, with planted controls (tamper →
`DEFORM-HASH`; sabotage → the error gate must trip; twin-run byte
identity; rest-pose bound; teacher sanity; range refusal). The evaluator
in this crate is the runtime half of that discipline; the harness and
trainer live with the programme of record, not in this bundled copy.
