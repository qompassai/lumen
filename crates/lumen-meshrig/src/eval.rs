//! The analytic evaluator: a [`Params`] set deforms a
//! [`LayeredMesh`] built from a [`Rig`], in closed form. No
//! learned inference anywhere: every displacement is a documented
//! formula over the rig's ellipses, bands and pivots, so a planted
//! fixture can be checked against hand-computed geometry.
//!
//! Engine behaviour constants (jaw drop, brow travel, parallax
//! share, breath travel) are fixed here, as the upstream format
//! leaves parameter ranges and motion tuning to the engine.
//!
//! Deformation order, per vertex, from its rest position `p`:
//! 1. jaw drop and brow travel (local, band-faded Gaussians);
//! 2. blink (base and eyeball layers: vertices are drawn toward
//!    the lid mid-line; lid layers use the lid rule in
//!    [`lid_vertex`]);
//! 3. gaze (eyeball layers only: a rigid iris-travel translation);
//! 4. face-feature parallax (features ride the head turn further
//!    than the plate);
//! 5. head turn (shift, turn-band faded);
//! 6. head roll (rotation about the head pivot, weight faded);
//! 7. body roll (rotation about the body pivot, roll-band faded);
//! 8. breath (chest Gaussian rise/fall, breath-band faded).
//!
//! Tassel layers are swung by the two-bone pendulum of
//! [`accessory_skeleton`]; the hand layer follows steps 4–8 only
//! (it is pinned to the face by its contact point). Hair strands
//! are dynamic; see [`StrandSim`].

use crate::mesh::{Layer, LayeredMesh};
use crate::rig::{Accessory, Ellipse, Point, Rig, Strand, sample_curve};

/// Jaw drop at full `ParamMouthOpenY`, px.
pub const JAW_DROP: f64 = 10.0;
/// Lip-region drop at full `ParamMouthOpenY`, px.
pub const MOUTH_DROP: f64 = 6.0;
/// Brow travel at full brow parameter, px.
pub const BROW_TRAVEL: f64 = 6.0;
/// Extra share of the head-turn shift applied at a face feature's
/// Gaussian centre.
pub const PARALLAX: f64 = 0.30;
/// Chest rise at the extremes of `ParamBreath`, px.
pub const BREATH_TRAVEL: f64 = 4.0;

/// A driving parameter set, in the estate's standard ids
/// (`estate-faceparams/1` vocabulary). Angles are in the Cubism
/// degree convention (head ±30, body ±10); opens and breath are
/// 0..1; form, brow, ball and cheek follow their id ranges.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Params {
    pub angle_x: f32,
    pub angle_y: f32,
    pub angle_z: f32,
    pub eye_open_l: f32,
    pub eye_open_r: f32,
    pub eye_smile_l: f32,
    pub eye_smile_r: f32,
    pub eye_ball_x: f32,
    pub eye_ball_y: f32,
    pub brow_l_y: f32,
    pub brow_r_y: f32,
    pub mouth_open_y: f32,
    pub mouth_form: f32,
    pub cheek: f32,
    pub breath: f32,
    pub body_angle_x: f32,
    pub body_angle_z: f32,
}

impl Default for Params {
    fn default() -> Self {
        Params::neutral()
    }
}

impl Params {
    /// The rest pose: eyes open, everything else centred.
    pub fn neutral() -> Params {
        Params {
            angle_x: 0.0,
            angle_y: 0.0,
            angle_z: 0.0,
            eye_open_l: 1.0,
            eye_open_r: 1.0,
            eye_smile_l: 0.0,
            eye_smile_r: 0.0,
            eye_ball_x: 0.0,
            eye_ball_y: 0.0,
            brow_l_y: 0.0,
            brow_r_y: 0.0,
            mouth_open_y: 0.0,
            mouth_form: 0.0,
            cheek: 0.0,
            breath: 0.5,
            body_angle_x: 0.0,
            body_angle_z: 0.0,
        }
    }

