//! genstudio — the estate generation pipeline: one image in, one
//! textured GLB out, through lumen's own stages only.
//!
//! This is the clean-room rebuild of the 3DGenStudio generation
//! pipeline (census of record: hatch
//! `~/workspace/3dgenstudio-census-20261226/CENSUS.md`), with lumen
//! standing in the slot ComfyUI occupies in the original. The stage
//! order and the exposed parameters are the original's; every stage
//! is lumen's own code, and no stage names ComfyUI or any hosted
//! API:
//!
//! 1. **generate** — lumen's TRELLIS.2 stage driver
//!    (`tools/trellis2-native/trellis2_runner.py`, record
//!    `lumen-trellis2/1`): matte, conditioning, sparse structure,
//!    shape cascade, and shape decode against the estate-held
//!    upstream library and weights, writing a raw position-only
//!    GLB.
//! 2. **budget** — [`crate::lod::decimate_part`]: QEM edge-collapse
//!    simplification of every part, landing the document at or
//!    under the caller's target face count (the original's
//!    `target_face_num`). Generation-density parts are
//!    grid-clustered first ([`cluster_to_band`]): a direct QEM
//!    pass over a raw generated mesh costs hours; the cluster
//!    pass is linear.
//! 3. **texture** — this module: a six-chart box unwrap and a
//!    projection bake of the conditioning image (the original's
//!    unwrap-and-rasterise stage), at the caller's texture size,
//!    with coverage counted texel by texel.
//!
//! The run emits a `lumen-genstudio/1` report: the input hash, the
//! seeds, the runner record, per-stage counts, texture coverage,
//! and the output hash.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

use crate::base::{BaseMesh, MeshPart, Vertex};
use crate::{FactoryError, gltf, lod, sha256_hex};

/// Version tag of the pipeline report document.
pub const REPORT_VERSION: &str = "lumen-genstudio/1";

/// One pipeline run's inputs. The four exposed parameters of the
/// original workflow — source image, seed, texture size, target
/// face number — plus the generation seed split the runner takes
/// (structure / shape).
pub struct GenstudioParams {
    /// Path to lumen's TRELLIS.2 stage driver script.
    pub runner_script: PathBuf,
    /// Python interpreter for the runner.
    pub python: PathBuf,
    /// Input image path (PNG/JPEG).
    pub image_path: PathBuf,
    /// Output GLB path.
    pub out_path: PathBuf,
    /// Scratch directory for the runner's raw GLB + record.
    pub work_dir: PathBuf,
    /// Seed for the sparse-structure stage.
    pub seed_structure: i64,
    /// Seed for the shape stages.
    pub seed_shape: i64,
    /// Face budget for the budget stage; 0 keeps generated density.
    pub target_faces: usize,
    /// Texture atlas edge length in texels.
    pub texture_size: usize,
    /// Pass `--allow-any-device` to the runner (default refuses
    /// any CUDA device but the A6000).
    pub allow_any_device: bool,
}

/// Texture-stage coverage counts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Coverage {
    /// Texels painted by direct projection.
    pub baked: usize,
    /// Texels painted by gutter dilation.
    pub dilated: usize,
    /// Texels painted with the mean baked colour (no projection
    /// and no baked neighbour).
    pub mean_filled: usize,
}

fn err(message: impl Into<String>) -> FactoryError {
    FactoryError::MeshInvalid(message.into())
}

/// Read a little-endian accessor out of a GLB binary chunk.
fn accessor_f32_vec3(
    json: &Value,
    bin: &[u8],
    accessor_index: usize,
) -> Result<Vec<[f32; 3]>, FactoryError> {
    let accessor = &json["accessors"][accessor_index];
    if accessor["componentType"].as_u64() != Some(5126) || accessor["type"].as_str() != Some("VEC3")
    {
        return Err(err("accessor is not f32 VEC3"));
    }
    let count = accessor["count"].as_u64().unwrap_or(0) as usize;
    let view_index = accessor["bufferView"].as_u64().unwrap_or(0) as usize;
    let view = &json["bufferViews"][view_index];
    let offset = view["byteOffset"].as_u64().unwrap_or(0) as usize
        + accessor["byteOffset"].as_u64().unwrap_or(0) as usize;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let base = offset + i * 12;
        let bytes: [u8; 12] = bin
            .get(base..base + 12)
            .ok_or_else(|| err("POSITION accessor overruns the binary chunk"))?
            .try_into()
            .expect("12-byte window");
        out.push([
            f32::from_le_bytes(bytes[0..4].try_into().expect("4")),
            f32::from_le_bytes(bytes[4..8].try_into().expect("4")),
            f32::from_le_bytes(bytes[8..12].try_into().expect("4")),
        ]);
    }
    Ok(out)
}

