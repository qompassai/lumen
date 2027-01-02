//! FBX census over the fbx-rs scene: the adapter's per-file
//! accounting of what the parser actually exposes, class by
//! class. Pure reporting; conversion lives in `glb.rs`.

use serde_json::{json, Value};

/// The FBX version from the file's own header (binary: the
/// uint32 at offset 23; ASCII: the FBXVersion in the header
/// extension is not in the first bytes, so ASCII reports the
/// settings version after load instead — here we only sniff).
pub fn sniff_header(bytes: &[u8]) -> (String, Option<u32>) {
    if bytes.starts_with(b"Kaydara FBX Binary") && bytes.len() >= 27 {
        let v = u32::from_le_bytes([bytes[23], bytes[24], bytes[25], bytes[26]]);
        ("binary".to_string(), Some(v))
    } else if bytes
        .iter()
        .take(64)
        .all(|b| b.is_ascii() && !matches!(b, 0))
        && (bytes.starts_with(b";") || bytes.starts_with(b"\xef\xbb\xbf;"))
    {
        ("ascii".to_string(), None)
    } else {
        ("unknown".to_string(), None)
    }
}

pub fn census(
    scene: &fbx_rs::Scene,
    bytes_len: usize,
    kind: &str,
    header_version: Option<u32>,
) -> Value {
    let settings = scene.settings();
    let mut meshes = Vec::new();
    for mesh in scene.meshes() {
        meshes.push(json!({
            "name": mesh.name(),
            "control_points": mesh.num_vertices(),
            "corners": mesh.num_corners(),
            "faces": mesh.faces().len(),
            "triangles": mesh.triangles().len() / 3,
            "uv_sets": mesh.uv_sets().len(),
            "color_sets": mesh.color_sets().len(),
            "has_normals": mesh.normals().is_some(),
            "generated_normals": mesh.generated_normals(),
            "skin_deformers": mesh.skin_deformers().len(),
            "blend_deformers": mesh.blend_deformers().len(),
            "material_slots": mesh.materials().len(),
            "instances": mesh.instances().len(),
        }));
    }
    let mut skins = Vec::new();
    for skin in scene.skin_deformers() {
        let weighted = skin.vertices.iter().filter(|v| v.num_weights > 0).count();
        skins.push(json!({
            "name": skin.name,
            "clusters": skin.clusters.len(),
            "weighted_vertices": weighted,
            "max_weights_per_vertex": skin.max_weights_per_vertex,
            "skinning_method": format!("{:?}", skin.skinning_method),
        }));
    }
    let mut blends = Vec::new();
    for def in scene.blend_deformers() {
        let mut channels = Vec::new();
        for &ci in &def.channels {
            let ch = &scene.blend_channels()[ci];
            channels.push(json!({
                "name": ch.name,
                "rest_weight": ch.weight,
                "keyframes": ch.keyframes.len(),
                "target_shapes": ch.keyframes.iter().map(|k| {
                    let s = &scene.blend_shapes()[k.shape];
                    json!({"name": s.name, "offset_vertices": s.offset_vertices.len(), "target_weight": k.target_weight})
                }).collect::<Vec<_>>(),
            }));
        }
        blends.push(json!({"name": def.name, "channels": channels}));
    }
    let mut materials = Vec::new();
    for mat in scene.materials() {
        let pbr: Vec<String> = mat.pbr_maps().map(|(n, _)| n.to_string()).collect();
        let mut tex = Vec::new();
        for t in mat.textures() {
            tex.push(json!({"texture": t.texture, "property": String::from_utf8_lossy(&t.material_prop).to_string()}));
        }
        materials.push(json!({
            "name": mat.name(),
            "shading_model": mat.shading_model(),
            "pbr_maps": pbr,
            "textures": tex,
        }));
    }
    let mut textures = Vec::new();
    for tex in scene.textures() {
        textures.push(json!({
            "name": tex.name(),
            "filename": tex.filename(),
            "relative_filename": tex.relative_filename(),
            "embedded_bytes": tex.content().len(),
        }));
    }
    let mut stacks = Vec::new();
    for stack in scene.animation_stacks() {
        stacks.push(json!({
            "name": stack.name,
            "time_begin": stack.time_begin,
            "time_end": stack.time_end,
            "layers": stack.layers.len(),
        }));
    }
    let total_keys: usize = scene.animation_curves().iter().map(|c| c.keys.len()).sum();
    let bone_nodes = scene.nodes().iter().filter(|n| n.bone().is_some()).count();
    json!({
        "bytes": bytes_len,
        "header_kind": kind,
        "header_version": header_version,
        "settings_version": settings.version(),
        "frames_per_second": settings.frames_per_second(),
        "unit_meters": settings.unit_meters(),
        "nodes": scene.nodes().len(),
        "bone_nodes": bone_nodes,
        "bones": scene.bones().len(),
        "meshes": meshes,
        "skin_deformers": skins,
        "skin_clusters": scene.skin_clusters().len(),
        "blend_deformers": blends,
        "materials": materials,
        "textures": textures,
        "cameras": scene.cameras().iter().map(|c| json!({"name": c.name(), "fov_deg": c.field_of_view_deg(), "near": c.near_plane(), "far": c.far_plane()})).collect::<Vec<_>>(),
        "lights": scene.lights().iter().map(|l| json!({"name": l.name(), "kind": format!("{:?}", l.kind()), "intensity": l.intensity()})).collect::<Vec<_>>(),
        "animation_stacks": stacks,
        "animation_curves": scene.animation_curves().len(),
        "animation_keys_total": total_keys,
        "unsupported": scene.unsupported().iter().map(|u| format!("{:?}", u.kind)).collect::<Vec<_>>(),
        "warnings": scene.warnings().len(),
    })
}
