//! The compiler: spec + source still → `layerset/1` package, and
//! the package verifier (the proving gates, measured).
//!
//! Draw order is back-to-front: `layers[0]` is the furthest back.
//! A layer's observed region is its footprint minus the opaque
//! (alpha >= 250) footprints of every layer above it, adjusted by
//! the authored observed overrides. Only observed pixels are
//! source pixels.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::spec::{Completion, LayerClass, LayerSpec, Spec};
use crate::{
    Error, Img, Mask, PROV_EXTENSION, PROV_NONE, PROV_ROUTE, PROV_SOURCE, Result, composite_over,
    dilate, sha256_hex,
};

/// Alpha at or above this is "opaque" for occlusion and for the
/// rest-hidden proof (the design's alpha >= 0.98).
pub const OPAQUE_ALPHA: u8 = 250;

/// Per-layer working state, shared by compile and the completion
/// stage.
pub struct LayerWork {
    /// Footprint alpha canvas (after margin growth).
    pub footprint: Mask,
    /// Observed alpha canvas (source-visible part of the footprint).
    pub observed: Mask,
    /// Completion region: footprint pixels that are not observed.
    pub completion_region: Mask,
    /// Full-canvas layer art (source pixels + any fill).
    pub art: Img,
    /// Full-canvas provenance map.
    pub provenance: Mask,
    /// Crop rectangle [x, y, w, h] of the footprint.
    pub crop: [u32; 4],
    /// Completion state: `complete` | `incomplete` |
    /// `awaiting_completion` | `completed` (after ingest).
    pub state: String,
    /// Unobserved footprint pixels left transparent.
    pub incomplete_px: u64,
}

/// Compute one layer's work state. `above_opaque` is the union of
/// opaque footprints of all layers above this one.
pub fn layer_work(
    spec: &Spec,
    spec_dir: &Path,
    source: &Img,
    layer: &LayerSpec,
    above_opaque: &Mask,
) -> Result<LayerWork> {
    let (w, h) = (spec.source.width, spec.source.height);
    let mut footprint = spec.footprint_alpha(spec_dir, layer)?;
    if layer.margin_px > 0 {
        footprint = dilate(&footprint, layer.margin_px);
    }
    // Observed: footprint where nothing opaque sits above.
    let mut observed = Mask::new(w, h);
    for i in 0..(w * h) as usize {
        if footprint.px[i] > 0 && above_opaque.px[i] < OPAQUE_ALPHA {
            observed.px[i] = footprint.px[i];
        }
    }
    if let Some(shapes) = &layer.observed_add {
        let add = crate::spec::rasterize(shapes, w, h);
        for i in 0..(w * h) as usize {
            if add.px[i] > 0 && footprint.px[i] > 0 {
                observed.px[i] = footprint.px[i];
            }
        }
    }
    if let Some(shapes) = &layer.observed_subtract {
        let sub = crate::spec::rasterize(shapes, w, h);
        for i in 0..(w * h) as usize {
            if sub.px[i] > 0 {
                observed.px[i] = 0;
            }
        }
    }
    // Completion region + art + provenance.
    let mut region = Mask::new(w, h);
    let mut art = Img::new(w, h);
    let mut provenance = Mask::new(w, h);
    let mut incomplete_px = 0u64;
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            let fa = footprint.px[i];
            if fa == 0 {
                continue;
            }
            if observed.px[i] > 0 {
                let s = source.get(x, y);
                art.set(x, y, [s[0], s[1], s[2], observed.px[i]]);
                provenance.px[i] = PROV_SOURCE;
            } else {
                region.px[i] = fa;
            }
        }
    }
    let state = match layer.completion {
        Completion::Extend if layer.class != LayerClass::Identity => {
            extend_fill(&mut art, &mut provenance, &footprint, &region);
            "complete".to_string()
        }
        Completion::Routed => {
            incomplete_px = region.count_nonzero();
            if incomplete_px > 0 {
                "awaiting_completion".to_string()
            } else {
                "complete".to_string()
            }
        }
        _ => {
            incomplete_px = region.count_nonzero();
            if incomplete_px > 0 {
                "incomplete".to_string()
            } else {
                "complete".to_string()
            }
        }
    };
    // Crop = footprint bounding box.
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0u32, 0u32);
    for y in 0..h {
        for x in 0..w {
            if footprint.get(x, y) > 0 {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x + 1);
                y1 = y1.max(y + 1);
            }
        }
    }
    if x1 <= x0 || y1 <= y0 {
        return Err(Error::named(
            "EMPTY_LAYER",
            format!("layer {:?} has an empty footprint", layer.id),
        ));
    }
    Ok(LayerWork {
        footprint,
        observed,
        completion_region: region,
        art,
        provenance,
        crop: [x0, y0, x1 - x0, y1 - y0],
        state,
        incomplete_px,
    })
}

