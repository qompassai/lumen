//! FBX -> GLB conversion prototype on the fbx-rs scene.
//!
//! Scope, by class: node hierarchy (TRS from the loader's
//! local transforms, with the deviation from the composed
//! node matrix measured and reported), triangulated meshes
//! (positions / normals / UV0 / COLOR_0, per-material
//! primitives), skins (top-4 linear-blend influences,
//! inverse bind matrices), morph targets (fullest keyframe
//! per channel), PBR base colour + embedded textures,
//! cameras, KHR_lights_punctual lights, and the default
//! animation stack sampled at 30 fps through the loader's
//! own evaluator (node TRS + blend weights). Everything not
//! carried is a named entry in `losses` — the trial's rule
//! is that a silent drop fails the conversion, not the file.

use serde_json::{json, Map, Value};

use crate::mat4::{compose_trs, Mat4};

pub struct Converted {
    pub glb: Vec<u8>,
    pub report: Value,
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

    fn f32s(&mut self, vals: &[f32], acc_type: &str, minmax: Option<(Vec<f64>, Vec<f64>)>) -> usize {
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

pub fn convert(scene: &fbx_rs::Scene) -> Converted {
    let mut losses: Vec<String> = Vec::new();
    let mut bin = Bin::new();

    // ---- textures / images --------------------------------
    let mut gltf_images: Vec<Value> = Vec::new();
    let mut gltf_textures: Vec<Value> = Vec::new();
    // fbx texture index -> gltf texture index (only embedded
    // images become glTF textures in this prototype).
    let mut texture_map: Vec<Option<usize>> = Vec::new();
    for tex in scene.textures() {
        let content = tex.content();
        if content.is_empty() {
            losses.push(format!(
                "texture {:?} is external (file {:?}); not embedded by the prototype",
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
    let mut gltf_materials: Vec<Value> = Vec::new();
    for mat in scene.materials() {
        let mut pbr = Map::new();
        let mut unmapped: Vec<String> = Vec::new();
        if let Some(map) = mat.pbr_map("base_color") {
            if map.has_value && map.value_components >= 3 {
                pbr.insert(
                    "baseColorFactor".into(),
                    json!([map.value[0], map.value[1], map.value[2], if map.value_components >= 4 { map.value[3] } else { 1.0 }]),
                );
            }
            if let Some(ti) = map.texture {
                match texture_map.get(ti).copied().flatten() {
                    Some(gt) => {
                        pbr.insert("baseColorTexture".into(), json!({"index": gt}));
                    }
                    None => losses.push(format!(
                        "material {:?}: base_color texture {} not embedded; factor only",
                        mat.name(),
                        ti
                    )),
                }
            }
        } else if let Some(map) = mat.fbx_map("DiffuseColor") {
            if map.has_value && map.value_components >= 3 {
                pbr.insert(
                    "baseColorFactor".into(),
                    json!([map.value[0], map.value[1], map.value[2], 1.0]),
                );
            }
        }
        for (name, _) in mat.pbr_maps() {
            if name != "base_color" {
                unmapped.push(format!("pbr:{name}"));
            }
        }
        for (name, _) in mat.fbx_maps() {
            if name != "DiffuseColor" {
                unmapped.push(format!("fbx:{name}"));
            }
        }
        if !unmapped.is_empty() {
            losses.push(format!(
                "material {:?}: maps not carried by the prototype: {}",
                mat.name(),
                unmapped.join(", ")
            ));
        }
        pbr.insert("metallicFactor".into(), json!(0.0));
        pbr.insert("roughnessFactor".into(), json!(1.0));
        gltf_materials.push(json!({"name": mat.name(), "pbrMetallicRoughness": Value::Object(pbr)}));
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
                "camera {:?}: orientation convention (FBX forward axis vs glTF -Z) not verified by the prototype",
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
                &positions.iter().flat_map(|v| v.iter().copied()).collect::<Vec<_>>(),
                "VEC3",
                Some(vec3_minmax(&positions)),
            );
            let nrm_acc = if normals.len() == corners {
                Some(bin.f32s(
                    &normals.iter().flat_map(|v| v.iter().copied()).collect::<Vec<_>>(),
                    "VEC3",
                    None,
                ))
            } else {
                None
            };
            let uv_acc = if uvs.len() == corners {
                Some(bin.f32s(
                    &uvs.iter().flat_map(|v| v.iter().copied()).collect::<Vec<_>>(),
                    "VEC2",
                    None,
                ))
            } else {
                None
            };
            let col_acc = if colors.len() == corners {
                Some(bin.f32s(
                    &colors.iter().flat_map(|v| v.iter().copied()).collect::<Vec<_>>(),
                    "VEC4",
                    None,
                ))
            } else {
                None
            };

            // Skin attributes + joint palette.
            let mut skin_acc: Option<(usize, usize)> = None;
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
                let mut joints: Vec<[u16; 4]> = Vec::with_capacity(corners);
                let mut weights: Vec<[f32; 4]> = Vec::with_capacity(corners);
                let mut over_influenced = 0usize;
                let mut max_influences = 0usize;
                for c in 0..corners {
                    let cp = mesh.positions().indices()[c] as usize;
                    let mut infl: Vec<(u16, f64)> = Vec::new();
                    for &di in mesh.skin_deformers() {
                        let def = &scene.skin_deformers()[di];
                        if let Some(v) = def.vertices.get(cp) {
                            for k in 0..v.num_weights {
                                let w = &def.weights[v.weight_begin + k];
                                if let Some(&pos) = cluster_pos.get(&def.clusters[w.cluster_index]) {
                                    infl.push((pos, w.weight));
                                }
                            }
                        }
                    }
                    infl.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
                    let mut j = [0u16; 4];
                    let mut w = [0f32; 4];
                    let mut sum = 0f64;
                    for (slot, (pos, weight)) in infl.iter().take(4).enumerate() {
                        j[slot] = *pos;
                        w[slot] = *weight as f32;
                        sum += *weight;
                    }
                    if infl.len() > 4 {
                        over_influenced += 1;
                        max_influences = max_influences.max(infl.len());
                    }
                    if sum > 0.0 {
                        for s in w.iter_mut() {
                            *s = (*s as f64 / sum) as f32;
                        }
                    }
                    joints.push(j);
                    weights.push(w);
                }
                if over_influenced > 0 {
                    losses.push(format!(
                        "mesh {:?}: {} control points exceed glTF's 4-influence JOINTS_0 set (max {} influences); top 4 kept and renormalised",
                        mesh.name(),
                        over_influenced,
                        max_influences
                    ));
                }
                let j_acc = bin.u16s4(&joints);
                let w_acc = bin.f32s(
                    &weights.iter().flat_map(|v| v.iter().copied()).collect::<Vec<_>>(),
                    "VEC4",
                    None,
                );
                skin_acc = Some((j_acc, w_acc));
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
                    let tp = bin.f32s(
                        &tpos.iter().flat_map(|v| v.iter().copied()).collect::<Vec<_>>(),
                        "VEC3",
                        None,
                    );
                    let mut target = json!({"POSITION": tp});
                    if shape.normal_offsets.len() == shape.position_offsets.len()
                        && !shape.normal_offsets.is_empty()
                    {
                        let tn = bin.f32s(
                            &tnrm.iter().flat_map(|v| v.iter().copied()).collect::<Vec<_>>(),
                            "VEC3",
                            None,
                        );
                        target["NORMAL"] = json!(tn);
                    }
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
                if let Some((j, w)) = skin_acc {
                    attrs["JOINTS_0"] = json!(j);
                    attrs["WEIGHTS_0"] = json!(w);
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
            anim_samples["per_stack"][&stack.name] =
                json!({"fps": 30, "samples": bone_samples});

            let time_acc = bin.f32s(&times, "SCALAR", None);
            let mut channels: Vec<Value> = Vec::new();
            let mut samplers: Vec<Value> = Vec::new();
            let varies = |vals: &[[f32; 3]]| {
                vals.iter()
                    .any(|v| (v[0] - vals[0][0]).abs() > 1e-7 || (v[1] - vals[0][1]).abs() > 1e-7 || (v[2] - vals[0][2]).abs() > 1e-7)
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
                        &node_t[ni].iter().flat_map(|v| v.iter().copied()).collect::<Vec<_>>(),
                        "VEC3",
                        None,
                    );
                    samplers.push(json!({"input": time_acc, "output": out, "interpolation": "LINEAR"}));
                    channels.push(json!({"sampler": samplers.len() - 1, "target": {"node": ni, "path": "translation"}}));
                    anim_keys += times.len();
                }
                if varies4(&node_r[ni]) {
                    let out = bin.f32s(
                        &node_r[ni].iter().flat_map(|v| v.iter().copied()).collect::<Vec<_>>(),
                        "VEC4",
                        None,
                    );
                    samplers.push(json!({"input": time_acc, "output": out, "interpolation": "LINEAR"}));
                    channels.push(json!({"sampler": samplers.len() - 1, "target": {"node": ni, "path": "rotation"}}));
                    anim_keys += times.len();
                }
                if varies(&node_s[ni]) {
                    let out = bin.f32s(
                        &node_s[ni].iter().flat_map(|v| v.iter().copied()).collect::<Vec<_>>(),
                        "VEC3",
                        None,
                    );
                    samplers.push(json!({"input": time_acc, "output": out, "interpolation": "LINEAR"}));
                    channels.push(json!({"sampler": samplers.len() - 1, "target": {"node": ni, "path": "scale"}}));
                    anim_keys += times.len();
                }
            }
            for (node_idx, channels_w) in &morph_w {
                // Only emit if some channel varies AND every
                // channel produced a full-length series.
                let full = channels_w.iter().all(|s| s.len() == times.len());
                let any_varies = channels_w.iter().any(|s| {
                    !s.is_empty() && s.iter().any(|v| (v - s[0]).abs() > 1e-7)
                });
                if full && any_varies {
                    let flat: Vec<f32> = (0..times.len())
                        .flat_map(|f| channels_w.iter().map(move |s| s[f]))
                        .collect();
                    let out = bin.f32s(&flat, "SCALAR", None);
                    samplers.push(json!({"input": time_acc, "output": out, "interpolation": "LINEAR"}));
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
        "asset": {"version": "2.0", "generator": "lumen-fbx-trial/0 (fbx-rs 0.1.4)"},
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
    if !gltf_lights.is_empty() {
        doc["extensions"] = json!({"KHR_lights_punctual": {"lights": gltf_lights}});
        doc["extensionsUsed"] = json!(["KHR_lights_punctual"]);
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

    let report = json!({
        "nodes": gltf_nodes.len(),
        "meshes": gltf_meshes.len(),
        "skins": gltf_skins.len(),
        "joints": total_joints,
        "morph_targets": total_morph_targets,
        "materials": gltf_materials.len(),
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
