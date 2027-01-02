//! The two bridges from automatic proposers to this compiler:
//! `import-layersplit` (from the landed `layersplit/1`) and
//! `import-seethrough` (from a see-through proposer output
//! directory). Both draft specs on the same terms: proposer
//! output is cited input data, never delivered art.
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

/// The see-through V3 tag set (23 tags), verified against
/// `bodytags_v3.json` in the proposer's own tree. A tag outside
/// this set is refused by name, never silently mapped.
const SEETHROUGH_TAGS: [&str; 23] = [
    "front hair",
    "back hair",
    "headwear",
    "face",
    "irides",
    "eyebrow",
    "eyewhite",
    "eyelash",
    "eyewear",
    "ears",
    "earwear",
    "nose",
    "mouth",
    "neck",
    "neckwear",
    "topwear",
    "handwear",
    "bottomwear",
    "legwear",
    "footwear",
    "tail",
    "wings",
    "objects",
];

/// The identity half of the V3 mapping: the face group and both
/// hair tags are class `identity`, completion `none`; everything
/// else is `standard`, completion undecided (drafted `none`).
fn seethrough_is_identity(tag: &str) -> bool {
    matches!(
        tag,
        "face" | "irides" | "eyebrow" | "eyewhite" | "eyelash" | "front hair" | "back hair"
    )
}

/// A proposer alpha counts as footprint presence at >= 128.
const SEETHROUGH_ALPHA_MIN: u8 = 128;

struct SeethroughLayer {
    tag: String,
    id: String,
    depth: f64,
    mask: Mask,
    pivot: [f64; 2],
}

