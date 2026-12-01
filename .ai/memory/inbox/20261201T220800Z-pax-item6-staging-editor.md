# Item 6 editor gap-build: lumen-staging-editor + lumen-editor-core (2026-12-01)

- The multiplane construct (Item 6, `lumen-multiplane/1`) now has its
  graphical hand surface: the `lumen-staging-editor` crate (Slint, the
  estate 1.19.1 pin), landed on main as `af30903e`. Every staging
  mutation is a named command on an inspectable stack; the bin mirrors
  the exposure editor's wiring pattern.
- The command-stack protocol is factored once into the new
  `lumen-editor-core` crate (Document/Command traits + CommandStack:
  clone-validate-commit, undo/redo, entry view). The exposure,
  composite and plastic editors keep their own stack implementations
  and adopt the core at their next material revision (the
  command-stack standard's adoption posture — no retrofit campaign).
- Durable protocol finding: a command stack over a freezable document
  must thaw BEFORE validating. A frozen document's freeze block
  mismatches the moment any edit lands, so validate-before-thaw makes
  frozen documents uneditable (LMN-MP-FREEZE-MISMATCH). Freeze is a
  pipeline seal, not edited state; undo never resurrects a seal.
- The editor holds the document Value, not a re-serialised typed
  model: the typed model normalises omitted `interp` to "linear", so
  a model round-trip would change canonical bytes. The typed
  Multiplane is kept as a refreshed read model only.
- Trial evidence: the MoonDeep restage scene, staged entirely through
  editor commands, is byte-identical to the data-authored document,
  resolves identically at every frame, and composites pixel-identical
  frames (tests/trial.rs in lumen-staging-editor).