/// Read an index accessor (u8/u16/u32) out of a GLB binary chunk.
fn accessor_indices(
    json: &Value,
    bin: &[u8],
    accessor_index: usize,
) -> Result<Vec<u32>, FactoryError> {
    let accessor = &json["accessors"][accessor_index];
    let count = accessor["count"].as_u64().unwrap_or(0) as usize;
    let view_index = accessor["bufferView"].as_u64().unwrap_or(0) as usize;
    let view = &json["bufferViews"][view_index];
    let offset = view["byteOffset"].as_u64().unwrap_or(0) as usize
        + accessor["byteOffset"].as_u64().unwrap_or(0) as usize;
    let mut out = Vec::with_capacity(count);
    match accessor["componentType"].as_u64() {
        Some(5125) => {
            for i in 0..count {
                let base = offset + i * 4;
                let bytes: [u8; 4] = bin
                    .get(base..base + 4)
                    .ok_or_else(|| err("index accessor overruns the binary chunk"))?
                    .try_into()
                    .expect("4-byte window");
                out.push(u32::from_le_bytes(bytes));
            }
        }
        Some(5123) => {
            for i in 0..count {
                let base = offset + i * 2;
                let bytes: [u8; 2] = bin
                    .get(base..base + 2)
                    .ok_or_else(|| err("index accessor overruns the binary chunk"))?
                    .try_into()
                    .expect("2-byte window");
                out.push(u32::from(u16::from_le_bytes(bytes)));
            }
        }
        Some(5121) => {
            for i in 0..count {
                out.push(u32::from(*bin.get(offset + i).ok_or_else(|| {
                    err("index accessor overruns the binary chunk")
                })?));
            }
        }
        other => return Err(err(format!("unsupported index componentType {other:?}"))),
    }
    Ok(out)
}

/// Decode a position-only GLB (the runner's output class) into
/// mesh parts with smooth normals.
pub fn read_parts(bytes: &[u8]) -> Result<Vec<MeshPart>, FactoryError> {
    let parsed = gltf::parse_glb_parts(bytes)?;
    let json = &parsed.json;
    let bin = &parsed.bin;
    let mut parts = Vec::new();
    let meshes = json["meshes"]
        .as_array()
        .ok_or_else(|| err("GLB has no meshes array"))?;
    for (mesh_index, mesh) in meshes.iter().enumerate() {
        let mesh_name = mesh["name"]
            .as_str()
            .map_or_else(|| format!("mesh{mesh_index}"), ToString::to_string);
        let primitives = mesh["primitives"]
            .as_array()
            .ok_or_else(|| err("mesh has no primitives array"))?;
        for (prim_index, prim) in primitives.iter().enumerate() {
            let pos_index = prim["attributes"]["POSITION"]
                .as_u64()
                .ok_or_else(|| err("primitive has no POSITION attribute"))?
                as usize;
            let positions = accessor_f32_vec3(json, bin, pos_index)?;
            let idx_index = prim["indices"]
                .as_u64()
                .ok_or_else(|| err("primitive has no index accessor"))?
                as usize;
            let indices = accessor_indices(json, bin, idx_index)?;
            let mut vertices: Vec<Vertex> = positions
                .iter()
                .map(|&position| Vertex {
                    joints: [0; 4],
                    normal: [0.0, 0.0, 1.0],
                    position,
                    uv: [0.0, 0.0],
                    weights: [0.0; 4],
                })
                .collect();
            let normals = smooth_normals(&positions, &indices);
            for (vertex, n) in vertices.iter_mut().zip(normals.iter()) {
                vertex.normal = *n;
            }
            parts.push(MeshPart {
                indices,
                name: if primitives.len() > 1 {
                    format!("{mesh_name}#{prim_index}")
                } else {
                    mesh_name.clone()
                },
                vertices,
            });
        }
    }
    if parts.is_empty() {
        return Err(err("GLB contains no primitives"));
    }
    Ok(parts)
}

/// Axis bounds of a vertex set: (min, max) per component.
fn bounds(positions: &[[f32; 3]]) -> ([f32; 3], [f32; 3]) {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for p in positions {
        for axis in 0..3 {
            min[axis] = min[axis].min(p[axis]);
            max[axis] = max[axis].max(p[axis]);
        }
    }
    (min, max)
}

