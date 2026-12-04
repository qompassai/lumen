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

## Payload DFA3 (two inputs: pose angle + contact phase; Tranche 4a)

```
magic "DFA3" | u32 version (=3) | u32 n_inputs (=2)
f64 theta_min | f64 theta_max | f64 contact_min | f64 contact_max
u32 feature_dim F (=8) | u32 hidden | u32 n_regions
per region: u32 R | u32 k | f64 cmean[k] | f64 cstd[k]
            f64 W1[F*hidden] | f64 b1[hidden] | f64 W2[hidden*k] | f64 b2[k]
u8 basis_sha256[32]   (over basis.f64le: per-region blocks concatenated)
```

Contact-phase deformation (two-body touch: indentation + volume-
preserving rim bulge) is carried **only** because the contact phase is
an explicit declared input — the physiology carriage rule. Features are
the DFA2 8-feature shape with x2 = normalised contact phase. No coupled
envelope: the contact input is independent, bounded by its own declared
range, refused by name (`contact_phase`) outside it.

## Payload DFA4 (exemplar retrieval; Tranche 4b)

```
magic "DFA4" | u32 version (=4) | u32 n_inputs (1|2)
per input: f64 min | f64 max | f64 dist_scale
u32 n_exemplars E | u32 n_regions
per region: u32 R
f64 poses[E * n_inputs]        (exemplar-major)
u8 basis_sha256[32]   (over basis.f64le: for e in E, for each region,
                       that region's R*3 field for exemplar e)
```

The Nearest-Neighbor-model analogue for deformation classes a smooth
basis represents badly (high-frequency folds): evaluation returns the
frozen field of the nearest exemplar in weighted normalised pose
distance (`sum_i ((q_i − p_i)·scale_i)²`), ties broken by lowest
exemplar index. No MLP, no blending — the returned field is one of the
frozen exemplar fields verbatim. Range refusal names the input
(`input_0`, `input_1`, …).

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
deform-eval info3  <artefact-dir>                          DFA3 summary
deform-eval eval3  <artefact-dir> <theta> <contact> <out.f64le>
deform-eval sweep3 <artefact-dir> <grid.txt> <out.f64le>   DFA3 pose list ("theta contact" per line)
deform-eval info4  <artefact-dir>                          DFA4 summary
deform-eval eval4  <artefact-dir> <input...> <out.f64le>   DFA4 nearest-exemplar field
deform-eval sweep4 <artefact-dir> <grid.txt> <out.f64le>   DFA4 pose list (one query per line)
```

## The trainer: `deform-train` (second binary in this crate)

Training is offline and lives in the same crate so the frozen artefact
and its producer can never drift apart (the dual-usability pair: the
evaluator is the runtime surface, the trainer the authoring surface;
both are code surfaces, deterministic and inspectable).

```
deform-train <package-dir> <out-artefact-dir>
```

A **training package** is a directory: `train.json` (the spec) plus
`poses.f64le`, `samples.f64le`, `validation_poses.f64le`,
`validation.f64le` (f64 little-endian; samples are per-region blocks).
Every data file is sha256-pinned inside `train.json` and verified
before any use. The spec declares: format (`deformer-approx/1`), class
(DFA1|DFA2|DFA3|DFA4), inputs (names + ranges; DFA2 adds the coupled
envelope), regions (explicit vertex indices), seed, epochs, hidden
size, the basis-count ladder, the gate bars
(`gate.max_m / rms_m / rel`), and — required for the MLP classes,
with no default — `rest_anchor_copies` and `rest_pose` (the rest
anchor is load-bearing for the rest-pose gate; a missing field
refuses `TRAIN-FORMAT` rather than silently training unanchored).

The trainer fits each region by SVD of the training delta fields
(covariance eigendecomposition by default; a package may opt into
the Gram side with `"svd_path": "gram"` -- eigendecomposition of
D D^T at sample-count cost, recovering the same singular vectors
(zero-energy components completed with a fixed orthonormal
complement),
for regions whose dimension dwarfs the sample count) + the
format's tiny MLP (full-batch
Adam), tries ladder entries in ascending order, and freezes the first
artefact whose **validation** measurement passes the declared gate —
or refuses and freezes nothing. DFA4 freezes the exemplar set verbatim
after the same validation. Fitting is deterministic: fixed seed,
fixed iteration order, no wall-clock or thread nondeterminism; a twin
run over the same package produces byte-identical artefact files.

Trainer refusals (stderr `CODE: message`, exit 2, nothing frozen):

| code | condition |
|---|---|
| `TRAIN-FORMAT` | spec unreadable / not JSON / a required field missing or mistyped |
| `TRAIN-SPEC` | format or class unknown; an input range empty (min ≥ max); empty ladder; epochs/hidden ≤ 0; rest-pose width ≠ input count; DFA2 envelope missing; a ladder k above the region dimension |
| `TRAIN-HASH` | a package file's sha256 ≠ its pin in the spec |
| `TRAIN-SHAPE` | a data file's byte length ≠ the declared layout (poses, samples, validation) |
| `TRAIN-NONFINITE` | a non-finite value in poses or samples (file, region and flat index named) |
| `TRAIN-RANGE` | a train/validation pose outside the declared ranges or the DFA2 coupled envelope (input and pose index named) |
| `TRAIN-EMPTY` | zero training or zero validation samples |
| `TRAIN-DEGENERATE` | a region's training field is identically zero (nothing to fit); DFA4 with fewer than 2 exemplars |
| `TRAIN-DUPPOSE` | DFA4 exemplar poses coincide (normalised distance < 1e-12) |
| `TRAIN-GATE` | no ladder entry passes the validation gate; `ladder-results.json` is written to the output dir as evidence, no artefact is frozen |
| `TRAIN-IO` | package read / artefact write failure |

## Admission discipline (programme-level, stated for consumers)

An artefact is admitted only when an independent harness — not the
trainer — measures held-out error against its named teacher under the
gate bars stated in its manifest, with planted controls (tamper →
`DEFORM-HASH`; sabotage → the error gate must trip; twin-run byte
identity; rest-pose bound; teacher sanity; range refusal). The evaluator
in this crate is the runtime half of that discipline; the harness and
trainer live with the programme of record, not in this bundled copy.
