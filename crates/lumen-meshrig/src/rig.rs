//! The `rig.json` format v1 data model: analytic geometry over one
//! uncut source image, in source-image pixels (origin top-left,
//! x right, y down; angles in radians).
//!
//! Field shapes and meanings follow mesh-avatar-studio's rig
//! format (MIT), re-derived natively. Groups this crate does not
//! evaluate — the experimental `cloth`, `legs` and `arms` groups,
//! and any future group — are preserved verbatim in
//! [`Rig::extra`] so a load → save round-trip never loses them;
//! their solvers are named residuals, not silently dropped data.

use serde::{Deserialize, Serialize};

use crate::error::RigError;

/// A point in source-image pixels, `[x, y]`.
pub type Point = [f64; 2];

/// A `[start, end]` fade band in source-image pixels.
pub type Band = [f64; 2];

/// An axis-aligned ellipse influence region.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ellipse {
    pub cx: f64,
    pub cy: f64,
    pub rx: f64,
    pub ry: f64,
}

/// An ellipse with a y fade band (brow, jaw).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BandEllipse {
    pub cx: f64,
    pub cy: f64,
    pub rx: f64,
    pub ry: f64,
    pub band: Band,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Head {
    pub cx: f64,
    pub cy: f64,
    pub rx: f64,
    pub ry: f64,
    pub shift_x: f64,
    pub shift_y: f64,
    pub pivot_x: f64,
    pub pivot_y: f64,
    pub max_roll: f64,
    pub weight_band: Band,
    pub turn_band: Band,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight_outline: Option<Vec<Point>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight_feather: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hip {
    pub shift: f64,
    pub band: Band,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Body {
    pub pivot_x: f64,
    pub pivot_y: f64,
    pub max_roll: f64,
    pub breath_band: Band,
    pub roll_band: Band,
    pub chest: Ellipse,
    pub shoulders: Vec<Ellipse>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hip: Option<Hip>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Face {
    pub nose: Ellipse,
    pub mouth: Ellipse,
    pub eye_a: Ellipse,
    pub eye_b: Ellipse,
    pub ear_l: Ellipse,
    pub ear_r: Ellipse,
    pub brow: BandEllipse,
    pub jaw: BandEllipse,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Buns {
    pub bun_l: Ellipse,
    pub bun_r: Ellipse,
}

/// One eye: the traced opening polygon, its ROI polygon, and the
/// generated lid curves (24 samples each). The four generated
/// fields are all present in a complete rig and all absent in a
/// draft; [`sample_lid_curves`] derives them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Eye {
    pub opening: Vec<Point>,
    pub roi: Vec<Point>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x0: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x1: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<Vec<f64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot: Option<Vec<f64>>,
}

/// The sampled lid curves of one eye: 24 upper and 24 lower y
/// values evenly spaced from `x0` to `x1`.
#[derive(Debug, Clone, PartialEq)]
pub struct LidCurves {
    pub x0: f64,
    pub x1: f64,
    pub top: Vec<f64>,
    pub bot: Vec<f64>,
}

impl Eye {
    /// The eye's lid curves: the stored samples when present, else
    /// sampled from the opening polygon.
    pub fn lid_curves(&self) -> Result<LidCurves, RigError> {
        match (&self.x0, &self.x1, &self.top, &self.bot) {
            (Some(x0), Some(x1), Some(top), Some(bot)) => Ok(LidCurves {
                x0: *x0,
                x1: *x1,
                top: top.clone(),
                bot: bot.clone(),
            }),
            (None, None, None, None) => sample_lid_curves(&self.opening),
            _ => Err(RigError::PartialLidSamples { eye: 0 }),
        }
    }
}

/// Sample the 24-point lid curves of an eye opening polygon: at
/// each of 24 evenly spaced x positions from the polygon's leftmost
/// to rightmost point, the top curve is the smallest and the bottom
/// curve the largest y where the vertical line crosses the polygon
/// boundary.
pub fn sample_lid_curves(opening: &[Point]) -> Result<LidCurves, RigError> {
    if opening.len() < 3 {
        return Err(RigError::DegeneratePolygon {
            path: "eyes.opening".into(),
        });
    }
    let x0 = opening.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min);
    let x1 = opening
        .iter()
        .map(|p| p[0])
        .fold(f64::NEG_INFINITY, f64::max);
    if x1.partial_cmp(&x0) != Some(std::cmp::Ordering::Greater) {
        return Err(RigError::DegeneratePolygon {
            path: "eyes.opening".into(),
        });
    }
    let mut top = Vec::with_capacity(24);
    let mut bot = Vec::with_capacity(24);
    let n = opening.len();
    for i in 0..24 {
        let x = x0 + (x1 - x0) * (i as f64) / 23.0;
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for j in 0..n {
            let a = opening[j];
            let b = opening[(j + 1) % n];
            if (a[0] - x) * (b[0] - x) <= 0.0 && a[0] != b[0] {
                let t = (x - a[0]) / (b[0] - a[0]);
                if (0.0..=1.0).contains(&t) {
                    let y = a[1] + (b[1] - a[1]) * t;
                    lo = lo.min(y);
                    hi = hi.max(y);
                }
            }
        }
        if !lo.is_finite() || !hi.is_finite() {
            return Err(RigError::DegeneratePolygon {
                path: "eyes.opening".into(),
            });
        }
        top.push(lo);
        bot.push(hi);
    }
    Ok(LidCurves { x0, x1, top, bot })
}

/// Interpolate a 24-sample lid curve at source x.
pub fn sample_curve(curve: &LidCurves, top: bool, x: f64) -> f64 {
    let values = if top { &curve.top } else { &curve.bot };
    let t = ((x - curve.x0) / (curve.x1 - curve.x0)).clamp(0.0, 1.0) * 23.0;
    let i = t.floor() as usize;
    if i >= 23 {
        return values[23];
    }
    let frac = t - i as f64;
    values[i] + (values[i + 1] - values[i]) * frac
}

/// A rotated ellipse (the mouth edit area).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RotEllipse {
    pub cx: f64,
    pub cy: f64,
    pub rx: f64,
    pub ry: f64,
    pub angle: f64,
}

/// The mouth line model: a line through the lip corners (centre,
/// angle, half-length) with a downward bow at the middle.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mouth {
    pub cx: f64,
    pub cy: f64,
    pub angle: f64,
    pub half_len: f64,
    pub bow: f64,
    pub area: RotEllipse,
}