/// Smooth vertex normals from face cross products.
fn smooth_normals(positions: &[[f32; 3]], indices: &[u32]) -> Vec<[f32; 3]> {
    let mut normals = vec![[0.0f32; 3]; positions.len()];
    for tri in indices.as_chunks::<3>().0 {
        let (a, b, c) = (
            positions[tri[0] as usize],
            positions[tri[1] as usize],
            positions[tri[2] as usize],
        );
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let n = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        for &index in tri {
            let slot = &mut normals[index as usize];
            slot[0] += n[0];
            slot[1] += n[1];
            slot[2] += n[2];
        }
    }
    for n in normals.iter_mut() {
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len > 0.0 {
            *n = [n[0] / len, n[1] / len, n[2] / len];
        } else {
            *n = [0.0, 0.0, 1.0];
        }
    }
    normals
}

/// Grid-cluster one part's vertices onto cells of `cell` edge
/// length: every vertex moves to the mean of its cell's members,
/// faces whose corners collapse into fewer than three distinct
/// vertices are dropped, and smooth normals are recomputed.
pub fn cluster_part(part: &MeshPart, cell: f32) -> MeshPart {
    use std::collections::BTreeMap;
    let mut cells: BTreeMap<(i64, i64, i64), usize> = BTreeMap::new();
    let mut sums: Vec<[f64; 3]> = Vec::new();
    let mut counts: Vec<u64> = Vec::new();
    let mut remap: Vec<u32> = Vec::with_capacity(part.vertices.len());
    for vertex in &part.vertices {
        let position = vertex.position;
        let key = (
            (position[0] / cell).floor() as i64,
            (position[1] / cell).floor() as i64,
            (position[2] / cell).floor() as i64,
        );
        let slot = *cells.entry(key).or_insert_with(|| {
            sums.push([0.0; 3]);
            counts.push(0);
            sums.len() - 1
        });
        for axis in 0..3 {
            sums[slot][axis] += f64::from(position[axis]);
        }
        counts[slot] += 1;
        remap.push(slot as u32);
    }
    let positions: Vec<[f32; 3]> = sums
        .iter()
        .zip(&counts)
        .map(|(sum, &count)| {
            [
                (sum[0] / count as f64) as f32,
                (sum[1] / count as f64) as f32,
                (sum[2] / count as f64) as f32,
            ]
        })
        .collect();
    let mut indices: Vec<u32> = Vec::with_capacity(part.indices.len());
    for tri in part.indices.as_chunks::<3>().0 {
        let mapped = [
            remap[tri[0] as usize],
            remap[tri[1] as usize],
            remap[tri[2] as usize],
        ];
        if mapped[0] != mapped[1] && mapped[1] != mapped[2] && mapped[0] != mapped[2] {
            indices.extend_from_slice(&mapped);
        }
    }
    let normals = smooth_normals(&positions, &indices);
    let vertices: Vec<Vertex> = positions
        .into_iter()
        .zip(&normals)
        .map(|(position, &normal)| Vertex {
            joints: [0; 4],
            normal,
            position,
            uv: [0.0, 0.0],
            weights: [0.0; 4],
        })
        .collect();
    MeshPart {
        indices,
        name: part.name.clone(),
        vertices,
    }
}

/// Cluster a part toward the band [target, 6x target] faces.
/// The cell estimate comes from the part's mean edge length
/// (face density scales with (edge/cell)^2 per patch); misses
/// re-cluster from the original part with an adjusted cell, at
/// most four passes, keeping the closest result.
pub fn cluster_to_band(part: &MeshPart, target: usize) -> MeshPart {
    let faces = part.indices.len() / 3;
    if target == 0 || faces <= target {
        return part.clone();
    }
    let mut edge_sum = 0.0f64;
    let mut edge_count = 0u64;
    for tri in part.indices.as_chunks::<3>().0.iter().take(50_000) {
        for (a, b) in [(0usize, 1usize), (1, 2), (2, 0)] {
            let pa = part.vertices[tri[a] as usize].position;
            let pb = part.vertices[tri[b] as usize].position;
            edge_sum += f64::from(
                ((pa[0] - pb[0]).powi(2) + (pa[1] - pb[1]).powi(2) + (pa[2] - pb[2]).powi(2))
                    .sqrt(),
            );
            edge_count += 1;
        }
    }
    if edge_count == 0 {
        return part.clone();
    }
    let mean_edge = (edge_sum / edge_count as f64) as f32;
    let mut cell = mean_edge * (faces as f32 / (3.0 * target as f32)).sqrt();
    let mut best: Option<(MeshPart, usize)> = None;
    for _ in 0..4 {
        if cell <= 0.0 {
            break;
        }
        let clustered = cluster_part(part, cell);
        let clustered_faces = clustered.indices.len() / 3;
        let score = |f: usize| {
            if f >= target {
                (f - target) as i64
            } else {
                4 * (target - f) as i64
            }
        };
        let closer = match &best {
            None => true,
            Some((_, best_faces)) => score(clustered_faces) < score(*best_faces),
        };
        if closer {
            best = Some((clustered, clustered_faces));
        }
        if clustered_faces >= target && clustered_faces <= target.saturating_mul(6) {
            break;
        }
        if clustered_faces > target.saturating_mul(6) {
            cell *= 2.0;
        } else {
            cell *= 0.5;
        }
    }
    best.map_or_else(|| part.clone(), |(part, _)| part)
}

