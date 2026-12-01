# lumen-inbetween — autoinbetweening for the vector route

Landed `crates/lumen-inbetween` (workspace member) on top of the
Item 2 vector landing: deterministic autoinbetweening for
`lumen-vector-level/1`, commissioned as Item 7 of the OpenToonz
adaptation walk (Owner ruling 2026-12-01).

What it does:

- Correspondence between two key levels: style ID first, then
  greedy geometry cost (symmetric mean distance over polylines
  sampled at the renderer's flattening density). Every stroke is
  paired or named unmatched with a reason (`style-absent-in-other`,
  `no-eligible-partner`, `cost-above-threshold`, `partner-taken`,
  `segment-count-mismatch`). Nothing is silently dropped.
- Interpolation is anchor-wise at an exact `t` with easing as data.
  Segment-count-mismatched pairs interpolate only via the opt-in
  resample path; at `t = 0` / `t = 1` the output is the key level
  byte for byte.
- Outputs are generated candidates: each run emits a
  `lumen-inbetween-run/1` record (canonical JSON, hashed) listing
  inputs, parameters, the full correspondence, and every output
  marked `generated: true, accepted: false` by document hash. The
  vector format is field-strict with no metadata slot, so
  provenance lives in the run record, not a forked format field.

Evidence: `cargo test -p lumen-inbetween` 12/12 (endpoint identity,
twin-run byte-identity, planted unmatched/threshold/segment-count
controls, mid-t render vs stated math); clippy zero; fmt clean.
Trial: `cargo run -p lumen-inbetween --example trial -- <dir>`
(face + arm keys, tuft unmatched, t = 0.25/0.5/0.75).

Full record: `~/workspace/opentoonz-adaptation-20261201/ITEM7-RECORD.md`
(estate workspace, not this repo).
