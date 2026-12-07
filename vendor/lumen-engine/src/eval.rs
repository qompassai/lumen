//! The deterministic evaluator (M2 mechanism extract) and the
//! engine session built on it.
//!
//! Frame lifecycle (contract of record: the torogao-rig
//! evaluation contract, D-869/D-876): reset working state →
//! the driver sets parameter values from the loaded clips at
//! the frame → apply all parameters in file order (every
//! value, no rest-value skip — a parameter at exactly (0, 0)
//! applies like any other) → update transforms (hierarchy
//! composition in file order) → constraint pass (M3) →
//! physics hook (M5: an explicit no-op slot in this stage —
//! no physics content) → writeback → apply a second time
//! (the full pass repeats, so the second apply is
//! authoritative).
//!
//! Evaluation at an integer frame is a pure function of
//! (rig, clips, frame): no state is carried between frames,
//! so seeking reproduces a frame exactly and `seek(f)` equals
//! stepping to `f` bit for bit. All arithmetic is plain f32
//! in a fixed operation order; all iteration is in file
//! order.

use serde_json::Value;

use crate::canonical::{sha256_hex, to_canonical_json};
use crate::clip::{Channel, Clip, ClipError};
use crate::face::{self, FaceError};
use crate::rig::{Bind, Constraint, IkTarget, Rig, RigError};

/// Maximum frames one step call may advance.
pub const STEP_FRAMES_MAX: i64 = 3600;
/// Maximum clips loaded into one session.
pub const SESSION_CLIPS_MAX: usize = 64;

// ---------------------------------------------------------------------
// Small f32 vector / quaternion / matrix machinery. Matrices
// are row-major [f32; 16] under the column-vector convention:
// world = parent_world * local, local = T * R * S.
// ---------------------------------------------------------------------

type Vec3 = [f32; 3];
type Quat = [f32; 4];
type Mat4 = [f32; 16];

fn v_add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn v_sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn v_scale(a: Vec3, s: f32) -> Vec3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn v_dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn v_cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn v_len(a: Vec3) -> f32 {
    v_dot(a, a).sqrt()
}

fn v_norm(a: Vec3) -> Vec3 {
    let len = v_len(a);
    if len == 0.0 {
        return [0.0; 3];
    }
    v_scale(a, 1.0 / len)
}

fn q_norm(q: Quat) -> Quat {
    let len = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if len == 0.0 {
        return [0.0, 0.0, 0.0, 1.0];
    }
    [q[0] / len, q[1] / len, q[2] / len, q[3] / len]
}

/// Shortest-arc quaternion rotating unit vector `from` onto
/// unit vector `to`.
fn q_from_unit_vectors(from: Vec3, to: Vec3) -> Quat {
    let dot = v_dot(from, to).clamp(-1.0, 1.0);
    if dot > 1.0 - 1e-6 {
        return [0.0, 0.0, 0.0, 1.0];
    }
    if dot < -1.0 + 1e-6 {
        // Opposite vectors: any perpendicular axis works; pick
        // deterministically from the larger component.
        let axis = if from[0].abs() <= from[1].abs() && from[0].abs() <= from[2].abs() {
            v_norm(v_cross(from, [1.0, 0.0, 0.0]))
        } else if from[1].abs() <= from[2].abs() {
            v_norm(v_cross(from, [0.0, 1.0, 0.0]))
        } else {
            v_norm(v_cross(from, [0.0, 0.0, 1.0]))
        };
        return [axis[0], axis[1], axis[2], 0.0];
    }
    let axis = v_cross(from, to);
    q_norm([axis[0], axis[1], axis[2], 1.0 + dot])
}

fn q_mul(a: Quat, b: Quat) -> Quat {
    let (ax, ay, az, aw) = (a[0], a[1], a[2], a[3]);
    let (bx, by, bz, bw) = (b[0], b[1], b[2], b[3]);
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

fn q_slerp(a: Quat, b: Quat, t: f32) -> Quat {
    let mut b = b;
    let mut dot = a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3];
    if dot < 0.0 {
        b = [-b[0], -b[1], -b[2], -b[3]];
        dot = -dot;
    }
    if dot > 0.9995 {
        return q_norm([
            a[0] + t * (b[0] - a[0]),
            a[1] + t * (b[1] - a[1]),
            a[2] + t * (b[2] - a[2]),
            a[3] + t * (b[3] - a[3]),
        ]);
    }
    let theta = dot.clamp(-1.0, 1.0).acos();
    let sin_theta = theta.sin();
    let wa = ((1.0 - t) * theta).sin() / sin_theta;
    let wb = (t * theta).sin() / sin_theta;
    [
        wa * a[0] + wb * b[0],
        wa * a[1] + wb * b[1],
        wa * a[2] + wb * b[2],
        wa * a[3] + wb * b[3],
    ]
}

pub(crate) fn mat_identity() -> Mat4 {
    let mut m = [0.0f32; 16];
    m[0] = 1.0;
    m[5] = 1.0;
    m[10] = 1.0;
    m[15] = 1.0;
    m
}

pub(crate) fn mat_mul(a: Mat4, b: Mat4) -> Mat4 {
    let mut out = [0.0f32; 16];
    for row in 0..4 {
        for col in 0..4 {
            let mut sum = 0.0f32;
            for k in 0..4 {
                sum += a[row * 4 + k] * b[k * 4 + col];
            }
            out[row * 4 + col] = sum;
        }
    }
    out
}

pub(crate) fn mat_from_trs(t: Vec3, q: Quat, s: Vec3) -> Mat4 {
    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    let (xx, yy, zz) = (x * x, y * y, z * z);
    let (xy, xz, yz) = (x * y, x * z, y * z);
    let (wx, wy, wz) = (w * x, w * y, w * z);
    let mut m = mat_identity();
    m[0] = (1.0 - 2.0 * (yy + zz)) * s[0];
    m[1] = 2.0 * (xy - wz) * s[1];
    m[2] = 2.0 * (xz + wy) * s[2];
    m[3] = t[0];
    m[4] = 2.0 * (xy + wz) * s[0];
    m[5] = (1.0 - 2.0 * (xx + zz)) * s[1];
    m[6] = 2.0 * (yz - wx) * s[2];
    m[7] = t[1];
    m[8] = 2.0 * (xz - wy) * s[0];
    m[9] = 2.0 * (yz + wx) * s[1];
    m[10] = (1.0 - 2.0 * (xx + yy)) * s[2];
    m[11] = t[2];
    m
}

fn mat_translation(m: Mat4) -> Vec3 {
    [m[3], m[7], m[11]]
}

