//! canon1 — the canonical geometry normalisation (DESIGN section 8.1), a
//! faithful port of the publisher's vendored `canonical.py`:
//!
//! evaluated world-space geometry is centred on its full-bbox midpoint and
//! uniformly scaled by 1 / max-extent into the unit box [-0.5, 0.5]^3 (the
//! max-extent axis exactly spans it); a degenerate bbox (max extent <= EPS)
//! keeps scale 1.0 so the transform stays invertible. The composed matrix
//! is `S(1/scale) @ T(-centre)`.
//!
//! `gf.tex` displacement is the one absolute quantity and is NOT
//! canon1-scaled (GRAMMAR section 1.3); this module has no texture role.

/// The canon version this module implements.
pub const CANON_VERSION: &str = "canon1";

/// The degenerate-bbox epsilon of the vendored original.
pub const EPS: f64 = 1e-9;

/// `(center, scale)` of the canon1 unit-box normalisation for a bounding
/// box: `p' = (p - center) / scale` maps the full axis-aligned bbox into
/// [-0.5, 0.5]^3.
pub fn norm_from_bounds(bbox_min: [f64; 3], bbox_max: [f64; 3]) -> ([f64; 3], f64) {
    let mut center = [0.0; 3];
    let mut scale = 0.0_f64;
    for i in 0..3 {
        center[i] = (bbox_min[i] + bbox_max[i]) / 2.0;
        scale = scale.max(bbox_max[i] - bbox_min[i]);
    }
    if !(scale > EPS) {
        scale = 1.0;
    }
    (center, scale)
}

/// The 4x4 world matrix applying canon1: `S(1/scale) @ T(-center)`,
/// row-major, as the vendored original composes it.
pub fn compose_norm_matrix(center: [f64; 3], scale: f64) -> [[f64; 4]; 4] {
    let inv = 1.0 / scale;
    [
        [inv, 0.0, 0.0, -center[0] * inv],
        [0.0, inv, 0.0, -center[1] * inv],
        [0.0, 0.0, inv, -center[2] * inv],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

/// The canon1 normalisation matrix for a bounding box, in one call.
pub fn norm_matrix(bbox_min: [f64; 3], bbox_max: [f64; 3]) -> [[f64; 4]; 4] {
    let (center, scale) = norm_from_bounds(bbox_min, bbox_max);
    compose_norm_matrix(center, scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_cube_is_identity() {
        let (c, s) = norm_from_bounds([-0.5, -0.5, -0.5], [0.5, 0.5, 0.5]);
        assert_eq!(c, [0.0, 0.0, 0.0]);
        assert_eq!(s, 1.0);
    }

    #[test]
    fn degenerate_bbox_keeps_scale_one() {
        let (c, s) = norm_from_bounds([1.0, 2.0, 3.0], [1.0, 2.0, 3.0]);
        assert_eq!(c, [1.0, 2.0, 3.0]);
        assert_eq!(s, 1.0);
    }

    #[test]
    fn max_extent_axis_spans_the_box() {
        let m = norm_matrix([0.0, 0.0, 0.0], [2.0, 1.0, 1.0]);
        // centre (1, .5, .5), scale 2 -> x maps 0->-0.5, 2->0.5
        assert_eq!(m[0], [0.5, 0.0, 0.0, -0.5]);
        assert_eq!(m[1], [0.0, 0.5, 0.0, -0.25]);
    }
}
