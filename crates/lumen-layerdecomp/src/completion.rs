//! The completion stage — separate, explicit, fail-closed.
//!
//! `compile` never calls any image route. This module plans
//! completion packets (`plan-completion`), optionally drives the
//! route of record through its adapter (`run-completion`), and
//! ingests returns (`ingest-completion`) taking pixels ONLY inside
//! the computed completion mask.
//!
//! The mask is computed, never hand-waved:
//! `mask = (footprint − observed) ∩ uncoverable − identity
//! exclusion`, where uncoverable is the union of the footprints of
//! the layers above, dilated by the spec's `travel_px`, and the
//! identity exclusion is the union of the declared identity zones
//! and the identity-class footprints, dilated by feather +
//! registration tolerance. If the subtraction empties a region the
//! spec asked to complete, that is reported — never routed around
//! by shrinking the exclusion.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::compile::{OPAQUE_ALPHA, all_work, load_manifest, load_package_spec, verify_package};
use crate::spec::{LayerClass, REGISTRATION_TOLERANCE_PX};
use crate::{Error, Img, Mask, PROV_ROUTE, Result, composite_over, dilate, sha256_hex};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Packet {
    pub format: String,
    pub layer: String,
    pub route: String,
    pub prompt: String,
    pub mask_file: String,
    pub mask_sha256: String,
    /// Pixels the route may fill (mask value 255).
    pub eligible_px: u64,
    /// Completion-region pixels the exclusion removed from the
    /// mask — named, never silently dropped.
    pub excluded_px: u64,
    pub source_sha256: String,
    pub canvas: [u32; 2],
    #[serde(default)]
    pub fallback_reason: Option<String>,
    #[serde(default)]
    pub consent_ref: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Receipt {
    pub layer: String,
    pub accepted_px: u64,
    /// Pixels where the return differed from the source OUTSIDE
    /// the mask. All of them were discarded by construction; the
    /// count is the receipt's evidence that the discard mattered
    /// or did not.
    pub discarded_outside_mask_changed_px: u64,
    pub mask_sha256: String,
    pub return_sha256: String,
    pub rest_diff_px: u64,
}

fn completion_dir(pkg_dir: &Path) -> PathBuf {
    pkg_dir.join("completion")
}

/// Plan completion packets for every routed layer with an
/// unobserved region. Returns the packets written.
pub fn plan_completion(pkg_dir: &Path, source_path: &Path) -> Result<Vec<Packet>> {
    let manifest = load_manifest(pkg_dir)?;
    let spec = load_package_spec(pkg_dir)?;
    let source = Img::load(source_path)?;
    if sha256_hex(&std::fs::read(source_path).map_err(|e| crate::io_err("read source", e))?)
        != manifest.source_sha256
    {
        return Err(Error::named(
            "SOURCE_HASH_MISMATCH",
            "the supplied source does not hash to the package's source pin",
        ));
    }
    let works = all_work(&spec, pkg_dir, &source)?;
    let (w, h) = (spec.source.width, spec.source.height);
    let zones = spec.identity_zone_canvas(pkg_dir)?;
    // Identity exclusion base: zones ∪ identity-class footprints.
    let mut exclusion_base = zones.clone();
    for (layer, work) in spec.layers.iter().zip(&works) {
        if layer.class == LayerClass::Identity {
            for i in 0..exclusion_base.px.len() {
                exclusion_base.px[i] = exclusion_base.px[i].max(work.footprint.px[i]);
            }
        }
    }
    let exclusion = dilate(&exclusion_base, spec.feather_px + REGISTRATION_TOLERANCE_PX);
    let dir = completion_dir(pkg_dir);
    std::fs::create_dir_all(&dir).map_err(|e| crate::io_err("create completion dir", e))?;
    let mut packets = Vec::new();
    for (i, (layer, work)) in spec.layers.iter().zip(&works).enumerate() {
        if !layer.completion.is_routed() || work.completion_region.count_nonzero() == 0 {
            continue;
        }
        // Uncoverable: union of footprints above, dilated by travel.
        let mut above = Mask::new(w, h);
        for upper in works.iter().skip(i + 1) {
            for k in 0..above.px.len() {
                above.px[k] = above.px[k].max(upper.footprint.px[k]);
            }
        }
        let uncoverable = dilate(&above, spec.travel_px);
        let mut mask = Mask::new(w, h);
        let mut excluded_px = 0u64;
        for k in 0..mask.px.len() {
            if work.completion_region.px[k] > 0 {
                if exclusion.px[k] > 0 {
                    excluded_px += 1;
                } else if uncoverable.px[k] > 0 {
                    mask.px[k] = 255;
                }
            }
        }
        let mask_file = format!("completion/{}.mask.png", layer.id);
        mask.save_gray(&pkg_dir.join(&mask_file))?;
        let mask_bytes =
            std::fs::read(pkg_dir.join(&mask_file)).map_err(|e| crate::io_err("read mask", e))?;
        let packet = Packet {
            format: "completion-packet/1".to_string(),
            layer: layer.id.clone(),
            route: layer
                .route
                .clone()
                .unwrap_or_else(|| "local-qwen".to_string()),
            prompt: layer.prompt.clone().unwrap_or_default(),
            mask_file,
            mask_sha256: sha256_hex(&mask_bytes),
            eligible_px: mask.count(255),
            excluded_px,
            source_sha256: manifest.source_sha256.clone(),
            canvas: [w, h],
            fallback_reason: layer.fallback_reason.clone(),
            consent_ref: layer.consent_ref.clone(),
        };
        let packet_json = serde_json::to_string_pretty(&packet)
            .map_err(|e| crate::json_err("serialise packet", e))?;
        std::fs::write(dir.join(format!("{}.packet.json", layer.id)), packet_json)
            .map_err(|e| crate::io_err("write packet", e))?;
        packets.push(packet);
    }
    Ok(packets)
}

pub fn load_packet(pkg_dir: &Path, layer_id: &str) -> Result<Packet> {
    let raw = std::fs::read(completion_dir(pkg_dir).join(format!("{layer_id}.packet.json")))
        .map_err(|e| crate::io_err("read packet (run plan-completion first)", e))?;
    serde_json::from_slice(&raw).map_err(|e| crate::json_err("parse packet", e))
}

/// Ingest a route return for one layer. Takes pixels ONLY inside
/// the packet mask; runs the fail-closed rest gates in memory
/// before persisting anything.
pub fn ingest_completion(
    pkg_dir: &Path,
    source_path: &Path,
    layer_id: &str,
    return_path: &Path,
) -> Result<Receipt> {
    let mut manifest = load_manifest(pkg_dir)?;
    let packet = load_packet(pkg_dir, layer_id)?;
    let source = Img::load(source_path)?;
    let (w, h) = (manifest.canvas[0], manifest.canvas[1]);
    let ret = Img::load(return_path)?;
    if ret.w != w || ret.h != h {
        return Err(Error::named(
            "RETURN_SIZE_MISMATCH",
            format!(
                "return is {}x{}, canvas is {w}x{h}; resized or misregistered returns are refused, never resampled into a layer",
                ret.w, ret.h
            ),
        ));
    }
    let mask = Mask::load_gray(&pkg_dir.join(&packet.mask_file))?;
    if sha256_hex(
        &std::fs::read(pkg_dir.join(&packet.mask_file))
            .map_err(|e| crate::io_err("read mask", e))?,
    ) != packet.mask_sha256
    {
        return Err(Error::named(
            "MASK_HASH_MISMATCH",
            "the mask on disk does not hash to the packet's pin",
        ));
    }
    let li = manifest
        .layers
        .iter()
        .position(|l| l.id == layer_id)
        .ok_or_else(|| Error::named("LAYER_NOT_FOUND", format!("no layer {layer_id:?}")))?;
    let ml = manifest.layers[li].clone();

    // Load all layer crops; build the updated art for the target.
    let mut arts: Vec<Img> = Vec::new();
    let mut provs: Vec<Mask> = Vec::new();
    for l in &manifest.layers {
        arts.push(Img::load(&pkg_dir.join(&l.layer_file))?);
        provs.push(Mask::load_rgba(&pkg_dir.join(&l.provenance_file))?);
    }
    let [cx, cy, cw, ch] = ml.crop;
    let mut accepted = 0u64;
    let mut discarded_changed = 0u64;
    for y in 0..h {
        for x in 0..w {
            let in_mask = mask.get(x, y) == 255;
            if in_mask {
                if x >= cx && x < cx + cw && y >= cy && y < cy + ch {
                    arts[li].set(x - cx, y - cy, ret.get(x, y));
                    provs[li].set(x - cx, y - cy, PROV_ROUTE);
                    accepted += 1;
                }
            } else if ret.get(x, y) != source.get(x, y) {
                discarded_changed += 1;
            }
        }
    }
    // Rest gates, in memory: the recomposite must still equal the
    // source exactly (completed pixels are rest-hidden by
    // construction or the ingest refuses).
    let mut composite = Img::new(w, h);
    for (l, art) in manifest.layers.iter().zip(&arts) {
        composite_over(&mut composite, art, l.crop[0], l.crop[1]);
    }
    let mut rest_diff = 0u64;
    for y in 0..h {
        for x in 0..w {
            if composite.get(x, y) != source.get(x, y) {
                rest_diff += 1;
            }
        }
    }
    if rest_diff > 0 {
        return Err(Error::named(
            "COMPLETION_VISIBLE_AT_REST",
            format!(
                "{rest_diff} pixels would change at rest; completed pixels must be covered by an opaque layer above — ingest refused, package untouched"
            ),
        ));
    }
    // Persist: layer art + provenance, atlas rect, composite,
    // manifest counts, receipt, refreshed report.
    arts[li].save(&pkg_dir.join(&ml.layer_file))?;
    provs[li].save_rgba(&pkg_dir.join(&ml.provenance_file))?;
    let mut page = Img::load(&pkg_dir.join(&manifest.atlas_pages[ml.atlas_page]))?;
    page.blit(&arts[li], ml.atlas_rect[0], ml.atlas_rect[1]);
    page.save(&pkg_dir.join(&manifest.atlas_pages[ml.atlas_page]))?;
    composite.save(&pkg_dir.join("composite.png"))?;
    let entry = &mut manifest.layers[li];
    entry.provenance.route = provs[li].count(PROV_ROUTE);
    entry.provenance.source = provs[li].count(crate::PROV_SOURCE);
    entry.provenance.extension = provs[li].count(crate::PROV_EXTENSION);
    entry.provenance.transparent = provs[li].count(crate::PROV_NONE);
    entry.completion_state = "completed".to_string();
    entry.incomplete_px = 0;
    let manifest_json = serde_json::to_string_pretty(&manifest)
        .map_err(|e| crate::json_err("serialise manifest", e))?;
    std::fs::write(pkg_dir.join("layerset.json"), manifest_json)
        .map_err(|e| crate::io_err("write manifest", e))?;
    let receipt = Receipt {
        layer: layer_id.to_string(),
        accepted_px: accepted,
        discarded_outside_mask_changed_px: discarded_changed,
        mask_sha256: packet.mask_sha256.clone(),
        return_sha256: sha256_hex(
            &std::fs::read(return_path).map_err(|e| crate::io_err("read return", e))?,
        ),
        rest_diff_px: 0,
    };
    let receipt_json = serde_json::to_string_pretty(&receipt)
        .map_err(|e| crate::json_err("serialise receipt", e))?;
    std::fs::write(
        completion_dir(pkg_dir).join(format!("{layer_id}.receipt.json")),
        receipt_json,
    )
    .map_err(|e| crate::io_err("write receipt", e))?;
    let report = verify_package(pkg_dir, source_path)?;
    let report_json = serde_json::to_string_pretty(&report)
        .map_err(|e| crate::json_err("serialise report", e))?;
    std::fs::write(pkg_dir.join("report.json"), report_json)
        .map_err(|e| crate::io_err("write report", e))?;
    if !report.pass {
        return Err(Error::named(
            "VERIFY_FAILED",
            "package failed verification after ingest; see report.json",
        ));
    }
    Ok(receipt)
}

/// The `local-qwen` route adapter: drive primo's `edit-local.py`
/// (the estate's route of record) with the packet's mask and
/// prompt, and return the driver's delivered composite path. The
/// driver itself paste-backs under the mask and self-checks
/// outside-mask diff = 0; this crate's ingest then takes pixels
/// only inside the same mask, again.
pub fn run_local_qwen(
    driver: &Path,
    pkg_dir: &Path,
    source_path: &Path,
    layer_id: &str,
    seed: u32,
) -> Result<PathBuf> {
    if !driver.exists() {
        return Err(Error::named(
            "COMPLETION_ROUTE_UNAVAILABLE",
            format!(
                "local-qwen driver {} is not present; the completion stage reports unavailable and never falls back silently",
                driver.display()
            ),
        ));
    }
    let packet = load_packet(pkg_dir, layer_id)?;
    if packet.route != "local-qwen" {
        return Err(Error::named(
            "ROUTE_NOT_LOCAL",
            format!(
                "layer {layer_id:?} names route {:?}; only local-qwen is driven by this adapter",
                packet.route
            ),
        ));
    }
    if packet.eligible_px == 0 {
        return Err(Error::named(
            "EMPTY_COMPLETION_MASK",
            format!("layer {layer_id:?}: the computed completion mask is empty"),
        ));
    }
    let driver_dir = driver
        .parent()
        .ok_or_else(|| Error::named("ROUTE_DRIVER_INVALID", "driver path has no parent dir"))?;
    let prompt_path = completion_dir(pkg_dir).join(format!("{layer_id}.prompt.txt"));
    std::fs::write(&prompt_path, &packet.prompt).map_err(|e| crate::io_err("write prompt", e))?;
    let prefix = format!("layerdecomp-{layer_id}");
    let status = std::process::Command::new(driver)
        .arg("edit")
        .arg(source_path)
        .arg(&prompt_path)
        .arg(&prefix)
        .arg("--mask")
        .arg(pkg_dir.join(&packet.mask_file))
        .arg("--seed")
        .arg(seed.to_string())
        .status()
        .map_err(|e| crate::io_err("spawn edit-local.py", e))?;
    if !status.success() {
        return Err(Error::named(
            "ROUTE_CALL_FAILED",
            format!("edit-local.py exited with {status}"),
        ));
    }
    let out = driver_dir.join("output").join(format!("{prefix}_comp.png"));
    if !out.exists() {
        return Err(Error::named(
            "ROUTE_OUTPUT_MISSING",
            format!("driver delivered no composite at {}", out.display()),
        ));
    }
    Ok(out)
}

/// Opaque-alpha check used by tests and the ingest gate.
pub fn is_opaque(a: u8) -> bool {
    a >= OPAQUE_ALPHA
}
