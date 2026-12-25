# Clip corpus freeze — lumen G-1 corpus of record (cure F-2)

Frozen 2026-12-25 (Phase 2 continuation, grill finding F-2).

- **Contents:** 64 native blend-spec files, `spec-00.json` …
  `spec-63.json`, each the canonical serialisation of one
  `BlendSpec` (`lumen-blend-spec/1`), plus `MANIFEST.sha256`
  (per-file SHA-256, `sha256sum` format).
- **Freeze hash** (SHA-256 of `MANIFEST.sha256`):
  `f23a9ec1fd90b1a6c5004a0b06d074e34603a754f0ede825bf2a6b5f888723c7`
- **Generator provenance:** `lumen_phase2::corpus::corpus_spec(i)`
  for `i` in 0..64 — a pure function of the spec index (the
  F-1 cured design: contact curves varying per spec and per
  clip across three clips — walk/wave/step — with blend
  boundaries at 50,000 µs and 120,000 µs). No clock, no
  randomness, no external seed. Files were written once by a
  one-shot generator binary over `corpus_spec` +
  `spec_bytes`, since removed.
- **Honesty pin:** the provenance test
  `frozen_corpus_matches_generator_and_manifest`
  (`crates/lumen-phase2/tests/corpus.rs`) asserts the
  generator still reproduces every frozen file byte-exactly,
  that every manifest hash matches its file, and that this
  record carries the freeze hash above.
- **Use:** the G-1 measure leg (`lumen-phase2-measure`) runs
  over these files (file-driven mode is the gate run). The
  planted control spec is NOT part of the frozen corpus; it
  lives in `corpus::control_spec` and is excluded from the
  gate statistics.