    /// Read one parameter by its estate id.
    pub fn get(&self, id: &str) -> Option<f32> {
        Some(match id {
            "ParamAngleX" => self.angle_x,
            "ParamAngleY" => self.angle_y,
            "ParamAngleZ" => self.angle_z,
            "ParamEyeLOpen" => self.eye_open_l,
            "ParamEyeROpen" => self.eye_open_r,
            "ParamEyeLSmile" => self.eye_smile_l,
            "ParamEyeRSmile" => self.eye_smile_r,
            "ParamEyeBallX" => self.eye_ball_x,
            "ParamEyeBallY" => self.eye_ball_y,
            "ParamBrowLY" => self.brow_l_y,
            "ParamBrowRY" => self.brow_r_y,
            "ParamMouthOpenY" => self.mouth_open_y,
            "ParamMouthForm" => self.mouth_form,
            "ParamCheek" => self.cheek,
            "ParamBreath" => self.breath,
            "ParamBodyAngleX" => self.body_angle_x,
            "ParamBodyAngleZ" => self.body_angle_z,
            _ => return None,
        })
    }

    /// Write one parameter by its estate id; `false` for an
    /// unknown id.
    pub fn set(&mut self, id: &str, value: f32) -> bool {
        match id {
            "ParamAngleX" => self.angle_x = value,
            "ParamAngleY" => self.angle_y = value,
            "ParamAngleZ" => self.angle_z = value,
            "ParamEyeLOpen" => self.eye_open_l = value,
            "ParamEyeROpen" => self.eye_open_r = value,
            "ParamEyeLSmile" => self.eye_smile_l = value,
            "ParamEyeRSmile" => self.eye_smile_r = value,
            "ParamEyeBallX" => self.eye_ball_x = value,
            "ParamEyeBallY" => self.eye_ball_y = value,
            "ParamBrowLY" => self.brow_l_y = value,
            "ParamBrowRY" => self.brow_r_y = value,
            "ParamMouthOpenY" => self.mouth_open_y = value,
            "ParamMouthForm" => self.mouth_form = value,
            "ParamCheek" => self.cheek = value,
            "ParamBreath" => self.breath = value,
            "ParamBodyAngleX" => self.body_angle_x = value,
            "ParamBodyAngleZ" => self.body_angle_z = value,
            _ => return false,
        }
        true
    }

    /// The declared `[min, max]` range of an estate id.
    pub fn range(id: &str) -> Option<(f32, f32)> {
        Some(match id {
            "ParamAngleX" | "ParamAngleY" | "ParamAngleZ" => (-30.0, 30.0),
            "ParamBodyAngleX" | "ParamBodyAngleZ" => (-10.0, 10.0),
            "ParamEyeLOpen" | "ParamEyeROpen" | "ParamEyeLSmile" | "ParamEyeRSmile"
            | "ParamMouthOpenY" | "ParamCheek" | "ParamBreath" => (0.0, 1.0),
            "ParamEyeBallX" | "ParamEyeBallY" | "ParamBrowLY" | "ParamBrowRY"
            | "ParamMouthForm" => (-1.0, 1.0),
            _ => return None,
        })
    }

    /// Every estate id this rig consumes, in declaration order.
    pub const IDS: [&'static str; 17] = [
        "ParamAngleX",
        "ParamAngleY",
        "ParamAngleZ",
        "ParamEyeLOpen",
        "ParamEyeROpen",
        "ParamEyeLSmile",
        "ParamEyeRSmile",
        "ParamEyeBallX",
        "ParamEyeBallY",
        "ParamBrowLY",
        "ParamBrowRY",
        "ParamMouthOpenY",
        "ParamMouthForm",
        "ParamCheek",
        "ParamBreath",
        "ParamBodyAngleX",
        "ParamBodyAngleZ",
    ];

    /// Clamp every field into its declared range (the evaluator
    /// clamps; converters refuse instead, so conversion is
    /// lossless).
    pub fn clamped(mut self) -> Params {
        for id in Self::IDS {
            let (lo, hi) = Self::range(id).unwrap();
            if let Some(v) = self.get(id) {
                self.set(id, v.clamp(lo, hi));
            }
        }
        self
    }
}

/// Gaussian influence of an ellipse at `p`: 1 at the centre,
/// `e^-1` on the boundary, decaying outward.
pub fn gauss(p: Point, e: &Ellipse) -> f64 {
    let u = (p[0] - e.cx) / e.rx;
    let v = (p[1] - e.cy) / e.ry;
    (-(u * u + v * v)).exp()
}

