//! Determinism battery (D-1397): twin runs of the rotation over
//! every fixture and angle produce byte-identical rasters and
//! bit-identical offsets, and a run with a copied parameter set
//! agrees with the original run.

mod common;

use common::{ANGLES, FIXTURES, read_fixture};
use lumen_pixels::{CleanRotateParams, clean_rotate};

#[test]
fn twin_run_byte_identity() {
    let params = CleanRotateParams::default();
    for fixture in FIXTURES {
        let src = read_fixture(fixture);
        for angle in ANGLES {
            let angle_deg = angle.parse::<f64>().expect("angle parses");
            let first = clean_rotate(&src, angle_deg, &params).expect("first run");
            let second = clean_rotate(&src, angle_deg, &params).expect("second run");
            assert_eq!(
                first.image, second.image,
                "{fixture} @ {angle}: twin-run raster"
            );
            assert_eq!(
                first.offset_x.to_bits(),
                second.offset_x.to_bits(),
                "{fixture} @ {angle}: twin-run offset_x"
            );
            assert_eq!(
                first.offset_y.to_bits(),
                second.offset_y.to_bits(),
                "{fixture} @ {angle}: twin-run offset_y"
            );
            let copied = CleanRotateParams { ..params };
            let third = clean_rotate(&src, angle_deg, &copied).expect("third run");
            assert_eq!(
                first.image, third.image,
                "{fixture} @ {angle}: copied-params run"
            );
        }
    }
}
