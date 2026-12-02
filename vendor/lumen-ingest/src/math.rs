//! f64 vector / quaternion / basis math for the retarget core.
//!
//! The core works in f64 end to end; values narrow to the clip
//! document's numbers only at emission. Quaternion layout is
//! `[x, y, z, w]` throughout, matching the clip format and the
//! rig document. All functions are pure.

/// A 3-vector.
pub type Vec3 = [f64; 3];
/// A quaternion, `[x, y, z, w]`.
pub type Quat = [f64; 4];
/// A 3x3 matrix in row-major order (`m[row][col]`), acting on
/// column vectors.
pub type Mat3 = [[f64; 3]; 3];

/// The identity quaternion.
pub const QUAT_IDENTITY: Quat = [0.0, 0.0, 0.0, 1.0];

/// Vector addition.
pub fn v_add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// Vector subtraction.
pub fn v_sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// Vector scaling.
pub fn v_scale(a: Vec3, s: f64) -> Vec3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

/// Dot product.
pub fn v_dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Cross product.
pub fn v_cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Euclidean length.
pub fn v_len(a: Vec3) -> f64 {
    v_dot(a, a).sqrt()
}

/// Unit vector in the direction of `a`; a zero vector maps to
/// the zero vector (callers validate before relying on it).
pub fn v_norm(a: Vec3) -> Vec3 {
    let len = v_len(a);
    if len == 0.0 {
        return [0.0; 3];
    }
    v_scale(a, 1.0 / len)
}

/// Linear interpolation.
pub fn v_lerp(a: Vec3, b: Vec3, t: f64) -> Vec3 {
    v_add(a, v_scale(v_sub(b, a), t))
}

/// Quaternion multiplication: `a * b` applies `b` first, then
/// `a` (column-vector convention).
pub fn q_mul(a: Quat, b: Quat) -> Quat {
    let (ax, ay, az, aw) = (a[0], a[1], a[2], a[3]);
    let (bx, by, bz, bw) = (b[0], b[1], b[2], b[3]);
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

/// Quaternion conjugate (the inverse for unit quaternions).
pub fn q_conj(q: Quat) -> Quat {
    [-q[0], -q[1], -q[2], q[3]]
}

/// Unit-normalised quaternion; a zero quaternion maps to
/// identity.
pub fn q_norm(q: Quat) -> Quat {
    let len = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if len == 0.0 {
        return QUAT_IDENTITY;
    }
    [q[0] / len, q[1] / len, q[2] / len, q[3] / len]
}

/// Quaternion from a unit axis and an angle in radians.
pub fn q_axis_angle(axis: Vec3, angle_rad: f64) -> Quat {
    let half = angle_rad * 0.5;
    let s = half.sin();
    [axis[0] * s, axis[1] * s, axis[2] * s, half.cos()]
}

/// The minimal rotation taking unit vector `a` to unit
/// vector `b`, as a quaternion. Parallel vectors give the
/// identity; antiparallel vectors give a half-turn about a
/// deterministic perpendicular axis. (The direction-transfer
/// prototype's `rot_align`, ported — Mocap Transposition
/// Programme, Phase C cure.)
pub fn q_align(a: Vec3, b: Vec3) -> Quat {
    let cr = v_cross(a, b);
    let n = v_len(cr);
    let dt = v_dot(a, b).clamp(-1.0, 1.0);
    if n < 1e-9 {
        if dt > 0.0 {
            return QUAT_IDENTITY;
        }
        let ax = if a[0].abs() < 0.9 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        return q_axis_angle(v_norm(v_cross(a, ax)), std::f64::consts::PI);
    }
    q_axis_angle(v_scale(cr, 1.0 / n), dt.acos())
}

/// A deterministic unit vector perpendicular to unit `d`:
/// the direction prototype's reference projection (the x
/// axis unless `d` is near it, else z), projected onto the
/// plane normal to `d` and normalised. A zero result means
/// `d` was not a usable direction; callers treat that as
/// degenerate and fall back rather than approximate.
pub fn v_perp_ref(d: Vec3) -> Vec3 {
    let r = if d[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 0.0, 1.0]
    };
    v_norm(v_sub(r, v_scale(d, v_dot(r, d))))
}

/// Rotates vector `v` by unit quaternion `q`.
pub fn q_rotate(q: Quat, v: Vec3) -> Vec3 {
    let u = [q[0], q[1], q[2]];
    let s = q[3];
    let uv = v_cross(u, v);
    let uuv = v_cross(u, uv);
    v_add(v, v_add(v_scale(uv, 2.0 * s), v_scale(uuv, 2.0)))
}

