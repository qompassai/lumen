//! `lumen-vbridger` — the Persona Engine lip-sync parameter-side
//! conversion, built into lumen (Qompass, SFW) under the Owner's
//! ruling of 2026-12-28 (VTuber grill item 5, "option 1 and build
//! it out"): this tree's own implementation, no code shared with
//! the torogao/meister/ardor/superposition legs.
//!
//! Source of record: `elevenyellow/handcrafted-persona-engine`
//! @ a709b18b (mechanism spec `ITEM5-SPEC.md` §A in the grill
//! intake of record). Licence evidence: no LICENSE or NOTICE
//! file exists anywhere in that tree (full-tree search,
//! 2026-12-28); the Owner's standing no-licence standard treats
//! no recorded licence as unrestricted use, and this take is
//! made under that standard.
//!
//! Two maps, both onto `estate-faceparams/1`-shaped parameter
//! vectors (named ids, each with a declared min/max/default):
//!
//! - [`map_arkit`] — 52 ARKit blendshape weights in standard
//!   ARKit order → the 17-parameter VBridger frame, with the
//!   source's response curves ([`ease_in`], [`center_weighted`])
//!   and formulas verbatim. A wrong weight count is a named
//!   refusal ([`VbError::BadLength`]), never a panic; non-finite
//!   or out-of-range weights are sanitised into range, as the
//!   sibling `lumen-openseeface` mapper sanitises its channels.
//! - The Misaki phoneme set — 47 IPA phoneme poses over the
//!   frame's 9 mouth fields ([`pose_for`]), the source's
//!   phoneme-string splitter ([`split_phonemes`]), and the
//!   timed form ([`timed_poses`]): a token's duration split
//!   evenly across its phonemes, each pose stamped at
//!   `start + i · (duration / count)`. Unknown phonemes fall
//!   back to the Neutral pose (all zeros), exactly as the
//!   source's processor falls back.
//!
//! Not taken (named in the lane account): the PGD/BVLS
//! vertex-delta blendshape solvers and `ParamSmoother`
//! (Audio2Face-side fitting; no estate consumer yet).

#![forbid(unsafe_code)]

use std::fmt;

mod phonemes;

pub use phonemes::PHONEME_POSES;

/// Exact ARKit blendshape count the mapper consumes.
pub const ARKIT_WEIGHT_COUNT: usize = 52;

/// The 17 `estate-faceparams/1` parameters of the VBridger
/// frame, in spec order: (id, min, max, default). The source
/// frame also carries EyeBallX/Y; the mapper does not produce
/// them, so they are not in this spec.
pub const PARAM_SPEC: [(&str, f32, f32, f32); 17] = [
    ("ParamMouthOpenY", 0.0, 1.0, 0.0),
    ("ParamJawOpen", 0.0, 1.0, 0.0),
    ("ParamMouthForm", -1.0, 1.0, 0.0),
    ("ParamMouthShrug", 0.0, 1.0, 0.0),
    ("ParamMouthFunnel", 0.0, 1.0, 0.0),
    ("ParamMouthPuckerWiden", -1.0, 1.0, 0.0),
    ("ParamMouthPressLipOpen", -1.3, 1.3, 0.0),
    ("ParamMouthX", -1.0, 1.0, 0.0),
    ("ParamCheekPuffC", 0.0, 1.0, 0.0),
    ("ParamEyeLOpen", 0.0, 2.0, 1.0),
    ("ParamEyeROpen", 0.0, 2.0, 1.0),
    ("ParamEyeSquintL", 0.0, 1.0, 0.0),
    ("ParamEyeSquintR", 0.0, 1.0, 0.0),
    ("ParamBrowLY", -1.0, 1.0, 0.0),
    ("ParamBrowRY", -1.0, 1.0, 0.0),
    ("ParamBrowInnerUp", 0.0, 1.0, 0.0),
    ("ParamCheek", 0.0, 1.0, 0.0),
];

/// A mapping failure. Length is the only failure: every weight
/// is read from a fixed index inside a length-checked slice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VbError {
    /// Weights were not exactly [`ARKIT_WEIGHT_COUNT`] long.
    BadLength { expected: usize, got: usize },
}

impl fmt::Display for VbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VbError::BadLength { expected, got } => {
                write!(f, "vbridger weights length: expected {expected}, got {got}")
            }
        }
    }
}

