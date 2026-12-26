//! Alpha-grid auto-meshing and part-image-space deformation
//! for parts that arrive without an authored mesh.
//!
//! The method, stated plainly (clean-room; the mechanisms are
//! the census of record's, the code is this tree's own):
//!
//! - A regular grid is laid over the part image's opaque
//!   bounding box. The grid spacing depends on the part class
//!   (face 6 px, torso and hair 8 px, everything else 10 px).
//!   A cell is kept when it contains at least one opaque pixel,
//!   plus a one-cell margin around kept cells. Each kept cell
//!   becomes two triangles. When the grid would exceed the
//!   16-bit index budget ([`MAX_AUTO_VERTICES`] vertices), the
//!   spacing is doubled until it fits — the coarsening is
//!   bounded and the spacing actually used is reported in the
//!   result, never hidden.
//! - Vertices are authored in part-image coordinates (pixel
//!   units, origin at the image's top-left corner, y down).
//!   Deformation happens in that space; placement (scale,
//!   rotation, translation into scene coordinates) is applied
//!   afterwards by [`place`]. Because the deformers never see
//!   placed coordinates, a part's rig coordinates stay valid
//!   when its layout is edited: deform in image space, then
//!   place, under any placement, and the image-space result is
//!   the same.
//! - The two closed-form deformers are built so they cannot
//!   fold the mesh. [`sphere_turn`] displaces x by
//!   `radius * sin(angle) * z^2 * u` with `z^2 = 1 - u^2 - v^2`
//!   clamped at zero and the angle clamped to ±30 degrees; its
//!   x-derivative is `1 + sin(angle) * (1 - 3u^2 - v^2)`, which
//!   is non-negative on the whole disc for `|sin(angle)| <= 1/2`,
//!   so x stays strictly increasing along every horizontal line
//!   and y is untouched. [`ellipse_squash`] scales y by a factor
//!   that depends only on the point's normalized height inside
//!   the ellipse's vertical extent at its x, is at least the
//!   residual height, and rises monotonically to 1 outside a
//!   smoothstep band — so vertical order is preserved exactly.
//!
//! Everything here is a pure function of its inputs: the same
//! alpha plane in gives a byte-identical mesh out.

use crate::model::{BlendMode, Mesh};

/// The 16-bit index budget: an auto-mesh never has more
/// vertices than this, so its indices always fit in a `u16`
/// index buffer.
pub const MAX_AUTO_VERTICES: usize = 65_535;

/// The largest spacing the bounded coarsening will reach.
/// Past this the grid is a single cell column/row at most, so
/// the loop always terminates well before it.
const MAX_SPACING: u32 = 1 << 20;

/// A part class, carrying the census spacing table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartClass {
    /// Face parts: the finest grid, 6 px.
    Face,
    /// Torso parts: 8 px.
    Torso,
    /// Hair parts: 8 px.
    Hair,
    /// Everything else: 10 px.
    Default,
}

impl PartClass {
    /// The grid spacing for this class, in pixels.
    pub fn spacing(self) -> u32 {
        match self {
            PartClass::Face => 6,
            PartClass::Torso | PartClass::Hair => 8,
            PartClass::Default => 10,
        }
    }
}

/// The result of auto-meshing one part image: geometry in
/// part-image coordinates, plus the facts a caller needs to
/// judge it (the spacing actually used after any coarsening,
/// and the opaque bounding box it was laid over).
#[derive(Debug, Clone, PartialEq)]
pub struct AutoMesh {
    /// Vertex positions in part-image pixel coordinates.
    pub vertices: Vec<[f32; 2]>,
    /// Per-vertex UVs, normalized over the full image.
    pub uvs: Vec<[f32; 2]>,
    /// Triangle indices, three per triangle.
    pub indices: Vec<u32>,
    /// The grid spacing used, in pixels (the class spacing,
    /// doubled as many times as the vertex budget required).
    pub spacing: u32,
    /// The opaque bounding box: `[x, y, width, height]` in
    /// pixels.
    pub bbox: [u32; 4],
}

