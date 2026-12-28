//! `lumen-openseeface` — an OpenSeeFace protocol source for the
//! estate face-parameter driver: it decodes OpenSeeFace UDP frames
//! and maps them onto the `estate-faceparams/1` parameter set
//! (the C4 parameter set, design of record
//! `sumus-candidates-20261227/C4-DESIGN.md`), emitting the C4
//! JSONL stream shape. Commissioned by the Owner 2026-12-28
//! (VTuber grill item 2, adopted, built into lumen under the
//! engine-separation doctrine: this tree's own implementation,
//! no code shared with the torogao/ardor/meister legs).
//!
//! Doctrine boundary (C4, binding): the output is a *recorded
//! parameter stream* — a take — never a runtime dependency on
//! live tracking. The decoder is pure on bytes; the one thin
//! [`recv_frame`] UDP receive is the only network surface.
//!
//! # Frame format (verified firsthand against the sender source)
//!
//! Little-endian, packed, no padding, exactly [`FRAME_LEN`]
//! (1785) bytes. Verified against the BSD-2 OpenSeeFace clone's
//! sender (`facetracker.py` packet construction) and receiver
//! (`Unity/OpenSee.cs` gaze derivation), not from a live capture;
//! sender/receiver skew is the named residual.
//!
//! | offset | field |
//! |---|---|
//! | 0 | f64 timestamp (seconds) |
//! | 8 | i32 face id |
//! | 12 | f32 image width, f32 image height |
//! | 20 | f32 eye-open right, f32 eye-open left (0..1, 1 = open) |
//! | 28 | u8 success (1 = 3D fit ok) |
//! | 29 | f32 PnP error |
//! | 33 | f32×4 quaternion (x, y, z, w) |
//! | 49 | f32×3 euler raw (OpenCV `RQDecomp3x3` degrees; carried raw, never derived from — it wraps) |
//! | 61 | f32×3 translation |
//! | 73 | f32×68 landmark confidences |
//! | 345 | 68 2D points, each packed (y, x) — row then column, image coords; 66/67 are the pupils |
//! | 889 | 70 3D points, each packed (x, −y, −z); decoded back to sender space (x, y, z). 66/67 pupils, 68/69 eyeball centres |
//! | 1729 | f32×14 features (wire order in [`Features`]) |
//!
//! Eye-open wire order: `facetracker.py` packs `eye_blink[0]`
//! then `eye_blink[1]`; `tracker.py` sets `eye_blink[0]` from
//! feature `eye_r` and `eye_blink[1]` from `eye_l`, each
//! `1 − clamp(−feature, 0..1)` — so the first wire value is the
//! RIGHT eye's openness, the second the LEFT's.
//!
//! # Features: raw measures and median-relative normalisation
//!
//! Each of the 14 features is produced sender-side by
//! `tracker.py`'s `FeatureExtractor` over the fitted 3D points'
//! 2D projection, normalised by two face scales: `norm_distance_x`
//! (mean horizontal jaw span, points 0−16 and 1−15) and
//! `norm_distance_y` (mean vertical nose-bridge step, points
//! 27→28→29→30). Every raw measure below is then passed through
//! a `Feature` (tracker.py): a Remedian running median
//! (`remedian.py` — nested lists posting medians-of-medians, so
//! the median tracks the sitter's neutral over time), with
//! min/max extremes learned the same way. The emitted value is
//! median-relative: `0` at the running median, `−1` at the
//! learned minimum, `+1` at the learned maximum (piecewise
//! linear), exponentially smoothed (α = 0.2). So every feature
//! reads ~0 at neutral by construction.
//!
//! - `eye_l` / `eye_r`: vertical lid gap of the aligned eye
//!   contour (upper-lid mean minus lower-lid mean, after rotating
//!   the eye corners level), over `norm_distance_y`. Drives the
//!   eye-open wire values above, not the stream directly.
//! - `eyebrow_steepness_l/r`: brow-line angle in degrees after
//!   alignment, minus the mean alignment angle of eyes/jaw/nose
//!   (`norm_angle`); left negated (mirror).
//! - `eyebrow_updown_l/r`: mean brow height (points 22/26 left,
//!   17/21 right) minus nose-bridge top (point 27), over
//!   `norm_distance_y`.
//! - `eyebrow_quirk_l/r`: largest vertical deviation of the
//!   inner brow points from the outer brow point, over
//!   `norm_distance_y` (threshold 0.05).
//! - `mouth_corner_updown_l/r`: upper-lip line (mean of points
//!   49–51) minus the corner point (62 left, 58 right), over
//!   `norm_distance_y`.
//! - `mouth_corner_inout_l/r`: horizontal distance of the corner
//!   from the face centre line (mean x of points 50, 60, 27, 30,
//!   64, 55), over `norm_distance_x` (threshold 0.02).
//! - `mouth_open`: vertical gap between the inner-lip means
//!   (points 59–61 vs 63–65), over `norm_distance_y`.
//! - `mouth_wide`: corner-to-corner width (points 58−62), over
//!   `norm_distance_x` (threshold 0.02).
//!
//! # Mapping to `estate-faceparams/1`
//!
//! - Angles: YXZ Euler decomposition of the quaternion, degrees,
//!   clamped ±30. Convention, calibrated by planted quaternions
//!   in the tests: `ParamAngleX` = yaw about +Y, `ParamAngleY` =
//!   pitch about +X, `ParamAngleZ` = roll about +Z, each
//!   right-hand-rule in sender (OpenCV camera) space — x right,
//!   y down, z into the scene.
//! - `ParamEyeROpen` = wire eye-open right, `ParamEyeLOpen` =
//!   wire eye-open left, clamped 0..1.
//! - Gaze: per eye `d = pupil3D − centre3D` in restored sender
//!   space (receiver: right gaze from points 66−68, left from
//!   67−69), normalised, meaned over both eyes;
//!   `ParamEyeBallX = clamp(nx·GAZE_GAIN)`,
//!   `ParamEyeBallY = clamp(−ny·GAZE_GAIN)` (y is down on the
//!   wire's camera, up in the parameter).
//! - `ParamBrowLY/RY = clamp(eyebrow_updown_l/r · BROW_GAIN)`.
//! - `ParamMouthOpenY = clamp01(mouth_open · MOUTH_GAIN)`,
//!   `ParamMouthForm = clamp(mean(corner_updown_l, _r) · FORM_GAIN)`.
//!
//! All gains are named constants below and are recorded in the
//! stream header. Non-finite inputs never reach the stream: the
//! mapper sanitises every channel to a finite in-range value.
//! On `success = 0` frames the [`Source`] emits `face: false`
//! with the previous parameters held (C4 doctrine: hold, never
//! invent).