/// A hair strand: a root-to-tip polyline with spring parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Strand {
    pub name: String,
    pub nodes: Vec<Point>,
    pub sigma: f64,
    pub k: f64,
    pub max: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccessoryColor {
    pub redness: f64,
    pub min_red: f64,
}

/// A hanging accessory: a two-bone chain from `pivot` to `tip`,
/// split at fraction `split`, cut from the integer search `box_`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Accessory {
    pub name: String,
    pub pivot: Point,
    pub tip: Point,
    pub split: f64,
    #[serde(rename = "box")]
    pub box_: [i64; 4],
    pub color: AccessoryColor,
}

/// The optional hand rig (a hand/forearm occluding the jaw).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hand {
    pub outline: Vec<Point>,
    pub jaw: Vec<Point>,
    pub jaw_range: [f64; 2],
    pub background: Vec<Point>,
    pub elbow: Point,
    pub wrist: Point,
    pub knuckle: Point,
    pub contact: Point,
    pub forearm_share: f64,
    pub arm_band: Band,
    pub wrist_band: Band,
    pub hand_band: Band,
    pub finger_x_band: Band,
    pub finger_y_band: Band,
    pub pin_band: Band,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FineRect {
    pub x0: f64,
    pub x1: f64,
    pub y0: f64,
    pub y1: f64,
    pub cell: u32,
}

/// Per-layer mesh cell sizes, in source pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeshSpec {
    pub base_cell: u32,
    pub fine: FineRect,
    pub hand_cell: u32,
    pub tassel_cell: u32,
    pub eye_ball_cell: u32,
    pub eye_cell: u32,
    pub sprite_cell: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloth_cell: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub pad_top: f64,
    pub pad_side: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gaze_center: Option<Point>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iris_travel: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageSize {
    pub width: u32,
    pub height: u32,
}

/// How much of the format a validation pass enforces: `Draft`
/// accepts the intentionally-incomplete authoring state (untraced
/// or unsampled eyes); `Complete` requires the full geometry the
/// evaluator consumes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Completeness {
    Draft,
    Complete,
}

