//! The `lumen_rig_*` MCP face: the estate-rig/1 rig surface
//! (VTuber grill item 7, iki fold-in) over the `lumen-rig` crate.
//! Six tools, following iki's MCP surface shape in lumen's naming:
//! validate / describe / measure_layers / auto_from_layers /
//! render_poses / probe. Stateless document-in/report-out, like
//! the run_wave faces. Errors are named refusals (the crate's
//! path-qualified messages), never panics. Layer and pixel bounds:
//! at most [`MAX_LAYERS`] layers, each PNG capped by the crate's
//! 64 MP decode cap.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use lumen_rig::measure::LayerImage;
use lumen_rig::model::Model;
use lumen_rig::png::decode_png;
use lumen_rig::render::sha256_hex;
use lumen_rig::{
    build_rig, measure_layers, parse_model, probe, render_pose, validate, write_model,
};

/// Layer-count bound for the layer-set tools.
pub const MAX_LAYERS: usize = 64;

/// A model given inline as JSON text or by path (exactly one).
#[derive(Debug, Deserialize, JsonSchema)]
pub struct RigModelInput {
    /// The estate-rig/1 model as raw JSON text. Give this or `model_path`.
    pub model_json: Option<String>,
    /// Path to an estate-rig/1 model JSON file (absolute, or relative to the project root).
    pub model_path: Option<String>,
}

/// Request for `lumen_rig_validate`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct RigValidateReq {
    #[serde(flatten)]
    pub model: RigModelInput,
}

/// Request for `lumen_rig_describe`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct RigDescribeReq {
    #[serde(flatten)]
    pub model: RigModelInput,
}

/// Request for `lumen_rig_probe`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct RigProbeReq {
    #[serde(flatten)]
    pub model: RigModelInput,
}

/// One role-named PNG layer, by path.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct RigLayerInput {
    /// Core role name: face, eye_L, eye_R, mouth (or the lip set
    /// mouth_inner/lip_lower/lip_upper), iris_L/R, brow_L/R,
    /// lash_L/R, nose, blush_L/R, hair_front, hair_back,
    /// hair_side_L/R, body, arm_L/R.
    pub role: String,
    /// Path to the layer's full-canvas PNG (absolute, or relative to the project root).
    pub path: String,
}

/// Request for `lumen_rig_measure_layers`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct RigMeasureLayersReq {
    /// The layer set: role-named, full-canvas PNG layers, all the same size.
    pub layers: Vec<RigLayerInput>,
}

/// Request for `lumen_rig_auto_from_layers`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct RigAutoFromLayersReq {
    /// The layer set: role-named, full-canvas PNG layers, all the same size.
    pub layers: Vec<RigLayerInput>,
    /// The rigged model's name.
    pub name: String,
    /// Optional output path for the model JSON (absolute, or relative to the project root).
    pub output_path: Option<String>,
}

/// One named pose for `lumen_rig_render_poses`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct RigPoseInput {
    /// Pose name, reported back in the per-pose record.
    pub name: String,
    /// Parameter overrides for this pose (id -> value), clamped to the declared ranges.
    pub parameters: BTreeMap<String, f64>,
}

/// Request for `lumen_rig_render_poses`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct RigRenderPosesReq {
    #[serde(flatten)]
    pub model: RigModelInput,
    /// Named poses to render.
    pub poses: Vec<RigPoseInput>,
    /// Optional directory for the rendered PNG frames (absolute, or relative to the project root).
    pub output_dir: Option<String>,
}

fn resolve(root: &Path, path: &str) -> PathBuf {
    let p = Path::new(path);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        root.join(p)
    }
}

fn load_model(root: &Path, input: &RigModelInput) -> Result<Model, String> {
    match (&input.model_json, &input.model_path) {
        (Some(_), Some(_)) => Err("rig: give model_json or model_path, not both".to_string()),
        (None, None) => Err("rig: give model_json or model_path".to_string()),
        (Some(text), None) => parse_model(text),
        (None, Some(path)) => {
            let full = resolve(root, path);
            let text = std::fs::read_to_string(&full)
                .map_err(|e| format!("rig: cannot read model at {}: {e}", full.display()))?;
            parse_model(&text)
        }
    }
}