/// Build an alpha-grid mesh for one part image.
///
/// `alpha` is the image's alpha plane, row-major, exactly
/// `width * height` bytes; a pixel counts as opaque when its
/// alpha is greater than zero. Returns `None` when the image
/// is empty, the plane length does not match the dimensions,
/// or no pixel is opaque.
pub fn auto_mesh(alpha: &[u8], width: u32, height: u32, class: PartClass) -> Option<AutoMesh> {
    if width == 0 || height == 0 {
        return None;
    }
    let expected = (width as usize).checked_mul(height as usize)?;
    if alpha.len() != expected {
        return None;
    }
    let at = |x: u32, y: u32| alpha[(y * width + x) as usize];

    // The opaque bounding box.
    let (mut min_x, mut min_y) = (width, height);
    let (mut max_x, mut max_y) = (0u32, 0u32);
    let mut any = false;
    for y in 0..height {
        for x in 0..width {
            if at(x, y) > 0 {
                any = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    if !any {
        return None;
    }
    let bw = max_x - min_x + 1;
    let bh = max_y - min_y + 1;

    // Bounded coarsening: double the spacing until the full
    // grid's vertex count fits the 16-bit index budget.
    let mut spacing = class.spacing().max(1);
    let (mut cols, mut rows) = grid_dims(bw, bh, spacing);
    while ((cols + 1) as usize) * ((rows + 1) as usize) > MAX_AUTO_VERTICES && spacing < MAX_SPACING
    {
        spacing *= 2;
        let dims = grid_dims(bw, bh, spacing);
        cols = dims.0;
        rows = dims.1;
    }

    // Cells containing at least one opaque pixel.
    let mut kept = vec![false; (cols * rows) as usize];
    for cy in 0..rows {
        for cx in 0..cols {
            let x0 = min_x + cx * spacing;
            let x1 = (min_x + (cx + 1) * spacing).min(max_x + 1);
            let y0 = min_y + cy * spacing;
            let y1 = (min_y + (cy + 1) * spacing).min(max_y + 1);
            'cell: for y in y0..y1 {
                for x in x0..x1 {
                    if at(x, y) > 0 {
                        kept[(cy * cols + cx) as usize] = true;
                        break 'cell;
                    }
                }
            }
        }
    }
    // One-cell margin around kept cells.
    let mut cells = kept.clone();
    for cy in 0..rows {
        for cx in 0..cols {
            if !kept[(cy * cols + cx) as usize] {
                continue;
            }
            for dy in -1i64..=1 {
                for dx in -1i64..=1 {
                    let nx = cx as i64 + dx;
                    let ny = cy as i64 + dy;
                    if nx >= 0 && ny >= 0 && nx < cols as i64 && ny < rows as i64 {
                        cells[(ny as u32 * cols + nx as u32) as usize] = true;
                    }
                }
            }
        }
    }

    // Vertices for kept cells' corners, deduplicated through a
    // grid map, assigned in row-major cell order so the output
    // is a deterministic function of the input.
    let grid_w = cols + 1;
    let mut vertex_at = vec![u32::MAX; (grid_w * (rows + 1)) as usize];
    let mut vertices: Vec<[f32; 2]> = Vec::new();
    let mut uvs: Vec<[f32; 2]> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    let corner = |gx: u32,
                  gy: u32,
                  vertex_at: &mut Vec<u32>,
                  vertices: &mut Vec<[f32; 2]>,
                  uvs: &mut Vec<[f32; 2]>|
     -> u32 {
        let slot = (gy * grid_w + gx) as usize;
        if vertex_at[slot] != u32::MAX {
            return vertex_at[slot];
        }
        let px = (min_x + (gx * spacing).min(bw)) as f32;
        let py = (min_y + (gy * spacing).min(bh)) as f32;
        let id = vertices.len() as u32;
        vertices.push([px, py]);
        uvs.push([px / width as f32, py / height as f32]);
        vertex_at[slot] = id;
        id
    };
    for cy in 0..rows {
        for cx in 0..cols {
            if !cells[(cy * cols + cx) as usize] {
                continue;
            }
            let a = corner(cx, cy, &mut vertex_at, &mut vertices, &mut uvs);
            let b = corner(cx + 1, cy, &mut vertex_at, &mut vertices, &mut uvs);
            let c = corner(cx, cy + 1, &mut vertex_at, &mut vertices, &mut uvs);
            let d = corner(cx + 1, cy + 1, &mut vertex_at, &mut vertices, &mut uvs);
            indices.extend_from_slice(&[a, b, c, b, d, c]);
        }
    }

    Some(AutoMesh {
        vertices,
        uvs,
        indices,
        spacing,
        bbox: [min_x, min_y, bw, bh],
    })
}

fn grid_dims(bw: u32, bh: u32, spacing: u32) -> (u32, u32) {
    (bw.div_ceil(spacing).max(1), bh.div_ceil(spacing).max(1))
}

/// A placement: where a part's image space lands in scene
/// space. Applied after deformation, never before.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    /// Uniform scale.
    pub scale: f32,
    /// Rotation in degrees, counter-clockwise in a y-up frame
    /// (with y-down image coordinates this reads clockwise on
    /// screen; the formula is the standard rotation either
    /// way).
    pub rotation_degrees: f32,
    /// Translation in scene units.
    pub translation: [f32; 2],
}

/// Apply a placement to part-image-space positions, returning
/// scene-space positions. The input is not modified.
pub fn place(positions: &[[f32; 2]], placement: Placement) -> Vec<[f32; 2]> {
    let (sin, cos) = placement.rotation_degrees.to_radians().sin_cos();
    positions
        .iter()
        .map(|p| {
            let x = p[0] * placement.scale;
            let y = p[1] * placement.scale;
            [
                x * cos - y * sin + placement.translation[0],
                x * sin + y * cos + placement.translation[1],
            ]
        })
        .collect()
}

/// Remove a placement (the exact inverse of [`place`]), for
/// proofs and tooling that need to get back to image space.
pub fn unplace(positions: &[[f32; 2]], placement: Placement) -> Vec<[f32; 2]> {
    let (sin, cos) = placement.rotation_degrees.to_radians().sin_cos();
    positions
        .iter()
        .map(|p| {
            let x = p[0] - placement.translation[0];
            let y = p[1] - placement.translation[1];
            [
                (x * cos + y * sin) / placement.scale,
                (-x * sin + y * cos) / placement.scale,
            ]
        })
        .collect()
}

/// The sphere-projection head turn, in part-image space.
///
/// Each point is read as a picture on a sphere of `radius`
/// around `centre`: with `u`, `v` the point's normalized
/// offset and `z^2 = 1 - u^2 - v^2` (zero outside the disc),
/// x moves by `radius * sin(angle) * z^2 * u` — features bunch
/// toward the turn while the outline, where `z` is near zero,
/// barely moves. The angle is clamped to ±30 degrees, the
/// documented head-turn range; inside it the map's
/// x-derivative is non-negative everywhere on the disc, so
/// the deformer cannot fold the mesh.
pub fn sphere_turn(positions: &mut [[f32; 2]], centre: [f32; 2], radius: f32, angle_degrees: f32) {
    if radius <= 0.0 {
        return;
    }
    let s = angle_degrees.clamp(-30.0, 30.0).to_radians().sin();
    for p in positions.iter_mut() {
        let u = (p[0] - centre[0]) / radius;
        let v = (p[1] - centre[1]) / radius;
        let z2 = (1.0 - u * u - v * v).max(0.0);
        p[0] += radius * s * z2 * u;
    }
}

/// The ellipse squash (blink / mouth), in part-image space.
///
/// Points are squashed vertically toward the ellipse's centre
/// line. At a point's x, the ellipse's vertical half-extent is
/// `radii[1] * sqrt(1 - dx^2)`; the point's height inside that
/// extent decides the factor: at most `residual` (the fraction
/// of height kept — about 0.10 for eyes, 0.12 for mouths) near
/// the centre line, rising through a smoothstep band to 1
/// (untouched) outside it. The factor depends only on the
/// normalized height at that x and never drops below
/// `residual`, so for `residual > 0` vertical order is
/// preserved exactly and the mesh cannot fold. Points outside
/// the ellipse's horizontal span are untouched.
pub fn ellipse_squash(
    positions: &mut [[f32; 2]],
    centre: [f32; 2],
    radii: [f32; 2],
    residual: f32,
) {
    if radii[0] <= 0.0 || radii[1] <= 0.0 {
        return;
    }
    let residual = residual.clamp(0.0, 1.0);
    for p in positions.iter_mut() {
        let dx = (p[0] - centre[0]) / radii[0];
        if dx.abs() >= 1.0 {
            continue;
        }
        let ry = radii[1] * (1.0 - dx * dx).sqrt();
        if ry <= 0.0 {
            continue;
        }
        let t = (p[1] - centre[1]) / ry;
        let band = ((t.abs() - 0.8) / 0.6).clamp(0.0, 1.0);
        let k = residual + (1.0 - residual) * smoothstep(band);
        p[1] = centre[1] + (p[1] - centre[1]) * k;
    }
}

fn smoothstep(x: f32) -> f32 {
    x * x * (3.0 - 2.0 * x)
}

impl Mesh {
    /// Default-fill entry point: build this mesh's geometry
    /// from a part image's alpha plane by alpha-grid
    /// auto-meshing (see [`auto_mesh`]), for a part that
    /// arrives without an authored mesh. All non-geometry
    /// fields take their rest values (opacity 1, normal
    /// blending, no deformer, no keyforms); the caller owns
    /// identity and placement in the model. Returns `None`
    /// exactly when [`auto_mesh`] does.
    pub fn auto(
        id: impl Into<String>,
        part: impl Into<String>,
        texture: impl Into<String>,
        alpha: &[u8],
        width: u32,
        height: u32,
        class: PartClass,
    ) -> Option<Mesh> {
        let built = auto_mesh(alpha, width, height, class)?;
        Some(Mesh {
            id: id.into(),
            part: part.into(),
            texture: texture.into(),
            deformer: None,
            vertices: built.vertices,
            uvs: built.uvs,
            indices: built.indices,
            opacity: 1.0,
            blend_mode: BlendMode::Normal,
            draw_order: 0,
            rendered: true,
            clipping_mask_ids: Vec::new(),
            keyforms: None,
        })
    }
}