fn mat_column(m: Mat4, col: usize) -> Vec3 {
    [m[col], m[4 + col], m[8 + col]]
}

/// Decomposes an affine matrix into translation, rotation
/// (unit quaternion), and scale (column lengths; a mirrored
/// axis reports a negative x scale, by the usual convention).
pub(crate) fn mat_decompose(m: Mat4) -> (Vec3, Quat, Vec3) {
    let t = mat_translation(m);
    let c0 = mat_column(m, 0);
    let c1 = mat_column(m, 1);
    let c2 = mat_column(m, 2);
    let mut sx = v_len(c0);
    let sy = v_len(c1);
    let sz = v_len(c2);
    let det = v_dot(c0, v_cross(c1, c2));
    if det < 0.0 {
        sx = -sx;
    }
    let r = [
        [c0[0] / sx, c1[0] / sy, c2[0] / sz],
        [c0[1] / sx, c1[1] / sy, c2[1] / sz],
        [c0[2] / sx, c1[2] / sy, c2[2] / sz],
    ];
    (t, mat_to_quat(r), [sx, sy, sz])
}

fn mat_to_quat(r: [[f32; 3]; 3]) -> Quat {
    let trace = r[0][0] + r[1][1] + r[2][2];
    let q = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        [
            (r[2][1] - r[1][2]) / s,
            (r[0][2] - r[2][0]) / s,
            (r[1][0] - r[0][1]) / s,
            0.25 * s,
        ]
    } else if r[0][0] > r[1][1] && r[0][0] > r[2][2] {
        let s = (1.0 + r[0][0] - r[1][1] - r[2][2]).sqrt() * 2.0;
        [
            0.25 * s,
            (r[0][1] + r[1][0]) / s,
            (r[0][2] + r[2][0]) / s,
            (r[2][1] - r[1][2]) / s,
        ]
    } else if r[1][1] > r[2][2] {
        let s = (1.0 + r[1][1] - r[0][0] - r[2][2]).sqrt() * 2.0;
        [
            (r[0][1] + r[1][0]) / s,
            0.25 * s,
            (r[1][2] + r[2][1]) / s,
            (r[0][2] - r[2][0]) / s,
        ]
    } else {
        let s = (1.0 + r[2][2] - r[0][0] - r[1][1]).sqrt() * 2.0;
        [
            (r[0][2] + r[2][0]) / s,
            (r[1][2] + r[2][1]) / s,
            0.25 * s,
            (r[1][0] - r[0][1]) / s,
        ]
    };
    q_norm(q)
}

/// Inverse of an affine matrix (rotation/scale part inverted
/// as a general 3x3). A singular linear part yields identity:
/// constraint solving treats that as "leave the node", never
/// a panic or a NaN.
fn mat_affine_inverse(m: Mat4) -> Mat4 {
    let a = m[0];
    let b = m[1];
    let c = m[2];
    let d = m[4];
    let e = m[5];
    let f = m[6];
    let g = m[8];
    let h = m[9];
    let i = m[10];
    let det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    if det == 0.0 || !det.is_finite() {
        return mat_identity();
    }
    let inv = 1.0 / det;
    let r = [
        [
            (e * i - f * h) * inv,
            (c * h - b * i) * inv,
            (b * f - c * e) * inv,
        ],
        [
            (f * g - d * i) * inv,
            (a * i - c * g) * inv,
            (c * d - a * f) * inv,
        ],
        [
            (d * h - e * g) * inv,
            (b * g - a * h) * inv,
            (a * e - b * d) * inv,
        ],
    ];
    let t = mat_translation(m);
    let mut out = mat_identity();
    for row in 0..3 {
        for col in 0..3 {
            out[row * 4 + col] = r[row][col];
        }
        out[row * 4 + 3] = -(r[row][0] * t[0] + r[row][1] * t[1] + r[row][2] * t[2]);
    }
    out
}

// ---------------------------------------------------------------------
// Pose
// ---------------------------------------------------------------------

/// One node's evaluated world transform.
#[derive(Debug, Clone, PartialEq)]
pub struct PoseNode {
    /// Node id.
    pub id: String,
    /// World translation.
    pub translation: Vec3,
    /// World rotation (unit quaternion).
    pub rotation: Quat,
    /// World scale.
    pub scale: Vec3,
    /// World matrix, row-major.
    pub matrix: Mat4,
}

/// One sprite binding's evaluated cell selection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoseSprite {
    /// Node id the sprite rides.
    pub node: String,
    /// Atlas path as declared in the rig.
    pub atlas: String,
    /// Selected cell index.
    pub cell: u32,
}

/// One exposure column's evaluated selection: the asset the
/// column's exposure track exposes at this frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoseExposure {
    /// Exposure column name.
    pub column: String,
    /// The exposed asset id.
    pub asset: String,
}

/// A frame's full evaluated pose.
#[derive(Debug, Clone, PartialEq)]
pub struct Pose {
    /// The frame this pose evaluates.
    pub frame: i64,
    /// Per-node world transforms, in rig file order.
    pub nodes: Vec<PoseNode>,
    /// Parameter values, in rig file order.
    pub parameters: Vec<(String, [f32; 2])>,
    /// Morph weights, in rig file order.
    pub morphs: Vec<(String, f32)>,
    /// Sprite cell selections, in rig file order.
    pub sprites: Vec<PoseSprite>,
    /// Exposure selections, in clip load order then track
    /// file order. Empty when no loaded clip carries an
    /// exposure section.
    pub exposure: Vec<PoseExposure>,
    /// Resolved face channel values (M4), in first-appearance
    /// order across the loaded clips' face groups and the
    /// facestate seat's driven channels. Empty when no loaded
    /// clip carries a face block and no seat is installed.
    pub face: Vec<(String, f32)>,
    /// Every parameter id in the order the apply pass applied
    /// it (all parameters, every frame — the no-rest-skip
    /// evidence).
    pub applied_parameters: Vec<String>,
}