/// Deterministic boundary-diffusion fill for `extend` layers:
/// breadth-first from observed pixels, each unobserved footprint
/// pixel takes the colour of the first known neighbour reached.
fn extend_fill(art: &mut Img, provenance: &mut Mask, footprint: &Mask, region: &Mask) {
    let (w, h) = (footprint.w, footprint.h);
    let mut known: Vec<bool> = provenance.px.iter().map(|&p| p == PROV_SOURCE).collect();
    let mut queue: std::collections::VecDeque<(u32, u32)> = std::collections::VecDeque::new();
    for y in 0..h {
        for x in 0..w {
            if known[(y * w + x) as usize] {
                queue.push_back((x, y));
            }
        }
    }
    while let Some((x, y)) = queue.pop_front() {
        let colour = art.get(x, y);
        for (nx, ny) in neighbours(x, y, w, h) {
            let ni = (ny * w + nx) as usize;
            if !known[ni] && region.px[ni] > 0 {
                known[ni] = true;
                art.set(nx, ny, [colour[0], colour[1], colour[2], footprint.px[ni]]);
                provenance.px[ni] = PROV_EXTENSION;
                queue.push_back((nx, ny));
            }
        }
    }
}

fn neighbours(x: u32, y: u32, w: u32, h: u32) -> Vec<(u32, u32)> {
    let mut out = Vec::with_capacity(4);
    if x > 0 {
        out.push((x - 1, y));
    }
    if x + 1 < w {
        out.push((x + 1, y));
    }
    if y > 0 {
        out.push((x, y - 1));
    }
    if y + 1 < h {
        out.push((x, y + 1));
    }
    out
}

/// Compute every layer's work state, back to front.
pub fn all_work(spec: &Spec, spec_dir: &Path, source: &Img) -> Result<Vec<LayerWork>> {
    let (w, h) = (spec.source.width, spec.source.height);
    // Footprints first; above[i] = opaque union of footprints of
    // layers strictly above layer i (later in draw order).
    let mut footprints: Vec<Mask> = Vec::with_capacity(spec.layers.len());
    for layer in &spec.layers {
        let mut fp = spec.footprint_alpha(spec_dir, layer)?;
        if layer.margin_px > 0 {
            fp = dilate(&fp, layer.margin_px);
        }
        footprints.push(fp);
    }
    let mut out = Vec::with_capacity(spec.layers.len());
    for (i, layer) in spec.layers.iter().enumerate() {
        let mut above = Mask::new(w, h);
        for fp in footprints.iter().skip(i + 1) {
            for k in 0..above.px.len() {
                if fp.px[k] >= OPAQUE_ALPHA {
                    above.px[k] = 255;
                }
            }
        }
        out.push(layer_work(spec, spec_dir, source, layer, &above)?);
    }
    Ok(out)
}

/// Load the source still and verify it against the spec (hash and
/// dimensions) before any compile work.
pub fn load_source_verified(spec: &Spec, spec_dir: &Path) -> Result<Img> {
    let path = spec.resolve(spec_dir, &spec.source.path);
    let bytes = std::fs::read(&path).map_err(|e| crate::io_err("read source", e))?;
    let actual = sha256_hex(&bytes);
    if actual != spec.source.sha256 {
        return Err(Error::named(
            "SOURCE_HASH_MISMATCH",
            format!(
                "source {} pins {} but hashes {actual}",
                spec.source.path, spec.source.sha256
            ),
        ));
    }
    let img = Img::load(&path)?;
    if img.w != spec.source.width || img.h != spec.source.height {
        return Err(Error::named(
            "SOURCE_SIZE_MISMATCH",
            format!(
                "source is {}x{}, spec says {}x{}",
                img.w, img.h, spec.source.width, spec.source.height
            ),
        ));
    }
    Ok(img)
}

