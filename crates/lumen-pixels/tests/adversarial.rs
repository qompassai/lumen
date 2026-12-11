//! Adversarial battery: the typed-error surface. Invalid inputs
//! are refused with ordinary control flow and the exact error —
//! never a panic, never a silent clamp.

use lumen_pixels::{CleanRotateParams, PixelsError, RgbaImage, clean_rotate};

fn one_pixel() -> RgbaImage {
    RgbaImage::new(1, 1, vec![[255, 0, 0, 255]]).expect("1x1 image is valid")
}

#[test]
fn non_finite_angles_are_refused() {
    let src = one_pixel();
    let params = CleanRotateParams::default();
    for angle in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let err = clean_rotate(&src, angle, &params).expect_err("non-finite angle refused");
        assert!(
            matches!(err, PixelsError::NonFiniteAngle { .. }),
            "angle {angle}: got {err:?}"
        );
    }
}

#[test]
fn image_shape_contract_is_enforced() {
    assert_eq!(
        RgbaImage::new(0, 4, vec![]).expect_err("zero width refused"),
        PixelsError::EmptyImage
    );
    assert_eq!(
        RgbaImage::new(4, 0, vec![]).expect_err("zero height refused"),
        PixelsError::EmptyImage
    );
    assert_eq!(
        RgbaImage::new(2, 2, vec![[0, 0, 0, 0]; 3]).expect_err("short buffer refused"),
        PixelsError::PixelCountMismatch {
            expected: 4,
            actual: 3
        }
    );
    // 16384 * 8192 = 2^27 pixels, over the 2^26 budget: refused
    // before the buffer length is even considered.
    assert_eq!(
        RgbaImage::new(16384, 8192, vec![]).expect_err("over-budget shape refused"),
        PixelsError::PixelBudgetExceeded {
            pixels: 134_217_728,
            max: 67_108_864
        }
    );
}

#[test]
fn extreme_finite_angles_stay_bounded() {
    // Huge-but-finite angles are valid input: the rotation must
    // complete with a bounded raster, never a panic or an
    // unbounded allocation.
    let src = one_pixel();
    let params = CleanRotateParams::default();
    for angle in [1.0e6, -1.0e6, 719.999] {
        let out = clean_rotate(&src, angle, &params).expect("extreme angle succeeds");
        assert!(out.image.width() >= 1 && out.image.height() >= 1);
        assert!(
            (out.image.width() as usize * out.image.height() as usize)
                <= lumen_pixels::IMAGE_PIXEL_COUNT_MAX
        );
    }
}