impl Pose {
    /// The canonical pose serialization: a canonical-JSON
    /// object over the frame, node matrices, parameter
    /// values, morph weights, sprite cells, and face channel
    /// values (the `face` array is always present, empty
    /// when no loaded clip carries a face block), with f32
    /// values widened exactly to f64.
    pub fn canonical(&self) -> String {
        let num = |v: f32| -> Value {
            serde_json::Number::from_f64(f64::from(v)).map_or(Value::Null, Value::Number)
        };
        let arr =
            |items: &[f32]| -> Value { Value::Array(items.iter().map(|v| num(*v)).collect()) };
        let nodes: Vec<Value> = self
            .nodes
            .iter()
            .map(|n| {
                serde_json::json!({
                    "id": n.id,
                    "matrix": arr(&n.matrix),
                    "rotation": arr(&n.rotation),
                    "scale": arr(&n.scale),
                    "translation": arr(&n.translation),
                })
            })
            .collect();
        let parameters: Vec<Value> = self
            .parameters
            .iter()
            .map(|(id, v)| serde_json::json!({"id": id, "value": arr(v)}))
            .collect();
        let morphs: Vec<Value> = self
            .morphs
            .iter()
            .map(|(id, v)| serde_json::json!({"id": id, "weight": num(*v)}))
            .collect();
        let sprites: Vec<Value> = self
            .sprites
            .iter()
            .map(|s| serde_json::json!({"atlas": s.atlas, "cell": s.cell, "node": s.node}))
            .collect();
        let face_values: Vec<Value> = self
            .face
            .iter()
            .map(|(id, v)| serde_json::json!({"id": id, "value": num(*v)}))
            .collect();
        let mut doc = serde_json::json!({
            "face": face_values,
            "frame": self.frame,
            "morphs": morphs,
            "nodes": nodes,
            "parameters": parameters,
            "sprites": sprites,
        });
        // The exposure array rides only when a loaded clip
        // carries exposure tracks, so poses of clips without
        // the section keep the canonical form (and the pinned
        // hashes) they have always had.
        if !self.exposure.is_empty() {
            let exposure: Vec<Value> = self
                .exposure
                .iter()
                .map(|e| serde_json::json!({"asset": e.asset, "column": e.column}))
                .collect();
            doc.as_object_mut()
                .expect("the pose document is an object")
                .insert("exposure".to_string(), Value::Array(exposure));
        }
        to_canonical_json(&doc)
    }

    /// SHA-256 of the canonical pose serialization.
    pub fn hash(&self) -> String {
        sha256_hex(self.canonical().as_bytes())
    }
}

// ---------------------------------------------------------------------
// Evaluator
// ---------------------------------------------------------------------

/// Per-frame working state, reset at the start of every pass.
#[derive(Debug, Clone)]
struct Working {
    local_t: Vec<Vec3>,
    local_r: Vec<Quat>,
    local_s: Vec<Vec3>,
    world: Vec<Mat4>,
    params: Vec<[f32; 2]>,
    morphs: Vec<f32>,
    face: Vec<(String, f32)>,
    exposure: Vec<(String, String)>,
}

/// A rig under evaluation with its loaded clips. Evaluation
/// is a pure function of (rig, clips, frame); the only state
/// kept between calls is the clip set and driver parameter
/// overrides, never frame results.
#[derive(Debug, Clone)]
pub struct Evaluator {
    rig: Rig,
    clips: Vec<Clip>,
    overrides: Vec<(usize, [f32; 2])>,
    facestate: Option<crate::faceseat::FacestateSeat>,
}

impl Evaluator {
    /// Opens an evaluator over a validated rig.
    pub fn new(rig: Rig) -> Evaluator {
        Evaluator {
            rig,
            clips: Vec::new(),
            overrides: Vec::new(),
            facestate: None,
        }
    }

    /// The rig under evaluation.
    pub fn rig(&self) -> &Rig {
        &self.rig
    }

    /// The loaded clips, in load order.
    pub fn clips(&self) -> &[Clip] {
        &self.clips
    }

    /// Installs a facestate seat, replacing any current
    /// one. Every channel the seat can drive — its table's
    /// recipe and blink channels, and its loaded line's
    /// channels — must resolve to a rig morph
    /// (`LMN-EVAL-UNKNOWN-TARGET` otherwise, the refusal a
    /// clip load gives for an unknown target), so a value
    /// the seat hands to the face composition always names
    /// a morph the pose can land.
    pub fn set_facestate(&mut self, seat: crate::faceseat::FacestateSeat) -> Result<(), EvalError> {
        for channel in seat.drivable_channels() {
            if self.rig.morph_index(&channel).is_none() {
                return Err(EvalError::new(
                    "LMN-EVAL-UNKNOWN-TARGET",
                    format!("facestate channel {channel} is not a rig morph"),
                ));
            }
        }
        self.facestate = Some(seat);
        Ok(())
    }

    /// The installed facestate seat, if any.
    pub fn facestate(&self) -> Option<&crate::faceseat::FacestateSeat> {
        self.facestate.as_ref()
    }

    /// Loads a baked lip-sync line into the installed seat.
    /// The line's channels must resolve to rig morphs
    /// (checked here, before the seat's own verification
    /// runs); the seat's refusals — a channel off the bound
    /// panel, a tampered line — surface with the facestate
    /// surface's own codes and messages.
    pub fn load_facestate_line(
        &mut self,
        baked: lumen_facestate::facestate::BakedLine,
    ) -> Result<(), EvalError> {
        if self.facestate.is_none() {
            return Err(EvalError::new(
                "LMN-EVAL-FACESTATE",
                "no facestate seat is installed",
            ));
        }
        for channel in &baked.asset.channels {
            if self.rig.morph_index(channel).is_none() {
                return Err(EvalError::new(
                    "LMN-EVAL-UNKNOWN-TARGET",
                    format!("facestate channel {channel} is not a rig morph"),
                ));
            }
        }
        self.facestate
            .as_mut()
            .expect("seat checked above")
            .load_line(baked)
    }

    /// Applies a recipe on the installed seat, through the
    /// facestate protocol path. The seat's refusals surface
    /// with the surface's own codes and messages.
    pub fn apply_facestate_recipe(&mut self, name: &str) -> Result<(), EvalError> {
        let Some(seat) = &mut self.facestate else {
            return Err(EvalError::new(
                "LMN-EVAL-FACESTATE",
                "no facestate seat is installed",
            ));
        };
        seat.apply_recipe(name)
    }

    /// Loads a clip document: full M1 validation, then every
    /// channel target must resolve against the rig
    /// (`LMN-EVAL-UNKNOWN-TARGET` otherwise).
    pub fn load_clip(&mut self, bytes: &[u8]) -> Result<Clip, EvalError> {
        if self.clips.len() >= SESSION_CLIPS_MAX {
            return Err(EvalError::new(
                "LMN-EVAL-CLIPS-FULL",
                format!("session already carries {SESSION_CLIPS_MAX} clips"),
            ));
        }
        let clip = crate::clip::parse_clip(bytes)?;
        for channel in &clip.channels {
            self.check_target(channel)?;
        }
        face::validate_clip_face(&clip, &self.rig)?;
        self.clips.push(clip.clone());
        Ok(clip)
    }

