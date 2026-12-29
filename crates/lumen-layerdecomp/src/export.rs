//! Consumer export: a `layerset/1` package → the lumen-live2d
//! flat-rig spec JSON (as data) plus the atlas PNGs placed at the
//! spec's `textures` paths.
//!
//! This crate links nothing from `lumen-live2d`; the exporter
//! mirrors the consumer's `Spec::validate` rules (field-level
//! source: `crates/lumen-live2d/src/spec.rs` + `moc3.rs` at lumen
//! main `cf77e302`) and refuses by name rather than emitting a
//! spec the consumer would refuse. The output is layers + meshes
//! + draw order only — `deformers` is absent, and the output must
//!
//! It must never be described as an articulated model.
//!
//! Pixel→model conversion (exporter-owned): the consumer's canvas
//! carries pixel dimensions; its renderer maps a vertex as
//! `pixel = canvas_centre + pixels_per_unit × position`, with
//! v-down UVs and no flip. So `position = (pixel − centre) /
//! pixels_per_unit`, y down. The orientation control in the gate
//! suite proves this against the consumer's own write+render
//! route before any real export is trusted.

use serde::Serialize;
use std::path::Path;

use crate::compile::{MeshFile, load_manifest};
use crate::{Error, Result};

// The consumer's reader bounds (moc3.rs at cf77e302), mirrored.
const PARTS_MAX: usize = 100_000;
const DRAWABLES_MAX: usize = 100_000;
const ART_MESH_KEYFORMS_MAX: usize = 1_000_000;
const KEYFORM_POSITIONS_MAX: usize = 33_554_432;
const UV_VALUES_MAX: usize = 33_554_432;
const POSITION_INDICES_MAX: usize = 33_554_432;
const DRAWABLE_MASKS_MAX: usize = 33_554_432;
const VERTEX_MAX: usize = 32_767;

#[derive(Serialize)]
struct CanvasSpec {
    pixels_per_unit: f32,
    width: f32,
    height: f32,
}

#[derive(Serialize)]
struct PartSpec {
    id: String,
    parent: i32,
}

#[derive(Serialize)]
struct KeyformSpec {
    positions: Vec<f32>,
    opacity: f32,
    draw_order: f32,
}

#[derive(Serialize)]
struct DrawableSpec {
    id: String,
    part: i32,
    texture: i32,
    flags: i32,
    uvs: Vec<f32>,
    indices: Vec<i32>,
    masks: Vec<i32>,
    keyforms: Vec<KeyformSpec>,
}

#[derive(Serialize)]
struct DrawOrderObjectSpec {
    #[serde(rename = "type")]
    kind: String,
    index: i32,
}

#[derive(Serialize)]
struct DrawOrderGroupSpec {
    min: i32,
    max: i32,
    objects: Vec<DrawOrderObjectSpec>,
}

#[derive(Serialize, Default)]
struct GroupsSpec {
    eye_blink: Vec<String>,
    lip_sync: Vec<String>,
}

#[derive(Serialize)]
struct FlatSpec {
    name: String,
    canvas: CanvasSpec,
    textures: Vec<String>,
    parts: Vec<PartSpec>,
    parameters: Vec<serde_json::Value>,
    drawables: Vec<DrawableSpec>,
    bindings: Vec<serde_json::Value>,
    draw_order_groups: Vec<DrawOrderGroupSpec>,
    groups: GroupsSpec,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 63 && id.bytes().all(|b| (0x21..=0x7e).contains(&b))
}

fn sanitize_part_id(group: &str) -> String {
    let mut out: String = group
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if out.is_empty() {
        out = "part".to_string();
    }
    out.truncate(63);
    out
}