/// Spherical linear interpolation between unit quaternions,
/// shortest path.
pub fn q_slerp(a: Quat, b: Quat, t: f64) -> Quat {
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

/// The angle in degrees of the rotation taking `a` to `b`
/// (the angle of `b * a^-1`), in [0, 180].
pub fn q_angle_between_deg(a: Quat, b: Quat) -> f64 {
    let d = q_mul(b, q_conj(q_norm(a)));
    let w = d[3].abs().clamp(0.0, 1.0);
    2.0 * w.acos() * 180.0 / std::f64::consts::PI
}

/// Matrix times vector.
pub fn m_apply(m: Mat3, v: Vec3) -> Vec3 {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

/// Matrix determinant.
pub fn m_det(m: Mat3) -> f64 {
    m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
}

/// Re-expresses a rotation under a change of basis. For an
/// orthogonal basis matrix `b` with determinant `det` (+1 for a
/// rotation, -1 for a reflection), the conjugated rotation
/// `b * R * b^-1` has quaternion vector part
/// `det * (b * v)` and unchanged scalar part. This one formula
/// carries both the right-handed profiles (det +1) and the
/// left-handed MMD profile (det -1, where rotation senses
/// flip) into the canonical frame.
pub fn q_change_basis(q: Quat, basis: Mat3, det: f64) -> Quat {
    let v = m_apply(basis, [q[0], q[1], q[2]]);
    q_norm([det * v[0], det * v[1], det * v[2], q[3]])
}

/// The declared Euler composition orders. For order `ABC` the
/// composed rotation is `R = RA * RB * RC` (column-vector
/// convention: the first-named axis is the outermost
/// rotation). BVH channel orders are read from each file's
/// CHANNELS declaration by the Phase 2 adapter; the core
/// honours whatever order a key declares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EulerOrder {
    /// X, then Y, then Z (outermost X).
    Xyz,
    /// X, then Z, then Y.
    Xzy,
    /// Y, then X, then Z.
    Yxz,
    /// Y, then Z, then X.
    Yzx,
    /// Z, then X, then Y.
    Zxy,
    /// Z, then Y, then X.
    Zyx,
}

impl EulerOrder {
    /// Parses the three-letter order token (`"XYZ"` .. `"ZYX"`).
    pub fn parse(token: &str) -> Option<EulerOrder> {
        match token {
            "XYZ" => Some(EulerOrder::Xyz),
            "XZY" => Some(EulerOrder::Xzy),
            "YXZ" => Some(EulerOrder::Yxz),
            "YZX" => Some(EulerOrder::Yzx),
            "ZXY" => Some(EulerOrder::Zxy),
            "ZYX" => Some(EulerOrder::Zyx),
            _ => None,
        }
    }

    /// The token for this order.
    pub fn token(&self) -> &'static str {
        match self {
            EulerOrder::Xyz => "XYZ",
            EulerOrder::Xzy => "XZY",
            EulerOrder::Yxz => "YXZ",
            EulerOrder::Yzx => "YZX",
            EulerOrder::Zxy => "ZXY",
            EulerOrder::Zyx => "ZYX",
        }
    }

    /// The axis indices in composition order (0 = X, 1 = Y,
    /// 2 = Z); element 0 is the outermost rotation.
    fn axes(&self) -> [usize; 3] {
        match self {
            EulerOrder::Xyz => [0, 1, 2],
            EulerOrder::Xzy => [0, 2, 1],
            EulerOrder::Yxz => [1, 0, 2],
            EulerOrder::Yzx => [1, 2, 0],
            EulerOrder::Zxy => [2, 0, 1],
            EulerOrder::Zyx => [2, 1, 0],
        }
    }
}

/// Composes a quaternion from Euler angles under the declared
/// order. `angles` are indexed by axis (0 = X, 1 = Y, 2 = Z),
/// in radians unless `degrees` is set.
pub fn q_from_euler(order: EulerOrder, angles: [f64; 3], degrees: bool) -> Quat {
    let to_rad = if degrees {
        std::f64::consts::PI / 180.0
    } else {
        1.0
    };
    let axes = order.axes();
    let mut out = QUAT_IDENTITY;
    for axis in axes {
        let unit = {
            let mut u = [0.0; 3];
            u[axis] = 1.0;
            u
        };
        let single = q_axis_angle(unit, angles[axis] * to_rad);
        // Right-multiply: axes()[0] is the outermost rotation,
        // so the product is q(outer) * q(mid) * q(inner) —
        // the declared convention (and the BVH CHANNELS
        // composition). Left-multiplying here would silently
        // reverse every declared order.
        out = q_mul(out, single);
    }
    out
}
