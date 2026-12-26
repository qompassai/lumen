//! lumen-lookview — diagnostic look-switching viewport with synchronized
//! side-by-side comparison (clean-room, gap commission item 06 / T10).
//!
//! One software-rendered viewport over a mesh asset. The look can be
//! switched between diagnostic modes (PBR, cel, clay, UV-checker,
//! normal-map), an animation clip can be scrubbed at any speed factor
//! (slow motion included), and 2–4 candidate meshes can be rendered
//! side-by-side at the same clip, the same time, and the same look so a
//! comparison is a comparison of the assets, not of the setup.
//!
//! Dual surface, per estate doctrine:
//! - code: this library — every operation is a pure function of its
//!   inputs and is deterministic byte-for-byte;
//! - hand: the `lumen-lookview` binary (see `src/main.rs`) drives the
//!   same functions from a terminal.
//!
//! Bounds (Tiger Style): every public entry point validates its inputs
//! and returns a named [`LookError`]; nothing panics on bad data.

use std::fmt;

/// Hard limits, named once and enforced everywhere.
pub const MIN_SIZE: u32 = 16;
pub const MAX_SIZE: u32 = 1024;
pub const MAX_CANDIDATES: usize = 4;
pub const MIN_CANDIDATES: usize = 2;
pub const MIN_SPEED: f32 = 0.05;
pub const MAX_SPEED: f32 = 2.0;
pub const MAX_VERTICES: usize = 1_000_000;
pub const MAX_FRAMES: usize = 10_000;

/// A triangle mesh: positions, per-vertex normals and UVs, indices.
#[derive(Debug, Clone, PartialEq)]
pub struct Mesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
}

/// An animation clip: full position sets, one per frame, at `fps`.
#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    pub name: String,
    pub fps: f32,
    pub frames: Vec<Vec<[f32; 3]>>,
}

/// The diagnostic looks. `NormalMap` shows interpolated vertex normals
/// as RGB; `UvChecker` shows a checkerboard in UV space.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Pbr,
    Cel,
    Clay,
    UvChecker,
    NormalMap,
}

impl Look {
    pub fn name(self) -> &'static str {
        match self {
            Look::Pbr => "pbr",
            Look::Cel => "cel",
            Look::Clay => "clay",
            Look::UvChecker => "uv-checker",
            Look::NormalMap => "normal-map",
        }
    }

    pub fn all() -> [Look; 5] {
        [
            Look::Pbr,
            Look::Cel,
            Look::Clay,
            Look::UvChecker,
            Look::NormalMap,
        ]
    }

    pub fn parse(s: &str) -> Result<Look, LookError> {
        match s {
            "pbr" => Ok(Look::Pbr),
            "cel" => Ok(Look::Cel),
            "clay" => Ok(Look::Clay),
            "uv-checker" | "uvchecker" | "uv" => Ok(Look::UvChecker),
            "normal-map" | "normalmap" | "normals" => Ok(Look::NormalMap),
            _ => Err(LookError::UnknownLook(s.to_string())),
        }
    }
}

/// Render options for one cell.
#[derive(Debug, Clone, Copy)]
pub struct RenderOpts {
    pub width: u32,
    pub height: u32,
    pub look: Look,
    /// Depth-edge outline pass over the finished cell.
    pub outline: bool,
}

impl Default for RenderOpts {
    fn default() -> Self {
        RenderOpts {
            width: 256,
            height: 256,
            look: Look::Pbr,
            outline: false,
        }
    }
}

/// A rendered RGB image, row-major, 3 bytes per pixel.
#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