fn load_layers(root: &Path, inputs: &[RigLayerInput]) -> Result<Vec<LayerImage>, String> {
    if inputs.is_empty() {
        return Err("layers: empty layer set (no layers given)".to_string());
    }
    if inputs.len() > MAX_LAYERS {
        return Err(format!(
            "layers: {} layers exceeds the {MAX_LAYERS}-layer bound",
            inputs.len()
        ));
    }
    let mut out = Vec::with_capacity(inputs.len());
    for input in inputs {
        let full = resolve(root, &input.path);
        let bytes = std::fs::read(&full).map_err(|e| {
            format!(
                "layers: cannot read layer \"{}\" at {}: {e}",
                input.role,
                full.display()
            )
        })?;
        let image = decode_png(&bytes, &format!("layer {}", input.role))?;
        out.push(LayerImage {
            role: input.role.clone(),
            image,
        });
    }
    Ok(out)
}

/// `lumen_rig_validate` face: valid, or the one path-qualified refusal.
pub fn rig_validate_face(root: &Path, req: &RigValidateReq) -> Result<Value, String> {
    let model = load_model(root, &req.model)?;
    validate(&model)?;
    Ok(json!({
        "valid": true,
        "format": model.format,
        "name": model.name,
        "parameters": model.parameters.len(),
        "parts": model.parts.len(),
        "deformers": model.deformers.len(),
    }))
}

/// `lumen_rig_describe` face: the patch-writer's view — parts with
/// rest boxes + warp stops, parameters, animation summary.
pub fn rig_describe_face(root: &Path, req: &RigDescribeReq) -> Result<Value, String> {
    let model = load_model(root, &req.model)?;
    let parts: Vec<Value> = model
        .parts
        .iter()
        .map(|p| {
            let warp_stops: Vec<Value> = p
                .warps
                .iter()
                .map(|w| {
                    json!({
                        "parameter": w.parameter,
                        "values": w.keyforms.iter().map(|k| k.value).collect::<Vec<_>>(),
                    })
                })
                .collect();
            json!({
                "id": p.id,
                "order": p.order,
                "rest_box": {
                    "x": p.transform.x - p.width / 2.0,
                    "y": p.transform.y - p.height / 2.0,
                    "width": p.width,
                    "height": p.height,
                },
                "deformer": p.deformer,
                "has_mesh": p.mesh.is_some(),
                "clip_masks": p.clip.as_ref().map(|c| c.masks.clone()).unwrap_or_default(),
                "warp_stops": warp_stops,
            })
        })
        .collect();
    let parameters: Vec<Value> = model
        .parameters
        .iter()
        .map(|p| json!({ "id": p.id, "min": p.min, "max": p.max, "default": p.default }))
        .collect();
    let group_summary = |groups: &BTreeMap<String, Vec<lumen_rig::model::MotionClip>>| {
        groups
            .iter()
            .map(|(name, clips)| {
                json!({
                    "group": name,
                    "clips": clips.len(),
                    "description": clips.first().map(|c| c.description.clone()),
                    "parameters": clips
                        .first()
                        .map(|c| c.curves.iter().map(|u| u.parameter.clone()).collect::<Vec<_>>())
                        .unwrap_or_default(),
                })
            })
            .collect::<Vec<_>>()
    };
    Ok(json!({
        "format": model.format,
        "name": model.name,
        "canvas": { "width": model.canvas.width, "height": model.canvas.height },
        "parts": parts,
        "parameters": parameters,
        "expressions": model
            .expressions
            .iter()
            .map(|e| json!({ "id": e.id, "description": e.description }))
            .collect::<Vec<_>>(),
        "motions": group_summary(&model.motions),
        "loops": group_summary(&model.loops),
        "physics": model.physics.iter().map(|p| p.id.clone()).collect::<Vec<_>>(),
        "physics_chains": model.physics_chains.iter().map(|c| c.id.clone()).collect::<Vec<_>>(),
    }))
}

/// `lumen_rig_measure_layers` face: the measurement report, no rig built.
pub fn rig_measure_layers_face(root: &Path, req: &RigMeasureLayersReq) -> Result<Value, String> {
    let layers = load_layers(root, &req.layers)?;
    let report = measure_layers(&layers)?;
    serde_json::to_value(&report).map_err(|e| format!("rig: serialise report: {e}"))
}