impl std::error::Error for VbError {}

/// Clamp to `min..=max`; non-finite input becomes the in-range
/// neutral (0 clamped into range), so a mapped frame can never
/// carry NaN or infinity.
fn clamp(v: f32, min: f32, max: f32) -> f32 {
    if v.is_finite() {
        v.clamp(min, max)
    } else {
        0.0_f32.clamp(min, max)
    }
}

fn clamp01(v: f32) -> f32 {
    clamp(v, 0.0, 1.0)
}

/// Ease-in response curve: `clamp01(t) · (2 − clamp01(t))`.
/// Steep at the start (tangent 2), flat at the end.
pub fn ease_in(t: f32) -> f32 {
    let t = clamp01(t);
    t * (2.0 - t)
}

/// Center-weighted response curve: a 3-key Hermite spline over
/// `[lo, hi]` with keys `(lo, lo, m=0)`, `(0, 0, m=2·span)`,
/// `(hi, hi, m=0)` — flat at the extremes, steep through the
/// centre. Non-finite input reads as 0 (the centre key).
pub fn center_weighted(t: f32, lo: f32, hi: f32) -> f32 {
    let t = clamp(t, lo, hi);
    if t <= 0.0 {
        let span = -lo;
        if span < 1e-6 {
            return t;
        }
        let s = (t - lo) / span;
        hermite(s, lo, 0.0, 0.0, 2.0 * span)
    } else {
        let span = hi;
        if span < 1e-6 {
            return t;
        }
        let s = t / span;
        hermite(s, 0.0, hi, 2.0 * span, 0.0)
    }
}

fn hermite(s: f32, p0: f32, p1: f32, m0: f32, m1: f32) -> f32 {
    let s2 = s * s;
    let s3 = s2 * s;
    let h00 = 2.0 * s3 - 3.0 * s2 + 1.0;
    let h10 = s3 - 2.0 * s2 + s;
    let h01 = -2.0 * s3 + 3.0 * s2;
    let h11 = s3 - s2;
    h00 * p0 + h10 * m0 + h01 * p1 + h11 * m1
}

/// One VBridger frame: the 17 parameters of [`PARAM_SPEC`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub mouth_open_y: f32,
    pub jaw_open: f32,
    pub mouth_form: f32,
    pub mouth_shrug: f32,
    pub mouth_funnel: f32,
    pub mouth_pucker_widen: f32,
    pub mouth_press_lip_open: f32,
    pub mouth_x: f32,
    pub cheek_puff_c: f32,
    pub eye_l_open: f32,
    pub eye_r_open: f32,
    pub eye_squint_l: f32,
    pub eye_squint_r: f32,
    pub brow_l_y: f32,
    pub brow_r_y: f32,
    pub brow_inner_up: f32,
    pub cheek: f32,
}

impl Default for Frame {
    /// The spec defaults from [`PARAM_SPEC`] (eyes open at 1).
    fn default() -> Self {
        Frame {
            mouth_open_y: 0.0,
            jaw_open: 0.0,
            mouth_form: 0.0,
            mouth_shrug: 0.0,
            mouth_funnel: 0.0,
            mouth_pucker_widen: 0.0,
            mouth_press_lip_open: 0.0,
            mouth_x: 0.0,
            cheek_puff_c: 0.0,
            eye_l_open: 1.0,
            eye_r_open: 1.0,
            eye_squint_l: 0.0,
            eye_squint_r: 0.0,
            brow_l_y: 0.0,
            brow_r_y: 0.0,
            brow_inner_up: 0.0,
            cheek: 0.0,
        }
    }
}

impl Frame {
    /// Values in [`PARAM_SPEC`] order.
    pub fn as_array(&self) -> [f32; 17] {
        [
            self.mouth_open_y,
            self.jaw_open,
            self.mouth_form,
            self.mouth_shrug,
            self.mouth_funnel,
            self.mouth_pucker_widen,
            self.mouth_press_lip_open,
            self.mouth_x,
            self.cheek_puff_c,
            self.eye_l_open,
            self.eye_r_open,
            self.eye_squint_l,
            self.eye_squint_r,
            self.brow_l_y,
            self.brow_r_y,
            self.brow_inner_up,
            self.cheek,
        ]
    }