impl Image {
    /// Encode as a 24-bit BMP (the estate's fixture-frame format).
    pub fn to_bmp(&self) -> Vec<u8> {
        let w = self.width as usize;
        let h = self.height as usize;
        let row = (w * 3 + 3) & !3;
        let data_len = row * h;
        let mut out = Vec::with_capacity(54 + data_len);
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&((54 + data_len) as u32).to_le_bytes());
        out.extend_from_slice(&[0, 0, 0, 0]);
        out.extend_from_slice(&54u32.to_le_bytes());
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&(self.width as i32).to_le_bytes());
        out.extend_from_slice(&(self.height as i32).to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&24u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(data_len as u32).to_le_bytes());
        out.extend_from_slice(&[0; 16]);
        for y in (0..h).rev() {
            for x in 0..w {
                let i = (y * w + x) * 3;
                out.push(self.rgb[i + 2]);
                out.push(self.rgb[i + 1]);
                out.push(self.rgb[i]);
            }
            out.resize(out.len() + (row - w * 3), 0);
        }
        out
    }

    /// Count of non-background pixels (background is the clear colour).
    pub fn covered_pixels(&self) -> usize {
        self.rgb
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|&p| p != &CLEAR)
            .count()
    }
}

const CLEAR: [u8; 3] = [24, 24, 28];
const ALBEDO: [f32; 3] = [0.78, 0.56, 0.42];
const LIGHT: [f32; 3] = [-0.45, 0.75, 0.62];

#[derive(Debug, Clone, PartialEq)]
pub enum LookError {
    EmptyMesh,
    MeshTooLarge(usize),
    AttributeCountMismatch(&'static str),
    IndexOutOfRange(u32),
    NonFiniteVertex(usize),
    EmptyClip,
    ClipTooLarge(usize),
    ClipVertexMismatch {
        frame: usize,
        want: usize,
        got: usize,
    },
    BadFps(f32),
    BadTime(f32),
    BadSpeed(f32),
    BadSize(u32),
    CandidateCount(usize),
    UnknownLook(String),
    UnknownFixture(String),
}

impl fmt::Display for LookError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LookError::EmptyMesh => write!(f, "mesh has no vertices"),
            LookError::MeshTooLarge(n) => {
                write!(f, "mesh vertex count {n} over limit {MAX_VERTICES}")
            }
            LookError::AttributeCountMismatch(what) => {
                write!(f, "mesh attribute count mismatch: {what}")
            }
            LookError::IndexOutOfRange(i) => write!(f, "mesh index {i} out of range"),
            LookError::NonFiniteVertex(i) => write!(f, "mesh vertex {i} is not finite"),
            LookError::EmptyClip => write!(f, "clip has no frames"),
            LookError::ClipTooLarge(n) => write!(f, "clip frame count {n} over limit {MAX_FRAMES}"),
            LookError::ClipVertexMismatch { frame, want, got } => {
                write!(f, "clip frame {frame} has {got} vertices, mesh has {want}")
            }
            LookError::BadFps(v) => write!(f, "clip fps {v} not in (0, 240]"),
            LookError::BadTime(v) => write!(f, "time {v} is negative or not finite"),
            LookError::BadSpeed(v) => {
                write!(f, "speed {v} not in [{MIN_SPEED}, {MAX_SPEED}]")
            }
            LookError::BadSize(v) => write!(f, "size {v} not in [{MIN_SIZE}, {MAX_SIZE}]"),
            LookError::CandidateCount(n) => {
                write!(
                    f,
                    "candidate count {n} not in [{MIN_CANDIDATES}, {MAX_CANDIDATES}]"
                )
            }
            LookError::UnknownLook(s) => write!(f, "unknown look '{s}'"),
            LookError::UnknownFixture(s) => write!(f, "unknown fixture '{s}'"),
        }
    }
}

impl std::error::Error for LookError {}

fn finite3(v: [f32; 3]) -> bool {
    v.iter().all(|c| c.is_finite())
}