/// Six-chart box unwrap. Every face is assigned to the chart of
/// its dominant normal axis; vertices are expanded per face (flat
/// shading) so each face owns its UVs. Chart layout in the atlas:
/// 3 columns × 2 rows — (+X, −X, +Y) over (−Y, +Z, −Z). Planar
/// coordinates come from the mesh AABB, so the unwrap is a pure
/// function of the geometry.
pub fn box_unwrap(part: &MeshPart) -> MeshPart {
    let positions: Vec<[f32; 3]> = part.vertices.iter().map(|v| v.position).collect();
    let (min, max) = bounds(&positions);
    let extent = [
        (max[0] - min[0]).max(f32::EPSILON),
        (max[1] - min[1]).max(f32::EPSILON),
        (max[2] - min[2]).max(f32::EPSILON),
    ];
    // Chart index -> (cell column, cell row, plane axes (u, v)).
    const CHARTS: [(usize, usize, usize, usize); 6] = [
        (0, 0, 1, 2), // +X: plane (Y, Z)
        (1, 0, 1, 2), // −X: plane (Y, Z)
        (2, 0, 0, 2), // +Y: plane (X, Z)
        (0, 1, 0, 2), // −Y: plane (X, Z)
        (1, 1, 0, 1), // +Z: plane (X, Y)
        (2, 1, 0, 1), // −Z: plane (X, Y)
    ];
    let mut vertices: Vec<Vertex> = Vec::with_capacity(part.indices.len());
    let mut indices: Vec<u32> = Vec::with_capacity(part.indices.len());
    for tri in part.indices.as_chunks::<3>().0 {
        let p: Vec<[f32; 3]> = tri.iter().map(|&i| positions[i as usize]).collect();
        let u = [p[1][0] - p[0][0], p[1][1] - p[0][1], p[1][2] - p[0][2]];
        let v = [p[2][0] - p[0][0], p[2][1] - p[0][1], p[2][2] - p[0][2]];
        let n = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let axis = (0..3)
            .max_by(|&a, &b| n[a].abs().partial_cmp(&n[b].abs()).expect("finite"))
            .expect("3 axes");
        let chart = axis * 2 + usize::from(n[axis] < 0.0);
        let (col, row, au, av) = CHARTS[chart];
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        let normal = if len > 0.0 {
            [n[0] / len, n[1] / len, n[2] / len]
        } else {
            [0.0, 0.0, 1.0]
        };
        for &point in &p {
            let su = (point[au] - min[au]) / extent[au];
            let sv = (point[av] - min[av]) / extent[av];
            let uv = [(col as f32 + su) / 3.0, (row as f32 + sv) / 2.0];
            indices.push(vertices.len() as u32);
            vertices.push(Vertex {
                joints: [0; 4],
                normal,
                position: point,
                uv,
                weights: [0.0; 4],
            });
        }
    }
    MeshPart {
        indices,
        name: part.name.clone(),
        vertices,
    }
}

