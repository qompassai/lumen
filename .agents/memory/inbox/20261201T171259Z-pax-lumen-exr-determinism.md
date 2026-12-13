# lumen-exr: EXR header determinism finding

Discovered building `crates/lumen-exr` (OpenToonz walk Item 14A,
landed in commit `8e1052e` on main, 2026-12-01).

The `exr` crate (1.74.x) stores custom header attributes in a
`HashMap` and its header writer iterates that map, so with two
or more custom attributes the byte order of attributes in the
file can vary between processes — twin-run byte-identity would
silently depend on hash-map iteration order. Cure, now the
crate's normative determinism rule: all mastering metadata
rides in exactly ONE custom attribute (`lumenMastering`, a
single canonical text value), the writer runs non-parallel,
rayon is not a dependency, and no timestamp/hostname is
written. Verified: twin writes in separate processes are
byte-identical (CLI exercise in ITEM14A-RECORD).

Also recorded for future lanes on this VM (not primo): the
root package's `ort-sys` build downloads prebuilt ONNX
binaries from cdn.pyke.io and currently gets HTTP 403, so
`cargo test -p lumen-mcp` cannot build here; and 13
lumen-ingest tests read the CMU corpus from primo-only paths
(`/home/phaedrus/.local/share/pax/ingest-corpus-cmu-20261130/`)
and fail with file-not-found anywhere else. Both are
environmental, pre-existing, and unrelated to lumen-exr.

Evidence: `~/workspace/opentoonz-adaptation-20261201/ITEM14A-RECORD.md`.
Validation: `cargo test -p lumen-exr -p lumen-render` on the
landing base (22 passed / 0 failed).