use std::fmt;

/// Exact OpenSeeFace frame size in bytes.
pub const FRAME_LEN: usize = 1785;

/// Gaze gain: normalised pupil-direction component → parameter.
pub const GAZE_GAIN: f32 = 2.0;
/// Brow gain: median-relative `eyebrow_updown` → parameter.
pub const BROW_GAIN: f32 = 1.0;
/// Mouth-open gain: median-relative `mouth_open` → parameter.
pub const MOUTH_GAIN: f32 = 1.0;
/// Mouth-form gain: mean median-relative corner up/down → parameter.
pub const FORM_GAIN: f32 = 1.0;

/// The 11 `estate-faceparams/1` parameters, in spec order:
/// (id, min, max, default).
pub const PARAM_SPEC: [(&str, f32, f32, f32); 11] = [
    ("ParamAngleX", -30.0, 30.0, 0.0),
    ("ParamAngleY", -30.0, 30.0, 0.0),
    ("ParamAngleZ", -30.0, 30.0, 0.0),
    ("ParamEyeLOpen", 0.0, 1.0, 1.0),
    ("ParamEyeROpen", 0.0, 1.0, 1.0),
    ("ParamEyeBallX", -1.0, 1.0, 0.0),
    ("ParamEyeBallY", -1.0, 1.0, 0.0),
    ("ParamBrowLY", -1.0, 1.0, 0.0),
    ("ParamBrowRY", -1.0, 1.0, 0.0),
    ("ParamMouthOpenY", 0.0, 1.0, 0.0),
    ("ParamMouthForm", -1.0, 1.0, 0.0),
];