/// A complete `rig.json` v1 document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rig {
    pub version: u32,
    pub image: ImageSize,
    pub head: Head,
    pub body: Body,
    pub face: Face,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buns: Option<Buns>,
    pub eyes: Vec<Eye>,
    pub mouth: Mouth,
    /// Exactly two blush centres, image-left then image-right.
    pub cheeks: Vec<Point>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub strands: Vec<Strand>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub accessories: Vec<Accessory>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hand: Option<Hand>,
    pub mesh: MeshSpec,
    pub view: View,
    /// Groups this crate preserves but does not evaluate
    /// (`cloth`, `legs`, `arms`, and future groups), verbatim.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

fn finite(path: &str, v: f64) -> Result<(), RigError> {
    if v.is_finite() {
        Ok(())
    } else {
        Err(RigError::NonFinite { path: path.into() })
    }
}

fn positive(path: &str, v: f64) -> Result<(), RigError> {
    finite(path, v)?;
    if v > 0.0 {
        Ok(())
    } else {
        Err(RigError::NonPositive { path: path.into() })
    }
}

fn band(path: &str, b: Band) -> Result<(), RigError> {
    finite(&format!("{path}[0]"), b[0])?;
    finite(&format!("{path}[1]"), b[1])?;
    if b[0] < b[1] {
        Ok(())
    } else {
        Err(RigError::BadBand { path: path.into() })
    }
}

fn ellipse(path: &str, e: &Ellipse) -> Result<(), RigError> {
    finite(&format!("{path}.cx"), e.cx)?;
    finite(&format!("{path}.cy"), e.cy)?;
    positive(&format!("{path}.rx"), e.rx)?;
    positive(&format!("{path}.ry"), e.ry)
}

fn band_ellipse(path: &str, e: &BandEllipse) -> Result<(), RigError> {
    ellipse(
        path,
        &Ellipse {
            cx: e.cx,
            cy: e.cy,
            rx: e.rx,
            ry: e.ry,
        },
    )?;
    band(&format!("{path}.band"), e.band)
}

fn points(path: &str, pts: &[Point], min: usize) -> Result<(), RigError> {
    if pts.len() < min {
        return Err(RigError::DegeneratePolygon { path: path.into() });
    }
    for (i, p) in pts.iter().enumerate() {
        finite(&format!("{path}[{i}][0]"), p[0])?;
        finite(&format!("{path}[{i}][1]"), p[1])?;
    }
    Ok(())
}

fn safe_name(path: &str, name: &str) -> Result<(), RigError> {
    if !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        Ok(())
    } else {
        Err(RigError::BadName {
            path: path.into(),
            name: name.into(),
        })
    }
}

impl Rig {
    /// Parse a rig document (structural JSON only; call
    /// [`Rig::validate`] before evaluating).
    pub fn from_json(text: &str) -> Result<Rig, RigError> {
        Ok(serde_json::from_str(text)?)
    }

    /// Parse and validate in one step.
    pub fn load(text: &str, completeness: Completeness) -> Result<Rig, RigError> {
        let rig = Rig::from_json(text)?;
        rig.validate(completeness)?;
        Ok(rig)
    }