    /// The C4 JSONL frame shape for this frame:
    /// `{"i":…,"t":…,"face":true,"p":{id:value,…}}` with the
    /// parameters in [`PARAM_SPEC`] order.
    pub fn to_jsonl(&self, index: u64, t_s: f64) -> String {
        let mut out = format!("{{\"i\":{index},\"t\":{t_s},\"face\":true,\"p\":{{");
        for (i, ((id, _, _, _), v)) in PARAM_SPEC.iter().zip(self.as_array()).enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&format!("\"{id}\":{}", fmt_f32(v)));
        }
        out.push_str("}}");
        out
    }
}

fn fmt_f32(v: f32) -> String {
    if v.is_finite() {
        format!("{v}")
    } else {
        "0".to_string()
    }
}

/// Map 52 ARKit blendshape weights (standard ARKit order) onto
/// a VBridger [`Frame`]. Pure; a wrong length is refused by
/// named error, and the output is always finite and inside
/// every parameter's declared range.
pub fn map_arkit(w: &[f32]) -> Result<Frame, VbError> {
    if w.len() != ARKIT_WEIGHT_COUNT {
        return Err(VbError::BadLength {
            expected: ARKIT_WEIGHT_COUNT,
            got: w.len(),
        });
    }
    // Sanitise once: every formula below reads finite weights.
    let mut s = [0.0_f32; ARKIT_WEIGHT_COUNT];
    for (dst, v) in s.iter_mut().zip(w) {
        *dst = if v.is_finite() { *v } else { 0.0 };
    }
    let w = &s[..];

    let jaw_open = ease_in(clamp01(w[17]));
    let mouth_open_y = ease_in(clamp01(
        (w[17] - w[18]) - (w[32] + w[31]) * 0.2 + w[19] * 0.2,
    ));
    let mouth_form = clamp(
        (2.0 - w[25] - w[26] - w[20] + w[24] + w[23] + (w[27] + w[28]) / 2.0) / 4.0,
        -1.0,
        1.0,
    );
    let mouth_funnel = clamp01(w[19] - w[17] * 0.2);
    let mouth_press_lip_open = center_weighted(
        clamp(
            (w[40] + w[39] + w[38] + w[37]) / 1.8 - (w[31] + w[32]),
            -1.3,
            1.3,
        ),
        -1.3,
        1.3,
    );
    let mouth_pucker_widen = clamp((w[28] + w[27]) * 2.0 - w[20], -1.0, 1.0);
    let mouth_x = clamp((w[21] - w[22]) + (w[23] - w[24]), -1.0, 1.0);
    let mouth_shrug = clamp01((w[34] + w[33] + w[36] + w[35]) / 4.0);
    let cheek_puff_c = clamp01(w[46]);
    let eye_l_open = clamp((0.5 - w[0] * 0.8 + w[6] * 0.8) * 2.0, 0.0, 2.0);
    let eye_r_open = clamp((0.5 - w[7] * 0.8 + w[13] * 0.8) * 2.0, 0.0, 2.0);
    let eye_squint_l = clamp01(w[5]);
    let eye_squint_r = clamp01(w[12]);
    let brow_l_y = clamp((w[44] - w[41]) + (w[22] - w[21]) / 8.0, -1.0, 1.0);
    let brow_r_y = clamp((w[45] - w[42]) + (w[21] - w[22]) / 8.0, -1.0, 1.0);
    let brow_inner_up = clamp01(w[43]);
    let cheek = clamp01((w[47] + w[48]) / 2.0);

    Ok(Frame {
        mouth_open_y,
        jaw_open,
        mouth_form,
        mouth_shrug,
        mouth_funnel,
        mouth_pucker_widen,
        mouth_press_lip_open,
        mouth_x,
        cheek_puff_c,
        eye_l_open,
        eye_r_open,
        eye_squint_l,
        eye_squint_r,
        brow_l_y,
        brow_r_y,
        brow_inner_up,
        cheek,
    })
}

/// One mouth pose: the frame's 9 mouth fields, in the order
/// (open_y, jaw_open, form, shrug, funnel, pucker_widen,
/// press_lip, mouth_x, cheek_puff).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MouthPose(pub [f32; 9]);

impl MouthPose {
    /// The Neutral pose: all zeros.
    pub const NEUTRAL: MouthPose = MouthPose([0.0; 9]);