/// A decode failure. Length is the only failure: every field is
/// read from a fixed offset inside a length-checked frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OsfError {
    /// Frame was not exactly [`FRAME_LEN`] bytes.
    BadLength { expected: usize, got: usize },
}

impl fmt::Display for OsfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OsfError::BadLength { expected, got } => {
                write!(f, "openseeface frame length: expected {expected} bytes, got {got}")
            }
        }
    }
}

impl std::error::Error for OsfError {}

/// The 14 median-relative features, in wire order.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Features {
    pub eye_l: f32,
    pub eye_r: f32,
    pub eyebrow_steepness_l: f32,
    pub eyebrow_updown_l: f32,
    pub eyebrow_quirk_l: f32,
    pub eyebrow_steepness_r: f32,
    pub eyebrow_updown_r: f32,
    pub eyebrow_quirk_r: f32,
    pub mouth_corner_updown_l: f32,
    pub mouth_corner_inout_l: f32,
    pub mouth_corner_updown_r: f32,
    pub mouth_corner_inout_r: f32,
    pub mouth_open: f32,
    pub mouth_wide: f32,
}

impl Features {
    /// All 14 values in wire order.
    pub fn as_array(&self) -> [f32; 14] {
        [
            self.eye_l,
            self.eye_r,
            self.eyebrow_steepness_l,
            self.eyebrow_updown_l,
            self.eyebrow_quirk_l,
            self.eyebrow_steepness_r,
            self.eyebrow_updown_r,
            self.eyebrow_quirk_r,
            self.mouth_corner_updown_l,
            self.mouth_corner_inout_l,
            self.mouth_corner_updown_r,
            self.mouth_corner_inout_r,
            self.mouth_open,
            self.mouth_wide,
        ]
    }
}

/// Feature names in wire order, for the stream `aux` block.
pub const FEATURE_NAMES: [&str; 14] = [
    "eye_l",
    "eye_r",
    "eyebrow_steepness_l",
    "eyebrow_updown_l",
    "eyebrow_quirk_l",
    "eyebrow_steepness_r",
    "eyebrow_updown_r",
    "eyebrow_quirk_r",
    "mouth_corner_updown_l",
    "mouth_corner_inout_l",
    "mouth_corner_updown_r",
    "mouth_corner_inout_r",
    "mouth_open",
    "mouth_wide",
];

/// One decoded OpenSeeFace frame. 2D points are stored in
/// logical (x, y) image order (the wire packs (y, x)); 3D points
/// are restored to sender space (the wire negates y and z).
#[derive(Debug, Clone, PartialEq)]
pub struct OsfFrame {
    pub timestamp_s: f64,
    pub face_id: i32,
    pub image_width: f32,
    pub image_height: f32,
    /// Right eye openness, 0..1 (1 = open). First on the wire.
    pub eye_open_right: f32,
    /// Left eye openness, 0..1 (1 = open). Second on the wire.
    pub eye_open_left: f32,
    /// Sender's 3D fit succeeded.
    pub success: bool,
    pub pnp_error: f32,
    /// (x, y, z, w).
    pub quaternion: [f32; 4],
    /// Raw OpenCV Euler triple, degrees. Carried, never used.
    pub euler_raw: [f32; 3],
    pub translation: [f32; 3],
    pub confidences: [f32; 68],
    /// (x, y) image coordinates; 66/67 are the pupils.
    pub points_2d: [[f32; 2]; 68],
    /// Sender-space (x, y, z); 66/67 pupils, 68/69 eyeball centres.
    pub points_3d: [[f32; 3]; 70],
    pub features: Features,
}

struct Reader<'a> {
    bytes: &'a [u8],
    off: usize,
}

impl<'a> Reader<'a> {
    fn f32(&mut self) -> f32 {
        let v = f32::from_le_bytes(self.bytes[self.off..self.off + 4].try_into().unwrap());
        self.off += 4;
        v
    }
    fn f32s<const N: usize>(&mut self) -> [f32; N] {
        let mut out = [0.0; N];
        for v in &mut out {
            *v = self.f32();
        }
        out
    }
}

