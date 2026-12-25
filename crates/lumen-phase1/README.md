# lumen-phase1

Lumen's Phase 1 capability core (engine capability programme,
DESIGN §6 Phase 1), implemented in lumen's own tree and idiom
from the shared behaviour specification — no code is shared
with the other engine's tree.

- `register` — register election for `lumen-production-spec/1`:
  REQUIRED, part of the spec hash, refused by name
  (`MissingRegister` and the contamination refusals (a)–(f)).
- `blend` — the deterministic blending layer (D-1397): clips,
  weight curves, normal/additive modes, transition windows,
  NLA tracks as data; compile is a pure function to a frozen,
  hashed output.
- `ik` — two-bone analytic IK and chain IK (fixed-iteration
  CCD) as spec-level constraints the compiler solves.
- `core` — the pure decide() capability core and the one
  command stack (`spec.validate`, `blend.compile`, `ik.solve`,
  `register.check`).
- Three faces over the one stack: `lumen-phase1-cli`
  (headless), `lumen-phase1-tui` (terminal face, line-drivable),
  `lumen-phase1-gui` (the Phase 2 editor foundation as a
  MINIMAL command-stack shell — a shell, not the full editor).
  The MCP face is a recorded residual (see the parity ledger,
  `docs/programme/parity-ledger.md`).

Gates: `cargo test -p lumen-phase1` (register battery,
blend/IK battery, three-face parity battery).
