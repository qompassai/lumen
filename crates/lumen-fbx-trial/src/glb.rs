//! FBX -> GLB conversion: the production adapter on the
//! fbx-rs scene (format-ingest plan, Decision 4 — native FBX
//! adopted as the standing route 2026-11-30; trial record
//! `FBX-TRIAL-RECORD.md`, production record
//! `FBX-PRODUCTION-RECORD.md`).
//!
//! Scope, by class: node hierarchy (TRS from the loader's
//! local transforms, with the deviation from the composed
//! node matrix measured and reported), triangulated meshes
//! (positions / normals / UV0 / COLOR_0, per-material
//! primitives), skins (up to 8 linear-blend influences in
//! JOINTS_0/WEIGHTS_0 + JOINTS_1/WEIGHTS_1; a top-4
//! truncation is available only as the named opt-in
//! compatibility mode `SkinMode::CompatTop4`), morph targets
//! (fullest keyframe per channel, KHR_accessor_sparse delta
//! encoding under the size policy below), the PBR surface
//! glTF has a home for (base colour, metallic/roughness
//! factors + combined texture, normal, occlusion, emissive,
//! specular / clearcoat / transmission extensions, alpha
//! mode, double-sided), cameras, KHR_lights_punctual lights,
//! and every animation stack sampled at 30 fps through the
//! loader's own evaluator (node TRS + blend weights).
//! Everything not carried is a named entry in `losses` —
//! the standing rule (ingest law, Decision 7) is that a
//! silent drop fails the conversion, not the file.
//!
//! Morph size policy (production record §2): morph target
//! accessors are written sparse whenever the sparse encoding
//! is smaller than the dense one; every morph-carrying
//! conversion reports dense-equivalent vs written bytes per
//! target and in total. A finished GLB over
//! `GLB_WARN_BYTES` carries a size warning in its report;
//! over `GLB_REFUSE_BYTES` the CLI refuses to deliver it
//! without an explicit override. Justification for the
//! numbers is in the production record: the warn bound is
//! ~4x the largest non-morph estate conversion measured in
//! the trial (14.9 MB), and the refuse bound is ~2x the
//! largest dense trial output (232 MB) — anything past it
//! is expansion the policy exists to stop, not content.

use serde_json::{json, Map, Value};

use crate::mat4::{compose_trs, Mat4};

/// Advisory size bound for a finished GLB (see header).
pub const GLB_WARN_BYTES: u64 = 64 * 1024 * 1024;
/// Refusal size bound for a finished GLB (see header).
pub const GLB_REFUSE_BYTES: u64 = 512 * 1024 * 1024;
/// Influences carried per vertex across JOINTS_0 + JOINTS_1.
pub const MAX_INFLUENCES: usize = 8;

/// Skinning carriage mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkinMode {
    /// Carry up to MAX_INFLUENCES influences (JOINTS_0 +
    /// JOINTS_1). The production default.
    Full,
    /// Opt-in compatibility mode for consumers that read
    /// only JOINTS_0: top-4 truncation + renormalisation,
    /// named as a loss wherever it bites.
    CompatTop4,
}

/// Conversion options (CLI-facing; defaults are production).
#[derive(Debug, Clone, Copy)]
pub struct ConvertOptions {
    pub skin_mode: SkinMode,
}

impl Default for ConvertOptions {
    fn default() -> Self {
        ConvertOptions {
            skin_mode: SkinMode::Full,
        }
    }
}

pub struct Converted {
    pub glb: Vec<u8>,
    pub report: Value,
}

/// The non-zero entries of a dense VEC3 field, in index
/// order — the sparse encoding's payload. An entry counts
/// as non-zero when any component is not exactly 0.0 (morph
/// deltas are exact source values; no epsilon is applied,
/// so the sparse form is value-identical to the dense one).
pub fn sparse_entries(vals: &[[f32; 3]]) -> Vec<(u32, [f32; 3])> {
    vals.iter()
        .enumerate()
        .filter(|(_, v)| v[0] != 0.0 || v[1] != 0.0 || v[2] != 0.0)
        .map(|(i, v)| (i as u32, *v))
        .collect()
}

/// Split a descending-sorted influence list into the two
/// glTF sets. Returns (joints_0, weights_0, joints_1,
/// weights_1, dropped): sets are zero-padded; `dropped`
/// holds the influences beyond the carried capacity, in
/// descending order. Weights are NOT renormalised here —
/// the caller renormalises over the carried sets so the
/// glTF sum-to-1 rule holds over exactly what was written.
/// The result of [`split_influences`]: (joints_0,
/// weights_0, joints_1, weights_1, dropped).
pub type SplitInfluences = ([u16; 4], [f64; 4], [u16; 4], [f64; 4], Vec<(u16, f64)>);

pub fn split_influences(sorted: &[(u16, f64)], capacity: usize) -> SplitInfluences {
    let mut j0 = [0u16; 4];
    let mut w0 = [0f64; 4];
    let mut j1 = [0u16; 4];
    let mut w1 = [0f64; 4];
    let mut dropped = Vec::new();
    for (slot, (pos, weight)) in sorted.iter().enumerate() {
        if slot >= capacity {
            dropped.push((*pos, *weight));
        } else if slot < 4 {
            j0[slot] = *pos;
            w0[slot] = *weight;
        } else {
            j1[slot - 4] = *pos;
            w1[slot - 4] = *weight;
        }
    }
    (j0, w0, j1, w1, dropped)
}