/// Decode one frame. Pure on bytes; refuses any length other
/// than [`FRAME_LEN`] by named error, never panics.
pub fn decode(bytes: &[u8]) -> Result<OsfFrame, OsfError> {
    if bytes.len() != FRAME_LEN {
        return Err(OsfError::BadLength { expected: FRAME_LEN, got: bytes.len() });
    }
    let mut r = Reader { bytes, off: 0 };
    let timestamp_s = f64::from_le_bytes(bytes[0..8].try_into().unwrap());
    r.off = 8;
    let face_id = i32::from_le_bytes(bytes[8..12].try_into().unwrap());
    r.off = 12;
    let image_width = r.f32();
    let image_height = r.f32();
    let eye_open_right = r.f32();
    let eye_open_left = r.f32();
    let success = bytes[28] != 0;
    r.off = 29;
    let pnp_error = r.f32();
    let quaternion = r.f32s::<4>();
    let euler_raw = r.f32s::<3>();
    let translation = r.f32s::<3>();
    let confidences = r.f32s::<68>();
    let mut points_2d = [[0.0; 2]; 68];
    for p in &mut points_2d {
        let (y, x) = (r.f32(), r.f32());
        *p = [x, y];
    }
    let mut points_3d = [[0.0; 3]; 70];
    for p in &mut points_3d {
        let (x, y, z) = (r.f32(), r.f32(), r.f32());
        *p = [x, -y, -z];
    }
    let f = r.f32s::<14>();
    let features = Features {
        eye_l: f[0],
        eye_r: f[1],
        eyebrow_steepness_l: f[2],
        eyebrow_updown_l: f[3],
        eyebrow_quirk_l: f[4],
        eyebrow_steepness_r: f[5],
        eyebrow_updown_r: f[6],
        eyebrow_quirk_r: f[7],
        mouth_corner_updown_l: f[8],
        mouth_corner_inout_l: f[9],
        mouth_corner_updown_r: f[10],
        mouth_corner_inout_r: f[11],
        mouth_open: f[12],
        mouth_wide: f[13],
    };
    debug_assert_eq!(r.off, FRAME_LEN);
    Ok(OsfFrame {
        timestamp_s,
        face_id,
        image_width,
        image_height,
        eye_open_right,
        eye_open_left,
        success,
        pnp_error,
        quaternion,
        euler_raw,
        translation,
        confidences,
        points_2d,
        points_3d,
        features,
    })
}

/// Thin UDP receive: one datagram, decoded. A datagram of any
/// other size is an `InvalidData` I/O error.
pub fn recv_frame(socket: &std::net::UdpSocket) -> std::io::Result<OsfFrame> {
    let mut buf = [0u8; 2048];
    let (n, _) = socket.recv_from(&mut buf)?;
    decode(&buf[..n]).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

/// The 11 mapped parameters of one frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FaceParams {
    pub angle_x: f32,
    pub angle_y: f32,
    pub angle_z: f32,
    pub eye_l_open: f32,
    pub eye_r_open: f32,
    pub eye_ball_x: f32,
    pub eye_ball_y: f32,
    pub brow_l_y: f32,
    pub brow_r_y: f32,
    pub mouth_open_y: f32,
    pub mouth_form: f32,
}

impl Default for FaceParams {
    /// The spec defaults from [`PARAM_SPEC`] (neutral, eyes open).
    fn default() -> Self {
        FaceParams {
            angle_x: 0.0,
            angle_y: 0.0,
            angle_z: 0.0,
            eye_l_open: 1.0,
            eye_r_open: 1.0,
            eye_ball_x: 0.0,
            eye_ball_y: 0.0,
            brow_l_y: 0.0,
            brow_r_y: 0.0,
            mouth_open_y: 0.0,
            mouth_form: 0.0,
        }
    }
}

impl FaceParams {
    /// Values in [`PARAM_SPEC`] order.
    pub fn as_array(&self) -> [f32; 11] {
        [
            self.angle_x,
            self.angle_y,
            self.angle_z,
            self.eye_l_open,
            self.eye_r_open,
            self.eye_ball_x,
            self.eye_ball_y,
            self.brow_l_y,
            self.brow_r_y,
            self.mouth_open_y,
            self.mouth_form,
        ]
    }
}

