# Fixture provenance

Data files copied read-only from the upstream Recast Navigation
evaluation seat at pinned commit
`b4acaf060c35b1358733a6476f511097c87743f8` (zlib licence; upstream is
an oracle/study source only — no upstream code is used anywhere in
this crate):

- `nav_test.obj` — RecastDemo demo mesh (884 verts, 792 faces).
- `nav_mesh_test.txt` — RecastDemo TestCases path-query set for
  `nav_test.obj` (21 `pf` cases).
- `raycast_test.txt` — RecastDemo TestCases raycast set (4 `rc` cases).

Rasterisation / walkable-marking expectations in `tests/nav.rs` are
re-expressed from the upstream Catch2 test sources
(`Tests/Recast/Tests_Recast.cpp`) read as text at the same commit:
`rcCalcGridSize`, `rcMarkWalkableTriangles`,
`rcClearUnwalkableTriangles`, `rcRasterizeTriangles`.

Estate-authored fixture (not upstream):

- `hole_test.obj` — 12x12 m plate with a central 8x8 m pillar box,
  authored for round 4 (2027-01-01) so the walkable ring region's
  contour set carries a hole loop; exercised by
  `hole_fixture_merges_hole_loop_into_outline` in `tests/nav.rs`.