impl Mesh {
    pub fn validate(&self) -> Result<(), LookError> {
        if self.positions.is_empty() {
            return Err(LookError::EmptyMesh);
        }
        if self.positions.len() > MAX_VERTICES {
            return Err(LookError::MeshTooLarge(self.positions.len()));
        }
        if self.normals.len() != self.positions.len() {
            return Err(LookError::AttributeCountMismatch("normals"));
        }
        if self.uvs.len() != self.positions.len() {
            return Err(LookError::AttributeCountMismatch("uvs"));
        }
        if !self.indices.len().is_multiple_of(3) {
            return Err(LookError::AttributeCountMismatch(
                "indices not a multiple of 3",
            ));
        }
        for (i, p) in self.positions.iter().enumerate() {
            if !finite3(*p) {
                return Err(LookError::NonFiniteVertex(i));
            }
        }
        let n = self.positions.len() as u32;
        for &i in &self.indices {
            if i >= n {
                return Err(LookError::IndexOutOfRange(i));
            }
        }
        Ok(())
    }
}

impl Clip {
    pub fn validate(&self, vertex_count: usize) -> Result<(), LookError> {
        if self.frames.is_empty() {
            return Err(LookError::EmptyClip);
        }
        if self.frames.len() > MAX_FRAMES {
            return Err(LookError::ClipTooLarge(self.frames.len()));
        }
        if !(self.fps > 0.0 && self.fps <= 240.0) {
            return Err(LookError::BadFps(self.fps));
        }
        for (fi, frame) in self.frames.iter().enumerate() {
            if frame.len() != vertex_count {
                return Err(LookError::ClipVertexMismatch {
                    frame: fi,
                    want: vertex_count,
                    got: frame.len(),
                });
            }
            for p in frame {
                if !finite3(*p) {
                    return Err(LookError::NonFiniteVertex(fi));
                }
            }
        }
        Ok(())
    }
}

/// Scrub `clip` to `time_s` seconds at `speed`× and return the
/// interpolated vertex positions. Playback loops. Speed scales time,
/// so slow motion is exact: `pose_at(t, 0.5) == pose_at(t * 0.5, 1.0)`.
pub fn pose_at(
    mesh: &Mesh,
    clip: &Clip,
    time_s: f32,
    speed: f32,
) -> Result<Vec<[f32; 3]>, LookError> {
    mesh.validate()?;
    clip.validate(mesh.positions.len())?;
    if !time_s.is_finite() || time_s < 0.0 {
        return Err(LookError::BadTime(time_s));
    }
    if !(MIN_SPEED..=MAX_SPEED).contains(&speed) {
        return Err(LookError::BadSpeed(speed));
    }
    let n = clip.frames.len() as f32;
    let pos = (time_s * speed * clip.fps).rem_euclid(n * 1.0);
    let pos = if pos >= n { 0.0 } else { pos };
    let i0 = pos.floor() as usize % clip.frames.len();
    let i1 = (i0 + 1) % clip.frames.len();
    let frac = pos - pos.floor();
    let a = &clip.frames[i0];
    let b = &clip.frames[i1];
    Ok(a.iter()
        .zip(b.iter())
        .map(|(p, q)| {
            [
                p[0] + (q[0] - p[0]) * frac,
                p[1] + (q[1] - p[1]) * frac,
                p[2] + (q[2] - p[2]) * frac,
            ]
        })
        .collect())
}