    /// This pose as a full [`Frame`] (non-mouth parameters at
    /// their spec defaults).
    pub fn to_frame(&self) -> Frame {
        let p = self.0;
        Frame {
            mouth_open_y: p[0],
            jaw_open: p[1],
            mouth_form: p[2],
            mouth_shrug: p[3],
            mouth_funnel: p[4],
            mouth_pucker_widen: p[5],
            mouth_press_lip_open: p[6],
            mouth_x: p[7],
            cheek_puff_c: p[8],
            ..Frame::default()
        }
    }

    /// Componentwise linear interpolation between two poses.
    pub fn lerp(&self, other: &MouthPose, t: f32) -> MouthPose {
        let t = clamp01(t);
        let mut out = [0.0; 9];
        for i in 0..9 {
            out[i] = self.0[i] + (other.0[i] - self.0[i]) * t;
        }
        MouthPose(out)
    }
}

/// Interpolate two optional poses: absent if either side is
/// absent (the source timeline's nullable-field rule).
pub fn lerp_opt(a: Option<&MouthPose>, b: Option<&MouthPose>, t: f32) -> Option<MouthPose> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.lerp(b, t)),
        _ => None,
    }
}

/// The pose for one phoneme key. An unknown phoneme falls back
/// to the Neutral pose, exactly as the source's processor does.
pub fn pose_for(phoneme: &str) -> MouthPose {
    for (key, pose) in PHONEME_POSES {
        if key == phoneme {
            return MouthPose(pose);
        }
    }
    MouthPose::NEUTRAL
}

/// Split a phoneme string into phoneme keys. Per the spec of
/// record: the walk is char by char, whitespace is skipped, and
/// the one multi-char key (`SIL`) is matched whole. The source
/// splitter additionally skips the Misaki stress and length
/// marks (ˈ, ˌ, ː), which this walk also skips. Any other
/// character becomes a one-char key of its own, so an unknown
/// phoneme reaches [`pose_for`] and falls back to Neutral
/// rather than vanishing.
pub fn split_phonemes(phonemes: &str) -> Vec<String> {
    let chars: Vec<char> = phonemes.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() || matches!(c, 'ˈ' | 'ˌ' | 'ː') {
            i += 1;
            continue;
        }
        if chars[i..].starts_with(&['S', 'I', 'L']) {
            out.push("SIL".to_string());
            i += 3;
            continue;
        }
        out.push(c.to_string());
        i += 1;
    }
    out
}

/// One timed mouth pose on a lip-sync timeline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimedPose {
    /// Seconds from the timeline's origin.
    pub t_s: f64,
    pub pose: MouthPose,
}