    fn check_target(&self, channel: &Channel) -> Result<(), EvalError> {
        let found = match channel.kind.as_str() {
            "joint" => self.rig.node_index(&channel.name).is_some(),
            "morph" => self.rig.morph_index(&channel.name).is_some(),
            "parameter" => self.rig.parameter_index(&channel.name).is_some(),
            _ => false,
        };
        if found {
            Ok(())
        } else {
            Err(EvalError::new(
                "LMN-EVAL-UNKNOWN-TARGET",
                format!(
                    "clip channel targets unknown {} {:?}",
                    channel.kind, channel.name
                ),
            ))
        }
    }

    /// Sets a driver parameter override (vec2), applied after
    /// the clips on every evaluation until replaced. This is
    /// the driver's seat the lifecycle contract names: values
    /// are set between the reset and the apply, and a value of
    /// exactly (0, 0) applies like any other.
    pub fn set_parameter(&mut self, id: &str, value: [f32; 2]) -> Result<(), EvalError> {
        let index = self.rig.parameter_index(id).ok_or_else(|| {
            EvalError::new(
                "LMN-EVAL-UNKNOWN-TARGET",
                format!("unknown parameter {id:?}"),
            )
        })?;
        if !value[0].is_finite() || !value[1].is_finite() {
            return Err(EvalError::new(
                "LMN-EVAL-NONFINITE",
                format!("parameter {id:?} value is not finite"),
            ));
        }
        match self.overrides.iter_mut().find(|(i, _)| *i == index) {
            Some(slot) => slot.1 = value,
            None => self.overrides.push((index, value)),
        }
        Ok(())
    }

    /// Evaluates one integer frame through the full lifecycle:
    /// pass → physics hook → writeback → second pass.
    pub fn evaluate(&self, frame: i64) -> Pose {
        let (mut working, _first_pose) = self.pass(frame);
        self.physics_hook(&mut working);
        self.writeback(&mut working);
        let (_working, pose) = self.pass(frame);
        pose
    }

    /// The M5 physics slot: an explicit no-op in this stage.
    /// The slot exists in the pass order so a future physics
    /// tranche lands without moving the lifecycle; it reads
    /// and writes nothing.
    fn physics_hook(&self, _working: &mut Working) {}

    /// Physics writeback: physics outputs would be written
    /// back as parameter values here. With the hook a no-op
    /// there are no outputs; the second pass in
    /// [`Evaluator::evaluate`] re-applies from the reset state
    /// regardless, which is what makes the lifecycle's second
    /// apply authoritative.
    fn writeback(&self, _working: &mut Working) {}

    /// One full pass: reset → set values from clips → apply
    /// all parameters → update transforms → constraint pass.
    /// Returns the working state (the physics hook's seat)
    /// and the pose the pass produced.
    fn pass(&self, frame: i64) -> (Working, Pose) {
        let mut working = self.reset_working();
        self.set_values_from_clips(&mut working, frame);
        for (index, value) in &self.overrides {
            working.params[*index] = *value;
        }
        let applied = self.apply_parameters(&mut working);
        self.update_transforms(&mut working);
        self.apply_constraints(&mut working);
        let pose = self.build_pose(frame, &working, applied);
        (working, pose)
    }

    fn reset_working(&self) -> Working {
        Working {
            local_t: self.rig.nodes.iter().map(|n| n.translation).collect(),
            local_r: self.rig.nodes.iter().map(|n| n.rotation).collect(),
            local_s: self.rig.nodes.iter().map(|n| n.scale).collect(),
            world: vec![mat_identity(); self.rig.nodes.len()],
            params: self.rig.parameters.iter().map(|p| p.default).collect(),
            morphs: vec![0.0; self.rig.morphs.len()],
            face: Vec::new(),
            exposure: Vec::new(),
        }
    }

    fn set_values_from_clips(&self, working: &mut Working, frame: i64) {
        for clip in &self.clips {
            let clip_frame = effective_frame(clip, frame);
            for channel in &clip.channels {
                let value = evaluate_channel(channel, clip_frame);
                if face::is_face_channel(channel, &self.rig) {
                    // Face blocks compose across clips by
                    // summation (clamped below, once every
                    // block has contributed); they do not take
                    // the last-clip-wins morph path.
                    match working.face.iter_mut().find(|(id, _)| id == &channel.name) {
                        Some(slot) => slot.1 += value[0],
                        None => working.face.push((channel.name.clone(), value[0])),
                    }
                    continue;
                }
                self.apply_channel(working, channel, &value);
            }
            // Exposure tracks resolve discretely at the same
            // clip frame: the covering cell's asset is the
            // column's selection for this frame. A later clip
            // naming the same column replaces the earlier
            // selection, as channels do.
            for track in &clip.exposure {
                if let Some(asset) = lumen_exposure::resolve(track, clip_frame) {
                    match working
                        .exposure
                        .iter_mut()
                        .find(|(column, _)| column == &track.column)
                    {
                        Some(slot) => slot.1 = asset.to_string(),
                        None => working
                            .exposure
                            .push((track.column.clone(), asset.to_string())),
                    }
                }
            }
        }
        // The facestate seat contributes by the same rule
        // as a clip's face block: its driven channels sum
        // into the working face set, and the composition
        // clamp below lands them.
        if let Some(seat) = &self.facestate {
            for (id, value) in seat.face_values_at(frame) {
                match working.face.iter_mut().find(|(slot, _)| slot == &id) {
                    Some(slot) => slot.1 += value,
                    None => working.face.push((id, value)),
                }
            }
        }
        // The composition clamp, and the composed values land
        // in the morph weights the face channels name (a
        // parameter bind in the apply pass may still override
        // a morph afterwards, as for any morph channel).
        let composed = std::mem::take(&mut working.face);
        for (id, sum) in composed {
            let channel = self
                .clips
                .iter()
                .flat_map(|clip| clip.channels.iter())
                .find(|channel| channel.name == id);
            let value = match channel {
                Some(channel) => face::clamp_face_value(channel, &self.rig, sum),
                // A seat-driven channel has no clip channel
                // to take a range from; seat channels are
                // Fac_ panel morphs (install validation), a
                // class whose range is the panel range.
                None => sum.clamp(face::FACE_VALUE_MIN, face::FACE_VALUE_MAX),
            };
            if let Some(morph) = self.rig.morph_index(&id) {
                working.morphs[morph] = value;
            }
            working.face.push((id, value));
        }
    }