/// Clamp to `min..=max`; non-finite input becomes `min.max(0.0).min(max)`
/// (the in-range neutral), so the mapper can never emit NaN/inf.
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

/// YXZ Euler angles (degrees) of a quaternion (x, y, z, w):
/// (yaw about Y, pitch about X, roll about Z). A zero or
/// non-finite quaternion yields (0, 0, 0).
fn quat_yxz_deg(q: [f32; 4]) -> (f32, f32, f32) {
    let [x, y, z, w] = q;
    let n = (x * x + y * y + z * z + w * w).sqrt();
    if !n.is_finite() || n == 0.0 {
        return (0.0, 0.0, 0.0);
    }
    let (x, y, z, w) = (x / n, y / n, z / n, w / n);
    // Rotation matrix elements (row-major).
    let r02 = 2.0 * (x * z + w * y);
    let r12 = 2.0 * (y * z - w * x);
    let r22 = 1.0 - 2.0 * (x * x + y * y);
    let r10 = 2.0 * (x * y + w * z);
    let r11 = 1.0 - 2.0 * (x * x + z * z);
    let pitch = (-r12).clamp(-1.0, 1.0).asin();
    let yaw = r02.atan2(r22);
    let roll = r10.atan2(r11);
    (yaw.to_degrees(), pitch.to_degrees(), roll.to_degrees())
}

/// Normalised gaze direction component mean over both eyes.
/// Returns (nx, ny) of the mean normalised pupil−centre vector,
/// or (0, 0) when either eye's geometry is degenerate/non-finite.
fn gaze_xy(frame: &OsfFrame) -> (f32, f32) {
    let dir = |pupil: [f32; 3], centre: [f32; 3]| -> Option<[f32; 3]> {
        let d = [pupil[0] - centre[0], pupil[1] - centre[1], pupil[2] - centre[2]];
        let n = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        if n.is_finite() && n > 0.0 {
            Some([d[0] / n, d[1] / n, d[2] / n])
        } else {
            None
        }
    };
    let right = dir(frame.points_3d[66], frame.points_3d[68]);
    let left = dir(frame.points_3d[67], frame.points_3d[69]);
    match (right, left) {
        (Some(r), Some(l)) => ((r[0] + l[0]) / 2.0, (r[1] + l[1]) / 2.0),
        (Some(r), None) => (r[0], r[1]),
        (None, Some(l)) => (l[0], l[1]),
        (None, None) => (0.0, 0.0),
    }
}

/// Map one decoded frame onto the 11 parameters. Pure; output
/// is always finite and in range, whatever the frame carries.
pub fn map_frame(frame: &OsfFrame) -> FaceParams {
    let (yaw, pitch, roll) = quat_yxz_deg(frame.quaternion);
    let (nx, ny) = gaze_xy(frame);
    let feat = &frame.features;
    FaceParams {
        angle_x: clamp(yaw, -30.0, 30.0),
        angle_y: clamp(pitch, -30.0, 30.0),
        angle_z: clamp(roll, -30.0, 30.0),
        eye_l_open: clamp01(frame.eye_open_left),
        eye_r_open: clamp01(frame.eye_open_right),
        eye_ball_x: clamp(nx * GAZE_GAIN, -1.0, 1.0),
        eye_ball_y: clamp(-ny * GAZE_GAIN, -1.0, 1.0),
        brow_l_y: clamp(feat.eyebrow_updown_l * BROW_GAIN, -1.0, 1.0),
        brow_r_y: clamp(feat.eyebrow_updown_r * BROW_GAIN, -1.0, 1.0),
        mouth_open_y: clamp01(feat.mouth_open * MOUTH_GAIN),
        mouth_form: clamp(
            (feat.mouth_corner_updown_l + feat.mouth_corner_updown_r) / 2.0 * FORM_GAIN,
            -1.0,
            1.0,
        ),
    }
}

fn fmt_f32(v: f32) -> String {
    if v.is_finite() {
        format!("{v}")
    } else {
        "0".to_string()
    }
}