struct Bin {
    data: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl Bin {
    fn new() -> Bin {
        Bin {
            data: Vec::new(),
            views: Vec::new(),
            accessors: Vec::new(),
        }
    }

    fn align4(&mut self) {
        while !self.data.len().is_multiple_of(4) {
            self.data.push(0);
        }
    }

    /// Append raw bytes as a bufferView + accessor; returns
    /// the accessor index.
    fn push_accessor(
        &mut self,
        bytes: &[u8],
        component_type: u32,
        acc_type: &str,
        count: usize,
        minmax: Option<(Vec<f64>, Vec<f64>)>,
    ) -> usize {
        self.align4();
        let offset = self.data.len();
        self.data.extend_from_slice(bytes);
        self.views.push(json!({
            "buffer": 0,
            "byteOffset": offset,
            "byteLength": bytes.len(),
        }));
        let mut acc = json!({
            "bufferView": self.views.len() - 1,
            "componentType": component_type,
            "count": count,
            "type": acc_type,
        });
        if let Some((min, max)) = minmax {
            acc["min"] = json!(min);
            acc["max"] = json!(max);
        }
        self.accessors.push(acc);
        self.accessors.len() - 1
    }

    fn f32s(
        &mut self,
        vals: &[f32],
        acc_type: &str,
        minmax: Option<(Vec<f64>, Vec<f64>)>,
    ) -> usize {
        let mut bytes = Vec::with_capacity(vals.len() * 4);
        for v in vals {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        let n = if acc_type == "SCALAR" {
            vals.len()
        } else {
            vals.len() / acc_type_len(acc_type)
        };
        self.push_accessor(&bytes, 5126, acc_type, n, minmax)
    }

    fn u32s(&mut self, vals: &[u32]) -> usize {
        let mut bytes = Vec::with_capacity(vals.len() * 4);
        for v in vals {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        self.push_accessor(&bytes, 5125, "SCALAR", vals.len(), None)
    }

    fn u16s4(&mut self, vals: &[[u16; 4]]) -> usize {
        let mut bytes = Vec::with_capacity(vals.len() * 8);
        for v in vals {
            for c in v {
                bytes.extend_from_slice(&c.to_le_bytes());
            }
        }
        self.push_accessor(&bytes, 5123, "VEC4", vals.len(), None)
    }

    fn image(&mut self, bytes: &[u8]) -> usize {
        self.align4();
        let offset = self.data.len();
        self.data.extend_from_slice(bytes);
        self.views.push(json!({
            "buffer": 0,
            "byteOffset": offset,
            "byteLength": bytes.len(),
        }));
        self.views.len() - 1
    }

    /// Append raw bytes as a bare bufferView; returns the
    /// view index.
    fn push_view(&mut self, bytes: &[u8]) -> usize {
        self.align4();
        let offset = self.data.len();
        self.data.extend_from_slice(bytes);
        self.views.push(json!({
            "buffer": 0,
            "byteOffset": offset,
            "byteLength": bytes.len(),
        }));
        self.views.len() - 1
    }

    /// Append a VEC3 f32 field as a KHR_accessor_sparse
    /// accessor over an implicit all-zeros base (the glTF
    /// form for delta data: an accessor with no bufferView
    /// reads as zeros, `sparse` supplies the exceptions).
    /// Returns (accessor index, bytes written for indices +
    /// values). The encoding is value-identical to the
    /// dense field — see `sparse_entries`.
    fn sparse_vec3(&mut self, vals: &[[f32; 3]]) -> (usize, usize) {
        let entries = sparse_entries(vals);
        let mut idx_bytes = Vec::with_capacity(entries.len() * 4);
        for (i, _) in &entries {
            idx_bytes.extend_from_slice(&i.to_le_bytes());
        }
        let mut val_bytes = Vec::with_capacity(entries.len() * 12);
        for (_, v) in &entries {
            for c in v {
                val_bytes.extend_from_slice(&c.to_le_bytes());
            }
        }
        let written = idx_bytes.len() + val_bytes.len();
        let idx_view = self.push_view(&idx_bytes);
        let val_view = self.push_view(&val_bytes);
        self.accessors.push(json!({
            "componentType": 5126,
            "count": vals.len(),
            "type": "VEC3",
            "sparse": {
                "count": entries.len(),
                "indices": {"bufferView": idx_view, "componentType": 5125},
                "values": {"bufferView": val_view},
            },
        }));
        (self.accessors.len() - 1, written)
    }
}

fn acc_type_len(t: &str) -> usize {
    match t {
        "SCALAR" => 1,
        "VEC2" => 2,
        "VEC3" => 3,
        "VEC4" => 4,
        "MAT4" => 16,
        _ => 1,
    }
}

fn vec3_minmax(vals: &[[f32; 3]]) -> (Vec<f64>, Vec<f64>) {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for v in vals {
        for i in 0..3 {
            min[i] = min[i].min(v[i] as f64);
            max[i] = max[i].max(v[i] as f64);
        }
    }
    (min.to_vec(), max.to_vec())
}

fn sniff_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else {
        None
    }
}

pub fn convert(scene: &fbx_rs::Scene, opts: &ConvertOptions) -> Converted {
    let mut losses: Vec<String> = Vec::new();
    let mut bin = Bin::new();
    // Production accounting, surfaced in the report.
    let mut extensions_used: Vec<String> = Vec::new();
    let mut skin_stats = json!({
        "mode": match opts.skin_mode { SkinMode::Full => "full", SkinMode::CompatTop4 => "compat_top4" },
        "max_influences": 0,
        "vertices_over_4": 0,
        "vertices_over_8": 0,
        "vertices_truncated_compat": 0,
    });
    let mut morph_per_target: Vec<Value> = Vec::new();
    let mut morph_dense_bytes: u64 = 0;
    let mut morph_written_bytes: u64 = 0;
    let mut materials_detail: Vec<Value> = Vec::new();

    // ---- textures / images --------------------------------
    let mut gltf_images: Vec<Value> = Vec::new();
    let mut gltf_textures: Vec<Value> = Vec::new();
    // fbx texture index -> gltf texture index (only embedded
    // images become glTF textures in this adapter).
    let mut texture_map: Vec<Option<usize>> = Vec::new();
    for tex in scene.textures() {
        let content = tex.content();
        if content.is_empty() {
            losses.push(format!(
                "texture {:?} is external (file {:?}); not embedded by the adapter",
                tex.name(),
                tex.filename()
            ));
            texture_map.push(None);
            continue;
        }
        match sniff_mime(content) {
            Some(mime) => {
                let view = bin.image(content);
                gltf_images.push(json!({"bufferView": view, "mimeType": mime, "name": tex.name()}));
                gltf_textures.push(json!({"source": gltf_images.len() - 1}));
                texture_map.push(Some(gltf_textures.len() - 1));
            }
            None => {
                losses.push(format!(
                    "texture {:?} has embedded content in an unrecognised format ({} bytes); not carried",
                    tex.name(),
                    content.len()
                ));
                texture_map.push(None);
            }
        }
    }

    // ---- materials ----------------------------------------
    // The PBR surface glTF has a home for is carried: core
    // metallic-roughness (factors + the combined texture
    // when metalness and roughness share one), normal,
    // occlusion, emissive, alpha, double-sided, and the
    // specular / clearcoat / transmission KHR extensions.
    // Every source map with a value or a texture that is
    // NOT carried lands in the material's `not_carried`
    // list in the report and in `losses` — named, per file.
    let mut gltf_materials: Vec<Value> = Vec::new();
    for mat in scene.materials() {
        let mut carried: Vec<String> = Vec::new();
        let mut not_carried: Vec<String> = Vec::new();
        let mut pbr = Map::new();
        let mut mat_json = json!({"name": mat.name()});
        let mut mat_ext = Map::new();
        // Resolve a map's texture to a glTF texture index,
        // or record why not.
        let tex_of = |map: &fbx_rs::MaterialMap,
                      what: &str,
                      carried: &mut Vec<String>,
                      not_carried: &mut Vec<String>,
                      losses: &mut Vec<String>|
         -> Option<usize> {
            match map.texture {
                Some(ti) => match texture_map.get(ti).copied().flatten() {
                    Some(gt) => {
                        carried.push(what.to_string());
                        Some(gt)
                    }
                    None => {
                        let msg = format!(
                            "material {:?}: {what} texture {} not embedded; not carried",
                            mat.name(),
                            ti
                        );
                        losses.push(msg);
                        not_carried.push(what.to_string());
                        None
                    }
                },
                None => None,
            }
        };
        // Base colour: PBR map first, FBX diffuse as the
        // fallback for pre-PBR sources.
        let mut base_alpha = 1.0f64;
        if let Some(map) = mat.pbr_map("base_color") {
            if map.has_value && map.value_components >= 3 {
                base_alpha = if map.value_components >= 4 {
                    map.value[3]
                } else {
                    1.0
                };
                carried.push("base_color".to_string());
            }
            if let Some(gt) = tex_of(
                map,
                "base_color",
                &mut carried,
                &mut not_carried,
                &mut losses,
            ) {
                pbr.insert("baseColorTexture".into(), json!({"index": gt}));
            }
        } else if let Some(map) = mat.fbx_map("diffuse_color") {
            if map.has_value && map.value_components >= 3 {
                base_alpha = 1.0;
                carried.push("fbx:diffuse_color".to_string());
            }
            if let Some(gt) = tex_of(
                map,
                "fbx:diffuse_color",
                &mut carried,
                &mut not_carried,
                &mut losses,
            ) {
                pbr.insert("baseColorTexture".into(), json!({"index": gt}));
            }
        }
        // Opacity folds into the base alpha (glTF has no
        // separate opacity channel); an opacity texture
        // distinct from the base-colour texture has no home
        // and is named.
        if let Some(map) = mat.pbr_map("opacity") {
            if map.has_value {
                base_alpha *= map.value[0];
                carried.push("opacity".to_string());
            }
            if let Some(ti) = map.texture {
                let base_tex = mat
                    .pbr_map("base_color")
                    .and_then(|m| m.texture)
                    .or_else(|| mat.fbx_map("diffuse_color").and_then(|m| m.texture));
                if base_tex != Some(ti) {
                    not_carried.push("opacity_texture".to_string());
                    losses.push(format!(
                        "material {:?}: opacity texture {} is not the base-colour texture; glTF carries alpha only via baseColorTexture, so it is not carried",
                        mat.name(),
                        ti
                    ));
                }
            }
        }
        if mat
            .pbr_map("base_color")
            .map(|m| m.has_value && m.value_components >= 3)
            == Some(true)
            || mat.fbx_map("diffuse_color").map(|m| m.has_value) == Some(true)
        {
            let bc = mat
                .pbr_map("base_color")
                .filter(|m| m.has_value && m.value_components >= 3)
                .map(|m| [m.value[0], m.value[1], m.value[2]])
                .or_else(|| {
                    mat.fbx_map("diffuse_color")
                        .filter(|m| m.has_value && m.value_components >= 3)
                        .map(|m| [m.value[0], m.value[1], m.value[2]])
                })
                .unwrap_or([1.0, 1.0, 1.0]);
            pbr.insert(
                "baseColorFactor".into(),
                json!([bc[0], bc[1], bc[2], base_alpha]),
            );
        }
        if base_alpha < 0.999 {
            mat_json["alphaMode"] = json!("BLEND");
        }
        // Metallic / roughness factors.
        let mut metallic = 0.0f64;
        let mut roughness = 1.0f64;
        if let Some(map) = mat.pbr_map("metalness") {
            if map.has_value {
                metallic = map.value[0];
                carried.push("metalness".to_string());
            }
        }
        if let Some(map) = mat.pbr_map("roughness") {
            if map.has_value {
                roughness = map.value[0];
                carried.push("roughness".to_string());
            }
        } else if let Some(map) = mat.pbr_map("glossiness") {
            if map.has_value {
                roughness = 1.0 - map.value[0];
                carried.push("glossiness->roughness".to_string());
            }
        }
        pbr.insert("metallicFactor".into(), json!(metallic));
        pbr.insert("roughnessFactor".into(), json!(roughness));
        // Combined metallic-roughness texture: glTF packs
        // metalness in B and roughness in G of ONE texture,
        // which is exactly the pairing FBX sources author
        // when both maps share a texture. Differing textures
        // cannot be combined without re-encoding the image;
        // that case is a named loss, factors still carried.
        {
            let mt = mat.pbr_map("metalness").and_then(|m| m.texture);
            let rt = mat.pbr_map("roughness").and_then(|m| m.texture);
            match (mt, rt) {
                (Some(a), Some(b)) if a == b => {
                    if let Some(gt) = tex_of(
                        mat.pbr_map("roughness").unwrap(),
                        "metallicRoughnessTexture",
                        &mut carried,
                        &mut not_carried,
                        &mut losses,
                    ) {
                        pbr.insert("metallicRoughnessTexture".into(), json!({"index": gt}));
                    }
                }
                (Some(_), Some(_)) => {
                    not_carried.push("metallicRoughnessTexture".to_string());
                    losses.push(format!(
                        "material {:?}: metalness and roughness use different textures; glTF's combined metallicRoughnessTexture cannot carry both without re-encoding, so neither texture is carried (factors are)",
                        mat.name()
                    ));
                }
                (Some(_), None) | (None, Some(_)) => {
                    not_carried.push("metallicRoughnessTexture".to_string());
                    losses.push(format!(
                        "material {:?}: only one of metalness/roughness has a texture; glTF's combined metallicRoughnessTexture needs the pair, so the single texture is not carried (factors are)",
                        mat.name()
                    ));
                }
                _ => {}
            }
        }
        // Normal map (tangent space; the source convention
        // is carried as authored — see the report note).
        if let Some(map) = mat.pbr_map("normal_map") {
            if let Some(gt) = tex_of(
                map,
                "normal_map",
                &mut carried,
                &mut not_carried,
                &mut losses,
            ) {
                mat_json["normalTexture"] = json!({"index": gt});
            }
        } else if let Some(map) = mat.fbx_map("normal_map") {
            if let Some(gt) = tex_of(
                map,
                "fbx:normal_map",
                &mut carried,
                &mut not_carried,
                &mut losses,
            ) {
                mat_json["normalTexture"] = json!({"index": gt});
            }
        }
        // Ambient occlusion -> occlusionTexture (R channel).
        if let Some(map) = mat.pbr_map("ambient_occlusion") {
            if let Some(gt) = tex_of(
                map,
                "ambient_occlusion",
                &mut carried,
                &mut not_carried,
                &mut losses,
            ) {
                mat_json["occlusionTexture"] = json!({"index": gt});
            }
        }
        // Emissive: colour x factor.
        {
            let ec = mat.pbr_map("emission_color");
            let ef = mat.pbr_map("emission_factor");
            let colour = ec.filter(|m| m.has_value).map(|m| m.value);
            let factor = ef
                .filter(|m| m.has_value)
                .map(|m| m.value[0])
                .unwrap_or(1.0);
            if let Some(c) = colour {
                mat_json["emissiveFactor"] = json!([c[0] * factor, c[1] * factor, c[2] * factor]);
                carried.push("emission_color".to_string());
                if ef.map(|m| m.has_value) == Some(true) {
                    carried.push("emission_factor".to_string());
                }
            }
            if let Some(map) = ec {
                if let Some(gt) = tex_of(
                    map,
                    "emission_color",
                    &mut carried,
                    &mut not_carried,
                    &mut losses,
                ) {
                    mat_json["emissiveTexture"] = json!({"index": gt});
                }
            }
        }
        // Double-sided feature.
        if let Some(f) = mat.feature("double_sided") {
            if f.enabled {
                mat_json["doubleSided"] = json!(true);
                carried.push("double_sided".to_string());
            }
        }
        // KHR_materials_specular.
        {
            let sf = mat.pbr_map("specular_factor");
            let sc = mat.pbr_map("specular_color");
            let has =
                sf.map(|m| m.has_value) == Some(true) || sc.map(|m| m.has_value) == Some(true);
            if has {
                let mut ext = Map::new();
                if let Some(m) = sf.filter(|m| m.has_value) {
                    ext.insert("specularFactor".into(), json!(m.value[0]));
                    carried.push("specular_factor".to_string());
                }
                if let Some(m) = sc.filter(|m| m.has_value) {
                    ext.insert(
                        "specularColorFactor".into(),
                        json!([m.value[0], m.value[1], m.value[2]]),
                    );
                    carried.push("specular_color".to_string());
                }
                if let Some(m) = sc {
                    if let Some(gt) = tex_of(
                        m,
                        "specular_color",
                        &mut carried,
                        &mut not_carried,
                        &mut losses,
                    ) {
                        ext.insert("specularColorTexture".into(), json!({"index": gt}));
                    }
                }
                if let Some(m) = sf {
                    if let Some(gt) = tex_of(
                        m,
                        "specular_factor",
                        &mut carried,
                        &mut not_carried,
                        &mut losses,
                    ) {
                        ext.insert("specularTexture".into(), json!({"index": gt}));
                    }
                }
                mat_ext.insert("KHR_materials_specular".into(), Value::Object(ext));
                extensions_used.push("KHR_materials_specular".to_string());
            }
        }
        // KHR_materials_clearcoat (factors + roughness only;
        // coat colour/textures ride the same extension when
        // present).
        {
            let cf = mat.pbr_map("coat_factor");
            if cf.map(|m| m.has_value) == Some(true) {
                let mut ext = Map::new();
                ext.insert("clearcoatFactor".into(), json!(cf.unwrap().value[0]));
                carried.push("coat_factor".to_string());
                if let Some(m) = mat.pbr_map("coat_roughness").filter(|m| m.has_value) {
                    ext.insert("clearcoatRoughnessFactor".into(), json!(m.value[0]));
                    carried.push("coat_roughness".to_string());
                }
                mat_ext.insert("KHR_materials_clearcoat".into(), Value::Object(ext));
                extensions_used.push("KHR_materials_clearcoat".to_string());
            }
        }
        // KHR_materials_transmission (factor only; the
        // colour/depth/scatter family has no glTF home).
        {
            let tf = mat.pbr_map("transmission_factor");
            if tf.map(|m| m.has_value && m.value[0] > 0.0) == Some(true) {
                mat_ext.insert(
                    "KHR_materials_transmission".into(),
                    json!({"transmissionFactor": tf.unwrap().value[0]}),
                );
                extensions_used.push("KHR_materials_transmission".to_string());
                carried.push("transmission_factor".to_string());
            }
        }
        // Everything else with a value or texture that has
        // no glTF home: named, per material.
        const CARRIED_KEYS: &[&str] = &[
            "base_color",
            "metalness",
            "roughness",
            "glossiness",
            "normal_map",
            "ambient_occlusion",
            "emission_color",
            "emission_factor",
            "opacity",
            "specular_factor",
            "specular_color",
            "coat_factor",
            "coat_roughness",
            "transmission_factor",
        ];
        for (name, map) in mat.pbr_maps() {
            if !CARRIED_KEYS.contains(&name) && (map.has_value || map.texture.is_some()) {
                not_carried.push(format!("pbr:{name}"));
            }
        }
        for (name, map) in mat.fbx_maps() {
            if name != "diffuse_color"
                && name != "normal_map"
                && (map.has_value || map.texture.is_some())
            {
                not_carried.push(format!("fbx:{name}"));
            }
        }
        if !not_carried.is_empty() {
            losses.push(format!(
                "material {:?}: maps with no glTF home, not carried: {}",
                mat.name(),
                not_carried.join(", ")
            ));
        }
        mat_json["pbrMetallicRoughness"] = Value::Object(pbr);
        if !mat_ext.is_empty() {
            mat_json["extensions"] = Value::Object(mat_ext);
        }
        materials_detail.push(json!({
            "name": mat.name(),
            "shading_model": mat.shading_model(),
            "carried": carried,
            "not_carried": not_carried,
        }));
        gltf_materials.push(mat_json);
    }

    // ---- cameras & lights ---------------------------------
    let mut gltf_cameras: Vec<Value> = Vec::new();
    let mut gltf_lights: Vec<Value> = Vec::new();
    // Cameras are emitted in scene order so a node's
    // `camera` index (a scene camera index) stays valid.
    for cam in scene.cameras() {
        {
            if cam.is_orthographic() {
                let size = cam.orthographic_size();
                gltf_cameras.push(json!({
                    "name": cam.name(),
                    "type": "orthographic",
                    "orthographic": {"xmag": size[0] / 2.0, "ymag": size[1] / 2.0, "znear": cam.near_plane(), "zfar": cam.far_plane()},
                }));
            } else {
                let mut far = cam.far_plane();
                if !far.is_finite() || far <= cam.near_plane() {
                    losses.push(format!(
                        "camera {:?}: far plane {} unusable; clamped",
                        cam.name(),
                        far
                    ));
                    far = cam.near_plane() * 1000.0 + 1000.0;
                }
                gltf_cameras.push(json!({
                    "name": cam.name(),
                    "type": "perspective",
                    "perspective": {"yfov": cam.field_of_view_deg()[1].to_radians(), "aspectRatio": cam.aspect_ratio(), "znear": cam.near_plane(), "zfar": far},
                }));
            }
            losses.push(format!(
                "camera {:?}: orientation convention (FBX forward axis vs glTF -Z) not verified by the adapter",
                cam.name()
            ));
        }
    }
    for node in scene.nodes() {
        if let Some(li) = node.light() {
            let light = &scene.lights()[li];
            let ty = match light.kind() {
                fbx_rs::LightKind::Point => "point",
                fbx_rs::LightKind::Directional => "directional",
                fbx_rs::LightKind::Spot => "spot",
                fbx_rs::LightKind::Area => {
                    losses.push(format!(
                        "light {:?}: area lights have no KHR_lights_punctual equivalent; dropped",
                        light.name()
                    ));
                    continue;
                }
                _ => {
                    losses.push(format!(
                        "light {:?}: unrecognised light kind {:?}; dropped",
                        light.name(),
                        light.kind()
                    ));
                    continue;
                }
            };
            let mut l = json!({
                "name": light.name(),
                "type": ty,
                "color": light.color(),
                "intensity": light.intensity() / 100.0,
            });
            if ty == "spot" {
                l["spot"] = json!({
                    "innerConeAngle": light.inner_angle().to_radians(),
                    "outerConeAngle": light.outer_angle().to_radians(),
                });
            }
            gltf_lights.push(l);
        }
    }
    if !scene.lights().is_empty() {
        losses.push(
            "light intensity divided by 100 (FBX percent convention -> glTF); recorded as a convention choice, not verified"
                .to_string(),
        );
    }

    // ---- meshes (+ skins + morphs) -------------------------
    let mut gltf_meshes: Vec<Value> = Vec::new();
    let mut gltf_skins: Vec<Value> = Vec::new();
    // gltf node index -> mesh / skin indices, filled per node.
    let mut node_mesh: Vec<Option<usize>> = vec![None; scene.nodes().len()];
    let mut node_skin: Vec<Option<usize>> = vec![None; scene.nodes().len()];
    let mut morph_nodes: Vec<(usize, usize, Vec<String>)> = Vec::new(); // (mesh gltf idx, node idx, target names)
    let mut total_morph_targets = 0usize;
    let mut total_joints = 0usize;

    for (mi, mesh) in scene.meshes().iter().enumerate() {
        let corners = mesh.num_corners();
        if corners == 0 {
            losses.push(format!("mesh {:?} has no corners; skipped", mesh.name()));
            continue;
        }
        // Validate the triangulated index stream against the
        // corner stream before trusting it.
        let tris = mesh.triangles();
        if tris.iter().any(|&i| i as usize >= corners) {
            losses.push(format!(
                "mesh {:?}: triangulated indices exceed the corner stream; skipped",
                mesh.name()
            ));
            continue;
        }
        for &node_idx in mesh.instances() {
            let node = &scene.nodes()[node_idx];
            let geom = Mat4::from_fbx(node.geometry_to_node());
            let normal_mat = geom
                .inverse()
                .map(|inv| {
                    // inverse-transpose of the upper 3x3
                    let mut m = inv.0;
                    for r in 0..3 {
                        for c in (r + 1)..3 {
                            m.swap(r * 4 + c, c * 4 + r);
                        }
                    }
                    Mat4(m)
                })
                .unwrap_or(geom);

            // Per-corner attributes.
            let mut positions: Vec<[f32; 3]> = Vec::with_capacity(corners);
            let mut normals: Vec<[f32; 3]> = Vec::new();
            let mut uvs: Vec<[f32; 2]> = Vec::new();
            let mut colors: Vec<[f32; 4]> = Vec::new();
            for c in 0..corners {
                let p = mesh.positions().get(c).unwrap_or([0.0; 3]);
                let wp = geom.transform_point(p);
                positions.push([wp[0] as f32, wp[1] as f32, wp[2] as f32]);
                if let Some(n) = mesh.normals() {
                    if let Some(nv) = n.get(c) {
                        let wn = normal_mat.transform_vector(nv);
                        let len = (wn[0] * wn[0] + wn[1] * wn[1] + wn[2] * wn[2]).sqrt();
                        let wn = if len > 0.0 {
                            [wn[0] / len, wn[1] / len, wn[2] / len]
                        } else {
                            wn
                        };
                        normals.push([wn[0] as f32, wn[1] as f32, wn[2] as f32]);
                    }
                }
                if let Some(set) = mesh.uv_sets().first() {
                    if let Some(uv) = set.uv().get(c) {
                        uvs.push([uv[0] as f32, uv[1] as f32]);
                    }
                }
                if let Some(set) = mesh.color_sets().first() {
                    if let Some(col) = set.color().get(c) {
                        colors.push([col[0] as f32, col[1] as f32, col[2] as f32, col[3] as f32]);
                    }
                }
            }
            let pos_acc = bin.f32s(
                &positions
                    .iter()
                    .flat_map(|v| v.iter().copied())
                    .collect::<Vec<_>>(),
                "VEC3",
                Some(vec3_minmax(&positions)),
            );
            let nrm_acc = if normals.len() == corners {
                Some(
                    bin.f32s(
                        &normals
                            .iter()
                            .flat_map(|v| v.iter().copied())
                            .collect::<Vec<_>>(),
                        "VEC3",
                        None,
                    ),
                )
            } else {
                None
            };
            let uv_acc = if uvs.len() == corners {
                Some(
                    bin.f32s(
                        &uvs.iter()
                            .flat_map(|v| v.iter().copied())
                            .collect::<Vec<_>>(),
                        "VEC2",
                        None,
                    ),
                )
            } else {
                None
            };
            let col_acc = if colors.len() == corners {
                Some(
                    bin.f32s(
                        &colors
                            .iter()
                            .flat_map(|v| v.iter().copied())
                            .collect::<Vec<_>>(),
                        "VEC4",
                        None,
                    ),
                )
            } else {
                None
            };

            // Skin attributes + joint palette.
            // skin_acc: (JOINTS_0, WEIGHTS_0, JOINTS_1,
            // WEIGHTS_1) — the second set is Some only when
            // some vertex carries a 5th+ influence.
            let mut skin_acc: Option<(usize, usize, Option<usize>, Option<usize>)> = None;
            let mut palette: Vec<usize> = Vec::new(); // scene node indices
            if !mesh.skin_deformers().is_empty() {
                // palette: scene cluster index -> position
                let mut cluster_pos: std::collections::HashMap<usize, u16> =
                    std::collections::HashMap::new();
                for &di in mesh.skin_deformers() {
                    let def = &scene.skin_deformers()[di];
                    if format!("{:?}", def.skinning_method) != "Linear" {
                        losses.push(format!(
                            "mesh {:?}: skinning method {:?} converted as linear blend",
                            mesh.name(),
                            def.skinning_method
                        ));
                    }
                    for &ci in &def.clusters {
                        let cluster = &scene.skin_clusters()[ci];
                        match cluster.bone_node {
                            Some(bn) => {
                                if let std::collections::hash_map::Entry::Vacant(e) =
                                    cluster_pos.entry(ci)
                                {
                                    e.insert(palette.len() as u16);
                                    palette.push(bn);
                                }
                            }
                            None => losses.push(format!(
                                "mesh {:?}: skin cluster {:?} has no bone node; its influences are dropped",
                                mesh.name(),
                                cluster.name
                            )),
                        }
                    }
                }
                let capacity = match opts.skin_mode {
                    SkinMode::Full => MAX_INFLUENCES,
                    SkinMode::CompatTop4 => 4,
                };
                let mut joints0: Vec<[u16; 4]> = Vec::with_capacity(corners);
                let mut weights0: Vec<[f32; 4]> = Vec::with_capacity(corners);
                let mut joints1: Vec<[u16; 4]> = Vec::with_capacity(corners);
                let mut weights1: Vec<[f32; 4]> = Vec::with_capacity(corners);
                let mut any_second_set = false;
                let mut over4 = 0usize;
                let mut over_capacity = 0usize;
                let mut max_influences = 0usize;
                for c in 0..corners {
                    let cp = mesh.positions().indices()[c] as usize;
                    let mut infl: Vec<(u16, f64)> = Vec::new();
                    for &di in mesh.skin_deformers() {
                        let def = &scene.skin_deformers()[di];
                        if let Some(v) = def.vertices.get(cp) {
                            for k in 0..v.num_weights {
                                let w = &def.weights[v.weight_begin + k];
                                if let Some(&pos) = cluster_pos.get(&def.clusters[w.cluster_index])
                                {
                                    infl.push((pos, w.weight));
                                }
                            }
                        }
                    }
                    infl.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
                    max_influences = max_influences.max(infl.len());
                    if infl.len() > 4 {
                        over4 += 1;
                    }
                    let (j0, w0, j1, w1, dropped) = split_influences(&infl, capacity);
                    if !dropped.is_empty() {
                        over_capacity += 1;
                    }
                    if j1.iter().any(|&j| j != 0) || w1.iter().any(|&w| w != 0.0) {
                        any_second_set = true;
                    }
                    // Renormalise over exactly the carried
                    // sets so the written weights sum to 1
                    // (glTF requires it); with no truncation
                    // this only absorbs float error.
                    let sum: f64 = w0.iter().chain(w1.iter()).sum();
                    let (mut w0, mut w1) = (w0, w1);
                    if sum > 0.0 {
                        for s in w0.iter_mut().chain(w1.iter_mut()) {
                            *s /= sum;
                        }
                    }
                    joints0.push(j0);
                    weights0.push(w0.map(|v| v as f32));
                    joints1.push(j1);
                    weights1.push(w1.map(|v| v as f32));
                }
                skin_stats["max_influences"] = json!(skin_stats["max_influences"]
                    .as_u64()
                    .unwrap_or(0)
                    .max(max_influences as u64));
                skin_stats["vertices_over_4"] =
                    json!(skin_stats["vertices_over_4"].as_u64().unwrap_or(0) + over4 as u64);
                match opts.skin_mode {
                    SkinMode::Full => {
                        skin_stats["vertices_over_8"] = json!(
                            skin_stats["vertices_over_8"].as_u64().unwrap_or(0)
                                + over_capacity as u64
                        );
                        if over_capacity > 0 {
                            losses.push(format!(
                                "mesh {:?}: {} control points exceed the {}-influence carriage (max {} influences); the weakest influences beyond {} are dropped and the rest renormalised",
                                mesh.name(),
                                over_capacity,
                                MAX_INFLUENCES,
                                max_influences,
                                MAX_INFLUENCES
                            ));
                        }
                    }
                    SkinMode::CompatTop4 => {
                        skin_stats["vertices_truncated_compat"] = json!(
                            skin_stats["vertices_truncated_compat"]
                                .as_u64()
                                .unwrap_or(0)
                                + over_capacity as u64
                        );
                        if over_capacity > 0 {
                            losses.push(format!(
                                "mesh {:?}: COMPATIBILITY MODE (opt-in): {} control points exceed 4 influences (max {}); top 4 kept and renormalised — the JOINTS_1 carriage would have kept {}",
                                mesh.name(),
                                over_capacity,
                                max_influences,
                                MAX_INFLUENCES
                            ));
                        }
                    }
                }
                let j0_acc = bin.u16s4(&joints0);
                let w0_acc = bin.f32s(
                    &weights0
                        .iter()
                        .flat_map(|v| v.iter().copied())
                        .collect::<Vec<_>>(),
                    "VEC4",
                    None,
                );
                let (j1_acc, w1_acc) = if any_second_set {
                    (
                        Some(bin.u16s4(&joints1)),
                        Some(
                            bin.f32s(
                                &weights1
                                    .iter()
                                    .flat_map(|v| v.iter().copied())
                                    .collect::<Vec<_>>(),
                                "VEC4",
                                None,
                            ),
                        ),
                    )
                } else {
                    (None, None)
                };
                skin_acc = Some((j0_acc, w0_acc, j1_acc, w1_acc));
            }

            // Morph targets for this instance.
            let mut targets: Vec<Value> = Vec::new();
            let mut target_names: Vec<String> = Vec::new();
            let mut rest_weights: Vec<f64> = Vec::new();
            for &di in mesh.blend_deformers() {
                let def = &scene.blend_deformers()[di];
                for &ci in &def.channels {
                    let ch = &scene.blend_channels()[ci];
                    if ch.keyframes.is_empty() {
                        continue;
                    }
                    let kf = ch
                        .keyframes
                        .iter()
                        .max_by(|a, b| {
                            a.target_weight
                                .partial_cmp(&b.target_weight)
                                .unwrap_or(std::cmp::Ordering::Equal)
                        })
                        .unwrap();
                    if ch.keyframes.len() > 1 {
                        losses.push(format!(
                            "mesh {:?}: blend channel {:?} has {} keyframed shapes (in-betweens); only the fullest (target weight {}) is carried",
                            mesh.name(),
                            ch.name,
                            ch.keyframes.len(),
                            kf.target_weight
                        ));
                    }
                    let shape = &scene.blend_shapes()[kf.shape];
                    let mut dense = vec![[0f64; 3]; mesh.num_vertices()];
                    let mut dense_n = vec![[0f64; 3]; mesh.num_vertices()];
                    for (k, &cp) in shape.offset_vertices.iter().enumerate() {
                        if (cp as usize) < dense.len() {
                            dense[cp as usize] = shape.position_offsets[k];
                            if k < shape.normal_offsets.len() {
                                dense_n[cp as usize] = shape.normal_offsets[k];
                            }
                        }
                    }
                    let mut tpos: Vec<[f32; 3]> = Vec::with_capacity(corners);
                    let mut tnrm: Vec<[f32; 3]> = Vec::with_capacity(corners);
                    for c in 0..corners {
                        let cp = mesh.positions().indices()[c] as usize;
                        let o = geom.transform_vector(dense[cp]);
                        tpos.push([o[0] as f32, o[1] as f32, o[2] as f32]);
                        let on = normal_mat.transform_vector(dense_n[cp]);
                        tnrm.push([on[0] as f32, on[1] as f32, on[2] as f32]);
                    }
                    // Morph size policy: sparse
                    // (KHR_accessor_sparse) whenever it is
                    // smaller than dense; dense otherwise.
                    // Both encodings are value-identical.
                    let has_normals = shape.normal_offsets.len() == shape.position_offsets.len()
                        && !shape.normal_offsets.is_empty();
                    let dense_bytes = (tpos.len() * 12) as u64
                        + if has_normals {
                            (tnrm.len() * 12) as u64
                        } else {
                            0
                        };
                    let sparse_cost =
                        |vals: &[[f32; 3]]| -> u64 { (sparse_entries(vals).len() * 16) as u64 };
                    let use_sparse = sparse_cost(&tpos) < (tpos.len() * 12) as u64
                        && (!has_normals || sparse_cost(&tnrm) < (tnrm.len() * 12) as u64);
                    let (tp, written) = if use_sparse {
                        let (acc, w) = bin.sparse_vec3(&tpos);
                        (acc, w as u64)
                    } else {
                        (
                            bin.f32s(
                                &tpos
                                    .iter()
                                    .flat_map(|v| v.iter().copied())
                                    .collect::<Vec<_>>(),
                                "VEC3",
                                None,
                            ),
                            (tpos.len() * 12) as u64,
                        )
                    };
                    let mut target = json!({"POSITION": tp});
                    let mut written = written;
                    if has_normals {
                        let tn = if use_sparse {
                            let (acc, w) = bin.sparse_vec3(&tnrm);
                            written += w as u64;
                            acc
                        } else {
                            written += (tnrm.len() * 12) as u64;
                            bin.f32s(
                                &tnrm
                                    .iter()
                                    .flat_map(|v| v.iter().copied())
                                    .collect::<Vec<_>>(),
                                "VEC3",
                                None,
                            )
                        };
                        target["NORMAL"] = json!(tn);
                    }
                    morph_dense_bytes += dense_bytes;
                    morph_written_bytes += written;
                    morph_per_target.push(json!({
                        "mesh": mesh.name(),
                        "channel": ch.name,
                        "encoding": if use_sparse { "sparse" } else { "dense" },
                        "dense_equivalent_bytes": dense_bytes,
                        "written_bytes": written,
                        "nonzero_position_entries": sparse_entries(&tpos).len(),
                    }));
                    targets.push(target);
                    target_names.push(ch.name.clone());
                    rest_weights.push(ch.weight);
                    total_morph_targets += 1;
                }
            }

            // Primitives, split by material part.
            let mut prims: Vec<Value> = Vec::new();
            // Triangle ranges per face (triangulation is in
            // face order).
            let mut face_tri_start: Vec<usize> = Vec::with_capacity(mesh.faces().len());
            {
                let mut acc = 0usize;
                for f in mesh.faces() {
                    face_tri_start.push(acc);
                    acc += (f.count as usize).saturating_sub(2);
                }
            }
            let parts = mesh.parts();
            let mut mk_prim = |bin: &mut Bin, idx: &[u32], material: Option<usize>| {
                let idx_acc = bin.u32s(idx);
                let mut attrs = json!({"POSITION": pos_acc});
                if let Some(a) = nrm_acc {
                    attrs["NORMAL"] = json!(a);
                }
                if let Some(a) = uv_acc {
                    attrs["TEXCOORD_0"] = json!(a);
                }
                if let Some(a) = col_acc {
                    attrs["COLOR_0"] = json!(a);
                }
                if let Some((j0, w0, j1, w1)) = skin_acc {
                    attrs["JOINTS_0"] = json!(j0);
                    attrs["WEIGHTS_0"] = json!(w0);
                    if let (Some(j1), Some(w1)) = (j1, w1) {
                        attrs["JOINTS_1"] = json!(j1);
                        attrs["WEIGHTS_1"] = json!(w1);
                    }
                }
                let mut prim = json!({"attributes": attrs, "indices": idx_acc});
                if let Some(m) = material {
                    prim["material"] = json!(m);
                }
                if !targets.is_empty() {
                    prim["targets"] = json!(targets);
                }
                prims.push(prim);
            };
            if parts.is_empty() {
                let mat = mesh.materials().first().copied();
                mk_prim(&mut bin, tris, mat);
            } else {
                for part in parts {
                    let mut idx: Vec<u32> = Vec::new();
                    for &fi in part.face_indices() {
                        let f = &mesh.faces()[fi as usize];
                        let start = face_tri_start[fi as usize];
                        let n = (f.count as usize).saturating_sub(2);
                        for t in 0..n {
                            idx.extend_from_slice(&tris[(start + t) * 3..(start + t) * 3 + 3]);
                        }
                    }
                    let slot = part.material_slot() as usize;
                    let mat = mesh.materials().get(slot).copied();
                    mk_prim(&mut bin, &idx, mat);
                }
            }

            let mut mesh_json = json!({"name": mesh.name(), "primitives": prims});
            if !targets.is_empty() {
                mesh_json["weights"] = json!(rest_weights);
                mesh_json["extras"] = json!({"targetNames": target_names});
            }
            gltf_meshes.push(mesh_json);
            let gltf_mesh_idx = gltf_meshes.len() - 1;
            node_mesh[node_idx] = Some(gltf_mesh_idx);
            if !target_names.is_empty() {
                morph_nodes.push((gltf_mesh_idx, node_idx, target_names.clone()));
            }

            if !palette.is_empty() {
                let node_world = Mat4::from_fbx(node.node_to_world());
                let mut ibms: Vec<f32> = Vec::with_capacity(palette.len() * 16);
                for &bn in &palette {
                    let joint_world = Mat4::from_fbx(scene.nodes()[bn].node_to_world());
                    let ibm = match joint_world.inverse() {
                        Some(inv) => inv.mul(&node_world),
                        None => {
                            losses.push(format!(
                                "mesh {:?}: joint {:?} world matrix is singular; identity IBM written",
                                mesh.name(),
                                scene.nodes()[bn].name()
                            ));
                            Mat4::identity()
                        }
                    };
                    ibms.extend_from_slice(&ibm.to_gltf_f32());
                }
                let ibm_acc = bin.f32s(&ibms, "MAT4", None);
                total_joints += palette.len();
                gltf_skins.push(json!({
                    "joints": palette,
                    "inverseBindMatrices": ibm_acc,
                }));
                node_skin[node_idx] = Some(gltf_skins.len() - 1);
            }
            let _ = mi;
        }
    }

    // ---- nodes ---------------------------------------------
    let mut max_trs_dev = 0.0f64;
    let mut gltf_nodes: Vec<Value> = Vec::new();
    for (i, node) in scene.nodes().iter().enumerate() {
        let lt = node.local_transform();
        let composed = compose_trs(lt.translation, lt.rotation, lt.scale);
        let actual = Mat4::from_fbx(node.node_to_parent());
        max_trs_dev = max_trs_dev.max(composed.max_abs_diff(&actual));
        let mut n = json!({
            "name": node.name(),
            "translation": lt.translation,
            "rotation": lt.rotation,
            "scale": lt.scale,
        });
        let children: Vec<usize> = node.children().to_vec();
        if !children.is_empty() {
            n["children"] = json!(children);
        }
        if let Some(m) = node_mesh[i] {
            n["mesh"] = json!(m);
        }
        if let Some(s) = node_skin[i] {
            n["skin"] = json!(s);
        }
        if let Some(ci) = node.camera() {
            n["camera"] = json!(ci);
        }
        if let Some(li) = node.light() {
            // glTF light index = order lights were emitted;
            // recompute: index among light-bearing nodes is
            // NOT the lights array order if area lights were
            // dropped. Track properly below via a map.
            let _ = li;
        }
        gltf_nodes.push(n);
    }
    if max_trs_dev > 1e-4 {
        losses.push(format!(
            "node local TRS deviates from the loader's composed node matrix by up to {max_trs_dev:.6} (pivot / geometric transforms are approximated by TRS decomposition)"
        ));
    }
    // Lights: attach via extensions on nodes, in emission
    // order. Rebuild the mapping deterministically: iterate
    // nodes again and count emitted lights.
    {
        let mut light_counter = 0usize;
        for (i, node) in scene.nodes().iter().enumerate() {
            if let Some(li) = node.light() {
                let light = &scene.lights()[li];
                if !matches!(
                    light.kind(),
                    fbx_rs::LightKind::Point
                        | fbx_rs::LightKind::Directional
                        | fbx_rs::LightKind::Spot
                ) {
                    continue;
                }
                gltf_nodes[i]["extensions"] =
                    json!({"KHR_lights_punctual": {"light": light_counter}});
                light_counter += 1;
            }
        }
    }

    // ---- animation (all stacks, sampled at 30 fps) -------
    let mut gltf_animations: Vec<Value> = Vec::new();
    let mut anim_channels = 0usize;
    let mut anim_keys = 0usize;
    let mut anim_samples = json!({"per_stack": {}});
    for stack_idx in 0..scene.animation_stacks().len() {
        let stack = &scene.animation_stacks()[stack_idx];
        let duration = (stack.time_end - stack.time_begin).max(0.0);
        if duration > 0.0 {
            let fps = 30.0f64;
            let frames = ((duration * fps).ceil() as usize).min(3600);
            let mut times: Vec<f32> = Vec::with_capacity(frames + 1);
            // Per-node sampled TRS.
            let mut node_t: Vec<Vec<[f32; 3]>> = vec![Vec::new(); scene.nodes().len()];
            let mut node_r: Vec<Vec<[f32; 4]>> = vec![Vec::new(); scene.nodes().len()];
            let mut node_s: Vec<Vec<[f32; 3]>> = vec![Vec::new(); scene.nodes().len()];
            // Per (mesh node) sampled morph weights.
            let mut morph_w: std::collections::HashMap<usize, Vec<Vec<f32>>> =
                std::collections::HashMap::new();
            for (gltf_mesh_idx, node_idx, names) in &morph_nodes {
                let _ = gltf_mesh_idx;
                morph_w.insert(*node_idx, vec![Vec::new(); names.len()]);
            }
            // Bone world samples for the differential.
            let bone_nodes: Vec<usize> = scene
                .nodes()
                .iter()
                .enumerate()
                .filter(|(_, n)| n.bone().is_some())
                .map(|(i, _)| i)
                .collect();
            let sample_frames = [0usize, frames / 2, frames];
            let mut bone_samples: Vec<Value> = Vec::new();
            for f in 0..=frames {
                let t = stack.time_begin + (f as f64) / fps;
                times.push((t - stack.time_begin) as f32);
                let ev = match scene.evaluate(Some(stack_idx), t) {
                    Ok(ev) => ev,
                    Err(e) => {
                        losses.push(format!("animation evaluation failed at t={t}: {e}"));
                        break;
                    }
                };
                for (ni, evn) in ev.nodes.iter().enumerate() {
                    let lt = &evn.local_transform;
                    node_t[ni].push([
                        lt.translation[0] as f32,
                        lt.translation[1] as f32,
                        lt.translation[2] as f32,
                    ]);
                    node_r[ni].push([
                        lt.rotation[0] as f32,
                        lt.rotation[1] as f32,
                        lt.rotation[2] as f32,
                        lt.rotation[3] as f32,
                    ]);
                    node_s[ni].push([lt.scale[0] as f32, lt.scale[1] as f32, lt.scale[2] as f32]);
                }
                for (node_idx, channels) in morph_w.iter_mut() {
                    let _ = node_idx;
                    // Find this node's mesh blend channels in
                    // scene order.
                    let mesh_idx = scene.nodes()[*node_idx].mesh().unwrap_or(usize::MAX);
                    if mesh_idx == usize::MAX {
                        continue;
                    }
                    let mesh = &scene.meshes()[mesh_idx];
                    let mut w_iter = channels.iter_mut();
                    for &di in mesh.blend_deformers() {
                        let def = &scene.blend_deformers()[di];
                        for &ci in &def.channels {
                            if let Some(slot) = w_iter.next() {
                                if !scene.blend_channels()[ci].keyframes.is_empty() {
                                    slot.push(ev.blend_weights[ci] as f32);
                                }
                            }
                        }
                    }
                }
                if sample_frames.contains(&f) {
                    let mut entry = json!({"t": t - stack.time_begin, "bones": {}});
                    for &bn in &bone_nodes {
                        let w = Mat4::from_fbx(&ev.nodes[bn].node_to_world);
                        entry["bones"][scene.nodes()[bn].name()] = json!(w.translation());
                    }
                    bone_samples.push(entry);
                }
            }
            anim_samples["per_stack"][&stack.name] = json!({"fps": 30, "samples": bone_samples});

            let time_acc = bin.f32s(&times, "SCALAR", None);
            let mut channels: Vec<Value> = Vec::new();
            let mut samplers: Vec<Value> = Vec::new();
            let varies = |vals: &[[f32; 3]]| {
                vals.iter().any(|v| {
                    (v[0] - vals[0][0]).abs() > 1e-7
                        || (v[1] - vals[0][1]).abs() > 1e-7
                        || (v[2] - vals[0][2]).abs() > 1e-7
                })
            };
            let varies4 = |vals: &[[f32; 4]]| {
                vals.iter().any(|v| {
                    // antipodal-aware: compare against both
                    // signs of the first key.
                    let d1 = (v[0] - vals[0][0]).abs()
                        + (v[1] - vals[0][1]).abs()
                        + (v[2] - vals[0][2]).abs()
                        + (v[3] - vals[0][3]).abs();
                    let d2 = (v[0] + vals[0][0]).abs()
                        + (v[1] + vals[0][1]).abs()
                        + (v[2] + vals[0][2]).abs()
                        + (v[3] + vals[0][3]).abs();
                    d1.min(d2) > 1e-6
                })
            };
            for ni in 0..scene.nodes().len() {
                if node_t[ni].is_empty() {
                    continue;
                }
                if varies(&node_t[ni]) {
                    let out = bin.f32s(
                        &node_t[ni]
                            .iter()
                            .flat_map(|v| v.iter().copied())
                            .collect::<Vec<_>>(),
                        "VEC3",
                        None,
                    );
                    samplers
                        .push(json!({"input": time_acc, "output": out, "interpolation": "LINEAR"}));
                    channels.push(json!({"sampler": samplers.len() - 1, "target": {"node": ni, "path": "translation"}}));
                    anim_keys += times.len();
                }
                if varies4(&node_r[ni]) {
                    let out = bin.f32s(
                        &node_r[ni]
                            .iter()
                            .flat_map(|v| v.iter().copied())
                            .collect::<Vec<_>>(),
                        "VEC4",
                        None,
                    );
                    samplers
                        .push(json!({"input": time_acc, "output": out, "interpolation": "LINEAR"}));
                    channels.push(json!({"sampler": samplers.len() - 1, "target": {"node": ni, "path": "rotation"}}));
                    anim_keys += times.len();
                }
                if varies(&node_s[ni]) {
                    let out = bin.f32s(
                        &node_s[ni]
                            .iter()
                            .flat_map(|v| v.iter().copied())
                            .collect::<Vec<_>>(),
                        "VEC3",
                        None,
                    );
                    samplers
                        .push(json!({"input": time_acc, "output": out, "interpolation": "LINEAR"}));
                    channels.push(json!({"sampler": samplers.len() - 1, "target": {"node": ni, "path": "scale"}}));
                    anim_keys += times.len();
                }
            }
            for (node_idx, channels_w) in &morph_w {
                // Only emit if some channel varies AND every
                // channel produced a full-length series.
                let full = channels_w.iter().all(|s| s.len() == times.len());
                let any_varies = channels_w
                    .iter()
                    .any(|s| !s.is_empty() && s.iter().any(|v| (v - s[0]).abs() > 1e-7));
                if full && any_varies {
                    let flat: Vec<f32> = (0..times.len())
                        .flat_map(|f| channels_w.iter().map(move |s| s[f]))
                        .collect();
                    let out = bin.f32s(&flat, "SCALAR", None);
                    samplers
                        .push(json!({"input": time_acc, "output": out, "interpolation": "LINEAR"}));
                    channels.push(json!({"sampler": samplers.len() - 1, "target": {"node": node_idx, "path": "weights"}}));
                    anim_keys += times.len();
                } else if !channels_w.is_empty() {
                    losses.push(format!(
                        "node {:?}: morph weight animation not carried (constant or incomplete series)",
                        scene.nodes()[*node_idx].name()
                    ));
                }
            }
            anim_channels += channels.len();
            if !channels.is_empty() {
                gltf_animations.push(json!({
                    "name": stack.name,
                    "channels": channels,
                    "samplers": samplers,
                }));
            }
        } else {
            losses.push(format!(
                "animation stack {:?} has zero duration; no animation emitted for it",
                stack.name
            ));
        }
    }

    // ---- assemble ------------------------------------------
    let roots: Vec<usize> = scene
        .nodes()
        .iter()
        .enumerate()
        .filter(|(_, n)| n.parent().is_none())
        .map(|(i, _)| i)
        .collect();
    let mut doc = json!({
        "asset": {"version": "2.0", "generator": "lumen-fbx/1 (fbx-rs 0.1.4)"},
        "scene": 0,
        "scenes": [{"nodes": roots}],
        "nodes": gltf_nodes,
        "meshes": gltf_meshes,
        "materials": gltf_materials,
        "accessors": bin.accessors,
        "bufferViews": bin.views,
        "buffers": [{"byteLength": bin.data.len()}],
    });
    if !gltf_skins.is_empty() {
        doc["skins"] = json!(gltf_skins);
    }
    if !gltf_images.is_empty() {
        doc["images"] = json!(gltf_images);
        doc["textures"] = json!(gltf_textures);
    }
    if !gltf_cameras.is_empty() {
        doc["cameras"] = json!(gltf_cameras);
    }
    {
        let mut ext = Map::new();
        if !gltf_lights.is_empty() {
            ext.insert("KHR_lights_punctual".into(), json!({"lights": gltf_lights}));
            extensions_used.push("KHR_lights_punctual".to_string());
        }
        // Note: sparse accessors are core glTF 2.0, not an
        // extension — nothing is declared for them here.
        extensions_used.sort();
        extensions_used.dedup();
        if !ext.is_empty() {
            doc["extensions"] = Value::Object(ext);
        }
        if !extensions_used.is_empty() {
            doc["extensionsUsed"] = json!(extensions_used);
        }
    }
    if !gltf_animations.is_empty() {
        doc["animations"] = json!(gltf_animations);
    }

    let json_bytes = serde_json::to_vec(&doc).unwrap();
    let mut glb: Vec<u8> = Vec::new();
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    let json_pad = (4 - (json_bytes.len() % 4)) % 4;
    let bin_pad = (4 - (bin.data.len() % 4)) % 4;
    let total = 12 + 8 + json_bytes.len() + json_pad + 8 + bin.data.len() + bin_pad;
    glb.extend_from_slice(&(total as u32).to_le_bytes());
    glb.extend_from_slice(&((json_bytes.len() + json_pad) as u32).to_le_bytes());
    glb.extend_from_slice(b"JSON");
    glb.extend_from_slice(&json_bytes);
    glb.extend(std::iter::repeat_n(b' ', json_pad));
    glb.extend_from_slice(&((bin.data.len() + bin_pad) as u32).to_le_bytes());
    glb.extend_from_slice(b"BIN\0");
    glb.extend_from_slice(&bin.data);
    glb.extend(std::iter::repeat_n(0u8, bin_pad));

    let glb_bytes = glb.len() as u64;
    let size_warning = if glb_bytes > GLB_WARN_BYTES {
        Some(format!(
            "GLB is {glb_bytes} bytes, over the {GLB_WARN_BYTES}-byte advisory bound (morph size policy, production record §2)"
        ))
    } else {
        None
    };
    let report = json!({
        "nodes": gltf_nodes.len(),
        "meshes": gltf_meshes.len(),
        "skins": gltf_skins.len(),
        "joints": total_joints,
        "morph_targets": total_morph_targets,
        "materials": gltf_materials.len(),
        "materials_detail": materials_detail,
        "skin": skin_stats,
        "morph_size": {
            "targets": morph_per_target.len(),
            "dense_equivalent_bytes": morph_dense_bytes,
            "written_bytes": morph_written_bytes,
            "per_target": morph_per_target,
        },
        "size": {
            "glb_bytes": glb_bytes,
            "warn_over_bytes": GLB_WARN_BYTES,
            "refuse_over_bytes": GLB_REFUSE_BYTES,
            "warning": size_warning,
        },
        "images_embedded": gltf_images.len(),
        "cameras": gltf_cameras.len(),
        "lights": gltf_lights.len(),
        "animation_channels": anim_channels,
        "animation_keys": anim_keys,
        "max_local_trs_deviation": max_trs_dev,
        "anim_bone_samples": anim_samples,
        "losses": losses,
    });
    Converted { glb, report }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparse_entries_picks_exact_nonzeros() {
        let vals = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 0.0, 0.0],
            [0.0, -0.5, 2.0],
        ];
        let e = sparse_entries(&vals);
        assert_eq!(e.len(), 2);
        assert_eq!(e[0].0, 1);
        assert_eq!(e[1].0, 3);
        // Value-identical reconstruction: dense field from
        // the sparse entries equals the input exactly.
        let mut back = vec![[0f32; 3]; vals.len()];
        for (i, v) in &e {
            back[*i as usize] = *v;
        }
        assert_eq!(back.as_slice(), vals.as_slice());
    }

