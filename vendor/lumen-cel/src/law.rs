//! The cel law's pure shading functions.
//!
//! Everything here is plain `f32` arithmetic in a fixed
//! order with no transcendental library calls, so a band
//! colour computed by the renderer and the same colour
//! computed by the census agree byte for byte.

/// The law's band value ratios (SK-0702 section 2): a band
/// colour is the material base with its HSV value scaled by
/// the band's ratio, hue held.
pub const RATIO_LIT: f32 = 1.00;
/// Mid band ratio (4-step only).
pub const RATIO_MID: f32 = 0.78;
/// Shadow band ratio.
pub const RATIO_SHADOW: f32 = 0.58;
/// Deep band ratio.
pub const RATIO_DEEP: f32 = 0.36;

/// The specular term's power. The lobe is an intermediate
/// *term* only — the step at the spec threshold is what
/// reaches the frame — and the power is evaluated by
/// repeated squaring so the shading path stays free of
/// transcendental calls.
pub const SPEC_POWER: u32 = 32;

/// Quantises a normalised lighting term into a band index
/// (0 = lowest band). Step functions only: a term exactly
/// at a threshold takes the UPPER band. There is no
/// interpolation anywhere in this function — that is the
/// hard terminator.
pub fn quantise(u: f32, thresholds: &[f32]) -> usize {
    let mut band = 0usize;
    for &t in thresholds {
        if u >= t {
            band += 1;
        }
    }
    band
}

/// The band ratios in ascending band order for a step
/// count: the top band is always lit; the lower bands take
/// the law's ratios by position (2-step: [shadow, lit];
/// 3-step: [deep, shadow, lit]; 4-step: [deep, shadow,
/// mid, lit]), each replaced by the spec's ratio of the
/// same name.
pub fn band_ratios(steps: u8, ratios: &crate::spec::Ratios) -> Vec<f32> {
    match steps {
        2 => vec![ratios.shadow, ratios.lit],
        3 => vec![ratios.deep, ratios.shadow, ratios.lit],
        _ => vec![ratios.deep, ratios.shadow, ratios.mid, ratios.lit],
    }
}

/// Derives a band colour from a material base colour:
/// HSV value scaled by `ratio`, hue held, except that a
/// non-zero `hue_shift_deg` rotates the hue by that many
/// degrees (the law's optional 5–10° toward blue/violet,
/// applied by the caller to the shadow bands only).
pub fn band_colour(base: [f32; 3], ratio: f32, hue_shift_deg: f32) -> [f32; 3] {
    let (h, s, v) = rgb_to_hsv(base);
    let h = if hue_shift_deg == 0.0 {
        h
    } else {
        (h + hue_shift_deg).rem_euclid(360.0)
    };
    hsv_to_rgb(h, s, v * ratio)
}

/// Scales a base colour's HSV value by `ratio`, hue and
/// saturation held — the rim and spec band derivation.
pub fn value_scaled(base: [f32; 3], ratio: f32) -> [f32; 3] {
    let (h, s, v) = rgb_to_hsv(base);
    hsv_to_rgb(h, s, (v * ratio).min(1.0))
}

/// `x` raised to [`SPEC_POWER`] by repeated squaring
/// (exact `f32` operations only).
pub fn spec_power(x: f32) -> f32 {
    let x2 = x * x;
    let x4 = x2 * x2;
    let x8 = x4 * x4;
    let x16 = x8 * x8;
    x16 * x16
}

