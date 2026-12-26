# lumen-partfit

Layout estimation for AI-split illustration parts. Given a source
illustration and the part images an image model's layer split
emitted — at mismatched scales and positions — recover each part's
similarity transform (scale, rotation, translation) onto the
source, with a measured residual error per part.

Method (clean-room; the technique as described in the Live2D-like
census, hatch `live2d-like-census-20261225`):

1. FFT all-translations squared-error surface over the source,
   evaluated over a ladder of part scales; every rung's best
   placement is a candidate seed.
2. Median-error coordinate descent over (scale, rotation, tx, ty)
   from every candidate, so occluded pixels cannot drag the fit;
   the reported residual is the median plus a silhouette-boundary
   term, so a part parked inside a flat region cannot fake a
   clean fit.
3. Landmark least squares (Umeyama) for parts that are mostly
   occluded in the source — both eyes and the mouth carry the face.

Surfaces: the library (`lumen_partfit`) for code, and the `partfit`
binary for by-hand use:

```
partfit <source.png> <part.png> [more parts...] [--cap 0.10] [--landmarks <file>]
```

Standalone-gated crate (own workspace, own gate), on the boneguide
precedent:

```
cargo test --release
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```