/// Fade of a band that is full at and above `band[0]` and zero at
/// and below `band[1]` (head weight/turn, brow, breath, body roll
/// bands all fade this way, downward).
pub fn fade_full_to_zero(band: [f64; 2], y: f64) -> f64 {
    ((band[1] - y) / (band[1] - band[0])).clamp(0.0, 1.0)
}

/// Fade of a band that is zero at `band[0]` and full at `band[1]`
/// (the jaw band, growing toward the chin).
pub fn fade_zero_to_full(band: [f64; 2], y: f64) -> f64 {
    ((y - band[0]) / (band[1] - band[0])).clamp(0.0, 1.0)
}

fn point_in_polygon(p: Point, poly: &[Point]) -> bool {
    let mut inside = false;
    let n = poly.len();
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        if (a[1] > p[1]) != (b[1] > p[1]) {
            let x = a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
            if p[0] < x {
                inside = !inside;
            }
        }
    }
    inside
}

fn distance_to_polygon(p: Point, poly: &[Point]) -> f64 {
    let n = poly.len();
    let mut best = f64::INFINITY;
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let ab = [b[0] - a[0], b[1] - a[1]];
        let len2 = ab[0] * ab[0] + ab[1] * ab[1];
        let t = if len2 > 0.0 {
            (((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let dx = p[0] - (a[0] + ab[0] * t);
        let dy = p[1] - (a[1] + ab[1] * t);
        best = best.min((dx * dx + dy * dy).sqrt());
    }
    best
}

/// The head outline factor: 1 inside `head.weightOutline`, fading
/// to 0 over `head.weightFeather` outside it; 1 when no outline.
fn outline_factor(rig: &Rig, p: Point) -> f64 {
    match &rig.head.weight_outline {
        None => 1.0,
        Some(poly) => {
            if point_in_polygon(p, poly) {
                1.0
            } else {
                let feather = rig.head.weight_feather.unwrap_or(16.0);
                (1.0 - distance_to_polygon(p, poly) / feather).clamp(0.0, 1.0)
            }
        }
    }
}

fn head_ellipse(rig: &Rig) -> Ellipse {
    Ellipse {
        cx: rig.head.cx,
        cy: rig.head.cy,
        rx: rig.head.rx,
        ry: rig.head.ry,
    }
}

/// Head weight at `p` (roll influence).
pub fn head_weight(rig: &Rig, p: Point) -> f64 {
    gauss(p, &head_ellipse(rig))
        * fade_full_to_zero(rig.head.weight_band, p[1])
        * outline_factor(rig, p)
}

/// Head turn weight at `p` (shift influence).
pub fn turn_weight(rig: &Rig, p: Point) -> f64 {
    gauss(p, &head_ellipse(rig))
        * fade_full_to_zero(rig.head.turn_band, p[1])
        * outline_factor(rig, p)
}

fn rotate(p: Point, pivot: Point, angle: f64) -> Point {
    if angle == 0.0 {
        return p; // a zero rotation is exact, not a round-trip
    }
    let (s, c) = angle.sin_cos();
    let dx = p[0] - pivot[0];
    let dy = p[1] - pivot[1];
    [pivot[0] + dx * c - dy * s, pivot[1] + dx * s + dy * c]
}

/// Steps 4–8 of the deformation order, shared by every layer.
/// Weights are taken at the rest position `p`; `q` is the
/// position after the layer's local steps.
fn carry(rig: &Rig, prm: &Params, p: Point, q: Point, parallax: bool) -> Point {
    let nx = (prm.angle_x / 30.0) as f64;
    let ny = (prm.angle_y / 30.0) as f64;
    let nz = (prm.angle_z / 30.0) as f64;
    let mut q = q;
    if parallax {
        let f = &rig.face;
        for e in [&f.nose, &f.mouth, &f.eye_a, &f.eye_b, &f.ear_l, &f.ear_r] {
            let g = gauss(p, e);
            q[0] += rig.head.shift_x * nx * PARALLAX * g;
            q[1] += rig.head.shift_y * ny * PARALLAX * g;
        }
    }
    let tw = turn_weight(rig, p);
    q[0] += rig.head.shift_x * nx * tw;
    q[1] += rig.head.shift_y * ny * tw;
    let hw = head_weight(rig, p);
    q = rotate(
        q,
        [rig.head.pivot_x, rig.head.pivot_y],
        rig.head.max_roll * nz * hw,
    );
    let bw = fade_full_to_zero(rig.body.roll_band, p[1]);
    q = rotate(
        q,
        [rig.body.pivot_x, rig.body.pivot_y],
        rig.body.max_roll * (prm.body_angle_z / 10.0) as f64 * bw,
    );
    q[1] -= (prm.breath as f64 - 0.5)
        * BREATH_TRAVEL
        * gauss(p, &rig.body.chest)
        * fade_full_to_zero(rig.body.breath_band, p[1]);
    q
}

/// The deformed position of one lid-layer vertex: the upper lid
/// travels to the lid mid-line as the eye closes; the lower edge
/// stays. `open` is the eye's open parameter, 0..1.
pub fn lid_vertex(rig: &Rig, eye: usize, open: f64, p: Point) -> Point {
    let curves = match rig.eyes[eye].lid_curves() {
        Ok(c) => c,
        Err(_) => return p,
    };
    if p[0] < curves.x0 || p[0] > curves.x1 {
        return p;
    }
    let top = sample_curve(&curves, true, p[0]);
    let bot = sample_curve(&curves, false, p[0]);
    if bot.partial_cmp(&top) != Some(std::cmp::Ordering::Greater) {
        return p;
    }
    let s = ((p[1] - top) / (bot - top)).clamp(0.0, 1.0);
    let mid = (top + bot) / 2.0;
    [p[0], p[1] + (mid - p[1]) * (1.0 - open) * (1.0 - s)]
}

/// The mouth line under parameters: `[left corner, middle, right
/// corner]`. Corners ride `ParamMouthForm` (smile raises them);
/// the middle drops with `ParamMouthOpenY` on top of the rig's
/// bow.
pub fn mouth_line(rig: &Rig, prm: &Params) -> [Point; 3] {
    let m = &rig.mouth;
    let (s, c) = m.angle.sin_cos();
    let dir = [c, s];
    let form_lift = prm.mouth_form as f64 * m.half_len * 0.25;
    let left = [
        m.cx - dir[0] * m.half_len,
        m.cy - dir[1] * m.half_len - form_lift,
    ];
    let right = [
        m.cx + dir[0] * m.half_len,
        m.cy + dir[1] * m.half_len - form_lift,
    ];
    let perp = [-s, c];
    let open_drop = prm.mouth_open_y as f64 * m.half_len * 0.6;
    let mid = [m.cx + perp[0] * m.bow, m.cy + perp[1] * m.bow + open_drop];
    [left, mid, right]
}

/// The two-bone skeleton of a hanging accessory swung by
/// `theta`: returns `(split point, tip)`. The upper bone takes
/// 55% of the swing, the lower bone the rest.
pub fn accessory_skeleton(acc: &Accessory, theta: f64) -> (Point, Point) {
    let d = [acc.tip[0] - acc.pivot[0], acc.tip[1] - acc.pivot[1]];
    let mid_rest = [
        acc.pivot[0] + d[0] * acc.split,
        acc.pivot[1] + d[1] * acc.split,
    ];
    let mid = rotate(mid_rest, acc.pivot, theta * 0.55);
    let tip = rotate(acc.tip, acc.pivot, theta);
    (mid, tip)
}

/// One evaluated frame: per-layer deformed vertex positions, in
/// the mesh's layer order.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub layers: Vec<(String, Vec<Point>)>,
}

/// Evaluate the rig's mesh under `prm`. Deterministic: the same
/// rig, mesh and parameters always produce the identical frame.
pub fn evaluate(rig: &Rig, mesh: &LayeredMesh, prm: &Params) -> Frame {
    let prm = prm.clamped();
    let mut layers = Vec::with_capacity(mesh.layers.len());
    for layer in &mesh.layers {
        layers.push((layer.name.clone(), evaluate_layer(rig, layer, &prm)));
    }
    Frame { layers }
}

fn evaluate_layer(rig: &Rig, layer: &Layer, prm: &Params) -> Vec<Point> {
    let name = layer.name.as_str();
    let mut out = Vec::with_capacity(layer.vertices.len());
    if let Some(acc_name) = name.strip_prefix("tassel:") {
        // Pendulum swing driven by head roll, weighted down the
        // two-bone chain.
        let theta = -0.5 * rig.head.max_roll * (prm.angle_z / 30.0) as f64;
        let acc = rig.accessories.iter().find(|a| a.name == acc_name);
        for &p in &layer.vertices {
            let q = match acc {
                Some(acc) => {
                    let span = acc.tip[1] - acc.pivot[1];
                    let t = if span.abs() > f64::EPSILON {
                        ((p[1] - acc.pivot[1]) / span).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let a = if t <= acc.split {
                        theta * 0.55 * (t / acc.split)
                    } else {
                        theta * (0.55 + 0.45 * (t - acc.split) / (1.0 - acc.split))
                    };
                    rotate(p, acc.pivot, a)
                }
                None => p,
            };
            out.push(carry(rig, prm, p, q, false));
        }
        return out;
    }
    let is_lid = name.starts_with("eyeLid");
    let is_ball = name.starts_with("eyeBall");
    let eye_idx = if name.ends_with('L') { 0 } else { 1 };
    for &p in &layer.vertices {
        let mut q = p;
        if is_lid {
            let open = if eye_idx == 0 {
                prm.eye_open_l as f64
            } else {
                prm.eye_open_r as f64
            };
            q = lid_vertex(rig, eye_idx, open, p);
        } else if name == "base" || is_ball {
            // Jaw drop and brow travel.
            let jaw = &rig.face.jaw;
            q[1] += prm.mouth_open_y as f64
                * JAW_DROP
                * gauss(
                    p,
                    &Ellipse {
                        cx: jaw.cx,
                        cy: jaw.cy,
                        rx: jaw.rx,
                        ry: jaw.ry,
                    },
                )
                * fade_zero_to_full(jaw.band, p[1]);
            q[1] += prm.mouth_open_y as f64 * MOUTH_DROP * gauss(p, &rig.face.mouth);
            let brow = &rig.face.brow;
            let brow_avg = (prm.brow_l_y + prm.brow_r_y) as f64 / 2.0;
            q[1] -= brow_avg
                * BROW_TRAVEL
                * gauss(
                    p,
                    &Ellipse {
                        cx: brow.cx,
                        cy: brow.cy,
                        rx: brow.rx,
                        ry: brow.ry,
                    },
                )
                * fade_full_to_zero(brow.band, p[1]);
            // Blink toward the lid mid-line.
            for (i, eye) in rig.eyes.iter().enumerate() {
                let open = if i == 0 {
                    prm.eye_open_l as f64
                } else {
                    prm.eye_open_r as f64
                };
                if open < 1.0
                    && let Ok(curves) = eye.lid_curves()
                    && p[0] >= curves.x0
                    && p[0] <= curves.x1
                {
                    let ellipse = if i == 0 {
                        &rig.face.eye_a
                    } else {
                        &rig.face.eye_b
                    };
                    let top = sample_curve(&curves, true, p[0]);
                    let bot = sample_curve(&curves, false, p[0]);
                    let mid = (top + bot) / 2.0;
                    q[1] += (mid - p[1]) * (1.0 - open) * gauss(p, ellipse);
                }
            }
            if is_ball {
                let travel = rig.view.iris_travel.unwrap_or(7.0);
                q[0] += prm.eye_ball_x as f64 * travel;
                q[1] += prm.eye_ball_y as f64 * travel;
            }
        }
        out.push(carry(rig, prm, p, q, name == "base"));
    }
    out
}

/// Fixed simulation step, seconds.
pub const STRAND_DT: f64 = 1.0 / 60.0;
/// Spring acceleration per pixel of target offset (× strand `k`).
pub const STRAND_SPRING: f64 = 90.0;
/// Gravity at the strand tip, px/s².
pub const STRAND_GRAVITY: f64 = 300.0;
/// Verlet velocity retention per step.
pub const STRAND_DAMPING: f64 = 0.92;

/// Resample a polyline to four points evenly spaced by arc
/// length (endpoints included).
pub fn resample4(nodes: &[Point]) -> [Point; 4] {
    let mut lengths = Vec::with_capacity(nodes.len());
    let mut total = 0.0;
    for w in nodes.windows(2) {
        let d = ((w[1][0] - w[0][0]).powi(2) + (w[1][1] - w[0][1]).powi(2)).sqrt();
        lengths.push(d);
        total += d;
    }
    if total <= 0.0 {
        return [nodes[0], nodes[0], nodes[0], nodes[nodes.len() - 1]];
    }
    let mut out = [nodes[0]; 4];
    out[3] = nodes[nodes.len() - 1];
    for (slot, target) in [0.25, 0.5, 0.75].iter().enumerate() {
        let want = total * target;
        let mut acc = 0.0;
        for (i, d) in lengths.iter().enumerate() {
            if acc + d >= want {
                let t = if *d > 0.0 { (want - acc) / d } else { 0.0 };
                out[slot + 1] = [
                    nodes[i][0] + (nodes[i + 1][0] - nodes[i][0]) * t,
                    nodes[i][1] + (nodes[i + 1][1] - nodes[i][1]) * t,
                ];
                break;
            }
            acc += d;
        }
    }
    out
}

/// A deterministic fixed-step spring simulation of one hair
/// strand. The strand's polyline is resampled to four nodes by
/// arc length (the reference four-node spring shape); node 0 is
/// the pinned root. Each free node springs toward its rest
/// position displaced by the head offset, lagged by depth
/// (`i/3`), plus a gravity term growing with depth; displacement
/// from rest is clamped to the strand's `max` (scaled by depth,
/// with a floor so shallow nodes still move).
///
/// Estate simplification, named: nodes are independent springs —
/// the upstream distance-constraint chain is a residual.
#[derive(Debug, Clone, PartialEq)]
pub struct StrandSim {
    rest: [Point; 4],
    pos: [Point; 4],
    prev: [Point; 4],
    sigma: f64,
    k: f64,
    max: f64,
}

impl StrandSim {
    /// Start a simulation at rest for one strand.
    pub fn new(strand: &Strand) -> StrandSim {
        let rest = resample4(&strand.nodes);
        StrandSim {
            rest,
            pos: rest,
            prev: rest,
            sigma: strand.sigma,
            k: strand.k,
            max: strand.max,
        }
    }

    /// The strand's influence width (Gaussian sigma, px).
    pub fn sigma(&self) -> f64 {
        self.sigma
    }

    /// Current node positions.
    pub fn nodes(&self) -> [Point; 4] {
        self.pos
    }

    /// Advance one fixed step. `head_offset` is the head centre's
    /// current displacement from rest, in px.
    pub fn step(&mut self, head_offset: Point) {
        for i in 1..4 {
            let lag = i as f64 / 3.0;
            let target = [
                self.rest[i][0] + head_offset[0] * lag,
                self.rest[i][1] + head_offset[1] * lag,
            ];
            let accel = [
                (target[0] - self.pos[i][0]) * STRAND_SPRING * self.k,
                (target[1] - self.pos[i][1]) * STRAND_SPRING * self.k + STRAND_GRAVITY * lag,
            ];
            let vel = [
                (self.pos[i][0] - self.prev[i][0]) * STRAND_DAMPING,
                (self.pos[i][1] - self.prev[i][1]) * STRAND_DAMPING,
            ];
            let mut next = [
                self.pos[i][0] + vel[0] + accel[0] * STRAND_DT * STRAND_DT,
                self.pos[i][1] + vel[1] + accel[1] * STRAND_DT * STRAND_DT,
            ];
            let disp = [next[0] - self.rest[i][0], next[1] - self.rest[i][1]];
            let len = (disp[0] * disp[0] + disp[1] * disp[1]).sqrt();
            let cap = self.max * lag.max(0.34);
            if len > cap && len > 0.0 {
                next = [
                    self.rest[i][0] + disp[0] * (cap / len),
                    self.rest[i][1] + disp[1] * (cap / len),
                ];
            }
            self.prev[i] = self.pos[i];
            self.pos[i] = next;
        }
    }
}
