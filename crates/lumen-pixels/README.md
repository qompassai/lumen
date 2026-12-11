# lumen-pixels

Deterministic sprite pixel operations for the estate's sprite
pipeline — a self-contained shared-core crate (no engine
dependencies): lumen owns the tree, and lumen and torogao each
bundle and consume it independently.

Every operation is a pure function of its inputs (D-1397): same
image + parameters → byte-identical output.

## Operations

- `clean_rotate` — CleanEdge cluster-preserving rotation. Rust
  re-authoring of the mechanism in "Clean Rotate for Aseprite"
  v1.0.0 (Cody Claus / Astropulse, Gumroad run-2 item RUN2-31)
  from its Lua behavioural spec; the Lua is read-only spec and
  never ships. Parity: pixel-exact against the original running
  under a stub Aseprite API on the fixture battery in
  `fixtures/` (inputs + oracle goldens), plus palette-containment
  and cluster-map invariants.

The Adopt Pixels denoise port (RUN2-30) composes here as a
sibling module when its lane lands; composition is a separate
act from either port.