    fn apply_channel(&self, working: &mut Working, channel: &Channel, value: &[f32]) {
        match channel.kind.as_str() {
            "joint" => {
                let Some(node) = self.rig.node_index(&channel.name) else {
                    return;
                };
                match channel.property.as_str() {
                    "translation" => working.local_t[node] = [value[0], value[1], value[2]],
                    "rotation" => {
                        working.local_r[node] = q_norm([value[0], value[1], value[2], value[3]])
                    }
                    "scale" => working.local_s[node] = [value[0], value[1], value[2]],
                    _ => {}
                }
            }
            "morph" => {
                if let Some(morph) = self.rig.morph_index(&channel.name) {
                    working.morphs[morph] = value[0];
                }
            }
            "parameter" => {
                if let Some(param) = self.rig.parameter_index(&channel.name) {
                    // A clip's scalar parameter value sets the
                    // vec2 parameter to (value, 0.0).
                    working.params[param] = [value[0], 0.0];
                }
            }
            _ => {}
        }
    }

    /// Applies every parameter in file order — every value,
    /// no rest-value skip — and returns the applied ids in
    /// application order.
    fn apply_parameters(&self, working: &mut Working) -> Vec<String> {
        let mut applied = Vec::with_capacity(self.rig.parameters.len());
        for (index, parameter) in self.rig.parameters.iter().enumerate() {
            let value = working.params[index];
            match &parameter.bind {
                Some(Bind::TranslationXy(node)) => {
                    working.local_t[*node][0] += value[0];
                    working.local_t[*node][1] += value[1];
                }
                Some(Bind::ScaleXy(node)) => {
                    working.local_s[*node][0] += value[0];
                    working.local_s[*node][1] += value[1];
                }
                Some(Bind::Morph(morph)) => {
                    working.morphs[*morph] = value[0];
                }
                None => {}
            }
            applied.push(parameter.id.clone());
        }
        applied
    }

    fn update_transforms(&self, working: &mut Working) {
        for index in 0..self.rig.nodes.len() {
            let local = mat_from_trs(
                working.local_t[index],
                working.local_r[index],
                working.local_s[index],
            );
            let base = match self.rig.nodes[index].parent {
                None => mat_identity(),
                Some(parent) => working.world[parent],
            };
            working.world[index] = mat_mul(base, local);
        }
    }

    fn apply_constraints(&self, working: &mut Working) {
        for index in 0..self.rig.constraints.len() {
            match self.rig.constraints[index].clone() {
                Constraint::Ride {
                    node,
                    source,
                    translate,
                    rotate,
                    scale,
                    ..
                } => apply_ride(working, &self.rig, node, source, translate, rotate, scale),
                Constraint::Ik {
                    root,
                    mid,
                    end,
                    target,
                    pole,
                    ..
                } => apply_ik(working, &self.rig, root, mid, end, target, pole),
            }
        }
    }

    fn build_pose(&self, frame: i64, working: &Working, applied: Vec<String>) -> Pose {
        let nodes = self
            .rig
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| {
                let matrix = working.world[index];
                let (translation, rotation, scale) = mat_decompose(matrix);
                PoseNode {
                    id: node.id.clone(),
                    translation,
                    rotation,
                    scale,
                    matrix,
                }
            })
            .collect();
        let parameters = self
            .rig
            .parameters
            .iter()
            .enumerate()
            .map(|(index, p)| (p.id.clone(), working.params[index]))
            .collect();
        let morphs = self
            .rig
            .morphs
            .iter()
            .enumerate()
            .map(|(index, m)| (m.id.clone(), working.morphs[index]))
            .collect();
        let sprites = self
            .rig
            .sprites
            .iter()
            .map(|sprite| {
                let value = working.params[sprite.cell_parameter][0];
                let cell = if value.is_finite() && value > 0.0 {
                    (value.round() as u32).min(sprite.cells - 1)
                } else {
                    0
                };
                PoseSprite {
                    node: self.rig.nodes[sprite.node].id.clone(),
                    atlas: sprite.atlas.clone(),
                    cell,
                }
            })
            .collect();
        let exposure = working
            .exposure
            .iter()
            .map(|(column, asset)| PoseExposure {
                column: column.clone(),
                asset: asset.clone(),
            })
            .collect();
        Pose {
            frame,
            nodes,
            parameters,
            morphs,
            sprites,
            exposure,
            face: working.face.clone(),
            applied_parameters: applied,
        }
    }
}

/// The frame a clip evaluates at: the session frame clamped
/// into the clip range, wrapped into the loop range when the
/// session frame runs past a looping clip's loop end.
pub(crate) fn effective_frame(clip: &Clip, frame: i64) -> i64 {
    if let Some((start, end)) = clip.loop_range {
        if frame > end && end > start {
            return start + (frame - start).rem_euclid(end - start);
        }
        if frame >= start && frame <= end {
            return frame;
        }
    }
    frame.clamp(clip.range_start, clip.range_end)
}

/// Evaluates one channel at an integer frame: the segment
/// opened by the key at or before the frame decides — `step`
/// holds, `linear` interpolates, `cubic` evaluates the
/// Hermite segment with the keys' explicit tangents
/// (derivatives with respect to frames). Before the first key
/// the first value holds; after the last key the last value
/// holds. Quaternion results are normalized.
pub fn evaluate_channel(channel: &Channel, frame: i64) -> Vec<f32> {
    let keys = &channel.keys;
    debug_assert!(!keys.is_empty());
    if frame <= keys[0].frame {
        return finish_value(channel, keys[0].value.clone());
    }
    let last = keys.len() - 1;
    if frame >= keys[last].frame {
        return finish_value(channel, keys[last].value.clone());
    }
    let mut index = 0;
    while keys[index + 1].frame <= frame {
        index += 1;
    }
    let a = &keys[index];
    let b = &keys[index + 1];
    let span = (b.frame - a.frame) as f32;
    let t = (frame - a.frame) as f32 / span;
    let value = match a.interp.as_str() {
        "linear" => lerp_components(&a.value, &b.value, t),
        "cubic" => hermite_components(a, b, t, span),
        _ => a.value.clone(),
    };
    finish_value(channel, value)
}

fn finish_value(channel: &Channel, value: Vec<f32>) -> Vec<f32> {
    if channel.property == "rotation" && value.len() == 4 {
        let q = q_norm([value[0], value[1], value[2], value[3]]);
        return q.to_vec();
    }
    value
}

fn lerp_components(a: &[f32], b: &[f32], t: f32) -> Vec<f32> {
    a.iter()
        .zip(b.iter())
        .map(|(x, y)| x + (y - x) * t)
        .collect()
}