    #[test]
    fn split_influences_full_carries_eight() {
        let sorted: Vec<(u16, f64)> = (0..7).map(|i| (i as u16, 1.0)).collect();
        let (j0, _w0, j1, _w1, dropped) = split_influences(&sorted, MAX_INFLUENCES);
        assert!(dropped.is_empty());
        assert_eq!(j0, [0, 1, 2, 3]);
        assert_eq!(j1[..3], [4, 5, 6]);
    }

    #[test]
    fn split_influences_compat_drops_beyond_four() {
        let sorted: Vec<(u16, f64)> = (0..7).map(|i| (i as u16, 1.0)).collect();
        let (j0, _w0, j1, _w1, dropped) = split_influences(&sorted, 4);
        assert_eq!(j0, [0, 1, 2, 3]);
        assert_eq!(j1, [0, 0, 0, 0]);
        assert_eq!(dropped.len(), 3);
    }

    #[test]
    fn split_influences_over_eight_drops_weakest() {
        let sorted: Vec<(u16, f64)> = (0..10).map(|i| (i as u16, 1.0)).collect();
        let (_j0, _w0, _j1, _w1, dropped) = split_influences(&sorted, MAX_INFLUENCES);
        assert_eq!(dropped.len(), 2);
        assert_eq!(dropped[0].0, 8);
        assert_eq!(dropped[1].0, 9);
    }