/// Full spec validation including the raster law: structure,
/// source hash, routed-vs-identity-zone refusal, and the
/// unclaimed-source-pixel census.
pub fn validate_spec_full(spec: &Spec, spec_dir: &Path) -> Result<Img> {
    spec.validate_structure()?;
    if spec.draft {
        return Err(Error::named(
            "SPEC_IS_DRAFT",
            "draft specs (import-layersplit output) are authoring input; author the completion policies and clear `draft` before compiling",
        ));
    }
    let source = load_source_verified(spec, spec_dir)?;
    let works = all_work(spec, spec_dir, &source)?;
    // Routed layers may not complete inside an identity zone.
    let zones = spec.identity_zone_canvas(spec_dir)?;
    for (layer, work) in spec.layers.iter().zip(&works) {
        if layer.completion.is_routed() {
            let mut hits = 0u64;
            for i in 0..zones.px.len() {
                if work.completion_region.px[i] > 0 && zones.px[i] > 0 {
                    hits += 1;
                }
            }
            if hits > 0 {
                return Err(Error::named(
                    "COMPLETION_IN_IDENTITY_ZONE",
                    format!(
                        "layer {:?}: {hits} completion pixels intersect an identity zone; routed completion is refused there (leave incomplete, complete by hand, or get the region confirmed)",
                        layer.id
                    ),
                ));
            }
        }
    }
    // Unclaimed source pixels.
    let ignore = crate::spec::rasterize(&spec.ignore, spec.source.width, spec.source.height);
    let mut unclaimed = 0u64;
    for y in 0..spec.source.height {
        for x in 0..spec.source.width {
            if source.get(x, y)[3] == 0 || ignore.get(x, y) > 0 {
                continue;
            }
            let claimed = works.iter().any(|wk| wk.observed.get(x, y) > 0);
            if !claimed {
                unclaimed += 1;
            }
        }
    }
    if unclaimed > 0 {
        return Err(Error::named(
            "UNCLAIMED_SOURCE_PIXEL",
            format!(
                "{unclaimed} source pixels with alpha > 0 are claimed by no layer's observed region (declare an `ignore` region to exempt pixels by name)"
            ),
        ));
    }
    Ok(source)
}

