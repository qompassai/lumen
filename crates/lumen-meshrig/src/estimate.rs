//! Face-region estimation: a draft [`Rig`] derived geometrically
//! from a landmark set. This is the estate's landmark source for
//! the no-layers case — MediaPipe-class landmarks arrive as
//! data (the tracker itself is another item's build), and every
//! derived value is a documented closed-form function of them,
//! so a planted landmark set yields a hand-computable rig. The
//! result is a draft: eye opening polygons are constructed
//! ellipses and lid curves are sampled from them by
//! [`complete_lids`]; a human or agent review pass remains the
//! authoring step, as in the upstream flow.

use crate::error::RigError;
use crate::rig::{
    BandEllipse, Body, Buns, Ellipse, Eye, Face, FineRect, Head, ImageSize, MeshSpec, Mouth, Point,
    Rig, RotEllipse, View, sample_lid_curves,
};

/// One eye's landmarks: the two corners and the top/bottom
/// midpoints of the opening.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EyeLandmarks {
    pub outer: Point,
    pub inner: Point,
    pub top: Point,
    pub bottom: Point,
}

/// The landmark set a draft rig is estimated from. Image-left /
/// image-right throughout (not anatomical).
#[derive(Debug, Clone, PartialEq)]
pub struct Landmarks {
    pub eye_l: EyeLandmarks,
    pub eye_r: EyeLandmarks,
    pub nose_tip: Point,
    pub mouth_l: Point,
    pub mouth_r: Point,
    /// The lowest point of the closed mouth line.
    pub mouth_bottom: Point,
    pub chin: Point,
    pub forehead: Point,
    pub face_l: Point,
    pub face_r: Point,
    pub ear_l: Option<Point>,
    pub ear_r: Option<Point>,
    pub brow_l: Point,
    pub brow_r: Point,
    pub shoulder_l: Point,
    pub shoulder_r: Point,
}