fn norm3(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l <= f32::EPSILON {
        [0.0, 0.0, 1.0]
    } else {
        [v[0] / l, v[1] / l, v[2] / l]
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn shade(look: Look, n: [f32; 3], uv: [f32; 2]) -> [u8; 3] {
    let light = norm3(LIGHT);
    let lam = dot(n, light).clamp(0.0, 1.0);
    let to_u8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    match look {
        Look::NormalMap => [
            to_u8(n[0] * 0.5 + 0.5),
            to_u8(n[1] * 0.5 + 0.5),
            to_u8(n[2] * 0.5 + 0.5),
        ],
        Look::UvChecker => {
            let cu = (uv[0] * 8.0).floor() as i32;
            let cv = (uv[1] * 8.0).floor() as i32;
            let on = (cu + cv).rem_euclid(2) == 0;
            let base = if on {
                [0.92, 0.92, 0.95]
            } else {
                [0.15, 0.15, 0.55]
            };
            let s = 0.35 + 0.65 * lam;
            [to_u8(base[0] * s), to_u8(base[1] * s), to_u8(base[2] * s)]
        }
        Look::Clay => {
            let g = 0.25 + 0.75 * lam;
            [to_u8(g * 0.62), to_u8(g * 0.62), to_u8(g * 0.64)]
        }
        Look::Cel => {
            let band = (lam * 4.0).floor() / 3.0;
            let s = 0.30 + 0.70 * band.clamp(0.0, 1.0);
            [
                to_u8(ALBEDO[0] * s),
                to_u8(ALBEDO[1] * s),
                to_u8(ALBEDO[2] * s),
            ]
        }
        Look::Pbr => {
            // Lambert + Blinn-Phong specular from a fixed view direction.
            let view = [0.0f32, 0.0, 1.0];
            let half = norm3([light[0] + view[0], light[1] + view[1], light[2] + view[2]]);
            let spec = dot(n, half).clamp(0.0, 1.0).powf(32.0) * 0.35;
            let s = 0.18 + 0.82 * lam;
            [
                to_u8(ALBEDO[0] * s + spec),
                to_u8(ALBEDO[1] * s + spec),
                to_u8(ALBEDO[2] * s + spec),
            ]
        }
    }
}

/// Render `mesh` with vertex positions `positions` (same count as the
/// mesh) in the look and size given. Orthographic front view, fitted to
/// the posed bounds; z-buffered; deterministic.
pub fn render(mesh: &Mesh, positions: &[[f32; 3]], opts: &RenderOpts) -> Result<Image, LookError> {
    mesh.validate()?;
    if positions.len() != mesh.positions.len() {
        return Err(LookError::AttributeCountMismatch("pose vertex count"));
    }
    if !(MIN_SIZE..=MAX_SIZE).contains(&opts.width) || !(MIN_SIZE..=MAX_SIZE).contains(&opts.height)
    {
        return Err(LookError::BadSize(opts.width.max(opts.height)));
    }
    let (w, h) = (opts.width as usize, opts.height as usize);
    let mut rgb = vec![0u8; w * h * 3];
    for px in rgb.as_chunks_mut::<3>().0 {
        px.copy_from_slice(&CLEAR);
    }
    let mut zbuf = vec![f32::NEG_INFINITY; w * h];

    let (mut lo, mut hi) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
    for p in positions {
        lo[0] = lo[0].min(p[0]);
        lo[1] = lo[1].min(p[1]);
        hi[0] = hi[0].max(p[0]);
        hi[1] = hi[1].max(p[1]);
    }
    let span = ((hi[0] - lo[0]).max(hi[1] - lo[1])).max(1e-6);
    let scale = (w.min(h) as f32 * 0.9) / span;
    let cx = (lo[0] + hi[0]) * 0.5;
    let cy = (lo[1] + hi[1]) * 0.5;
    let project = |p: [f32; 3]| -> [f32; 3] {
        [
            (p[0] - cx) * scale + w as f32 * 0.5,
            h as f32 * 0.5 - (p[1] - cy) * scale,
            p[2],
        ]
    };

    for tri in mesh.indices.as_chunks::<3>().0 {
        let (ia, ib, ic) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        let a = project(positions[ia]);
        let b = project(positions[ib]);
        let c = project(positions[ic]);
        let denom = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
        if denom.abs() < 1e-9 {
            continue;
        }
        let face_n = {
            let u = [
                positions[ib][0] - positions[ia][0],
                positions[ib][1] - positions[ia][1],
                positions[ib][2] - positions[ia][2],
            ];
            let v = [
                positions[ic][0] - positions[ia][0],
                positions[ic][1] - positions[ia][1],
                positions[ic][2] - positions[ia][2],
            ];
            norm3([
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ])
        };
        if face_n[2] <= 0.0 && opts.look != Look::NormalMap {
            // Back face for lit looks; the normal look shows all faces.
            if face_n[2] <= -1e-6 {
                continue;
            }
        }
        let minx = a[0].min(b[0]).min(c[0]).floor().max(0.0) as usize;
        let maxx = a[0].max(b[0]).max(c[0]).ceil().min(w as f32 - 1.0) as usize;
        let miny = a[1].min(b[1]).min(c[1]).floor().max(0.0) as usize;
        let maxy = a[1].max(b[1]).max(c[1]).ceil().min(h as f32 - 1.0) as usize;
        if maxx < minx || maxy < miny {
            continue;
        }
        for y in miny..=maxy {
            for x in minx..=maxx {
                let px = x as f32 + 0.5;
                let py = y as f32 + 0.5;
                let w0 = ((b[1] - c[1]) * (px - c[0]) + (c[0] - b[0]) * (py - c[1])) / denom;
                let w1 = ((c[1] - a[1]) * (px - c[0]) + (a[0] - c[0]) * (py - c[1])) / denom;
                let w2 = 1.0 - w0 - w1;
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                let z = w0 * a[2] + w1 * b[2] + w2 * c[2];
                let idx = y * w + x;
                if z <= zbuf[idx] {
                    continue;
                }
                zbuf[idx] = z;
                let n = norm3([
                    w0 * mesh.normals[ia][0] + w1 * mesh.normals[ib][0] + w2 * mesh.normals[ic][0],
                    w0 * mesh.normals[ia][1] + w1 * mesh.normals[ib][1] + w2 * mesh.normals[ic][1],
                    w0 * mesh.normals[ia][2] + w1 * mesh.normals[ib][2] + w2 * mesh.normals[ic][2],
                ]);
                let uv = [
                    w0 * mesh.uvs[ia][0] + w1 * mesh.uvs[ib][0] + w2 * mesh.uvs[ic][0],
                    w0 * mesh.uvs[ia][1] + w1 * mesh.uvs[ib][1] + w2 * mesh.uvs[ic][1],
                ];
                let col = shade(opts.look, n, uv);
                rgb[idx * 3] = col[0];
                rgb[idx * 3 + 1] = col[1];
                rgb[idx * 3 + 2] = col[2];
            }
        }
    }

    if opts.outline {
        let mut edge = vec![false; w * h];
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                if zbuf[i] == f32::NEG_INFINITY {
                    continue;
                }
                let mut is_edge = x + 1 >= w || y + 1 >= h;
                if !is_edge {
                    is_edge = (zbuf[i] - zbuf[i + 1]).abs() > 0.05
                        || (zbuf[i] - zbuf[i + w]).abs() > 0.05;
                }
                edge[i] = is_edge;
            }
        }
        for (i, &e) in edge.iter().enumerate() {
            if e {
                rgb[i * 3] = 8;
                rgb[i * 3 + 1] = 8;
                rgb[i * 3 + 2] = 10;
            }
        }
    }

    Ok(Image {
        width: opts.width,
        height: opts.height,
        rgb,
    })
}

