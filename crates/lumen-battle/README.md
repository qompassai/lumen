# lumen-battle — battle/1, bundled by lumen

Lumen's self-contained bundle of the shared-core battle spec
**battle/1, version 1.0**. Authority: Owner ruling 2026-12-07
(F-SM-1 — the battle family is reclassified as an SFW mechanism
extract, so the SFW engine may bundle it; F-SM-3 — one shared-core
battle spec, versioned once, bundled by both engines; no parallel
per-engine tables).

- **Spec of record:** `SPEC.md` in this directory — a byte-identical
  copy of `specs/battle/1.0/SPEC.md` from the extraction→adaptation
  implementation programme (sha256
  `260720e707b6837bfe819305e9fe404d93e7bf18d1e43854e5b2177db940db03`).
- **Implementation:** `vendor/lumen-battle/src/lib.rs` — a Rust port
  of the spec's stdlib-only Python reference implementation
  (`reference/battle.py`, sha256
  `1a112411baf77b55868cd65d242ccc3b8e2b5ba04398b4f332a58aa3761d5832`),
  wired into the workspace through this crate's `[lib]` path, the
  same vendored shared-core shape as `lumen-facestate` and
  `lane-gate`. One porting note: unparseable input (invalid UTF-8 or
  invalid JSON) is refused `E_NON_CANONICAL` — it cannot be in
  canonical form; the Python reference raises a decode error there
  rather than a named code. Every other refusal is the spec's named
  code, raised at the same check as the reference.
- **Fixtures:** `tests/fixtures/` — the spec's 12 synthetic fixture
  tables and its 4 planted controls under `tests/fixtures/controls/`,
  copied byte-identically (Bloch: mechanism only; every value and
  name is synthetic). `tests/fixtures/expected_trace.json` is the
  canonical evaluator trace produced by the Python reference
  (`run_gates.evaluate_all()`, 1,275 bytes) over those fixtures.

**Independence.** This bundle is lumen's own copy. It has no
dependency on torogao, no path in it points outside lumen's tree,
and torogao's own bundling of battle/1 is a separate act on
torogao's side. Neither engine's bundle is a runtime dependency of
the other.

## Gate

```
cargo test -p lumen-battle
```

The conformance suite (`tests/conformance.rs`) mirrors the spec's
gate runner: G1 round-trip byte-identity for all 12 fixtures plus
cross-table/case reproduction, G2 twin-run determinism and
byte-identity against the Python reference trace, and G3 — the four
planted controls refused with `E_FIX_PRODUCT_MISMATCH`,
`E_BUFF_STACK_EXCEEDS_SERIES_MAX`, `E_RESCALE_DISCIPLINE_SCALED`,
and `E_NEGATIVE_FRAMES`. The controls run in the same session as
the clean gates (verifier clause): a clean run without its controls
is UNVERIFIED, not PASS.