/// Stateful stream source: holds the last good parameters and
/// emits `estate-faceparams/1` JSONL lines. On `success = 0`
/// frames it emits `face: false` with the held parameters.
#[derive(Debug, Default)]
pub struct Source {
    held: FaceParams,
    index: u64,
}

impl Source {
    pub fn new() -> Self {
        Self::default()
    }

    /// The stream header line (format id, source block with the
    /// protocol, frame size and gains, the 11-parameter spec).
    pub fn header(&self) -> String {
        let mut params = String::new();
        for (i, (id, min, max, default)) in PARAM_SPEC.iter().enumerate() {
            if i > 0 {
                params.push(',');
            }
            params.push_str(&format!(
                "{{\"id\":\"{id}\",\"min\":{},\"max\":{},\"default\":{}}}",
                fmt_f32(*min),
                fmt_f32(*max),
                fmt_f32(*default)
            ));
        }
        format!(
            "{{\"format\":\"estate-faceparams/1\",\"source\":{{\"kind\":\"OpenSeeFace protocol\",\"protocol\":\"openseeface-udp\",\"frame_bytes\":{FRAME_LEN},\"gains\":{{\"gaze\":{},\"brow\":{},\"mouth\":{},\"form\":{}}}}},\"params\":[{params}]}}",
            fmt_f32(GAZE_GAIN),
            fmt_f32(BROW_GAIN),
            fmt_f32(MOUTH_GAIN),
            fmt_f32(FORM_GAIN)
        )
    }