/// Quantises one channel to a byte: clamp to [0, 1], round
/// `v * 255` half away from zero — the `lumen-render`
/// rule-6 convention shared across lumen's renderers.
pub fn to_byte(c: f32) -> u8 {
    (c.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Quantises an sRGB triplet to bytes.
pub fn colour_bytes(c: [f32; 3]) -> [u8; 3] {
    [to_byte(c[0]), to_byte(c[1]), to_byte(c[2])]
}

/// sRGB → HSV. Hue in degrees [0, 360); saturation and
/// value in [0, 1]. Achromatic colours get hue 0.
pub fn rgb_to_hsv(rgb: [f32; 3]) -> (f32, f32, f32) {
    let (r, g, b) = (rgb[0], rgb[1], rgb[2]);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let h = if delta <= 0.0 {
        0.0
    } else if max == r {
        60.0 * (((g - b) / delta) % 6.0)
    } else if max == g {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    let h = if h < 0.0 { h + 360.0 } else { h };
    let s = if max <= 0.0 { 0.0 } else { delta / max };
    (h, s, max)
}

/// HSV → sRGB, the inverse of [`rgb_to_hsv`].
pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [f32; 3] {
    let h = h.rem_euclid(360.0);
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    [r + m, g + m, b + m]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantise_boundaries_take_the_upper_band() {
        let t3 = [0.12, 0.30];
        assert_eq!(quantise(0.0, &t3), 0);
        assert_eq!(quantise(0.1199, &t3), 0);
        assert_eq!(quantise(0.12, &t3), 1, "exact threshold goes up");
        assert_eq!(quantise(0.2999, &t3), 1);
        assert_eq!(quantise(0.30, &t3), 2);
        assert_eq!(quantise(0.85, &t3), 2);
        assert_eq!(quantise(1.4, &t3), 2, "over-range clamps to the top band");
        let t2 = [0.18];
        assert_eq!(quantise(0.18, &t2), 1);
        assert_eq!(quantise(0.0, &t2), 0);
    }

    #[test]
    fn band_ratio_tables_match_the_law() {
        let r = crate::spec::Ratios::default();
        assert_eq!(band_ratios(2, &r), vec![0.58, 1.00]);
        assert_eq!(band_ratios(3, &r), vec![0.36, 0.58, 1.00]);
        assert_eq!(band_ratios(4, &r), vec![0.36, 0.58, 0.78, 1.00]);
    }

    #[test]
    fn band_colour_scales_value_and_holds_hue() {
        // A saturated blue: value scaling must hold the hue
        // exactly and scale the max channel by the ratio.
        let base = [0.20, 0.35, 0.90];
        let deep = band_colour(base, RATIO_DEEP, 0.0);
        let (h0, s0, v0) = rgb_to_hsv(base);
        let (h1, s1, v1) = rgb_to_hsv(deep);
        assert!((h0 - h1).abs() < 0.01, "hue held: {h0} vs {h1}");
        assert!((s0 - s1).abs() < 0.001, "saturation held");
        assert!((v1 - v0 * RATIO_DEEP).abs() < 0.001, "value scaled");
        // Lit is the base itself.
        let lit = band_colour(base, RATIO_LIT, 0.0);
        for i in 0..3 {
            assert!((lit[i] - base[i]).abs() < 0.001, "lit == base");
        }
    }

    #[test]
    fn hue_shift_rotates_only_when_asked() {
        let base = [0.85, 0.30, 0.25];
        let shifted = band_colour(base, RATIO_SHADOW, 8.0);
        let (h0, _, _) = rgb_to_hsv(base);
        let (h1, _, _) = rgb_to_hsv(shifted);
        let d = (h1 - h0).rem_euclid(360.0);
        assert!((d - 8.0).abs() < 0.05, "rotated by the shift: {d}");
    }

    #[test]
    fn hsv_round_trips() {
        for c in [
            [0.0, 0.0, 0.0],
            [1.0, 1.0, 1.0],
            [0.5, 0.5, 0.5],
            [0.92, 0.72, 0.58],
            [0.16, 0.12, 0.28],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        ] {
            let (h, s, v) = rgb_to_hsv(c);
            let back = hsv_to_rgb(h, s, v);
            for i in 0..3 {
                assert!(
                    (back[i] - c[i]).abs() < 0.002,
                    "round trip {c:?} -> {back:?}"
                );
            }
        }
    }

    #[test]
    fn spec_power_is_a_hard_shaped_term() {
        assert_eq!(spec_power(0.0), 0.0);
        assert_eq!(spec_power(1.0), 1.0);
        assert!(spec_power(0.5) < 1e-9, "the lobe falls fast");
        assert!(
            spec_power(0.99) > 0.7,
            "near the mirror direction it survives"
        );
    }

    #[test]
    fn byte_quantisation_rounds_half_away_from_zero() {
        assert_eq!(to_byte(0.0), 0);
        assert_eq!(to_byte(1.0), 255);
        assert_eq!(to_byte(0.5), 128);
        assert_eq!(to_byte(-0.2), 0);
        assert_eq!(to_byte(1.2), 255);
    }
}