/// Projection bake: rasterise every unwrapped face into the
/// atlas, sampling the source image at the face's front-view
/// projection (orthographic along −Y: image u from +X, image v
/// from +Z, matching the conditioning view). Texels no face
/// covers are gutter-dilated from baked neighbours; texels still
/// empty take the mean baked colour. Counts are exact.
pub fn bake_texture(
    parts: &[MeshPart],
    image: &image::RgbaImage,
    atlas_size: usize,
) -> (Vec<u8>, Coverage) {
    let all_positions: Vec<[f32; 3]> = parts
        .iter()
        .flat_map(|part| part.vertices.iter().map(|v| v.position))
        .collect();
    let (min, max) = bounds(&all_positions);
    let extent_x = (max[0] - min[0]).max(f32::EPSILON);
    let extent_z = (max[2] - min[2]).max(f32::EPSILON);
    let (img_w, img_h) = image.dimensions();
    let sample = |x: f32, z: f32| -> [u8; 4] {
        let u = ((x - min[0]) / extent_x).clamp(0.0, 1.0);
        let v = ((z - min[2]) / extent_z).clamp(0.0, 1.0);
        let px = (u * (img_w - 1) as f32).round() as u32;
        let py = ((1.0 - v) * (img_h - 1) as f32).round() as u32;
        image.get_pixel(px, py).0
    };

    let size = atlas_size;
    let mut atlas = vec![[0u8; 4]; size * size];
    let mut filled = vec![false; size * size];
    let mut coverage = Coverage::default();
    for part in parts {
        for tri in part.indices.as_chunks::<3>().0 {
            let verts: Vec<&Vertex> = tri.iter().map(|&i| &part.vertices[i as usize]).collect();
            let uv: Vec<[f32; 2]> = verts.iter().map(|v| v.uv).collect();
            // Texel-space triangle (atlas row 0 is v = 1).
            let pts: Vec<[f32; 2]> = uv
                .iter()
                .map(|&[u, v]| [u * size as f32, (1.0 - v) * size as f32])
                .collect();
            let min_x = pts.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
            let max_x = pts.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max);
            let min_y = pts.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
            let max_y = pts.iter().map(|p| p[1]).fold(f32::NEG_INFINITY, f32::max);
            let denom = (pts[1][1] - pts[2][1]) * (pts[0][0] - pts[2][0])
                + (pts[2][0] - pts[1][0]) * (pts[0][1] - pts[2][1]);
            if denom.abs() < f32::EPSILON {
                continue;
            }
            let x0 = (min_x.floor() as i64).max(0);
            let x1 = (max_x.ceil() as i64).min(size as i64 - 1);
            let y0 = (min_y.floor() as i64).max(0);
            let y1 = (max_y.ceil() as i64).min(size as i64 - 1);
            for ty in y0..=y1 {
                for tx in x0..=x1 {
                    let px = tx as f32 + 0.5;
                    let py = ty as f32 + 0.5;
                    let w0 = ((pts[1][1] - pts[2][1]) * (px - pts[2][0])
                        + (pts[2][0] - pts[1][0]) * (py - pts[2][1]))
                        / denom;
                    let w1 = ((pts[2][1] - pts[0][1]) * (px - pts[2][0])
                        + (pts[0][0] - pts[2][0]) * (py - pts[2][1]))
                        / denom;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                        continue;
                    }
                    let slot = ty as usize * size + tx as usize;
                    if filled[slot] {
                        continue;
                    }
                    let pos = [
                        verts[0].position[0] * w0
                            + verts[1].position[0] * w1
                            + verts[2].position[0] * w2,
                        verts[0].position[2] * w0
                            + verts[1].position[2] * w1
                            + verts[2].position[2] * w2,
                    ];
                    atlas[slot] = sample(pos[0], pos[1]);
                    filled[slot] = true;
                    coverage.baked += 1;
                }
            }
        }
    }

    // Gutter dilation: repeated neighbour fill.
    loop {
        let mut next = Vec::new();
        for y in 0..size {
            for x in 0..size {
                let slot = y * size + x;
                if filled[slot] {
                    continue;
                }
                let mut sum = [0u32; 4];
                let mut count = 0u32;
                for (dx, dy) in [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)] {
                    let nx = x as i64 + dx;
                    let ny = y as i64 + dy;
                    if nx < 0 || ny < 0 || nx >= size as i64 || ny >= size as i64 {
                        continue;
                    }
                    let nslot = ny as usize * size + nx as usize;
                    if filled[nslot] {
                        for c in 0..4 {
                            sum[c] += u32::from(atlas[nslot][c]);
                        }
                        count += 1;
                    }
                }
                if count > 0 {
                    let mut colour = [0u8; 4];
                    for c in 0..4 {
                        colour[c] = sum[c].checked_div(count).unwrap_or(0) as u8;
                    }
                    next.push((slot, colour));
                }
            }
        }
        if next.is_empty() {
            break;
        }
        for (slot, colour) in next {
            atlas[slot] = colour;
            filled[slot] = true;
            coverage.dilated += 1;
        }
    }

    // Mean fill for whatever dilation could not reach.
    if coverage.baked + coverage.dilated > 0 {
        let mut sum = [0u64; 4];
        let mut count = 0u64;
        for (slot, texel) in atlas.iter().enumerate() {
            if filled[slot] {
                for c in 0..4 {
                    sum[c] += u64::from(texel[c]);
                }
                count += 1;
            }
        }
        let mean: [u8; 4] = [
            (sum[0] / count) as u8,
            (sum[1] / count) as u8,
            (sum[2] / count) as u8,
            255,
        ];
        for (slot, texel) in atlas.iter_mut().enumerate() {
            if !filled[slot] {
                *texel = mean;
                coverage.mean_filled += 1;
            }
        }
    }

    let bytes: Vec<u8> = atlas
        .iter()
        .flat_map(|texel| texel.iter().copied())
        .collect();
    (bytes, coverage)
}