fn hermite_components(a: &crate::clip::Key, b: &crate::clip::Key, t: f32, span: f32) -> Vec<f32> {
    let (t2, t3) = (t * t, t * t * t);
    let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
    let h10 = t3 - 2.0 * t2 + t;
    let h01 = -2.0 * t3 + 3.0 * t2;
    let h11 = t3 - t2;
    let m0 = a.out_tangent.as_deref().unwrap_or(&[]);
    let m1 = b.in_tangent.as_deref().unwrap_or(&[]);
    let mut out = Vec::with_capacity(a.value.len());
    for i in 0..a.value.len() {
        let d0 = if i < m0.len() { m0[i] } else { 0.0 };
        let d1 = if i < m1.len() { m1[i] } else { 0.0 };
        out.push(h00 * a.value[i] + h10 * span * d0 + h01 * b.value[i] + h11 * span * d1);
    }
    out
}

// ---------------------------------------------------------------------
// Constraint solving (M3)
// ---------------------------------------------------------------------

/// Re-derives the world matrices of `node`'s subtree after a
/// constraint moved `node` itself: descendants compose from
/// their working local transforms under the new parent world,
/// in file order (parents precede children).
fn repropagate(working: &mut Working, rig: &Rig, node: usize) {
    for index in (node + 1)..rig.nodes.len() {
        // Only descendants of `node` change; ancestry is a
        // parent-chain walk bounded by the node count.
        let mut cursor = rig.nodes[index].parent;
        let mut is_descendant = false;
        while let Some(at) = cursor {
            if at == node {
                is_descendant = true;
                break;
            }
            cursor = rig.nodes[at].parent;
        }
        if !is_descendant {
            continue;
        }
        let local = mat_from_trs(
            working.local_t[index],
            working.local_r[index],
            working.local_s[index],
        );
        let parent = rig.nodes[index].parent.expect("a descendant has a parent");
        working.world[index] = mat_mul(working.world[parent], local);
    }
}

/// Sets a node's world matrix and re-derives its subtree,
/// keeping its working local transform consistent for later
/// constraints in the same pass.
fn set_world(working: &mut Working, rig: &Rig, node: usize, world: Mat4) {
    working.world[node] = world;
    let parent_world = match rig.nodes[node].parent {
        None => mat_identity(),
        Some(parent) => working.world[parent],
    };
    let local = mat_mul(mat_affine_inverse(parent_world), world);
    let (t, r, s) = mat_decompose(local);
    working.local_t[node] = t;
    working.local_r[node] = r;
    working.local_s[node] = s;
    repropagate(working, rig, node);
}

/// One ride: move `node`'s world transform toward `source`'s,
/// per component. The all-ones mix copies the source's world
/// matrix bitwise; a partial mix decomposes both matrices,
/// mixes translation (lerp), rotation (slerp), and scale
/// (lerp), and recomposes.
fn apply_ride(
    working: &mut Working,
    rig: &Rig,
    node: usize,
    source: usize,
    translate: f32,
    rotate: f32,
    scale: f32,
) {
    let source_world = working.world[source];
    let adjusted = if translate == 1.0 && rotate == 1.0 && scale == 1.0 {
        source_world
    } else {
        let (ct, cr, cs) = mat_decompose(working.world[node]);
        let (tt, tr, ts) = mat_decompose(source_world);
        let t = [
            ct[0] + (tt[0] - ct[0]) * translate,
            ct[1] + (tt[1] - ct[1]) * translate,
            ct[2] + (tt[2] - ct[2]) * translate,
        ];
        let r = q_slerp(cr, tr, rotate);
        let s = [
            cs[0] + (ts[0] - cs[0]) * scale,
            cs[1] + (ts[1] - cs[1]) * scale,
            cs[2] + (ts[2] - cs[2]) * scale,
        ];
        mat_from_trs(t, r, s)
    };
    set_world(working, rig, node, adjusted);
}

/// One two-bone IK chain, solved analytically: bone lengths
/// are the evaluated distances between joint origins this
/// frame; the reach distance clamps to [|L1-L2|, L1+L2] (full
/// extension beyond reach, maximal fold inside it); the mid
/// joint lands on the pole's side by the law of cosines. Each
/// bone is then aimed by the shortest-arc rotation about its
/// joint origin. Degenerate inputs (a zero evaluated bone, a
/// non-finite target, a target coincident with the root)
/// leave the chain exactly as evaluated.
fn apply_ik(
    working: &mut Working,
    rig: &Rig,
    root: usize,
    mid: usize,
    end: usize,
    target: IkTarget,
    pole: Vec3,
) {
    const EPS: f32 = 1e-6;
    let p0 = mat_translation(working.world[root]);
    let p1 = mat_translation(working.world[mid]);
    let p2 = mat_translation(working.world[end]);
    let l1 = v_len(v_sub(p1, p0));
    let l2 = v_len(v_sub(p2, p1));
    if l1 < EPS || l2 < EPS {
        return;
    }
    let target_pos = match target {
        IkTarget::Param(param) => {
            let v = working.params[param];
            [v[0], v[1], 0.0]
        }
        IkTarget::Node(node) => mat_translation(working.world[node]),
    };
    if !target_pos.iter().all(|c| c.is_finite()) {
        return;
    }
    let to_target = v_sub(target_pos, p0);
    let dist_raw = v_len(to_target);
    if dist_raw < EPS {
        return;
    }
    let dir = v_scale(to_target, 1.0 / dist_raw);
    let dist = dist_raw.clamp((l1 - l2).abs(), l1 + l2);
    if dist < EPS {
        return;
    }
    let a = (l1 * l1 - l2 * l2 + dist * dist) / (2.0 * dist);
    let h = (l1 * l1 - a * a).max(0.0).sqrt();
    // Bend plane: the perpendicular of the chain direction on
    // the pole's side. A pole parallel to the direction gives
    // no side; the first deterministic perpendicular stands.
    let mut perp = v_sub(pole, v_scale(dir, v_dot(pole, dir)));
    if v_len(perp) < EPS {
        perp = any_perpendicular(dir);
    }
    perp = v_norm(perp);
    let mid_target = v_add(v_add(p0, v_scale(dir, a)), v_scale(perp, h));
    let clamped_target = v_add(p0, v_scale(dir, dist));
    rotate_joint(working, rig, root, mid, mid_target);
    // The root rotation moved both downstream joints; the
    // second aim reads their fresh origins inside
    // rotate_joint.
    rotate_joint(working, rig, mid, end, clamped_target);
}

