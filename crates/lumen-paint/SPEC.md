# lumen-paint/1 — frozen-spec stroke op-log (estate spec, written first)

Clean-room rebuild of the p5.brush stroke mechanism from the grill
record only (hatch `~/workspace/grill-intake-20261229/p5-brush/GRILL.md`
§2 keep items 1–6). No upstream code was opened or copied. Spectral
Kubelka–Munk compositing and watercolour fill are REFERENCE-ONLY and
are not part of this spec; the v1 composite is plain alpha-over.

## Document shape

```json
{
  "format": "lumen-paint/1",
  "canvas": { "width": 64, "height": 64 },
  "ops": [ { "op": "stroke", ... } ]
}
```

Canonical serialisation: the document is converted to a JSON value
(object keys sort alphabetically), serialised with no whitespace,
floats in shortest round-trip form. The freeze hash is the SHA-256 of
those bytes. Parsing is fail-closed: any rule below that is violated
refuses the whole document with a named error, and nothing renders.

Bounds: canvas width/height in 1..=8192. Colour is `[r,g,b,a]` bytes.
All floats must be finite. Per-piece `pressure` and envelope values
must lie in [0, 2]. A custom pressure table has exactly 257 entries,
each in [0, 2] (a value outside is `PaintError::PressureCurveOutOfRange`).

## Brush record

Fields: `name, weight, scatter, sharpness, grain, opacity, spacing,
pressure, type, rotate, marker_tip`.

- `type` is one of `default | marker | spray | custom | image`.
- `rotate` is one of `none | random | natural` (stamp rotation mode).
- `pressure` names the brush's default pressure model
  (`bump | custom | linear`); the stroke's own pressure model (below)
  is authoritative for rendering.
- Units: 1 weight unit = 10 canvas px at density 1, so the tip
  diameter is `weight * 10 * pressure_value` px. The step distance is
  `spacing * tip_diameter_at_pressure_1`; step count per piece is
  `round(length / step_distance)`, hard-capped at 10,000,000 steps per
  stroke (`PaintError::StepCapExceeded`).

The 11 standard brushes are data rows in this space. Two rows carry
values named by the grill record (charcoal: weight 0.35, scatter 1.5,
spacing 0.03; spray: type spray, scatter 6, spacing 0.5); the rest are
estate-authored rows in the same space.

## Path pieces and steps

A stroke is a list of pieces:

- `{"kind":"line","from":[x,y],"to":[x,y],"pressure":p}`
- `{"kind":"arc","center":[x,y],"radius":r,"start":a,"sweep":s,"pressure":p}`
  (angles in radians, length = |sweep| * radius, radius must be > 0)

Steps walk each piece at the step distance. Every step carries
`(seed, global_step_index)` into a splitmix64 hashed PRNG
(`hash01(seed, index, salt)`), so scatter offsets, alpha jitter and
stamp rotations are deterministic per seed and replay byte-identically.

Per-step scatter: offset distance `scatter * tip_radius * sqrt(u1)`,
angle `2 * pi * u2`. For `spray`, the scatter disc is the tip itself:
dots of radius `0.15 * tip_radius` land anywhere in
`scatter * tip_radius`.

Alpha rule: `default` and `spray` use `opacity` directly; other types
use `opacity / min(weight, 1.3)`, clamped to [0, 1]. A per-step jitter
multiplies alpha by `1 + (u - 0.5) * grain`.

End caps: for `marker`, `custom` and `image` brushes, each stroke end
gets 9 extra steps at the end point, with a linear pressure ramp of
0.85, 0.8875, ..., 1.15 times the end pressure and 8x alpha (clamped),
simulating the nib soaking where it rests.

## Pressure — one home

Pressure is a function of arc-length distance `d` along the whole
stroke (total length `L`), multiplied by the piece pressure and by the
stroke's per-path pressure envelope (piecewise-linear points
`[[t, v], ...]` over t in [0, 1]; empty = 1.0).

- **Bump** (the Rust formula in `pressure.rs` is the single home; the
  shader texts carry the same constants and a test asserts equality):
  let `pd = peak * L` and the base half-width `hw = L / 2`. For
  `d < pd`, `x = (d - pd) / (hw * 1.2)`; for `d >= pd`,
  `x = (d - pd) / (hw * 0.8)`.
  `value = min + (max - min) / (1 + |x|^exponent)`.
  The asymmetric half-width factors are 1.2x before the peak and
  0.8x after it, applied to the one common base, so the trailing
  side is always steeper (constants `BUMP_HW_BEFORE = 1.2`,
  `BUMP_HW_AFTER = 0.8`).
  Authoring from a seed: `peak = 0.2 + 0.6 * hash01(seed, 101)`,
  `exponent = 2 * (3 + 0.5 * hash01(seed, 102))`, `min = 0.25`,
  `max = 1.0`.
- **Custom**: a 257-entry table sampled by linear interpolation at
  `t * 256`.
- **Linear**: `min + (max - min) * t` (end-cap ramps use this shape).

## Rasterisation and composite

Dots (types `default`, `spray`): a soft procedural disc; the edge is
`1 - smoothstep(sharpness_edge)` over normalised radius, modulated by
per-pixel grain hash (paper specks). Markers use a stadium SDF nib:
axis perpendicular to travel, half-length `r * (1 - marker_tip)`, cap
radius `r * marker_tip`.

Stamps (types `custom`, `image`): one textured quad per step. The tip
texture is a 32x32 deterministic procedural tip generated from the
stroke seed (radial falloff x hashed grain; the texture alpha is the
ink density). Rotation: `none`, `random` (hashed per step), or
`natural` (the path heading).

Steps accumulate into an f32 brush mask by alpha-over
(`m += a * (1 - m)`); then one alpha-over composite pass per stroke
colour writes the mask into the RGBA8 canvas:
`out = colour * (colour_a * m) + canvas * (1 - colour_a * m)` per
channel, alpha composed the same way against colour alpha 1.

Density: rendering at density `k` scales canvas size, coordinates and
weight by `k`. The pattern is a pure geometric scaling, so the
downsampled (box-averaged) alpha matches density 1 within the gate
tolerance stated in the tests (mean |delta alpha| <= 0.02, total-ink
relative deviation <= 5%), stated before measuring.

## Hatching

`hatch` rotates a polygon (list of contours) into scan space by
`-angle`, builds one flat edge list across all contours, sweeps
scanlines starting at spacing `dist` apart (each next spacing
multiplied by `1 + gradient`), pairs crossings by the even-odd or
non-zero winding rule, rotates the segments back, and emits each
segment as a line piece of a stroke op. `dist` must be >= 1e-6 and
finite, else `PaintError::HatchSpacingTooSmall`; the sweep is capped
at 100,000 scanlines (`PaintError::HatchLineCapExceeded`).