/// Run the full pipeline and write the textured GLB + the
/// `lumen-genstudio/1` report.
pub fn run(params: &GenstudioParams) -> Result<Value, FactoryError> {
    std::fs::create_dir_all(&params.work_dir)?;
    let raw_glb = params.work_dir.join("raw.glb");
    let runner_record_path = params.work_dir.join("runner-record.json");

    // Stage 1 — generate.
    let mut command = Command::new(&params.python);
    command
        .arg(&params.runner_script)
        .arg("--input")
        .arg(&params.image_path)
        .arg("--output")
        .arg(&raw_glb)
        .arg("--record")
        .arg(&runner_record_path)
        .arg("--seed-structure")
        .arg(params.seed_structure.to_string())
        .arg("--seed-shape")
        .arg(params.seed_shape.to_string());
    if params.allow_any_device {
        command.arg("--allow-any-device");
    }
    let status = command
        .status()
        .map_err(|e| err(format!("runner spawn failed: {e}")))?;
    if !status.success() {
        return Err(err(format!(
            "runner exited with {status}; its record and stderr carry the cause"
        )));
    }
    let runner_record: Value = serde_json::from_slice(&std::fs::read(&runner_record_path)?)
        .map_err(|e| err(format!("runner record is not JSON: {e}")))?;
    let raw_bytes = std::fs::read(&raw_glb)?;
    let mut parts = read_parts(&raw_bytes)?;
    let generated_faces: usize = parts.iter().map(|p| p.indices.len() / 3).sum();

    // Stage 2 — face budget, apportioned across parts by share.
    // Generation-density parts are grid-clustered first
    // (cluster_to_band): a direct QEM pass over a raw generated
    // mesh of millions of faces costs hours; the cluster pass is
    // linear and brings the QEM input to a small multiple of the
    // share. A part the cluster lands at or under its share skips
    // the QEM pass entirely.
    let mut budget_applied = false;
    let mut clustered_faces_total: Option<usize> = None;
    if params.target_faces > 0 && generated_faces > params.target_faces {
        let mut remaining = params.target_faces;
        let mut budgeted = Vec::with_capacity(parts.len());
        for (index, part) in parts.iter().enumerate() {
            let faces = part.indices.len() / 3;
            let share = if index + 1 == parts.len() {
                remaining
            } else {
                (faces * params.target_faces / generated_faces.max(1)).max(1)
            };
            let mut working = part.clone();
            if faces > share.saturating_mul(4) {
                working = cluster_to_band(&working, share);
                *clustered_faces_total.get_or_insert(0) += working.indices.len() / 3;
            }
            let final_part = if working.indices.len() / 3 > share {
                lod::decimate_part(&working, share)?.part
            } else {
                working
            };
            remaining = remaining.saturating_sub(final_part.indices.len() / 3);
            budgeted.push(final_part);
        }
        parts = budgeted;
        budget_applied = true;
    }
    let budgeted_faces: usize = parts.iter().map(|p| p.indices.len() / 3).sum();

    // Stage 3 — box unwrap + projection bake.
    let image = image::open(&params.image_path)
        .map_err(|e| err(format!("input image decode failed: {e}")))?
        .to_rgba8();
    let unwrapped: Vec<MeshPart> = parts.iter().map(box_unwrap).collect();
    let (atlas_bytes, coverage) = bake_texture(&unwrapped, &image, params.texture_size);
    let atlas_image = image::RgbaImage::from_raw(
        params.texture_size as u32,
        params.texture_size as u32,
        atlas_bytes,
    )
    .ok_or_else(|| err("atlas buffer size mismatch"))?;
    let mut png_bytes: Vec<u8> = Vec::new();
    atlas_image
        .write_to(
            &mut std::io::Cursor::new(&mut png_bytes),
            image::ImageFormat::Png,
        )
        .map_err(|e| err(format!("atlas PNG encode failed: {e}")))?;

    let mesh = BaseMesh {
        head_masks: Vec::new(),
        joints: Vec::new(),
        parts: unwrapped,
    };
    let glb_bytes = gltf::write_glb_with_texture(&mesh, &[], Some(&png_bytes))?;
    if let Some(parent) = params.out_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&params.out_path, &glb_bytes)?;

    let input_bytes = std::fs::read(&params.image_path)?;
    Ok(json!({
        "version": REPORT_VERSION,
        "input": {
            "image_sha256": sha256_hex(&input_bytes),
            "image_bytes": input_bytes.len(),
        },
        "parameters": {
            "seed_structure": params.seed_structure,
            "seed_shape": params.seed_shape,
            "target_faces": params.target_faces,
            "texture_size": params.texture_size,
        },
        "stages": [
            {
                "name": "generate",
                "surface": "lumen trellis2_runner (estate TRELLIS.2 stage driver)",
                "runner_record": runner_record,
                "faces": generated_faces,
            },
            {
                "name": "budget",
                "surface": "lumen-factory lod decimate_part (QEM)",
                "applied": budget_applied,
                "clustered_faces": clustered_faces_total,
                "faces_before": generated_faces,
                "faces_after": budgeted_faces,
            },
            {
                "name": "texture",
                "surface": "lumen-factory genstudio box unwrap + projection bake",
                "atlas": params.texture_size,
                "coverage": {
                    "baked": coverage.baked,
                    "dilated": coverage.dilated,
                    "mean_filled": coverage.mean_filled,
                },
            },
        ],
        "output": {
            "sha256": sha256_hex(&glb_bytes),
            "bytes": glb_bytes.len(),
            "faces": budgeted_faces,
        },
    }))
}

