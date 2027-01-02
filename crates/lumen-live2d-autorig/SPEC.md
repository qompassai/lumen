# lumen-live2d-autorig — SPEC

Clean-room auto-rig front end for lumen-live2d, rebuilt from the
estate grill record (Anime2.5DRig GRILL, 2026-12-29, §1.5 a–f,
§2 Keep 1–6). No third-party code, assets, or formats.

## Input (decision (i))

A named RGBA layer stack: in memory (`LayerInput`), or a
directory of PNGs (file stem = layer name, sorted by name) on
the CLI — the shape the estate's layer-decomposition output
takes. PSD container decoding stays with the engines' existing
ingest line; this crate carries no PSD parser.

## Pipeline

1. Name normalisation (NFKC-equivalent fold for fullwidth
   ASCII, lower-case, copy-suffix strip, squash) + the 29-slot
   alias/prior table as data (depth, group, physics class, fade
   class, split flag, cell size). Special cases: bare `mouth` →
   `mouth_open`; bare `hair` → front/back by draw order vs
   `face`. Unknown layers are reported with a guessed group
   (alpha centroid vs face box), never silently placed.
2. Alpha hygiene: components at alpha >16, keep ≥40 px, dilate
   keep-mask 3 px, zero the rest. Split-flagged slots split
   L/R by component centroid vs the face centre. Parts crop to
   alpha bbox + 2 px pad.
3. Measured anchors: face box/centroid; per-eye box, iris
   centroid (fallback `iris_from_eyewhite_centroid_<side>`),
   closed-eye line (fallback `closed_line_from_eye_box_62_<side>`
   = 62% down the eye box); mouth box/centroid (fallback
   `mouth_from_mouth_close`); neck pivot (centroid x, 85% down
   the neck box); body pivot at the canvas bottom; face-scale
   normaliser `faceWidth / 333`. Every fallback taken is named
   in the report.
4. Strands (hair ≤6/layer, sway ≤3): per-column silhouette
   bottom profile, box-smoothed k=41, prominence peaks,
   centre-line trace upward in 3 px steps, ≤16 points. Emitted
   as rig data (path with along-parameter u, root, tip, length)
   for a physics-authoring step to consume — decision (ii): no
   physics document is authored here.
5. Outlines: per-column top/bottom/centre at alpha threshold
   48 (centre = alpha-weighted for closed variants), k=5
   smoothed, part-local coordinates.
6. Mesh: regular grid, per-role cell sizes at a 1280 px canvas
   reference (mouth_open 5, eyes 7, face 15, back hair 22,
   default 26), painted-cell culling with 1 px bleed, midline-
   mirrored triangulation diagonal, 65,000 total vertex cap
   (cell scale grows until the cap and lumen-live2d's 32,767
   per-drawable cap both hold).

## Output

lumen-live2d's flat-rig `Spec` (unchanged form): one drawable
per part, `ParamAngleX` ∈ [-30, 30] bound to every drawable
with keyform x-shifts scaled by slot depth, plus a
`lumen-autorig-report/1` JSON report (classifications, parts,
anchors, strands, outlines, warnings, spec SHA-256) — the
shape the meister authoring surface consumes.