/// Export a package to `out_dir`: `<name>.spec.json` plus the
/// atlas PNGs at the spec's texture paths. `pixels_per_unit` is
/// the exporter's conversion constant.
pub fn export_lumen(pkg_dir: &Path, out_dir: &Path, pixels_per_unit: f32) -> Result<String> {
    if !pixels_per_unit.is_finite() || pixels_per_unit <= 0.0 {
        return Err(Error::named(
            "PPU_INVALID",
            "pixels_per_unit must be positive and finite",
        ));
    }
    let manifest = load_manifest(pkg_dir)?;
    let (w, h) = (manifest.canvas[0], manifest.canvas[1]);
    if manifest.layers.len() > DRAWABLES_MAX {
        return Err(Error::named(
            "EXPORT_TOTALS_OVER_BOUND",
            format!(
                "{} drawables over the consumer bound {DRAWABLES_MAX}",
                manifest.layers.len()
            ),
        ));
    }
    // Parts: one per group, first-seen order.
    let mut groups: Vec<String> = Vec::new();
    for l in &manifest.layers {
        if !groups.contains(&l.group) {
            groups.push(l.group.clone());
        }
    }
    if groups.len() > PARTS_MAX {
        return Err(Error::named("EXPORT_TOTALS_OVER_BOUND", "parts over bound"));
    }
    let parts: Vec<PartSpec> = groups
        .iter()
        .map(|g| PartSpec {
            id: sanitize_part_id(g),
            parent: -1,
        })
        .collect();
    for p in &parts {
        if !valid_id(&p.id) {
            return Err(Error::named(
                "EXPORT_ID_INVALID",
                format!("part id {:?} is not printable ASCII 1..=63 bytes", p.id),
            ));
        }
    }
    let mut drawables = Vec::new();
    let (mut total_keyforms, mut total_positions, mut total_uvs, mut total_indices) =
        (0usize, 0usize, 0usize, 0usize);
    // This tool emits no drawable masks, ever; the consumer's
    // masks bound is mirrored for completeness and cannot bind.
    let total_masks = 0usize;
    for l in &manifest.layers {
        if !valid_id(&l.id) {
            return Err(Error::named(
                "EXPORT_ID_INVALID",
                format!("drawable id {:?} is not printable ASCII 1..=63 bytes", l.id),
            ));
        }
        let mesh_raw =
            std::fs::read(pkg_dir.join(&l.mesh_file)).map_err(|e| crate::io_err("read mesh", e))?;
        let mesh: MeshFile =
            serde_json::from_slice(&mesh_raw).map_err(|e| crate::json_err("parse mesh", e))?;
        let nv = mesh.vertices.len();
        if nv == 0 || nv > VERTEX_MAX {
            return Err(Error::named(
                "EXPORT_VERTEX_OVER_BOUND",
                format!("layer {:?}: {nv} vertices, bound is 1..={VERTEX_MAX}", l.id),
            ));
        }
        if mesh.uvs.len() != nv || mesh.triangles.is_empty() {
            return Err(Error::named(
                "EXPORT_MESH_MALFORMED",
                format!(
                    "layer {:?}: uv/vertex count mismatch or empty triangles",
                    l.id
                ),
            ));
        }
        let mut uvs = Vec::with_capacity(nv * 2);
        let mut positions = Vec::with_capacity(nv * 2);
        for (v, uv) in mesh.vertices.iter().zip(&mesh.uvs) {
            // UV ∈ [0,1] is self-enforced: the consumer's writer
            // does not check it, and out-of-range UVs fail only
            // visually (nearest-texel route).
            if !(0.0..=1.0).contains(&uv[0]) || !(0.0..=1.0).contains(&uv[1]) {
                return Err(Error::named(
                    "EXPORT_UV_OUT_OF_RANGE",
                    format!("layer {:?}: uv {uv:?} outside [0,1]", l.id),
                ));
            }
            uvs.push(uv[0] as f32);
            uvs.push(uv[1] as f32);
            positions.push(((v[0] - w as f64 / 2.0) / pixels_per_unit as f64) as f32);
            positions.push(((v[1] - h as f64 / 2.0) / pixels_per_unit as f64) as f32);
        }
        if positions.iter().any(|v| !v.is_finite()) || uvs.iter().any(|v| !v.is_finite()) {
            return Err(Error::named(
                "EXPORT_NON_FINITE",
                format!("layer {:?}: non-finite geometry", l.id),
            ));
        }
        let mut indices = Vec::with_capacity(mesh.triangles.len() * 3);
        for tri in &mesh.triangles {
            for &i in tri {
                if (i as usize) >= nv {
                    return Err(Error::named(
                        "EXPORT_INDEX_OUT_OF_RANGE",
                        format!("layer {:?}: index {i} >= {nv} vertices", l.id),
                    ));
                }
                indices.push(i as i32);
            }
        }
        total_keyforms += 1;
        total_positions += positions.len();
        total_uvs += uvs.len();
        total_indices += indices.len();
        let part = groups.iter().position(|g| g == &l.group).unwrap() as i32;
        drawables.push(DrawableSpec {
            id: l.id.clone(),
            part,
            texture: l.atlas_page as i32,
            flags: 0,
            uvs,
            indices,
            masks: Vec::new(),
            keyforms: vec![KeyformSpec {
                positions,
                opacity: 1.0,
                draw_order: l.draw_index as f32,
            }],
        });
    }
    if total_keyforms > ART_MESH_KEYFORMS_MAX
        || total_positions > KEYFORM_POSITIONS_MAX
        || total_uvs > UV_VALUES_MAX
        || total_indices > POSITION_INDICES_MAX
        || total_masks > DRAWABLE_MASKS_MAX
    {
        return Err(Error::named(
            "EXPORT_TOTALS_OVER_BOUND",
            "export totals exceed the consumer's reader bounds",
        ));
    }
    // Draw-order groups: one per group, objects in draw order.
    let draw_order_groups = groups
        .iter()
        .map(|g| {
            let objects = manifest
                .layers
                .iter()
                .enumerate()
                .filter(|(_, l)| &l.group == g)
                .map(|(i, _)| DrawOrderObjectSpec {
                    kind: "drawable".to_string(),
                    index: i as i32,
                })
                .collect();
            DrawOrderGroupSpec {
                min: 0,
                max: 1000,
                objects,
            }
        })
        .collect();
    let spec = FlatSpec {
        name: manifest.name.clone(),
        canvas: CanvasSpec {
            pixels_per_unit,
            width: w as f32,
            height: h as f32,
        },
        textures: manifest.atlas_pages.clone(),
        parts,
        parameters: Vec::new(),
        drawables,
        bindings: Vec::new(),
        draw_order_groups,
        groups: GroupsSpec::default(),
    };
    std::fs::create_dir_all(out_dir).map_err(|e| crate::io_err("create export dir", e))?;
    for page in &manifest.atlas_pages {
        std::fs::copy(pkg_dir.join(page), out_dir.join(page))
            .map_err(|e| crate::io_err("copy atlas page", e))?;
    }
    let file = format!("{}.spec.json", manifest.name);
    let json = serde_json::to_string_pretty(&spec)
        .map_err(|e| crate::json_err("serialise export spec", e))?;
    std::fs::write(out_dir.join(&file), json).map_err(|e| crate::io_err("write export spec", e))?;
    Ok(file)
}