/// Render one candidate at a clip time (or at rest when it has no clip).
pub fn render_at(
    mesh: &Mesh,
    clip: Option<&Clip>,
    time_s: f32,
    speed: f32,
    opts: &RenderOpts,
) -> Result<Image, LookError> {
    match clip {
        Some(c) => {
            let pose = pose_at(mesh, c, time_s, speed)?;
            render(mesh, &pose, opts)
        }
        None => render(mesh, &mesh.positions, opts),
    }
}

/// One candidate in a synchronized comparison.
pub struct Candidate<'a> {
    pub mesh: &'a Mesh,
    pub clip: Option<&'a Clip>,
}

/// Render 2–4 candidates side-by-side at the same clip time, speed and
/// look. Synchronization is by construction: one `time_s`, one `speed`,
/// one `opts.look` for every cell. Layout: one row up to 3 candidates,
/// 2×2 for four.
pub fn compare(
    candidates: &[Candidate<'_>],
    time_s: f32,
    speed: f32,
    opts: &RenderOpts,
) -> Result<Image, LookError> {
    if !(MIN_CANDIDATES..=MAX_CANDIDATES).contains(&candidates.len()) {
        return Err(LookError::CandidateCount(candidates.len()));
    }
    let cells: Vec<Image> = candidates
        .iter()
        .map(|c| render_at(c.mesh, c.clip, time_s, speed, opts))
        .collect::<Result<_, _>>()?;
    let (cw, ch) = (opts.width as usize, opts.height as usize);
    let (cols, rows) = if candidates.len() == 4 {
        (2usize, 2usize)
    } else {
        (candidates.len(), 1usize)
    };
    let (gw, gh) = (cw * cols, ch * rows);
    let mut rgb = vec![0u8; gw * gh * 3];
    for px in rgb.as_chunks_mut::<3>().0 {
        px.copy_from_slice(&CLEAR);
    }
    for (i, cell) in cells.iter().enumerate() {
        let (ox, oy) = ((i % cols) * cw, (i / cols) * ch);
        for y in 0..ch {
            for x in 0..cw {
                let s = (y * cw + x) * 3;
                let d = ((oy + y) * gw + (ox + x)) * 3;
                rgb[d] = cell.rgb[s];
                rgb[d + 1] = cell.rgb[s + 1];
                rgb[d + 2] = cell.rgb[s + 2];
            }
        }
    }
    Ok(Image {
        width: gw as u32,
        height: gh as u32,
        rgb,
    })
}

/// Built-in fixture candidates (`a`, `b`, `c`, `d`): procedural UV
/// spheres with a looping wave clip, differing in proportions so a
/// comparison shows real differences. Deterministic; no assets needed.
pub fn fixture(name: &str) -> Result<(Mesh, Clip), LookError> {
    let (rx, ry, phase) = match name {
        "a" => (1.0f32, 1.25f32, 0.0f32),
        "b" => (1.2, 1.0, 1.3),
        "c" => (0.85, 1.45, 2.6),
        "d" => (1.35, 0.9, 4.1),
        _ => return Err(LookError::UnknownFixture(name.to_string())),
    };
    let (sectors, rings) = (24usize, 16usize);
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    for r in 0..=rings {
        let v = r as f32 / rings as f32;
        let theta = v * std::f32::consts::PI;
        for s in 0..=sectors {
            let u = s as f32 / sectors as f32;
            let phi = u * std::f32::consts::TAU;
            let n = [
                theta.sin() * phi.cos(),
                theta.cos(),
                theta.sin() * phi.sin(),
            ];
            normals.push(n);
            positions.push([n[0] * rx, n[1] * ry, n[2] * rx]);
            uvs.push([u, v]);
        }
    }
    let stride = sectors + 1;
    let mut indices = Vec::new();
    for r in 0..rings {
        for s in 0..sectors {
            let (i0, i1) = (r * stride + s, r * stride + s + 1);
            let (i2, i3) = (i0 + stride, i1 + stride);
            indices.extend_from_slice(&[
                i0 as u32, i2 as u32, i1 as u32, i1 as u32, i2 as u32, i3 as u32,
            ]);
        }
    }
    let mesh = Mesh {
        positions,
        normals,
        uvs,
        indices,
    };
    let frames: Vec<Vec<[f32; 3]>> = (0..8)
        .map(|f| {
            let t = f as f32 / 8.0 * std::f32::consts::TAU + phase;
            mesh.positions
                .iter()
                .zip(mesh.normals.iter())
                .map(|(p, n)| {
                    let d = 0.06 * (t + p[1] * 2.2).sin();
                    [p[0] + n[0] * d, p[1] + n[1] * d, p[2] + n[2] * d]
                })
                .collect()
        })
        .collect();
    let clip = Clip {
        name: format!("fixture-{name}-wave"),
        fps: 8.0,
        frames,
    };
    Ok((mesh, clip))
}