    /// Serialise. For a validated rig, `from_json(to_json(r))`
    /// is value-equal to `r` and serialises byte-identically.
    pub fn to_json(&self) -> Result<String, RigError> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    /// Validate every invariant of the format at the requested
    /// completeness. Errors are named and path-qualified.
    pub fn validate(&self, completeness: Completeness) -> Result<(), RigError> {
        if self.version != 1 {
            return Err(RigError::UnsupportedVersion(self.version as u64));
        }
        if self.image.width == 0 || self.image.height == 0 {
            return Err(RigError::NonPositive {
                path: "image".into(),
            });
        }
        let h = &self.head;
        finite("head.cx", h.cx)?;
        finite("head.cy", h.cy)?;
        positive("head.rx", h.rx)?;
        positive("head.ry", h.ry)?;
        finite("head.shiftX", h.shift_x)?;
        finite("head.shiftY", h.shift_y)?;
        finite("head.pivotX", h.pivot_x)?;
        finite("head.pivotY", h.pivot_y)?;
        finite("head.maxRoll", h.max_roll)?;
        band("head.weightBand", h.weight_band)?;
        band("head.turnBand", h.turn_band)?;
        if let Some(outline) = &h.weight_outline {
            points("head.weightOutline", outline, 3)?;
        }
        if let Some(feather) = h.weight_feather {
            positive("head.weightFeather", feather)?;
        }
        let b = &self.body;
        finite("body.pivotX", b.pivot_x)?;
        finite("body.pivotY", b.pivot_y)?;
        finite("body.maxRoll", b.max_roll)?;
        band("body.breathBand", b.breath_band)?;
        band("body.rollBand", b.roll_band)?;
        ellipse("body.chest", &b.chest)?;
        for (i, s) in b.shoulders.iter().enumerate() {
            ellipse(&format!("body.shoulders[{i}]"), s)?;
        }
        if let Some(hip) = &b.hip {
            finite("body.hip.shift", hip.shift)?;
            band("body.hip.band", hip.band)?;
        }
        let f = &self.face;
        ellipse("face.nose", &f.nose)?;
        ellipse("face.mouth", &f.mouth)?;
        ellipse("face.eyeA", &f.eye_a)?;
        ellipse("face.eyeB", &f.eye_b)?;
        ellipse("face.earL", &f.ear_l)?;
        ellipse("face.earR", &f.ear_r)?;
        band_ellipse("face.brow", &f.brow)?;
        band_ellipse("face.jaw", &f.jaw)?;
        if let Some(buns) = &self.buns {
            ellipse("buns.bunL", &buns.bun_l)?;
            ellipse("buns.bunR", &buns.bun_r)?;
        }
        if self.eyes.len() != 2 {
            return Err(RigError::EyeCount {
                what: "eyes",
                got: self.eyes.len(),
            });
        }
        for (i, eye) in self.eyes.iter().enumerate() {
            let path = format!("eyes[{i}]");
            points(&format!("{path}.opening"), &eye.opening, 3)?;
            points(&format!("{path}.roi"), &eye.roi, 3)?;
            if completeness == Completeness::Complete && !(14..=20).contains(&eye.opening.len()) {
                return Err(RigError::DegeneratePolygon {
                    path: format!("{path}.opening"),
                });
            }
            let group = [
                eye.x0.is_some(),
                eye.x1.is_some(),
                eye.top.is_some(),
                eye.bot.is_some(),
            ];
            if group.iter().any(|g| *g) && !group.iter().all(|g| *g) {
                return Err(RigError::PartialLidSamples { eye: i });
            }
            if completeness == Completeness::Complete && !group.iter().all(|g| *g) {
                return Err(RigError::PartialLidSamples { eye: i });
            }
            if let (Some(top), Some(bot)) = (&eye.top, &eye.bot) {
                if top.len() != 24 {
                    return Err(RigError::LidSampleLen {
                        eye: i,
                        field: "top",
                        got: top.len(),
                    });
                }
                if bot.len() != 24 {
                    return Err(RigError::LidSampleLen {
                        eye: i,
                        field: "bot",
                        got: bot.len(),
                    });
                }
                for v in top.iter().chain(bot.iter()) {
                    finite(&format!("{path}.top/bot"), *v)?;
                }
            }
            if let (Some(x0), Some(x1)) = (eye.x0, eye.x1) {
                finite(&format!("{path}.x0"), x0)?;
                finite(&format!("{path}.x1"), x1)?;
                if x1 <= x0 {
                    return Err(RigError::DegeneratePolygon {
                        path: format!("{path}.x0/x1"),
                    });
                }
            }
        }
        let m = &self.mouth;
        finite("mouth.cx", m.cx)?;
        finite("mouth.cy", m.cy)?;
        finite("mouth.angle", m.angle)?;
        positive("mouth.halfLen", m.half_len)?;
        finite("mouth.bow", m.bow)?;
        finite("mouth.area.cx", m.area.cx)?;
        finite("mouth.area.cy", m.area.cy)?;
        positive("mouth.area.rx", m.area.rx)?;
        positive("mouth.area.ry", m.area.ry)?;
        finite("mouth.area.angle", m.area.angle)?;
        if self.cheeks.len() != 2 {
            return Err(RigError::EyeCount {
                what: "cheeks",
                got: self.cheeks.len(),
            });
        }
        points("cheeks", &self.cheeks, 2)?;
        for (i, s) in self.strands.iter().enumerate() {
            let path = format!("strands[{i}]");
            safe_name(&format!("{path}.name"), &s.name)?;
            points(&format!("{path}.nodes"), &s.nodes, 2)?;
            positive(&format!("{path}.sigma"), s.sigma)?;
            positive(&format!("{path}.k"), s.k)?;
            positive(&format!("{path}.max"), s.max)?;
        }
        for (i, a) in self.accessories.iter().enumerate() {
            let path = format!("accessories[{i}]");
            safe_name(&format!("{path}.name"), &a.name)?;
            finite(&format!("{path}.pivot[0]"), a.pivot[0])?;
            finite(&format!("{path}.pivot[1]"), a.pivot[1])?;
            finite(&format!("{path}.tip[0]"), a.tip[0])?;
            finite(&format!("{path}.tip[1]"), a.tip[1])?;
            finite(&format!("{path}.split"), a.split)?;
            if a.split <= 0.0 || a.split >= 1.0 {
                return Err(RigError::SplitOutOfRange {
                    accessory: a.name.clone(),
                    split: a.split,
                });
            }
            let bx = a.box_;
            if !(bx[0] >= 0
                && bx[1] >= 0
                && bx[0] < bx[2]
                && bx[1] < bx[3]
                && bx[2] <= self.image.width as i64
                && bx[3] <= self.image.height as i64)
            {
                return Err(RigError::BadBox {
                    accessory: a.name.clone(),
                });
            }
            finite(&format!("{path}.color.redness"), a.color.redness)?;
            finite(&format!("{path}.color.minRed"), a.color.min_red)?;
        }
        if let Some(hand) = &self.hand {
            points("hand.outline", &hand.outline, 3)?;
            points("hand.jaw", &hand.jaw, 2)?;
            points("hand.background", &hand.background, 3)?;
            band("hand.jawRange", hand.jaw_range)?;
            for (name, bd) in [
                ("hand.armBand", hand.arm_band),
                ("hand.wristBand", hand.wrist_band),
                ("hand.handBand", hand.hand_band),
                ("hand.fingerXBand", hand.finger_x_band),
                ("hand.fingerYBand", hand.finger_y_band),
                ("hand.pinBand", hand.pin_band),
            ] {
                band(name, bd)?;
            }
            finite("hand.forearmShare", hand.forearm_share)?;
        }
        let ms = &self.mesh;
        for (name, cell) in [
            ("mesh.baseCell", ms.base_cell),
            ("mesh.fine.cell", ms.fine.cell),
            ("mesh.handCell", ms.hand_cell),
            ("mesh.tasselCell", ms.tassel_cell),
            ("mesh.eyeBallCell", ms.eye_ball_cell),
            ("mesh.eyeCell", ms.eye_cell),
            ("mesh.spriteCell", ms.sprite_cell),
        ] {
            if cell == 0 {
                return Err(RigError::NonPositive { path: name.into() });
            }
        }
        finite("mesh.fine.x0", ms.fine.x0)?;
        finite("mesh.fine.x1", ms.fine.x1)?;
        finite("mesh.fine.y0", ms.fine.y0)?;
        finite("mesh.fine.y1", ms.fine.y1)?;
        if ms.fine.x1 <= ms.fine.x0 || ms.fine.y1 <= ms.fine.y0 {
            return Err(RigError::DegeneratePolygon {
                path: "mesh.fine".into(),
            });
        }
        if let Some(c) = ms.cloth_cell
            && c == 0
        {
            return Err(RigError::NonPositive {
                path: "mesh.clothCell".into(),
            });
        }
        let v = &self.view;
        finite("view.padTop", v.pad_top)?;
        finite("view.padSide", v.pad_side)?;
        if v.pad_top <= -1.0 || v.pad_top >= 1.0 {
            return Err(RigError::BadView {
                field: "padTop",
                value: v.pad_top,
            });
        }
        if v.pad_side <= -0.5 {
            return Err(RigError::BadView {
                field: "padSide",
                value: v.pad_side,
            });
        }
        if let Some(t) = v.iris_travel {
            positive("view.irisTravel", t)?;
        }
        Ok(())
    }
}