fn any_perpendicular(dir: Vec3) -> Vec3 {
    let axis = if dir[0].abs() <= dir[1].abs() && dir[0].abs() <= dir[2].abs() {
        [1.0, 0.0, 0.0]
    } else if dir[1].abs() <= dir[2].abs() {
        [0.0, 1.0, 0.0]
    } else {
        [0.0, 0.0, 1.0]
    };
    v_norm(v_cross(dir, axis))
}

/// Rotates `joint`'s world transform about its own origin so
/// the bone toward `child` aims at `aim`: the joint's world
/// rotation is premultiplied by the shortest-arc rotation
/// from the current bone direction to the aim direction,
/// its working local transform is re-derived from its
/// parent, and its subtree is re-propagated.
fn rotate_joint(working: &mut Working, rig: &Rig, joint: usize, child: usize, aim: Vec3) {
    let origin = mat_translation(working.world[joint]);
    let child_origin = mat_translation(working.world[child]);
    let current = v_sub(child_origin, origin);
    let wanted = v_sub(aim, origin);
    if v_len(current) < 1e-6 || v_len(wanted) < 1e-6 {
        return;
    }
    let delta = q_from_unit_vectors(v_norm(current), v_norm(wanted));
    let (t, r, s) = mat_decompose(working.world[joint]);
    let rotated = mat_from_trs(t, q_norm(q_mul(delta, r)), s);
    set_world(working, rig, joint, rotated);
}

// ---------------------------------------------------------------------
// Session
// ---------------------------------------------------------------------

/// A typed refusal from the evaluator/session layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvalError {
    code: &'static str,
    message: String,
}

impl EvalError {
    /// Builds a refusal with a stable code.
    pub fn new(code: &'static str, message: impl Into<String>) -> EvalError {
        EvalError {
            code,
            message: message.into(),
        }
    }

    /// The stable machine-readable code.
    pub fn code(&self) -> &'static str {
        self.code
    }

    /// The human-readable explanation.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl std::fmt::Display for EvalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for EvalError {}

impl From<ClipError> for EvalError {
    fn from(error: ClipError) -> Self {
        // Clip codes are 'static in the spec vocabulary.
        let code: &'static str = match error.code() {
            "TG-CLIP-TOO-LARGE" => "TG-CLIP-TOO-LARGE",
            "TG-CLIP-NOT-JSON" => "TG-CLIP-NOT-JSON",
            "TG-CLIP-NOT-OBJECT" => "TG-CLIP-NOT-OBJECT",
            "TG-CLIP-FORMAT" => "TG-CLIP-FORMAT",
            "TG-CLIP-RIG-IDENTITY" => "TG-CLIP-RIG-IDENTITY",
            "TG-CLIP-RANGE" => "TG-CLIP-RANGE",
            "TG-CLIP-LOOP-RANGE" => "TG-CLIP-LOOP-RANGE",
            "TG-CLIP-CHANNELS-EMPTY" => "TG-CLIP-CHANNELS-EMPTY",
            "TG-CLIP-TOO-MANY-CHANNELS" => "TG-CLIP-TOO-MANY-CHANNELS",
            "TG-CLIP-TOO-MANY-KEYS" => "TG-CLIP-TOO-MANY-KEYS",
            "TG-CLIP-KEYS-EMPTY" => "TG-CLIP-KEYS-EMPTY",
            "TG-CLIP-DUP-CHANNEL" => "TG-CLIP-DUP-CHANNEL",
            "TG-CLIP-TARGET" => "TG-CLIP-TARGET",
            "TG-CLIP-INTERP" => "TG-CLIP-INTERP",
            "TG-CLIP-FRAME-ORDER" => "TG-CLIP-FRAME-ORDER",
            "TG-CLIP-FRAME-OUT-OF-RANGE" => "TG-CLIP-FRAME-OUT-OF-RANGE",
            "TG-CLIP-FLOAT-FRAME" => "TG-CLIP-FLOAT-FRAME",
            "TG-CLIP-VALUE-SHAPE" => "TG-CLIP-VALUE-SHAPE",
            "TG-CLIP-NONFINITE" => "TG-CLIP-NONFINITE",
            "TG-CLIP-MAGNITUDE" => "TG-CLIP-MAGNITUDE",
            "TG-CLIP-ZERO-QUATERNION" => "TG-CLIP-ZERO-QUATERNION",
            "TG-CLIP-QUATERNION-NORM" => "TG-CLIP-QUATERNION-NORM",
            "TG-CLIP-TANGENT-STRAY" => "TG-CLIP-TANGENT-STRAY",
            "TG-CLIP-TANGENT-MISSING" => "TG-CLIP-TANGENT-MISSING",
            "TG-CLIP-TANGENT-MODE" => "TG-CLIP-TANGENT-MODE",
            "TG-CLIP-UNRESOLVED-TANGENT" => "TG-CLIP-UNRESOLVED-TANGENT",
            "TG-CLIP-KEY-TYPE" => "TG-CLIP-KEY-TYPE",
            "TG-CLIP-POSE-REF" => "TG-CLIP-POSE-REF",
            "TG-CLIP-HOOK" => "TG-CLIP-HOOK",
            "TG-CLIP-SHADER-NAME-DUP" => "TG-CLIP-SHADER-NAME-DUP",
            "TG-CLIP-TOO-MANY-SHADERS" => "TG-CLIP-TOO-MANY-SHADERS",
            "TG-CLIP-TOO-MANY-UNIFORMS" => "TG-CLIP-TOO-MANY-UNIFORMS",
            "TG-CLIP-UNDECLARED-UNIFORM" => "TG-CLIP-UNDECLARED-UNIFORM",
            "TG-CLIP-WALLCLOCK-UNIFORM" => "TG-CLIP-WALLCLOCK-UNIFORM",
            "TG-CLIP-TICK-TYPE" => "TG-CLIP-TICK-TYPE",
            "TG-CLIP-OPLOG-EMPTY" => "TG-CLIP-OPLOG-EMPTY",
            "TG-CLIP-OPLOG-TOO-LONG" => "TG-CLIP-OPLOG-TOO-LONG",
            "TG-CLIP-OPLOG-SEQ" => "TG-CLIP-OPLOG-SEQ",
            "TG-CLIP-OPLOG-ACTOR" => "TG-CLIP-OPLOG-ACTOR",
            "TG-CLIP-EXPOSURE-DUP-COLUMN" => "TG-CLIP-EXPOSURE-DUP-COLUMN",
            "TG-CLIP-EXPOSURE-EMPTY" => "TG-CLIP-EXPOSURE-EMPTY",
            "TG-CLIP-EXPOSURE-GAP" => "TG-CLIP-EXPOSURE-GAP",
            "TG-CLIP-EXPOSURE-ORDER" => "TG-CLIP-EXPOSURE-ORDER",
            "TG-CLIP-EXPOSURE-OVERLAP" => "TG-CLIP-EXPOSURE-OVERLAP",
            "TG-CLIP-EXPOSURE-RANGE" => "TG-CLIP-EXPOSURE-RANGE",
            "TG-CLIP-EXPOSURE-SHAPE" => "TG-CLIP-EXPOSURE-SHAPE",
            "TG-CLIP-EXPOSURE-TOO-MANY" => "TG-CLIP-EXPOSURE-TOO-MANY",
            "TG-CLIP-FREEZE-FIELD" => "TG-CLIP-FREEZE-FIELD",
            "TG-CLIP-FREEZE-MISMATCH" => "TG-CLIP-FREEZE-MISMATCH",
            "TG-CLIP-ALREADY-FROZEN" => "TG-CLIP-ALREADY-FROZEN",
            "TG-CLIP-MISSING-FIELD" => "TG-CLIP-MISSING-FIELD",
            "TG-CLIP-WRONG-TYPE" => "TG-CLIP-WRONG-TYPE",
            "TG-CLIP-FIELD-TOO-LONG" => "TG-CLIP-FIELD-TOO-LONG",
            "TG-CLIP-RATE" => "TG-CLIP-RATE",
            _ => "TG-CLIP-UNKNOWN",
        };
        EvalError::new(code, error.message().to_string())
    }
}

