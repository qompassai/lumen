//! Minimal f64 4x4 matrix helpers (row-major storage) for the
//! trial converter: just enough to compose world transforms
//! and inverse bind matrices, and to emit glTF column-major
//! f32 arrays. Trial code; the production adapter would use
//! the shared core's math.

/// Row-major 4x4: element (r, c) at `m[r * 4 + c]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mat4(pub [f64; 16]);

impl Mat4 {
    pub fn identity() -> Mat4 {
        let mut m = [0.0; 16];
        m[0] = 1.0;
        m[5] = 1.0;
        m[10] = 1.0;
        m[15] = 1.0;
        Mat4(m)
    }

    /// From an fbx-rs matrix: 3x4, column-major basis columns
    /// (column 3 is the translation), implicit bottom row
    /// (0, 0, 0, 1).
    pub fn from_fbx(m: &fbx_rs::Matrix) -> Mat4 {
        let a = &m.0;
        let mut out = [0.0; 16];
        for c in 0..4 {
            for r in 0..3 {
                out[r * 4 + c] = a[c * 3 + r];
            }
        }
        out[15] = 1.0;
        Mat4(out)
    }

    pub fn mul(&self, other: &Mat4) -> Mat4 {
        let mut out = [0.0; 16];
        for r in 0..4 {
            for c in 0..4 {
                let mut s = 0.0;
                for k in 0..4 {
                    s += self.0[r * 4 + k] * other.0[k * 4 + c];
                }
                out[r * 4 + c] = s;
            }
        }
        Mat4(out)
    }

    /// Gauss-Jordan inverse with partial pivoting; `None` when
    /// singular.
    pub fn inverse(&self) -> Option<Mat4> {
        let mut a = self.0;
        let mut inv = Mat4::identity().0;
        for col in 0..4 {
            // Pivot.
            let mut pivot = col;
            let mut best = a[col * 4 + col].abs();
            for r in (col + 1)..4 {
                let v = a[r * 4 + col].abs();
                if v > best {
                    best = v;
                    pivot = r;
                }
            }
            if best < 1e-12 {
                return None;
            }
            if pivot != col {
                for c in 0..4 {
                    a.swap(col * 4 + c, pivot * 4 + c);
                    inv.swap(col * 4 + c, pivot * 4 + c);
                }
            }
            let d = a[col * 4 + col];
            for c in 0..4 {
                a[col * 4 + c] /= d;
                inv[col * 4 + c] /= d;
            }
            for r in 0..4 {
                if r == col {
                    continue;
                }
                let f = a[r * 4 + col];
                if f == 0.0 {
                    continue;
                }
                for c in 0..4 {
                    a[r * 4 + c] -= f * a[col * 4 + c];
                    inv[r * 4 + c] -= f * inv[col * 4 + c];
                }
            }
        }
        Some(Mat4(inv))
    }

    pub fn transform_point(&self, p: [f64; 3]) -> [f64; 3] {
        let m = &self.0;
        [
            m[0] * p[0] + m[1] * p[1] + m[2] * p[2] + m[3],
            m[4] * p[0] + m[5] * p[1] + m[6] * p[2] + m[7],
            m[8] * p[0] + m[9] * p[1] + m[10] * p[2] + m[11],
        ]
    }

    /// Upper 3x3 applied to a direction (no translation).
    pub fn transform_vector(&self, v: [f64; 3]) -> [f64; 3] {
        let m = &self.0;
        [
            m[0] * v[0] + m[1] * v[1] + m[2] * v[2],
            m[4] * v[0] + m[5] * v[1] + m[6] * v[2],
            m[8] * v[0] + m[9] * v[1] + m[10] * v[2],
        ]
    }

    pub fn translation(&self) -> [f64; 3] {
        [self.0[3], self.0[7], self.0[11]]
    }

    /// glTF wants column-major f32.
    pub fn to_gltf_f32(self) -> [f32; 16] {
        let mut out = [0.0f32; 16];
        for c in 0..4 {
            for r in 0..4 {
                out[c * 4 + r] = self.0[r * 4 + c] as f32;
            }
        }
        out
    }

    /// Max absolute elementwise difference (matrix comparison
    /// for the local-TRS fidelity measurement).
    pub fn max_abs_diff(&self, other: &Mat4) -> f64 {
        let mut d = 0.0f64;
        for i in 0..16 {
            d = d.max((self.0[i] - other.0[i]).abs());
        }
        d
    }
}

/// Compose a matrix from translation / quaternion / scale.
pub fn compose_trs(t: [f64; 3], q: [f64; 4], s: [f64; 3]) -> Mat4 {
    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    let r = [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y - z * w),
            2.0 * (x * z + y * w),
        ],
        [
            2.0 * (x * y + z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z - x * w),
        ],
        [
            2.0 * (x * z - y * w),
            2.0 * (y * z + x * w),
            1.0 - 2.0 * (x * x + y * y),
        ],
    ];
    let mut out = [0.0; 16];
    for row in 0..3 {
        for c in 0..3 {
            out[row * 4 + c] = r[row][c] * s[c];
        }
        out[row * 4 + 3] = t[row];
    }
    out[15] = 1.0;
    Mat4(out)
}
