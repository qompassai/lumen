//! Parity battery: the Rust port against the Lua original.
//!
//! The goldens were produced by running the original
//! `extension.lua` (the behavioural spec) under a stub of the
//! Aseprite Image/Color API on primo (Lua 5.5.1) — the original's
//! own arithmetic, not a re-derivation. Parity is asserted in the
//! census's form (cluster maps on fixture sprites) and in the
//! stronger pixel-exact form, plus the offsets bit-exactly.
//! Invariants pre-stated independently of the oracle:
//!
//! - Palette containment: every output colour is an input colour
//!   or fully transparent (a slice only substitutes texel colours;
//!   out-of-bounds samples read transparent).
//! - Dimensions: the output is the rotated bounding box the
//!   golden records — asserted through the golden comparison.

mod common;

use common::{ANGLES, FIXTURES, cluster_map, read_fixture, read_golden};
use lumen_pixels::{CleanRotateParams, TRANSPARENT, clean_rotate};

#[test]
fn oracle_parity_pixel_exact_and_cluster_maps() {
    let params = CleanRotateParams::default();
    for fixture in FIXTURES {
        let src = read_fixture(fixture);
        for angle in ANGLES {
            let angle_deg = angle.parse::<f64>().expect("angle parses");
            let out = clean_rotate(&src, angle_deg, &params).expect("rotation succeeds");
            let (golden, min_x, min_y) = read_golden(fixture, angle);
            assert_eq!(
                out.offset_x.to_bits(),
                min_x.to_bits(),
                "{fixture} @ {angle}: offset_x bits"
            );
            assert_eq!(
                out.offset_y.to_bits(),
                min_y.to_bits(),
                "{fixture} @ {angle}: offset_y bits"
            );
            assert_eq!(
                out.image, golden,
                "{fixture} @ {angle}: pixel-exact parity with the Lua oracle"
            );
            assert_eq!(
                cluster_map(&out.image),
                cluster_map(&golden),
                "{fixture} @ {angle}: cluster-map parity"
            );
        }
    }
}

#[test]
fn palette_containment_invariant() {
    let params = CleanRotateParams::default();
    for fixture in FIXTURES {
        let src = read_fixture(fixture);
        let mut palette: Vec<lumen_pixels::Rgba> = src.pixels().to_vec();
        palette.push(TRANSPARENT);
        palette.sort_unstable();
        palette.dedup();
        for angle in ANGLES {
            let angle_deg = angle.parse::<f64>().expect("angle parses");
            let out = clean_rotate(&src, angle_deg, &params).expect("rotation succeeds");
            for px in out.image.pixels() {
                assert!(
                    palette.binary_search(px).is_ok(),
                    "{fixture} @ {angle}: output colour {px:?} outside the input palette"
                );
            }
        }
    }
}