impl From<FaceError> for EvalError {
    fn from(error: FaceError) -> Self {
        // Face codes are 'static in the format vocabulary.
        EvalError::new(error.code(), error.message().to_string())
    }
}

impl From<RigError> for EvalError {
    fn from(error: RigError) -> Self {
        let code: &'static str = match error.code() {
            "LMN-EXT-001" => "LMN-EXT-001",
            "LMN-EXT-002" => "LMN-EXT-002",
            "LMN-EXT-003" => "LMN-EXT-003",
            "LMN-RIG-002" => "LMN-RIG-002",
            "LMN-RIG-NOT-JSON" => "LMN-RIG-NOT-JSON",
            _ => "LMN-RIG-001",
        };
        EvalError::new(code, error.message().to_string())
    }
}

/// One asset delivered into a session through the canon gate
/// (U2): a project asset bound into the session under its canon
/// handle, with the provenance the gate produced. Deliveries
/// are session state beside the pose, never inside it — a pose
/// stays a pure function of (rig, clips, frame); deliveries are
/// read back via session status.
#[derive(Debug, Clone, PartialEq)]
pub struct DeliveredAsset {
    /// Canon handle the asset was gated under
    /// (`canon://<lane>/<character>@<version>`).
    pub handle: String,
    /// Rig node id of the sprite binding whose declared atlas
    /// is the delivered source path, when the rig declares one.
    pub node: Option<String>,
    /// Project-relative source path of the delivered asset.
    pub source_path: String,
    /// SHA-256 of the delivered asset bytes.
    pub asset_sha256: String,
    /// SHA-256 pin of the canon record the gate ran against.
    pub record_sha256: String,
    /// Keeper-chain head of the canon record at delivery time
    /// (the provenance reference), when the record carries a
    /// keeper chain.
    pub keeper_chain_sha256: Option<String>,
    /// Lane that delivered the asset (`qompass` or `ntranch`).
    pub caller_lane: String,
}

/// One engine session: an evaluator plus its current frame
/// and current pose. Stepping advances the frame and
/// re-evaluates from scratch (evaluation is stateless), so
/// step and seek cannot diverge.
#[derive(Debug, Clone)]
pub struct EngineSession {
    evaluator: Evaluator,
    frame: i64,
    pose: Pose,
    deliveries: Vec<DeliveredAsset>,
}

impl EngineSession {
    /// Opens a session over a validated rig, evaluated at
    /// frame 0.
    pub fn new(rig: Rig) -> EngineSession {
        let evaluator = Evaluator::new(rig);
        let pose = evaluator.evaluate(0);
        EngineSession {
            evaluator,
            frame: 0,
            pose,
            deliveries: Vec::new(),
        }
    }

    /// The rig under evaluation.
    pub fn rig(&self) -> &Rig {
        self.evaluator.rig()
    }

    /// The loaded clips, in load order.
    pub fn clips(&self) -> &[Clip] {
        self.evaluator.clips()
    }

    /// The session's current frame.
    pub fn frame(&self) -> i64 {
        self.frame
    }

    /// The session's current pose.
    pub fn pose(&self) -> &Pose {
        &self.pose
    }

    /// Assets delivered into this session through the canon
    /// gate (U2), in delivery order.
    pub fn deliveries(&self) -> &[DeliveredAsset] {
        &self.deliveries
    }

    /// Binds one canon-gated asset into the session. Called by
    /// the server only after the gate has passed; the binding
    /// itself performs no gating and cannot fail.
    pub fn bind_delivery(&mut self, asset: DeliveredAsset) {
        self.deliveries.push(asset);
    }

    /// Loads a clip document into the session and re-evaluates
    /// the current frame with it.
    pub fn load_clip(&mut self, bytes: &[u8]) -> Result<Clip, EvalError> {
        let clip = self.evaluator.load_clip(bytes)?;
        self.pose = self.evaluator.evaluate(self.frame);
        Ok(clip)
    }

    /// Advances `frames` frames (1..=3600) and re-evaluates.
    pub fn step(&mut self, frames: i64) -> Result<&Pose, EvalError> {
        if !(1..=STEP_FRAMES_MAX).contains(&frames) {
            return Err(EvalError::new(
                "LMN-EVAL-STEP-RANGE",
                format!("step frames {frames} is outside 1..={STEP_FRAMES_MAX}"),
            ));
        }
        self.frame += frames;
        self.pose = self.evaluator.evaluate(self.frame);
        Ok(&self.pose)
    }

    /// Evaluates at an absolute frame (0..=36000).
    pub fn seek(&mut self, frame: i64) -> Result<&Pose, EvalError> {
        if !(0..=crate::clip::FRAMES_MAX).contains(&frame) {
            return Err(EvalError::new(
                "LMN-EVAL-SEEK-RANGE",
                format!(
                    "seek frame {frame} is outside 0..={}",
                    crate::clip::FRAMES_MAX
                ),
            ));
        }
        self.frame = frame;
        self.pose = self.evaluator.evaluate(self.frame);
        Ok(&self.pose)
    }
}
