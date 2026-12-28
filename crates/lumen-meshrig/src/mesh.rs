//! The layered mesh decomposition: a [`Rig`] becomes a stack of
//! triangle grids in draw order, each at the cell size the rig
//! assigns to its region — a coarse base grid refined inside the
//! face rectangle, fine grids over the eye openings and ROIs,
//! tassel grids over accessory boxes, and a hand grid when a
//! hand rig is present.
//!
//! This is the geometric decomposition. The upstream pixel
//! builder (inpainted base, per-eye cut PNG layers) is a separate
//! stage and a named residual; layers here are vertex grids over
//! the single source image, UV-mapped to it.

use crate::rig::{Point, Rig};

/// One mesh layer: a row-major grid of vertices over `rect`.
#[derive(Debug, Clone, PartialEq)]
pub struct Layer {
    pub name: String,
    /// Draw order, back to front.
    pub order: u32,
    /// The source rectangle the grid covers, `[x0, y0, x1, y1]`.
    pub rect: [f64; 4],
    pub vertices: Vec<Point>,
    pub uvs: Vec<Point>,
    pub indices: Vec<u32>,
    pub cols: usize,
    pub rows: usize,
}

/// The full layered mesh of one rig.
#[derive(Debug, Clone, PartialEq)]
pub struct LayeredMesh {
    pub layers: Vec<Layer>,
}

fn axis(min: f64, max: f64, cell: f64) -> Vec<f64> {
    let mut out = vec![min];
    let mut v = min + cell;
    while v < max {
        out.push(v);
        v += cell;
    }
    if max > min {
        out.push(max);
    }
    out
}

fn grid(name: &str, order: u32, rect: [f64; 4], cell: f64, image: (f64, f64)) -> Layer {
    let xs = axis(rect[0], rect[2], cell);
    let ys = axis(rect[1], rect[3], cell);
    let cols = xs.len();
    let rows = ys.len();
    let mut vertices = Vec::with_capacity(cols * rows);
    let mut uvs = Vec::with_capacity(cols * rows);
    for &y in &ys {
        for &x in &xs {
            vertices.push([x, y]);
            uvs.push([x / image.0, y / image.1]);
        }
    }
    let mut indices = Vec::with_capacity((cols - 1) * (rows - 1) * 6);
    for r in 0..rows - 1 {
        for c in 0..cols - 1 {
            let a = (r * cols + c) as u32;
            let b = a + 1;
            let d = ((r + 1) * cols + c) as u32;
            let e = d + 1;
            indices.extend_from_slice(&[a, b, d, b, e, d]);
        }
    }
    Layer {
        name: name.into(),
        order,
        rect,
        vertices,
        uvs,
        indices,
        cols,
        rows,
    }
}

fn bbox(points: &[Point]) -> [f64; 4] {
    let mut out = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for p in points {
        out[0] = out[0].min(p[0]);
        out[1] = out[1].min(p[1]);
        out[2] = out[2].max(p[0]);
        out[3] = out[3].max(p[1]);
    }
    out
}

impl LayeredMesh {
    /// Decompose a rig into its layered mesh. Deterministic:
    /// the same rig always builds the identical mesh. Call
    /// [`Rig::validate`] first; geometry is taken as given.
    pub fn build(rig: &Rig) -> LayeredMesh {
        let w = rig.image.width as f64;
        let h = rig.image.height as f64;
        let image = (w, h);
        let ms = &rig.mesh;
        let mut layers = Vec::new();

        // Base: the union grid of the coarse cell and the fine
        // face-rectangle cell.
        let mut xs = axis(0.0, w, ms.base_cell as f64);
        for x in axis(ms.fine.x0, ms.fine.x1, ms.fine.cell as f64) {
            if x > 0.0 && x < w && !xs.contains(&x) {
                xs.push(x);
            }
        }
        xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let mut ys = axis(0.0, h, ms.base_cell as f64);
        for y in axis(ms.fine.y0, ms.fine.y1, ms.fine.cell as f64) {
            if y > 0.0 && y < h && !ys.contains(&y) {
                ys.push(y);
            }
        }
        ys.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let cols = xs.len();
        let rows = ys.len();
        let mut vertices = Vec::with_capacity(cols * rows);
        let mut uvs = Vec::with_capacity(cols * rows);
        for &y in &ys {
            for &x in &xs {
                vertices.push([x, y]);
                uvs.push([x / w, y / h]);
            }
        }
        let mut indices = Vec::with_capacity((cols - 1) * (rows - 1) * 6);
        for r in 0..rows - 1 {
            for c in 0..cols - 1 {
                let a = (r * cols + c) as u32;
                let b = a + 1;
                let d = ((r + 1) * cols + c) as u32;
                let e = d + 1;
                indices.extend_from_slice(&[a, b, d, b, e, d]);
            }
        }
        layers.push(Layer {
            name: "base".into(),
            order: 0,
            rect: [0.0, 0.0, w, h],
            vertices,
            uvs,
            indices,
            cols,
            rows,
        });

        let mut order = 1;
        for (i, eye) in rig.eyes.iter().enumerate() {
            let side = if i == 0 { "L" } else { "R" };
            layers.push(grid(
                &format!("eyeBall{side}"),
                order,
                bbox(&eye.opening),
                ms.eye_ball_cell as f64,
                image,
            ));
            order += 1;
            layers.push(grid(
                &format!("eyeLid{side}"),
                order,
                bbox(&eye.roi),
                ms.eye_cell as f64,
                image,
            ));
            order += 1;
        }
        for acc in &rig.accessories {
            let b = acc.box_;
            layers.push(grid(
                &format!("tassel:{}", acc.name),
                order,
                [b[0] as f64, b[1] as f64, b[2] as f64, b[3] as f64],
                ms.tassel_cell as f64,
                image,
            ));
            order += 1;
        }
        if let Some(hand) = &rig.hand {
            layers.push(grid(
                "hand",
                order,
                bbox(&hand.outline),
                ms.hand_cell as f64,
                image,
            ));
        }
        LayeredMesh { layers }
    }

    /// Look up a layer by name.
    pub fn layer(&self, name: &str) -> Option<&Layer> {
        self.layers.iter().find(|l| l.name == name)
    }
}