    /// Decode one frame's bytes and emit its stream line. On a
    /// `success = 0` frame the line carries `face: false` and
    /// the held parameters; the raw features still travel in
    /// `aux`. Bad lengths are refused by [`OsfError`].
    pub fn push_bytes(&mut self, bytes: &[u8]) -> Result<String, OsfError> {
        let frame = decode(bytes)?;
        let face = frame.success;
        if face {
            self.held = map_frame(&frame);
        }
        let p = self.held.as_array();
        let mut params = String::new();
        for (i, (spec, v)) in PARAM_SPEC.iter().zip(p.iter()).enumerate() {
            if i > 0 {
                params.push(',');
            }
            params.push_str(&format!("\"{}\":{}", spec.0, fmt_f32(*v)));
        }
        let feat = frame.features.as_array();
        let mut aux = String::new();
        for (i, (name, v)) in FEATURE_NAMES.iter().zip(feat.iter()).enumerate() {
            if i > 0 {
                aux.push(',');
            }
            aux.push_str(&format!("\"{name}\":{}", fmt_f32(*v)));
        }
        let line = format!(
            "{{\"i\":{},\"t\":{},\"face\":{face},\"p\":{{{params}}},\"aux\":{{{aux},\"eye_open_right\":{},\"eye_open_left\":{},\"pnp_error\":{}}}}}",
            self.index,
            frame.timestamp_s,
            fmt_f32(frame.eye_open_right),
            fmt_f32(frame.eye_open_left),
            fmt_f32(frame.pnp_error),
        );
        self.index += 1;
        Ok(line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Synthetic-frame builder: a neutral valid frame the tests
    /// plant known values into. Mirrors the sender's packing,
    /// including (y, x) 2D order and (x, −y, −z) 3D negation.
    struct Builder {
        b: [u8; FRAME_LEN],
    }

    impl Builder {
        fn new() -> Self {
            let mut b = Builder { b: [0; FRAME_LEN] };
            b.f64_at(0, 1.25);
            b.i32_at(8, 7);
            b.f32_at(12, 640.0);
            b.f32_at(16, 480.0);
            b.f32_at(20, 1.0); // eye_open_right
            b.f32_at(24, 1.0); // eye_open_left
            b.b[28] = 1;
            b.f32_at(29, 0.5);
            b.f32_at(45, 1.0); // quaternion w
            b
        }
        fn f64_at(&mut self, off: usize, v: f64) {
            self.b[off..off + 8].copy_from_slice(&v.to_le_bytes());
        }
        fn i32_at(&mut self, off: usize, v: i32) {
            self.b[off..off + 4].copy_from_slice(&v.to_le_bytes());
        }
        fn f32_at(&mut self, off: usize, v: f32) {
            self.b[off..off + 4].copy_from_slice(&v.to_le_bytes());
        }
        /// Plant a sender-space 2D point (x, y); packed (y, x).
        fn point2d(&mut self, idx: usize, x: f32, y: f32) {
            self.f32_at(345 + idx * 8, y);
            self.f32_at(345 + idx * 8 + 4, x);
        }
        /// Plant a sender-space 3D point; packed (x, −y, −z).
        fn point3d(&mut self, idx: usize, x: f32, y: f32, z: f32) {
            self.f32_at(889 + idx * 12, x);
            self.f32_at(889 + idx * 12 + 4, -y);
            self.f32_at(889 + idx * 12 + 8, -z);
        }
        fn feature(&mut self, idx: usize, v: f32) {
            self.f32_at(1729 + idx * 4, v);
        }
        /// Plant a rotation of `deg` degrees about a unit axis.
        fn axis_quat(&mut self, axis: [f32; 3], deg: f32) {
            let half = (deg / 2.0).to_radians();
            self.quat(axis[0] * half.sin(), axis[1] * half.sin(), axis[2] * half.sin(), half.cos());
        }
        fn quat(&mut self, x: f32, y: f32, z: f32, w: f32) {
            self.f32_at(33, x);
            self.f32_at(37, y);
            self.f32_at(41, z);
            self.f32_at(45, w);
        }
    }

    #[test]
    fn round_trip_full_frame() {
        let mut b = Builder::new();
        b.f32_at(73, 0.11); // confidence 0
        b.f32_at(73 + 67 * 4, 0.99); // confidence 67
        b.point2d(0, 10.0, 20.0);
        b.point2d(66, 111.0, 222.0); // right pupil
        b.point3d(1, 1.0, 2.0, 3.0);
        b.point3d(68, -4.0, -5.0, -6.0); // right eyeball centre
        b.feature(0, 0.25);
        b.feature(13, -0.75);
        b.f32_at(49, 179.0); // euler raw carried, unused
        let f = decode(&b.b).unwrap();
        assert_eq!(f.timestamp_s, 1.25);
        assert_eq!(f.face_id, 7);
        assert_eq!((f.image_width, f.image_height), (640.0, 480.0));
        assert_eq!((f.eye_open_right, f.eye_open_left), (1.0, 1.0));
        assert!(f.success);
        assert_eq!(f.pnp_error, 0.5);
        assert_eq!(f.quaternion, [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(f.euler_raw[0], 179.0);
        assert_eq!(f.confidences[0], 0.11);
        assert_eq!(f.confidences[67], 0.99);
        // (y, x) wire order restored to (x, y).
        assert_eq!(f.points_2d[0], [10.0, 20.0]);
        assert_eq!(f.points_2d[66], [111.0, 222.0]);
        // (x, −y, −z) wire negation restored to sender space.
        assert_eq!(f.points_3d[1], [1.0, 2.0, 3.0]);
        assert_eq!(f.points_3d[68], [-4.0, -5.0, -6.0]);
        assert_eq!(f.features.eye_l, 0.25);
        assert_eq!(f.features.mouth_wide, -0.75);
    }

    #[test]
    fn mapping_planted_blink_yaw_gaze_brow_mouth() {
        let mut b = Builder::new();
        b.f32_at(20, 0.0); // right eye closed
        b.f32_at(24, 0.4); // left eye partly open
        // Yaw +20° about Y.
        b.axis_quat([0.0, 1.0, 0.0], 20.0);
        // Gaze: both pupils offset (0.25, −0.5, √(1−0.0625−0.25))
        // from their centres → normalised nx=0.25, ny=−0.5.
        let dz = (1.0f32 - 0.0625 - 0.25).sqrt();
        b.point3d(68, 0.0, 0.0, 0.0);
        b.point3d(66, 0.25, -0.5, dz);
        b.point3d(69, 10.0, 10.0, 10.0);
        b.point3d(67, 10.25, 9.5, 10.0 + dz);
        b.feature(3, 0.5); // eyebrow_updown_l
        b.feature(6, -0.25); // eyebrow_updown_r
        b.feature(8, 0.4); // mouth_corner_updown_l
        b.feature(10, 0.2); // mouth_corner_updown_r
        b.feature(12, 0.6); // mouth_open
        let p = map_frame(&decode(&b.b).unwrap());
        assert_eq!(p.eye_r_open, 0.0);
        assert_eq!(p.eye_l_open, 0.4);
        assert!((p.angle_x - 20.0).abs() < 0.01, "yaw {}", p.angle_x);
        assert!(p.angle_y.abs() < 0.01 && p.angle_z.abs() < 0.01);
        assert!((p.eye_ball_x - 0.25 * GAZE_GAIN).abs() < 1e-5);
        assert!((p.eye_ball_y - 0.5 * GAZE_GAIN).abs() < 1e-5);
        assert_eq!(p.brow_l_y, 0.5 * BROW_GAIN);
        assert_eq!(p.brow_r_y, -0.25 * BROW_GAIN);
        assert_eq!(p.mouth_open_y, 0.6 * MOUTH_GAIN);
        assert!((p.mouth_form - 0.3 * FORM_GAIN).abs() < 1e-6);
    }

    #[test]
    fn mapping_planted_pitch_and_roll() {
        let mut b = Builder::new();
        // Pitch +15° about X.
        b.axis_quat([1.0, 0.0, 0.0], 15.0);
        let p = map_frame(&decode(&b.b).unwrap());
        assert!((p.angle_y - 15.0).abs() < 0.01, "pitch {}", p.angle_y);
        // Roll −10° about Z.
        b.axis_quat([0.0, 0.0, 1.0], -10.0);
        let p = map_frame(&decode(&b.b).unwrap());
        assert!((p.angle_z + 10.0).abs() < 0.01, "roll {}", p.angle_z);
        // Yaw past the clamp: +45° → +30.
        b.axis_quat([0.0, 1.0, 0.0], 45.0);
        let p = map_frame(&decode(&b.b).unwrap());
        assert_eq!(p.angle_x, 30.0);
    }

    #[test]
    fn adversarial_lengths_refused_never_panic() {
        for len in [0usize, 1, 1784, 1786, 10000] {
            let buf = vec![0u8; len];
            assert_eq!(
                decode(&buf),
                Err(OsfError::BadLength { expected: FRAME_LEN, got: len }),
                "len {len}"
            );
        }
    }

    #[test]
    fn nan_frame_maps_finite() {
        let mut b = Builder::new();
        for off in (33..FRAME_LEN).step_by(4) {
            b.f32_at(off, f32::NAN);
        }
        let p = map_frame(&decode(&b.b).unwrap());
        for v in p.as_array() {
            assert!(v.is_finite(), "param {v}");
        }
        let mut src = Source::new();
        let line = src.push_bytes(&b.b).unwrap();
        assert!(!line.contains("NaN"), "{line}");
    }

    #[test]
    fn success_zero_holds_params() {
        let mut b = Builder::new();
        b.f32_at(20, 0.3);
        let mut src = Source::new();
        let first = src.push_bytes(&b.b).unwrap();
        assert!(first.contains("\"face\":true"), "{first}");
        assert!(first.contains("\"ParamEyeROpen\":0.3"), "{first}");
        // Failed fit, different eye value: params must hold.
        b.b[28] = 0;
        b.f32_at(20, 0.9);
        let second = src.push_bytes(&b.b).unwrap();
        assert!(second.contains("\"face\":false"), "{second}");
        assert!(second.contains("\"ParamEyeROpen\":0.3"), "{second}");
        assert!(second.contains("\"i\":1"), "{second}");
    }

    #[test]
    fn header_names_format_source_and_gains() {
        let h = Source::new().header();
        assert!(h.contains("\"format\":\"estate-faceparams/1\""), "{h}");
        assert!(h.contains("OpenSeeFace"), "{h}");
        assert!(h.contains("\"frame_bytes\":1785"), "{h}");
        for (id, _, _, _) in PARAM_SPEC {
            assert!(h.contains(id), "header missing {id}");
        }
    }
}