/// `lumen_rig_auto_from_layers` face: build the rig, optionally
/// write it, and summarise.
pub fn rig_auto_from_layers_face(root: &Path, req: &RigAutoFromLayersReq) -> Result<Value, String> {
    let layers = load_layers(root, &req.layers)?;
    let model = build_rig(&layers, &req.name)?;
    let text = write_model(&model)?;
    let mut out = json!({
        "format": model.format,
        "name": model.name,
        "canvas": { "width": model.canvas.width, "height": model.canvas.height },
        "parameters": model.parameters.len(),
        "parts": model.parts.iter().map(|p| p.id.clone()).collect::<Vec<_>>(),
        "deformers": model.deformers.iter().map(|d| d.id.clone()).collect::<Vec<_>>(),
        "model_sha256": sha256_hex(text.as_bytes()),
    });
    if let Some(output_path) = &req.output_path {
        let full = resolve(root, output_path);
        std::fs::write(&full, &text)
            .map_err(|e| format!("rig: cannot write model at {}: {e}", full.display()))?;
        out["written_to"] = json!(full.display().to_string());
    } else {
        out["model_json"] = json!(text);
    }
    Ok(out)
}

/// `lumen_rig_render_poses` face: render each named pose; per-pose
/// records carry the frame hash, and the PNG bytes when no output
/// directory is given (base64), else the written path.
pub fn rig_render_poses_face(root: &Path, req: &RigRenderPosesReq) -> Result<Value, String> {
    let model = load_model(root, &req.model)?;
    if req.poses.is_empty() {
        return Err("rig: no poses given".to_string());
    }
    if req.poses.len() > 32 {
        return Err(format!(
            "rig: {} poses exceeds the 32-pose bound",
            req.poses.len()
        ));
    }
    let out_dir = req.output_dir.as_ref().map(|d| resolve(root, d));
    if let Some(dir) = &out_dir {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("rig: cannot create output dir {}: {e}", dir.display()))?;
    }
    let mut records = Vec::new();
    for pose in &req.poses {
        // A pose may name an expression instead of raw parameters:
        // a pose whose name matches an expression id and whose
        // parameter set is empty renders that expression.
        let overrides = if pose.parameters.is_empty() {
            match model.expressions.iter().find(|e| e.id == pose.name) {
                Some(expr) => expr
                    .parameters
                    .iter()
                    .map(|ep| (ep.parameter.clone(), blended_default(&model, ep)))
                    .collect(),
                None => BTreeMap::new(),
            }
        } else {
            pose.parameters.clone()
        };
        let rendered = render_pose(&model, &overrides)?;
        let mut record = json!({
            "name": pose.name,
            "sha256": sha256_hex(&rendered.png),
            "bytes": rendered.png.len(),
        });
        if let Some(dir) = &out_dir {
            let file = dir.join(format!("{}.png", pose.name));
            std::fs::write(&file, &rendered.png)
                .map_err(|e| format!("rig: cannot write frame {}: {e}", file.display()))?;
            record["written_to"] = json!(file.display().to_string());
        } else {
            use base64::Engine as _;
            record["png_base64"] =
                json!(base64::engine::general_purpose::STANDARD.encode(&rendered.png));
        }
        records.push(record);
    }
    Ok(json!({ "poses": records }))
}

/// An expression term applied to the parameter's default per its
/// blend (add / multiply / overwrite), for pose rendering.
fn blended_default(model: &Model, ep: &lumen_rig::model::ExpressionParameter) -> f64 {
    let default = model
        .parameter(&ep.parameter)
        .map(|p| p.default)
        .unwrap_or(0.0);
    match ep.blend {
        Some(lumen_rig::model::Blend::Multiply) => default * ep.value,
        Some(lumen_rig::model::Blend::Overwrite) => ep.value,
        _ => default + ep.value,
    }
}

/// `lumen_rig_probe` face: the driven self-check report.
pub fn rig_probe_face(root: &Path, req: &RigProbeReq) -> Result<Value, String> {
    let model = load_model(root, &req.model)?;
    let report = probe(&model)?;
    serde_json::to_value(&report).map_err(|e| format!("rig: serialise report: {e}"))
}