/// The default runner script path, relative to the workspace
/// root of a lumen checkout.
pub fn default_runner_script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tools")
        .join("trellis2-native")
        .join("trellis2_runner.py")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn triangle_part() -> MeshPart {
        MeshPart {
            indices: vec![0, 1, 2],
            name: "tri".to_string(),
            vertices: vec![
                Vertex {
                    joints: [0; 4],
                    normal: [0.0, 0.0, 1.0],
                    position: [0.0, 0.0, 0.0],
                    uv: [0.0; 2],
                    weights: [0.0; 4],
                },
                Vertex {
                    joints: [0; 4],
                    normal: [0.0, 0.0, 1.0],
                    position: [1.0, 0.0, 0.0],
                    uv: [0.0; 2],
                    weights: [0.0; 4],
                },
                Vertex {
                    joints: [0; 4],
                    normal: [0.0, 0.0, 1.0],
                    position: [0.0, 1.0, 0.0],
                    uv: [0.0; 2],
                    weights: [0.0; 4],
                },
            ],
        }
    }

    /// The box unwrap puts a +Z-facing triangle in the +Z chart
    /// with UVs inside that chart's atlas cell, and expands the
    /// vertex list per face.
    #[test]
    fn box_unwrap_assigns_the_dominant_axis_chart() {
        let part = box_unwrap(&triangle_part());
        assert_eq!(part.vertices.len(), 3);
        // +Z chart is cell (col 1, row 1): u in [1/3, 2/3], v in [1/2, 1].
        for vertex in &part.vertices {
            assert!(
                (1.0 / 3.0..=2.0 / 3.0).contains(&vertex.uv[0]),
                "u {}",
                vertex.uv[0]
            );
            assert!((0.5..=1.0).contains(&vertex.uv[1]), "v {}", vertex.uv[1]);
        }
    }

    /// The bake paints every atlas texel: coverage sums to the
    /// atlas area, and baked texels carry the source colour.
    #[test]
    fn bake_covers_the_whole_atlas() {
        let part = box_unwrap(&triangle_part());
        let image = image::RgbaImage::from_pixel(8, 8, image::Rgba([200, 30, 30, 255]));
        let (bytes, coverage) = bake_texture(&[part], &image, 32);
        assert_eq!(bytes.len(), 32 * 32 * 4);
        assert_eq!(
            coverage.baked + coverage.dilated + coverage.mean_filled,
            32 * 32
        );
        assert!(coverage.baked > 0);
    }

    /// The cluster pre-reduction brings a dense grid part into
    /// the target band (or under it) and always reduces the
    /// vertex count.
    #[test]
    fn cluster_to_band_reduces_a_dense_grid() {
        // A 48x48 quad grid over [0,1]x[0,1] in the XY plane:
        // 4608 triangles, 2401 vertices.
        let n = 48usize;
        let mut vertices = Vec::new();
        for y in 0..=n {
            for x in 0..=n {
                vertices.push(Vertex {
                    joints: [0; 4],
                    normal: [0.0, 0.0, 1.0],
                    position: [x as f32 / n as f32, y as f32 / n as f32, 0.0],
                    uv: [0.0; 2],
                    weights: [0.0; 4],
                });
            }
        }
        let mut indices = Vec::new();
        for y in 0..n {
            for x in 0..n {
                let a = (y * (n + 1) + x) as u32;
                let b = a + 1;
                let c = a + (n + 1) as u32;
                let d = c + 1;
                indices.extend_from_slice(&[a, b, c, b, d, c]);
            }
        }
        let part = MeshPart {
            indices,
            name: "grid".to_string(),
            vertices,
        };
        let clustered = cluster_to_band(&part, 200);
        let faces = clustered.indices.len() / 3;
        assert!(faces > 0, "clustered grid must keep faces");
        assert!(faces <= 200 * 6, "clustered to {faces}, band ceiling 1200");
        assert!(clustered.vertices.len() < part.vertices.len());
    }

    /// A position-only GLB written by the module's own writer
    /// shape (one primitive, POSITION + indices) round-trips
    /// through read_parts and the engine's textured writer.
    #[test]
    fn runner_shaped_glb_round_trips_to_textured_glb() {
        // Build the raw GLB by hand: one triangle.
        let positions: Vec<f32> = vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];
        let indices: Vec<u32> = vec![0, 1, 2];
        let mut bin: Vec<u8> = Vec::new();
        for value in &positions {
            bin.extend_from_slice(&value.to_le_bytes());
        }
        let pos_len = bin.len();
        for value in &indices {
            bin.extend_from_slice(&value.to_le_bytes());
        }
        let gltf = json!({
            "asset": {"version": "2.0"},
            "scene": 0,
            "scenes": [{"nodes": [0]}],
            "nodes": [{"mesh": 0}],
            "meshes": [{"name": "raw", "primitives": [{"attributes": {"POSITION": 0}, "indices": 1, "mode": 4}]}],
            "buffers": [{"byteLength": bin.len()}],
            "bufferViews": [
                {"buffer": 0, "byteOffset": 0, "byteLength": pos_len, "target": 34962},
                {"buffer": 0, "byteOffset": pos_len, "byteLength": bin.len() - pos_len, "target": 34963}
            ],
            "accessors": [
                {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
                 "min": [0.0, 0.0, 0.0], "max": [1.0, 0.0, 1.0]},
                {"bufferView": 1, "componentType": 5125, "count": 3, "type": "SCALAR"}
            ]
        });
        let mut json_bytes = serde_json::to_vec(&gltf).expect("json");
        json_bytes.resize(json_bytes.len().next_multiple_of(4), b' ');
        let mut bin_chunk = bin;
        bin_chunk.resize(bin_chunk.len().next_multiple_of(4), 0);
        let total = 12 + 8 + json_bytes.len() + 8 + bin_chunk.len();
        let mut glb: Vec<u8> = Vec::new();
        glb.extend_from_slice(&0x4654_6C67u32.to_le_bytes());
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&(total as u32).to_le_bytes());
        glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
        glb.extend_from_slice(&json_bytes);
        glb.extend_from_slice(&(bin_chunk.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x004E_4942u32.to_le_bytes());
        glb.extend_from_slice(&bin_chunk);

        let parts = read_parts(&glb).expect("read runner-shaped GLB");
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].vertices.len(), 3);
        assert_eq!(parts[0].indices.len(), 3);

        let unwrapped = vec![box_unwrap(&parts[0])];
        let mesh = BaseMesh {
            head_masks: Vec::new(),
            joints: Vec::new(),
            parts: unwrapped,
        };
        let png = {
            let img = image::RgbaImage::from_pixel(4, 4, image::Rgba([10, 20, 30, 255]));
            let mut bytes = Vec::new();
            img.write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .expect("png");
            bytes
        };
        let out = gltf::write_glb_with_texture(&mesh, &[], Some(&png)).expect("textured write");
        let summary = gltf::parse_glb(&out).expect("parse textured GLB");
        assert!(summary.vertex_count > 0);
    }
}