/// Build the timed poses for one token: its duration is split
/// evenly across its phonemes, each pose stamped at
/// `start_s + i · (duration / count)`. A token with no
/// phonemes yields no poses.
pub fn timed_poses(phonemes: &str, start_s: f64, end_s: f64) -> Vec<TimedPose> {
    let keys = split_phonemes(phonemes);
    if keys.is_empty() {
        return Vec::new();
    }
    let step = (end_s - start_s) / keys.len() as f64;
    keys.iter()
        .enumerate()
        .map(|(i, key)| TimedPose {
            t_s: start_s + i as f64 * step,
            pose: pose_for(key),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOL: f32 = 1e-4;

    fn close(actual: f32, expected: f32, what: &str) {
        assert!(
            (actual - expected).abs() <= TOL,
            "{what}: expected {expected}, got {actual}"
        );
    }

    fn weights(plants: &[(usize, f32)]) -> [f32; 52] {
        let mut w = [0.0; 52];
        for (i, v) in plants {
            w[*i] = *v;
        }
        w
    }

    #[test]
    fn oracle_all_zeros() {
        let f = map_arkit(&[0.0; 52]).unwrap();
        close(f.mouth_open_y, 0.0, "MouthOpenY");
        close(f.jaw_open, 0.0, "JawOpen");
        close(f.mouth_form, 0.5, "MouthForm");
        close(f.mouth_shrug, 0.0, "MouthShrug");
        close(f.mouth_funnel, 0.0, "MouthFunnel");
        close(f.mouth_pucker_widen, 0.0, "MouthPuckerWiden");
        close(f.mouth_press_lip_open, 0.0, "MouthPressLipOpen");
        close(f.mouth_x, 0.0, "MouthX");
        close(f.cheek_puff_c, 0.0, "CheekPuffC");
        close(f.eye_l_open, 1.0, "EyeLOpen");
        close(f.eye_r_open, 1.0, "EyeROpen");
        close(f.brow_l_y, 0.0, "BrowLY");
        close(f.brow_r_y, 0.0, "BrowRY");
    }

    #[test]
    fn oracle_planted_weights() {
        let f = map_arkit(&weights(&[(17, 0.5)])).unwrap();
        close(f.jaw_open, 0.75, "JawOpen w17=0.5");
        close(f.mouth_open_y, 0.75, "MouthOpenY w17=0.5");

        let f = map_arkit(&weights(&[(17, 1.0), (18, 1.0)])).unwrap();
        close(f.mouth_open_y, 0.0, "MouthOpenY w17=w18=1");

        let f = map_arkit(&weights(&[(23, 0.8), (24, 0.8)])).unwrap();
        close(f.mouth_form, 0.9, "MouthForm smile 0.8");

        let f = map_arkit(&weights(&[(25, 0.8), (26, 0.8)])).unwrap();
        close(f.mouth_form, 0.1, "MouthForm frown 0.8");

        let f = map_arkit(&weights(&[(20, 0.7)])).unwrap();
        close(f.mouth_pucker_widen, -0.7, "MouthPuckerWiden w20=0.7");

        let f = map_arkit(&weights(&[(0, 1.0)])).unwrap();
        close(f.eye_l_open, 0.0, "EyeLOpen blink");

        let f = map_arkit(&weights(&[(6, 1.0)])).unwrap();
        close(f.eye_l_open, 2.0, "EyeLOpen wide");

        let f = map_arkit(&weights(&[(44, 0.6)])).unwrap();
        close(f.brow_l_y, 0.6, "BrowLY w44=0.6");
    }

    #[test]
    fn oracle_all_ones_inside_declared_ranges() {
        let f = map_arkit(&[1.0; 52]).unwrap();
        for ((id, min, max, _), v) in PARAM_SPEC.iter().zip(f.as_array()) {
            assert!(
                v.is_finite() && v >= *min && v <= *max,
                "{id}={v} outside [{min},{max}]"
            );
        }
    }

    #[test]
    fn oracle_response_curves() {
        close(ease_in(0.0), 0.0, "EaseIn 0");
        close(ease_in(0.5), 0.75, "EaseIn 0.5");
        close(ease_in(1.0), 1.0, "EaseIn 1");
        close(center_weighted(0.0, -1.3, 1.3), 0.0, "CW 0");
        close(center_weighted(-1.3, -1.3, 1.3), -1.3, "CW lo");
        close(center_weighted(1.3, -1.3, 1.3), 1.3, "CW hi");
        // Centre of the upper segment: Hermite with m0=2·span
        // passes through s=0.5 at 0.5·hi + 0.125·2·span·… —
        // evaluated from the source basis: h00·0 + h10·2.6 +
        // h01·1.3 + h11·0 at s=0.5 is 0.125·2.6 + 0.5·1.3.
        close(center_weighted(0.65, -1.3, 1.3), 0.975, "CW mid-upper");
        close(center_weighted(-0.65, -1.3, 1.3), -0.975, "CW mid-lower");
    }

    #[test]
    fn adversarial_wrong_lengths_refused_by_name() {
        for n in [0_usize, 1, 51, 53, 104] {
            let w = vec![0.0; n];
            assert_eq!(
                map_arkit(&w),
                Err(VbError::BadLength {
                    expected: 52,
                    got: n
                }),
                "length {n}"
            );
        }
    }

    #[test]
    fn adversarial_out_of_range_and_nonfinite_weights_sanitised() {
        // Weights far outside [0,1] clamp into declared ranges.
        let f = map_arkit(&[7.5; 52]).unwrap();
        for ((id, min, max, _), v) in PARAM_SPEC.iter().zip(f.as_array()) {
            assert!(v >= *min && v <= *max, "{id}={v} outside [{min},{max}]");
        }
        let f = map_arkit(&[-3.0; 52]).unwrap();
        for ((id, min, max, _), v) in PARAM_SPEC.iter().zip(f.as_array()) {
            assert!(v >= *min && v <= *max, "{id}={v} outside [{min},{max}]");
        }
        // NaN / infinity never reach the frame or its JSONL.
        let mut w = [f32::NAN; 52];
        w[17] = f32::INFINITY;
        w[23] = f32::NEG_INFINITY;
        let f = map_arkit(&w).unwrap();
        assert!(f.as_array().iter().all(|v| v.is_finite()));
        let line = f.to_jsonl(0, 0.0);
        assert!(!line.contains("NaN") && !line.contains("inf"), "{line}");
    }

    #[test]
    fn phoneme_table_is_the_spec_table() {
        assert_eq!(PHONEME_POSES.len(), 47);
        assert_eq!(pose_for("SIL"), MouthPose::NEUTRAL);
        // ɑ: open_y 0.9, jaw_open 1.0, press_lip 0.8 (JSON of record).
        assert_eq!(
            pose_for("ɑ"),
            MouthPose([0.9, 1.0, 0.0, 0.0, 0.0, 0.0, 0.8, 0.0, 0.0])
        );
        // b: press_lip −1, cheek_puff 0.6.
        assert_eq!(
            pose_for("b"),
            MouthPose([0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.6])
        );
        // Every pose value is a plausible parameter value.
        for (key, pose) in PHONEME_POSES {
            assert!(
                pose.iter()
                    .all(|v| v.is_finite() && *v >= -1.3 && *v <= 1.3),
                "{key}"
            );
        }
    }

    #[test]
    fn adversarial_unknown_phoneme_falls_back_to_neutral() {
        assert_eq!(pose_for("x"), MouthPose::NEUTRAL);
        assert_eq!(pose_for(""), MouthPose::NEUTRAL);
        assert_eq!(pose_for("SILX"), MouthPose::NEUTRAL);
        assert_eq!(pose_for("🦄"), MouthPose::NEUTRAL);
    }

    #[test]
    fn splitter_walks_keys_and_skips_marks() {
        assert_eq!(split_phonemes("SIL"), vec!["SIL".to_string()]);
        assert_eq!(
            split_phonemes("həˈloʊ"),
            vec![
                "h".to_string(),
                "ə".to_string(),
                "l".to_string(),
                "o".to_string(),
                "ʊ".to_string()
            ]
        );
        assert_eq!(
            split_phonemes("SIL ə"),
            vec!["SIL".to_string(), "ə".to_string()]
        );
        assert_eq!(split_phonemes(""), Vec::<String>::new());
        assert_eq!(split_phonemes("ː ˌ"), Vec::<String>::new());
    }

    #[test]
    fn timed_poses_split_duration_evenly() {
        let poses = timed_poses("ɑi", 1.0, 3.0);
        assert_eq!(poses.len(), 2);
        assert!((poses[0].t_s - 1.0).abs() < 1e-9);
        assert!((poses[1].t_s - 2.0).abs() < 1e-9);
        assert_eq!(poses[0].pose, pose_for("ɑ"));
        assert_eq!(poses[1].pose, pose_for("i"));
        assert!(timed_poses("", 0.0, 1.0).is_empty());
    }

    #[test]
    fn lerp_is_componentwise_and_nullable_fields_stay_absent() {
        let a = pose_for("ɑ");
        let b = MouthPose::NEUTRAL;
        let mid = a.lerp(&b, 0.5);
        assert!((mid.0[0] - 0.45).abs() <= TOL);
        assert!((mid.0[1] - 0.5).abs() <= TOL);
        assert_eq!(lerp_opt(Some(&a), None, 0.5), None);
        assert_eq!(lerp_opt(None, Some(&b), 0.5), None);
        assert_eq!(lerp_opt(Some(&a), Some(&b), 0.0), Some(a));
    }

    #[test]
    fn frame_jsonl_carries_the_c4_shape() {
        let f = map_arkit(&[0.0; 52]).unwrap();
        let line = f.to_jsonl(3, 0.5);
        assert!(
            line.starts_with("{\"i\":3,\"t\":0.5,\"face\":true,\"p\":{"),
            "{line}"
        );
        assert!(line.contains("\"ParamMouthForm\":0.5"), "{line}");
        assert!(line.contains("\"ParamEyeLOpen\":1"), "{line}");
        assert!(line.ends_with("}}"), "{line}");
    }
}
