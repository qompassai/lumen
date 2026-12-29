//! `import-layersplit` — the one bridge from the landed
//! `layersplit/1` proposer to this compiler.
//!
//! Reads a layersplit set and drafts a decomposition spec:
//! footprints from its layer alphas (written out as hash-pinned
//! raster masks); `face` / `eye_*` / `brow_*` / `hair_*` layers map
//! to class `identity` with completion `none`; everything else is
//! `standard` with completion `none` and the draft flag set — a
//! draft a human then authors against (completion policies are an
//! authoring decision, never a heuristic's), never a finished
//! spec. `compile` refuses drafts by name.

use std::path::Path;

use crate::spec::{Completion, LayerClass, LayerSpec, MaskRef, MeshSpec, SourceSpec, Spec, Zone};
use crate::{Error, Img, Mask, Result, SPEC_FORMAT, sha256_hex};

fn is_identity_name(name: &str) -> bool {
    name == "face"
        || name.starts_with("eye_")
        || name.starts_with("brow_")
        || name.starts_with("hair_")
        || name == "mouth"
}

/// Draft a spec from a layersplit directory into `out_dir`
/// (mask PNGs are written there; the spec is written to
/// `out_dir/draft-spec.json`). Returns the spec path.
pub fn import_layersplit(dir: &Path, out_dir: &Path) -> Result<std::path::PathBuf> {
    let manifest_raw = std::fs::read(dir.join("layersplit.json"))
        .map_err(|e| crate::io_err("read layersplit.json", e))?;
    let manifest: serde_json::Value = serde_json::from_slice(&manifest_raw)
        .map_err(|e| crate::json_err("parse layersplit.json", e))?;
    if manifest["format"].as_str() != Some("layersplit/1") {
        return Err(Error::named(
            "LAYERSPLIT_FORMAT_MISMATCH",
            "the directory's manifest is not layersplit/1",
        ));
    }
    let input = &manifest["input"];
    let (iw, ih) = (
        input["width"].as_u64().unwrap_or(0) as u32,
        input["height"].as_u64().unwrap_or(0) as u32,
    );
    if iw == 0 || ih == 0 {
        return Err(Error::named(
            "LAYERSPLIT_INPUT_INVALID",
            "layersplit manifest names no input dimensions",
        ));
    }
    std::fs::create_dir_all(out_dir).map_err(|e| crate::io_err("create draft dir", e))?;
    let mut layer_entries: Vec<(i64, String, String)> = Vec::new();
    for l in manifest["layers"].as_array().cloned().unwrap_or_default() {
        let name = l["name"].as_str().unwrap_or("").to_string();
        let file = l["file"].as_str().unwrap_or("").to_string();
        let z = l["z"].as_i64().unwrap_or(0);
        if name.is_empty() || file.is_empty() {
            return Err(Error::named(
                "LAYERSPLIT_LAYER_INVALID",
                "a layersplit layer lacks name or file",
            ));
        }
        layer_entries.push((z, name, file));
    }
    layer_entries.sort_by_key(|(z, _, _)| *z);
    let mut layers = Vec::new();
    for (_, name, file) in &layer_entries {
        let img = Img::load(&dir.join(file))?;
        if img.w != iw || img.h != ih {
            return Err(Error::named(
                "LAYERSPLIT_LAYER_SIZE_MISMATCH",
                format!("layer {name:?} is {}x{}, input is {iw}x{ih}", img.w, img.h),
            ));
        }
        let mut mask = Mask::new(iw, ih);
        for i in 0..(iw * ih) as usize {
            mask.px[i] = img.px[i * 4 + 3];
        }
        let mask_name = format!("mask-{name}.png");
        mask.save_gray(&out_dir.join(&mask_name))?;
        let bytes = std::fs::read(out_dir.join(&mask_name))
            .map_err(|e| crate::io_err("read written mask", e))?;
        let identity = is_identity_name(name);
        layers.push(LayerSpec {
            id: name.clone(),
            group: "imported".to_string(),
            class: if identity {
                LayerClass::Identity
            } else {
                LayerClass::Standard
            },
            footprint: Vec::new(),
            footprint_mask: Some(MaskRef {
                path: mask_name,
                sha256: sha256_hex(&bytes),
            }),
            alpha_shapes: None,
            alpha_mask: None,
            observed_add: None,
            observed_subtract: None,
            completion: Completion::None,
            margin_px: 0,
            swap_set: None,
            mesh: MeshSpec {
                cell_px: 16,
                pivot: [iw as f64 / 2.0, ih as f64 / 2.0],
            },
            prompt: None,
            route: None,
            fallback_reason: None,
            consent_ref: None,
        });
    }
    let spec = Spec {
        format: SPEC_FORMAT.to_string(),
        name: "imported-draft".to_string(),
        source: SourceSpec {
            path: input["file"].as_str().unwrap_or("").to_string(),
            sha256: input["sha256"].as_str().unwrap_or("").to_string(),
            width: iw,
            height: ih,
        },
        travel_px: 0,
        feather_px: 2,
        draft: true,
        identity_zones: Vec::<Zone>::new(),
        ignore: Vec::new(),
        layers,
    };
    let json = serde_json::to_string_pretty(&spec)
        .map_err(|e| crate::json_err("serialise draft spec", e))?;
    let out = out_dir.join("draft-spec.json");
    std::fs::write(&out, json).map_err(|e| crate::io_err("write draft spec", e))?;
    Ok(out)
}
