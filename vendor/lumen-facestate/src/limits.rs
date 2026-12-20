//! Bounds for the facestate formats, lifted with the
//! module from torogao-format's `limits` (only the
//! facestate section crosses — the rest of that module
//! bounds surfaces lumen did not lift). Names and values
//! are the format's own; a bound is part of the format
//! contract, identical in both engines' bundles.

// Facestate bounds (facestate-recipes/1, facestate-lipsync/1).
/// Maximum facestate document size, in bytes (16 MiB).
pub const FACESTATE_BYTES_MAX: usize = 16_777_216;
/// Maximum channels on one Fac_ panel census.
pub const FACESTATE_PANEL_CHANNELS_MAX: usize = 512;
/// Maximum recipes in one recipe table.
pub const FACESTATE_RECIPES_MAX: usize = 256;
/// Maximum viseme anchors on one line sequence.
pub const FACESTATE_ANCHORS_PER_LINE_MAX: usize = 4096;
/// Maximum baked keys on one lip-sync line (ten minutes at
/// 60 Hz).
pub const FACESTATE_KEYS_PER_LINE_MAX: usize = 36_000;
/// Maximum channels on one baked lip-sync line.
pub const FACESTATE_LINE_CHANNELS_MAX: usize = 512;

// DFEC mechanism bounds (gesture matrix / affected mask,
// 2026-12-19): the mask's work bounds — every loop in the
// rasterizer is bounded by one of these caps.
/// Maximum vertices in a DFEC mask input.
pub const DFEC_VERTICES_MAX: usize = 1_048_576;
/// Maximum triangles in a DFEC mask input.
pub const DFEC_TRIANGLES_MAX: usize = 2_097_152;
/// Maximum thumbnail pixels a DFEC mask may cover.
pub const DFEC_PIXELS_MAX: usize = 67_108_864;