// ---------- package types ----------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProvCounts {
    pub source: u64,
    pub extension: u64,
    pub route: u64,
    pub transparent: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ManifestLayer {
    pub id: String,
    pub group: String,
    pub class: String,
    pub draw_index: usize,
    pub crop: [u32; 4],
    pub atlas_page: usize,
    pub atlas_rect: [u32; 4],
    pub pivot: [f64; 2],
    #[serde(default)]
    pub swap_set: Option<String>,
    pub completion_state: String,
    pub provenance: ProvCounts,
    pub incomplete_px: u64,
    pub mesh_file: String,
    pub layer_file: String,
    pub provenance_file: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Manifest {
    pub format: String,
    pub name: String,
    pub source_sha256: String,
    pub spec_sha256: String,
    pub canvas: [u32; 2],
    pub atlas_page_size: [u32; 2],
    pub atlas_pages: Vec<String>,
    pub layers: Vec<ManifestLayer>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MeshFile {
    pub layer: String,
    /// Vertices in source-pixel coordinates.
    pub vertices: Vec<[f64; 2]>,
    pub triangles: Vec<[u32; 3]>,
    /// Atlas-normalised UVs, origin top-left, v down.
    pub uvs: Vec<[f64; 2]>,
    pub pivot: [f64; 2],
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Count2 {
    pub checked: u64,
    pub bad: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RecompositeGate {
    pub claimed: u64,
    pub unclaimed: u64,
    pub exact: u64,
    pub within1: u64,
    pub pass: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ConfinementGate {
    pub identity_layer_bad_px: u64,
    pub identity_zone_bad_px: u64,
    pub route_visible_at_rest: u64,
    pub pass: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MeshAtlasGate {
    pub bad_indices: u64,
    pub degenerate_triangles: u64,
    pub uv_outside_rect: u64,
    pub atlas_mismatch_px: u64,
    pub pass: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LayerReport {
    pub id: String,
    pub completion_state: String,
    pub source_px: u64,
    pub extension_px: u64,
    pub route_px: u64,
    pub incomplete_px: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Report {
    pub pass: bool,
    pub source_fidelity: Count2,
    pub recomposite: RecompositeGate,
    pub confinement: ConfinementGate,
    pub mesh_atlas: MeshAtlasGate,
    pub layers: Vec<LayerReport>,
}

/// Smallest grid cell (px) whose vertex count over a w×h crop fits
/// the consumer's 32,767-vertex cap.
pub fn min_cell_px(w: u32, h: u32) -> u32 {
    let mut c = 1u32;
    loop {
        let nx = w.div_ceil(c);
        let ny = h.div_ceil(c);
        if (nx as u64 + 1) * (ny as u64 + 1) <= 32_767 {
            return c;
        }
        c += 1;
    }
}

/// (positions, triangles as index triples, uvs) for one layer mesh.
type MeshData = (Vec<[f64; 2]>, Vec<[u32; 3]>, Vec<[f64; 2]>);

/// Build a layer's grid mesh in crop-local coordinates plus the
/// atlas UVs for its placed rect.
pub fn build_mesh(
    layer: &LayerSpec,
    crop: [u32; 4],
    atlas_rect: [u32; 4],
    page_size: [u32; 2],
) -> Result<MeshData> {
    let (cw, ch) = (crop[2], crop[3]);
    let min = min_cell_px(cw, ch);
    if layer.mesh.cell_px < min {
        return Err(Error::named(
            "MESH_VERTEX_CAP",
            format!(
                "layer {:?}: cell_px {} over a {cw}x{ch} crop exceeds the 32767-vertex cap; minimum cell_px is {min}",
                layer.id, layer.mesh.cell_px
            ),
        ));
    }
    let cell = layer.mesh.cell_px;
    let mut xs: Vec<u32> = (0..cw).step_by(cell as usize).collect();
    if *xs.last().unwrap() != cw {
        xs.push(cw);
    }
    let mut ys: Vec<u32> = (0..ch).step_by(cell as usize).collect();
    if *ys.last().unwrap() != ch {
        ys.push(ch);
    }
    let (nx, ny) = (xs.len(), ys.len());
    let mut vertices = Vec::with_capacity(nx * ny);
    let mut uvs = Vec::with_capacity(nx * ny);
    for &ly in &ys {
        for &lx in &xs {
            vertices.push([crop[0] as f64 + lx as f64, crop[1] as f64 + ly as f64]);
            uvs.push([
                (atlas_rect[0] as f64 + lx as f64) / page_size[0] as f64,
                (atlas_rect[1] as f64 + ly as f64) / page_size[1] as f64,
            ]);
        }
    }
    let mut triangles = Vec::new();
    for j in 0..ny - 1 {
        for i in 0..nx - 1 {
            let a = (j * nx + i) as u32;
            let b = a + 1;
            let c = a + nx as u32;
            let d = c + 1;
            triangles.push([a, c, b]);
            triangles.push([b, c, d]);
        }
    }
    Ok((vertices, triangles, uvs))
}

fn class_name(c: LayerClass) -> &'static str {
    match c {
        LayerClass::Identity => "identity",
        LayerClass::Standard => "standard",
        LayerClass::Plate => "plate",
    }
}

/// Compile a spec into a package directory. Refuses (by name) on
/// any validation failure; on success the package's own `verify`
/// report is written into it and returned.
pub fn compile(spec_path: &Path, out_dir: &Path) -> Result<Report> {
    let (spec, raw_spec) = Spec::load(spec_path)?;
    let spec_dir = Spec::dir_of(spec_path);
    let source = validate_spec_full(&spec, &spec_dir)?;
    let works = all_work(&spec, &spec_dir, &source)?;
    let (w, h) = (spec.source.width, spec.source.height);

    // Atlas planning: shelf pack in draw order.
    let widest = works.iter().map(|wk| wk.crop[2]).max().unwrap_or(1);
    let mut page = 1u32;
    while page < widest {
        page *= 2;
    }
    if page > 4096 {
        return Err(Error::named(
            "ATLAS_PAGE_TOO_NARROW",
            format!("widest layer crop is {widest}px; atlas page cap is 4096"),
        ));
    }
    let page_size = [page, page];
    struct Placement {
        page: usize,
        rect: [u32; 4],
    }
    let mut placements: Vec<Placement> = Vec::new();
    let (mut cx, mut cy, mut shelf_h, mut page_idx) = (0u32, 0u32, 0u32, 0usize);
    for work in &works {
        let (lw, lh) = (work.crop[2], work.crop[3]);
        if lh > page {
            return Err(Error::named(
                "ATLAS_PAGE_TOO_NARROW",
                format!("layer crop height {lh}px exceeds atlas page {page}px"),
            ));
        }
        if cx + lw > page {
            cx = 0;
            cy += shelf_h + 2;
            shelf_h = 0;
        }
        if cy + lh > page {
            page_idx += 1;
            cx = 0;
            cy = 0;
            shelf_h = 0;
        }
        placements.push(Placement {
            page: page_idx,
            rect: [cx, cy, lw, lh],
        });
        cx += lw + 2;
        shelf_h = shelf_h.max(lh);
    }
    let page_count = page_idx + 1;

    // Write the package.
    if out_dir.exists() {
        return Err(Error::named(
            "OUTPUT_EXISTS",
            format!(
                "{} already exists; refusing to overwrite",
                out_dir.display()
            ),
        ));
    }
    let layers_dir = out_dir.join("layers");
    let prov_dir = out_dir.join("provenance");
    let mesh_dir = out_dir.join("meshes");
    for d in [out_dir, &layers_dir, &prov_dir, &mesh_dir] {
        std::fs::create_dir_all(d).map_err(|e| crate::io_err("create package dir", e))?;
    }
    let mut pages: Vec<Img> = (0..page_count).map(|_| Img::new(page, page)).collect();
    let mut manifest_layers = Vec::new();
    let mut composite = Img::new(w, h);
    for (i, (layer, work)) in spec.layers.iter().zip(&works).enumerate() {
        let [cx0, cy0, cw, ch] = work.crop;
        let crop_img = work.art.crop(cx0, cy0, cw, ch);
        let crop_prov = work.provenance.crop(cx0, cy0, cw, ch);
        let layer_file = format!("layers/{}.png", layer.id);
        let prov_file = format!("provenance/{}.png", layer.id);
        crop_img.save(&out_dir.join(&layer_file))?;
        crop_prov.save_rgba(&out_dir.join(&prov_file))?;
        let pl = &placements[i];
        pages[pl.page].blit(&crop_img, pl.rect[0], pl.rect[1]);
        let (vertices, triangles, uvs) = build_mesh(layer, work.crop, pl.rect, page_size)?;
        let mesh = MeshFile {
            layer: layer.id.clone(),
            vertices,
            triangles,
            uvs,
            pivot: layer.mesh.pivot,
        };
        let mesh_file = format!("meshes/{}.json", layer.id);
        let mesh_json = serde_json::to_string_pretty(&mesh)
            .map_err(|e| crate::json_err("serialise mesh", e))?;
        std::fs::write(out_dir.join(&mesh_file), mesh_json)
            .map_err(|e| crate::io_err("write mesh", e))?;
        composite_over(&mut composite, &crop_img, cx0, cy0);
        manifest_layers.push(ManifestLayer {
            id: layer.id.clone(),
            group: layer.group.clone(),
            class: class_name(layer.class).to_string(),
            draw_index: i,
            crop: work.crop,
            atlas_page: pl.page,
            atlas_rect: pl.rect,
            pivot: layer.mesh.pivot,
            swap_set: layer.swap_set.clone(),
            completion_state: work.state.clone(),
            provenance: ProvCounts {
                source: crop_prov.count(PROV_SOURCE),
                extension: crop_prov.count(PROV_EXTENSION),
                route: crop_prov.count(PROV_ROUTE),
                transparent: crop_prov.count(PROV_NONE),
            },
            incomplete_px: work.incomplete_px,
            mesh_file,
            layer_file,
            provenance_file: prov_file,
        });
    }
    let mut page_names = Vec::new();
    for (pi, page_img) in pages.iter().enumerate() {
        let name = format!("atlas-{pi}.png");
        page_img.save(&out_dir.join(&name))?;
        page_names.push(name);
    }
    composite.save(&out_dir.join("composite.png"))?;
    std::fs::write(out_dir.join("spec.json"), &raw_spec)
        .map_err(|e| crate::io_err("write spec copy", e))?;
    let manifest = Manifest {
        format: crate::PACKAGE_FORMAT.to_string(),
        name: spec.name.clone(),
        source_sha256: spec.source.sha256.clone(),
        spec_sha256: sha256_hex(&raw_spec),
        canvas: [w, h],
        atlas_page_size: page_size,
        atlas_pages: page_names,
        layers: manifest_layers,
    };
    let manifest_json = serde_json::to_string_pretty(&manifest)
        .map_err(|e| crate::json_err("serialise manifest", e))?;
    std::fs::write(out_dir.join("layerset.json"), manifest_json)
        .map_err(|e| crate::io_err("write manifest", e))?;

    let report = verify_package(out_dir, &spec.resolve(&spec_dir, &spec.source.path))?;
    let report_json = serde_json::to_string_pretty(&report)
        .map_err(|e| crate::json_err("serialise report", e))?;
    std::fs::write(out_dir.join("report.json"), report_json)
        .map_err(|e| crate::io_err("write report", e))?;
    if !report.pass {
        return Err(Error::named(
            "VERIFY_FAILED",
            "the compiled package failed its own verification gates; see report.json in the package",
        ));
    }
    Ok(report)
}

/// Load a package manifest from a package directory.
pub fn load_manifest(pkg_dir: &Path) -> Result<Manifest> {
    let raw = std::fs::read(pkg_dir.join("layerset.json"))
        .map_err(|e| crate::io_err("read layerset.json", e))?;
    serde_json::from_slice(&raw).map_err(|e| crate::json_err("parse layerset.json", e))
}

/// Load the package's own spec copy.
pub fn load_package_spec(pkg_dir: &Path) -> Result<Spec> {
    let raw = std::fs::read(pkg_dir.join("spec.json"))
        .map_err(|e| crate::io_err("read package spec copy", e))?;
    serde_json::from_slice(&raw).map_err(|e| crate::json_err("parse package spec copy", e))
}

/// The proving gates, measured over a written package.
pub fn verify_package(pkg_dir: &Path, source_path: &Path) -> Result<Report> {
    let manifest = load_manifest(pkg_dir)?;
    let spec = load_package_spec(pkg_dir)?;
    let source_bytes = std::fs::read(source_path).map_err(|e| crate::io_err("read source", e))?;
    if sha256_hex(&source_bytes) != manifest.source_sha256 {
        return Err(Error::named(
            "SOURCE_HASH_MISMATCH",
            "the supplied source does not hash to the package's source pin",
        ));
    }
    let source = Img::load(source_path)?;
    let (w, h) = (manifest.canvas[0], manifest.canvas[1]);
    let zones = spec.identity_zone_canvas(pkg_dir)?;
    let ignore = crate::spec::rasterize(&spec.ignore, w, h);

    // Full-canvas reconstructions per layer.
    struct Loaded {
        art: Img,
        prov: Mask,
        ml: ManifestLayer,
    }
    let mut loaded: Vec<Loaded> = Vec::new();
    for ml in &manifest.layers {
        let crop_img = Img::load(&pkg_dir.join(&ml.layer_file))?;
        let crop_prov = Mask::load_rgba(&pkg_dir.join(&ml.provenance_file))?;
        let mut art = Img::new(w, h);
        let mut prov = Mask::new(w, h);
        art.blit(&crop_img, ml.crop[0], ml.crop[1]);
        for y in 0..ml.crop[3] {
            for x in 0..ml.crop[2] {
                prov.set(ml.crop[0] + x, ml.crop[1] + y, crop_prov.get(x, y));
            }
        }
        loaded.push(Loaded {
            art,
            prov,
            ml: ml.clone(),
        });
    }

    // Source fidelity.
    let mut fidelity = Count2::default();
    for l in &loaded {
        for y in 0..h {
            for x in 0..w {
                if l.prov.get(x, y) == PROV_SOURCE {
                    fidelity.checked += 1;
                    let a = l.art.get(x, y);
                    let s = source.get(x, y);
                    if a[0] != s[0] || a[1] != s[1] || a[2] != s[2] || s[3] == 0 {
                        fidelity.bad += 1;
                    }
                }
            }
        }
    }

    // Recomposite (stored composite vs source).
    let composite = Img::load(&pkg_dir.join("composite.png"))?;
    let mut recomp = RecompositeGate::default();
    for y in 0..h {
        for x in 0..w {
            let s = source.get(x, y);
            if s[3] == 0 {
                continue;
            }
            let c = composite.get(x, y);
            if c[3] == 0 {
                if ignore.get(x, y) == 0 {
                    recomp.unclaimed += 1;
                }
                continue;
            }
            recomp.claimed += 1;
            let max_delta = (0..4)
                .map(|ch| (c[ch] as i32 - s[ch] as i32).abs())
                .max()
                .unwrap();
            if max_delta == 0 {
                recomp.exact += 1;
            }
            if max_delta <= 1 {
                recomp.within1 += 1;
            }
        }
    }
    recomp.pass = recomp.unclaimed == 0
        && recomp.within1 == recomp.claimed
        && (recomp.claimed == 0 || (recomp.exact as f64) >= 0.9999 * (recomp.claimed as f64));

    // Confinement.
    let mut conf = ConfinementGate::default();
    for (i, l) in loaded.iter().enumerate() {
        for y in 0..h {
            for x in 0..w {
                let p = l.prov.get(x, y);
                if p == PROV_EXTENSION || p == PROV_ROUTE {
                    if l.ml.class == "identity" {
                        conf.identity_layer_bad_px += 1;
                    }
                    if zones.get(x, y) > 0 {
                        conf.identity_zone_bad_px += 1;
                    }
                }
                if p == PROV_ROUTE {
                    let hidden = loaded
                        .iter()
                        .skip(i + 1)
                        .any(|above| above.art.get(x, y)[3] >= OPAQUE_ALPHA);
                    if !hidden {
                        conf.route_visible_at_rest += 1;
                    }
                }
            }
        }
    }
    conf.pass = conf.identity_layer_bad_px == 0
        && conf.identity_zone_bad_px == 0
        && conf.route_visible_at_rest == 0;

    // Mesh / atlas.
    let mut ma = MeshAtlasGate::default();
    let pages: Vec<Img> = manifest
        .atlas_pages
        .iter()
        .map(|p| Img::load(&pkg_dir.join(p)))
        .collect::<Result<Vec<_>>>()?;
    for l in &loaded {
        let mesh_raw = std::fs::read(pkg_dir.join(&l.ml.mesh_file))
            .map_err(|e| crate::io_err("read mesh", e))?;
        let mesh: MeshFile =
            serde_json::from_slice(&mesh_raw).map_err(|e| crate::json_err("parse mesh", e))?;
        let nv = mesh.vertices.len() as u32;
        for tri in &mesh.triangles {
            for &idx in tri {
                if idx >= nv {
                    ma.bad_indices += 1;
                }
            }
            if tri.iter().all(|&idx| idx < nv) {
                let [a, b, c] = [
                    mesh.vertices[tri[0] as usize],
                    mesh.vertices[tri[1] as usize],
                    mesh.vertices[tri[2] as usize],
                ];
                let area2 = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
                if area2 == 0.0 {
                    ma.degenerate_triangles += 1;
                }
            }
        }
        let [pw, ph] = manifest.atlas_page_size;
        let [rx, ry, rw, rh] = l.ml.atlas_rect;
        for uv in &mesh.uvs {
            let (x0, x1) = (rx as f64 / pw as f64, (rx + rw) as f64 / pw as f64);
            let (y0, y1) = (ry as f64 / ph as f64, (ry + rh) as f64 / ph as f64);
            if uv[0] < x0 || uv[0] > x1 || uv[1] < y0 || uv[1] > y1 {
                ma.uv_outside_rect += 1;
            }
        }
        let page = &pages[l.ml.atlas_page];
        for y in 0..rh {
            for x in 0..rw {
                if page.get(rx + x, ry + y) != l.art.get(l.ml.crop[0] + x, l.ml.crop[1] + y) {
                    ma.atlas_mismatch_px += 1;
                }
            }
        }
    }
    ma.pass = ma.bad_indices == 0
        && ma.degenerate_triangles == 0
        && ma.uv_outside_rect == 0
        && ma.atlas_mismatch_px == 0;

    let layers = loaded
        .iter()
        .map(|l| LayerReport {
            id: l.ml.id.clone(),
            completion_state: l.ml.completion_state.clone(),
            source_px: l.prov.count(PROV_SOURCE),
            extension_px: l.prov.count(PROV_EXTENSION),
            route_px: l.prov.count(PROV_ROUTE),
            incomplete_px: l.ml.incomplete_px,
        })
        .collect::<Vec<_>>();
    let pass = fidelity.bad == 0 && recomp.pass && conf.pass && ma.pass;
    Ok(Report {
        pass,
        source_fidelity: fidelity,
        recomposite: recomp,
        confinement: conf,
        mesh_atlas: ma,
        layers,
    })
}

/// Resolve a path that may be absolute or package-relative.
pub fn pkg_path(pkg_dir: &Path, rel: &str) -> PathBuf {
    let p = Path::new(rel);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        pkg_dir.join(p)
    }
}
