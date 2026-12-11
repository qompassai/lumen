# Attribution

The parallax mechanism implemented in this crate — the named-plane
layer structure, the per-axis scroll (depth) factors, the
horizontal tiling rule, and the phase-variant organisation — is
adapted from:

Backgrounds by Pixel Dreamer Studio - https://pixeldreamerstudio.itch.io

"Asian Fantasy Parallax Backgrounds Vol 1" by Pixel Dreamer Studio
is licensed under CC BY 4.0
(https://creativecommons.org/licenses/by/4.0/). Credit as requested
by the author: "Pixel Dreamer Studio", with the link above kept.

No artwork from the source is included in this crate. Planes refer
to artwork by opaque reference strings only; the source's layer
names and scroll factors are mechanism data, reproduced in the
acceptance battery (`tests/battery.rs`) as the behavioural spec.