/// Draft a spec from a see-through proposer output directory
/// into `out_dir` (mask PNGs are written there; the spec is
/// written to `out_dir/draft-spec.json`). Returns the spec path.
///
/// The directory carries `seethrough.json` (the source still and
/// the tag stack, every file hash-pinned) and `depth.json` (tag
/// -> median depth). Every recorded hash is verified against the
/// file's own bytes before anything is drafted. Footprints come
/// from proposer alphas; draw order is drafted from depth
/// medians, descending (back to front), ties broken by tag so
/// the draft is a pure function of the inputs. As with
/// `import-layersplit`, the draft is authoring input only:
/// `compile` refuses drafts by name.
pub fn import_seethrough(dir: &Path, out_dir: &Path) -> Result<std::path::PathBuf> {
    let manifest_raw = std::fs::read(dir.join("seethrough.json"))
        .map_err(|e| crate::io_err("read seethrough.json", e))?;
    let manifest: serde_json::Value = serde_json::from_slice(&manifest_raw)
        .map_err(|e| crate::json_err("parse seethrough.json", e))?;
    if manifest["format"].as_str() != Some("seethrough/1") {
        return Err(Error::named(
            "SEETHROUGH_FORMAT_MISMATCH",
            "the directory's manifest is not seethrough/1",
        ));
    }
    let source = &manifest["source"];
    let (sw, sh) = (
        source["width"].as_u64().unwrap_or(0) as u32,
        source["height"].as_u64().unwrap_or(0) as u32,
    );
    let source_file = source["file"].as_str().unwrap_or("");
    let source_sha = source["sha256"].as_str().unwrap_or("");
    if sw == 0 || sh == 0 || source_file.is_empty() || source_sha.is_empty() {
        return Err(Error::named(
            "SEETHROUGH_INPUT_INVALID",
            "seethrough manifest names no source file, hash, or dimensions",
        ));
    }
    let source_bytes = std::fs::read(dir.join(source_file))
        .map_err(|e| crate::io_err("read proposer source still", e))?;
    if sha256_hex(&source_bytes) != source_sha {
        return Err(Error::named(
            "SEETHROUGH_SOURCE_HASH_MISMATCH",
            format!("source still {source_file:?} does not hash to the manifest's pin"),
        ));
    }
    let depth_raw =
        std::fs::read(dir.join("depth.json")).map_err(|e| crate::io_err("read depth.json", e))?;
    let depth: serde_json::Value =
        serde_json::from_slice(&depth_raw).map_err(|e| crate::json_err("parse depth.json", e))?;

    let mut seen = std::collections::HashSet::new();
    let mut found: Vec<SeethroughLayer> = Vec::new();
    for l in manifest["layers"].as_array().cloned().unwrap_or_default() {
        let tag = l["tag"].as_str().unwrap_or("").to_string();
        let file = l["file"].as_str().unwrap_or("").to_string();
        let pin = l["sha256"].as_str().unwrap_or("").to_string();
        if tag.is_empty() || file.is_empty() || pin.is_empty() {
            return Err(Error::named(
                "SEETHROUGH_LAYER_INVALID",
                "a seethrough layer lacks tag, file, or hash pin",
            ));
        }
        if !SEETHROUGH_TAGS.contains(&tag.as_str()) {
            return Err(Error::named(
                "SEETHROUGH_UNKNOWN_TAG",
                format!("tag {tag:?} is not in the see-through V3 tag set"),
            ));
        }
        if !seen.insert(tag.clone()) {
            return Err(Error::named(
                "SEETHROUGH_DUPLICATE_TAG",
                format!("tag {tag:?} appears twice"),
            ));
        }
        let bytes =
            std::fs::read(dir.join(&file)).map_err(|e| crate::io_err("read proposer layer", e))?;
        if sha256_hex(&bytes) != pin {
            return Err(Error::named(
                "SEETHROUGH_HASH_MISMATCH",
                format!("layer {tag:?} file {file:?} does not hash to the manifest's pin"),
            ));
        }
        let img = Img::load(&dir.join(&file))?;
        if img.w != sw || img.h != sh {
            return Err(Error::named(
                "SEETHROUGH_LAYER_SIZE_MISMATCH",
                format!("layer {tag:?} is {}x{}, source is {sw}x{sh}", img.w, img.h),
            ));
        }
        let median = depth.get(&tag).and_then(|v| v.as_f64()).ok_or_else(|| {
            Error::named(
                "SEETHROUGH_DEPTH_MISSING",
                format!("depth.json names no median for tag {tag:?}"),
            )
        })?;
        // The mask carries the raw alpha (the import-layersplit
        // form); presence, the empty test, and the pivot are read
        // at the >= 128 threshold.
        let mut mask = Mask::new(sw, sh);
        let (mut count, mut minx, mut miny, mut maxx, mut maxy) = (0u64, sw, sh, 0u32, 0u32);
        for y in 0..sh {
            for x in 0..sw {
                let a = img.px[((y * sw + x) * 4 + 3) as usize];
                mask.set(x, y, a);
                if a >= SEETHROUGH_ALPHA_MIN {
                    count += 1;
                    minx = minx.min(x);
                    maxx = maxx.max(x);
                    miny = miny.min(y);
                    maxy = maxy.max(y);
                }
            }
        }
        if count == 0 {
            return Err(Error::named(
                "SEETHROUGH_EMPTY_LAYER",
                format!("layer {tag:?} has no pixel at alpha >= {SEETHROUGH_ALPHA_MIN}"),
            ));
        }
        found.push(SeethroughLayer {
            id: tag.replace(' ', "_"),
            tag,
            depth: median,
            mask,
            pivot: [
                (minx + maxx + 1) as f64 / 2.0,
                (miny + maxy + 1) as f64 / 2.0,
            ],
        });
    }
    if found.is_empty() {
        return Err(Error::named(
            "SEETHROUGH_NO_LAYERS",
            "seethrough manifest names no layers",
        ));
    }
    found.sort_by(|a, b| {
        b.depth
            .partial_cmp(&a.depth)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.tag.cmp(&b.tag))
    });
    std::fs::create_dir_all(out_dir).map_err(|e| crate::io_err("create draft dir", e))?;
    let mut layers = Vec::new();
    for l in &found {
        let mask_name = format!("mask-{}.png", l.id);
        l.mask.save_gray(&out_dir.join(&mask_name))?;
        let bytes = std::fs::read(out_dir.join(&mask_name))
            .map_err(|e| crate::io_err("read written mask", e))?;
        layers.push(LayerSpec {
            id: l.id.clone(),
            group: "imported".to_string(),
            class: if seethrough_is_identity(&l.tag) {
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
                pivot: l.pivot,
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
            path: source_file.to_string(),
            sha256: source_sha.to_string(),
            width: sw,
            height: sh,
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
