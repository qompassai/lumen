# lumen-matslots

Semantic material slots + baked Color-ID mask for exported GLB assets.
Clean-room implementation for the lumen tree (gap commission item 1,
2026-12-25); it works on exported GLBs and never returns to the
factory or any spec.

## Contract

- Materials named `mat_*` are slots (an explicit assignment API can
  name slots for other materials).
- `bake` rasterizes each slotted primitive's triangles in UV space
  into an RGBA Color-ID mask, embeds the mask in the GLB as a PNG
  image + texture, and writes the slot table into root
  `extras.lumen_matslots`:
  `{ version, mask_texture, mask_image, mask_width, mask_height,
     slots: [{ name, material, id: [r,g,b,a] }] }`.
  ID colours pack slot ordinal+1 little-endian into (r, g, b),
  a = 255; background is [0, 0, 0, 0]. Unique by construction.
- `recolor` takes a GLB + slot→colour map and emits a NEW GLB
  (input untouched): base-colour texels are multiply-tinted only
  where the mask carries the slot's ID. A slotted material without
  a base-colour texture gets its `baseColorFactor` tinted instead,
  and the report names which path each slot took.
- In-engine tint contract: the slot table + mask are all a renderer
  needs for one-draw-call part tinting; `TintLookup` and
  `tint_pixel` are the CPU reference for that lookup and math.

All failures are named `MatError`s — malformed GLB, unknown slot,
mask/slot mismatch, unsupported construct — never panics.

## CLI

```
lumen-matslots bake    <in.glb> <out.glb> [--size N]
lumen-matslots recolor <in.glb> <out.glb> <slot=#RRGGBB>...
lumen-matslots slots   <in.glb>
```