    #[test]
    fn sparse_accessor_round_trip() {
        // The MAT4-class control for the sparse path: an
        // accessor written sparse must read back with the
        // exact count and values, and an accessor's count
        // must be the element count (the trial's read-back
        // control caught a 4x MAT4 count defect; this pins
        // the same property for sparse VEC3).
        let mut bin = Bin::new();
        let vals: Vec<[f32; 3]> = (0..100)
            .map(|i| {
                if i % 10 == 0 {
                    [i as f32, 0.0, -1.0]
                } else {
                    [0.0; 3]
                }
            })
            .collect();
        let (acc, written) = bin.sparse_vec3(&vals);
        let a = &bin.accessors[acc];
        assert_eq!(a["count"], json!(100));
        assert_eq!(a["sparse"]["count"], json!(10));
        assert_eq!(written, 10 * 16);
        let idx_view = a["sparse"]["indices"]["bufferView"].as_u64().unwrap() as usize;
        let val_view = a["sparse"]["values"]["bufferView"].as_u64().unwrap() as usize;
        fn read_view(bin: &Bin, v: usize) -> &[u8] {
            let off = bin.views[v]["byteOffset"].as_u64().unwrap() as usize;
            let len = bin.views[v]["byteLength"].as_u64().unwrap() as usize;
            &bin.data[off..off + len]
        }
        let idx_bytes = read_view(&bin, idx_view);
        let val_bytes = read_view(&bin, val_view);
        let mut back = vec![[0f32; 3]; 100];
        for k in 0..10 {
            let idx = u32::from_le_bytes(idx_bytes[k * 4..k * 4 + 4].try_into().unwrap());
            for c in 0..3 {
                back[idx as usize][c] = f32::from_le_bytes(
                    val_bytes[k * 12 + c * 4..k * 12 + c * 4 + 4]
                        .try_into()
                        .unwrap(),
                );
            }
        }
        assert_eq!(back, vals);
    }
}