fn mid(a: Point, b: Point) -> Point {
    [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
}

fn dist(a: Point, b: Point) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

fn ellipse_polygon(cx: f64, cy: f64, rx: f64, ry: f64) -> Vec<Point> {
    (0..16)
        .map(|i| {
            let t = std::f64::consts::TAU * (i as f64) / 16.0;
            [cx + rx * t.cos(), cy + ry * t.sin()]
        })
        .collect()
}

fn eye_from_landmarks(e: &EyeLandmarks) -> (Ellipse, Eye) {
    let centre = mid(e.outer, e.inner);
    let half_w = dist(e.outer, e.inner) / 2.0;
    let half_h = dist(e.top, e.bottom) / 2.0;
    let ellipse = Ellipse {
        cx: centre[0],
        cy: centre[1],
        rx: half_w * 1.45,
        ry: half_h.max(1.0) * 2.2,
    };
    let opening = ellipse_polygon(centre[0], centre[1], half_w, half_h.max(1.0));
    let roi = ellipse_polygon(centre[0], centre[1], half_w * 1.5, half_h.max(1.0) * 2.0);
    (
        ellipse,
        Eye {
            opening,
            roi,
            x0: None,
            x1: None,
            top: None,
            bot: None,
        },
    )
}

/// Estimate a draft rig for an image of `width` x `height` from
/// landmarks. All proportions are the documented constants in
/// this function; nothing is inferred by a model.
pub fn estimate(width: u32, height: u32, lm: &Landmarks) -> Rig {
    let w = width as f64;
    let h = height as f64;
    let face_cx = (lm.face_l[0] + lm.face_r[0]) / 2.0;
    let face_half_w = (lm.face_r[0] - lm.face_l[0]).abs() / 2.0;
    let face_h = lm.chin[1] - lm.forehead[1];
    let head = Head {
        cx: face_cx,
        cy: lm.forehead[1] + face_h * 0.44,
        rx: face_half_w * 1.12,
        ry: face_h * 0.58,
        shift_x: 0.035 * w,
        shift_y: 0.025 * h,
        pivot_x: face_cx,
        pivot_y: lm.chin[1] + face_h * 0.18,
        max_roll: 0.15,
        weight_band: [lm.chin[1] - face_h * 0.06, lm.chin[1] + face_h * 0.34],
        turn_band: [lm.chin[1] + face_h * 0.02, lm.chin[1] + face_h * 0.55],
        weight_outline: None,
        weight_feather: None,
    };
    let chest_c = mid(lm.shoulder_l, lm.shoulder_r);
    let body = Body {
        pivot_x: face_cx,
        pivot_y: h * 1.3,
        max_roll: 0.035,
        breath_band: [chest_c[1] + face_h * 0.25, h],
        roll_band: [chest_c[1] - face_h * 0.1, h],
        chest: Ellipse {
            cx: chest_c[0],
            cy: chest_c[1] + face_h * 0.22,
            rx: face_half_w * 0.95,
            ry: face_h * 0.42,
        },
        shoulders: vec![
            Ellipse {
                cx: lm.shoulder_l[0],
                cy: lm.shoulder_l[1],
                rx: face_half_w * 0.42,
                ry: face_h * 0.18,
            },
            Ellipse {
                cx: lm.shoulder_r[0],
                cy: lm.shoulder_r[1],
                rx: face_half_w * 0.42,
                ry: face_h * 0.18,
            },
        ],
        hip: None,
    };
    let (eye_a, eye_l) = eye_from_landmarks(&lm.eye_l);
    let (eye_b, eye_r) = eye_from_landmarks(&lm.eye_r);
    let ear_size = [face_half_w * 0.14, face_h * 0.11];
    let ear_l = lm
        .ear_l
        .unwrap_or([lm.face_l[0] + ear_size[0] * 0.4, eye_a.cy]);
    let ear_r = lm
        .ear_r
        .unwrap_or([lm.face_r[0] - ear_size[0] * 0.4, eye_b.cy]);
    let brow_c = mid(lm.brow_l, lm.brow_r);
    let mouth_c = mid(lm.mouth_l, lm.mouth_r);
    let face = Face {
        nose: Ellipse {
            cx: lm.nose_tip[0],
            cy: lm.nose_tip[1],
            rx: face_half_w * 0.11,
            ry: face_h * 0.07,
        },
        mouth: Ellipse {
            cx: mouth_c[0],
            cy: mouth_c[1],
            rx: dist(lm.mouth_l, lm.mouth_r) * 0.62,
            ry: face_h * 0.055,
        },
        eye_a,
        eye_b,
        ear_l: Ellipse {
            cx: ear_l[0],
            cy: ear_l[1],
            rx: ear_size[0],
            ry: ear_size[1],
        },
        ear_r: Ellipse {
            cx: ear_r[0],
            cy: ear_r[1],
            rx: ear_size[0],
            ry: ear_size[1],
        },
        brow: BandEllipse {
            cx: brow_c[0],
            cy: brow_c[1],
            rx: face_half_w * 0.52,
            ry: face_h * 0.045,
            band: [brow_c[1] + face_h * 0.03, brow_c[1] + face_h * 0.09],
        },
        jaw: BandEllipse {
            cx: face_cx,
            cy: lm.chin[1] - face_h * 0.10,
            rx: face_half_w * 0.52,
            ry: face_h * 0.12,
            band: [mouth_c[1] + face_h * 0.04, lm.chin[1] - face_h * 0.03],
        },
    };
    let mouth_angle = (lm.mouth_r[1] - lm.mouth_l[1]).atan2(lm.mouth_r[0] - lm.mouth_l[0]);
    let mouth = Mouth {
        cx: mouth_c[0],
        cy: mouth_c[1],
        angle: mouth_angle,
        half_len: dist(lm.mouth_l, lm.mouth_r) / 2.0,
        bow: (lm.mouth_bottom[1] - mouth_c[1]).max(0.0) * 0.6,
        area: RotEllipse {
            cx: mouth_c[0],
            cy: mouth_c[1] + face_h * 0.01,
            rx: dist(lm.mouth_l, lm.mouth_r) * 0.66,
            ry: face_h * 0.075,
            angle: mouth_angle,
        },
    };
    let cheek_y = mouth_c[1] + (lm.chin[1] - mouth_c[1]) * 0.30;
    let cheeks = vec![
        [face_cx - face_half_w * 0.52, cheek_y],
        [face_cx + face_half_w * 0.52, cheek_y],
    ];
    let eye_mid = mid(
        mid(lm.eye_l.outer, lm.eye_l.inner),
        mid(lm.eye_r.outer, lm.eye_r.inner),
    );
    let base_cell = ((w / 56.0).round() as u32).clamp(8, 24);
    let mesh = MeshSpec {
        base_cell,
        fine: FineRect {
            x0: (head.cx - head.rx).max(0.0),
            x1: (head.cx + head.rx).min(w),
            y0: (head.cy - head.ry).max(0.0),
            y1: (lm.chin[1] + face_h * 0.1).min(h),
            cell: (base_cell / 2).max(4),
        },
        hand_cell: 9,
        tassel_cell: 6,
        eye_ball_cell: 4,
        eye_cell: 3,
        sprite_cell: 4,
        cloth_cell: None,
    };
    Rig {
        version: 1,
        image: ImageSize { width, height },
        head,
        body,
        face,
        buns: None::<Buns>,
        eyes: vec![eye_l, eye_r],
        mouth,
        cheeks,
        strands: Vec::new(),
        accessories: Vec::new(),
        hand: None,
        mesh,
        view: View {
            pad_top: 0.0,
            pad_side: 0.0,
            gaze_center: Some(eye_mid),
            iris_travel: Some(0.15 * dist(lm.eye_l.outer, lm.eye_l.inner)),
        },
        extra: serde_json::Map::new(),
    }
}

/// Fill in every eye's generated lid-sample group from its
/// opening polygon, turning a draft rig into a complete one.
pub fn complete_lids(rig: &mut Rig) -> Result<(), RigError> {
    for eye in &mut rig.eyes {
        let curves = sample_lid_curves(&eye.opening)?;
        eye.x0 = Some(curves.x0);
        eye.x1 = Some(curves.x1);
        eye.top = Some(curves.top);
        eye.bot = Some(curves.bot);
    }
    Ok(())
}
