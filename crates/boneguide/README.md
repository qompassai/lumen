# boneguide

Bone-guide chain construction as data + rules: a zero-dependency Rust
port of the Bone Guide Blender add-on's chain mechanism (Ingo Clemens
/ brave rabbit, GPL-3.0-or-later), built to the estate's MoCapkite
precedent. The mechanism — guide chains with a Bend shape
interpolation, segment- and joint-style bone construction, planar
re-orientation of existing chains, a symmetry system with persistent
chain identity, 18 side-identifier naming presets, and
control-widget assignment — is implemented as pure functions over a
versioned text specification. No Python code was copied; the rules
were re-derived from the original's measured behaviour (see
`../BONEGUIDE.md` for the study, the parity evidence, and every named
divergence).

## Formats

* `boneguide-guide/1` — input: one guide chain (reference points,
  Bend, primary/secondary axes, up), its symmetry / naming /
  controls settings, and a snapshot of the bones already in the
  armature. Coordinates are armature-local.
* `boneguide-rig/1` — output: the exact bone layout (names, parents,
  connection, head/tail, basis, control assignment, persistent
  `bone_guide_id` / `bone_guide_id_sibling` values) that a
  Blender-side consumer applies to a scene.

## CLI

```
boneguide build  <guide>   # guide/1 -> rig/1 on stdout
boneguide detect <guide>   # detect-mode guide -> detected chain data
boneguide emit   <rig>     # rig/1 -> canonical rig/1
```

Refusals print one named error line to stderr and exit nonzero.

## Consumer

`consumer/boneguide_consumer.py` applies a rig to a live Blender
scene and re-reads it byte-identically (spec → scene → re-read →
spec), and exports live armatures as guide snapshots so by-hand work
re-enters the spec world. `consumer/verify_roundtrip.py` runs the
whole fixture set through apply → re-read → compare, plus scene
parity against the original's measured baseline.

## Tests

```
cargo test          # parity (measured baseline) + adversarial + determinism
cargo fmt --check
cargo clippy --all-targets -- -D warnings
```

Fixtures under `fixtures/` were transcribed from the original's
measured behaviour by `fixtures/transcribe.py`; the study drivers
and dumps are the port record's evidence (`../BONEGUIDE.md`).
