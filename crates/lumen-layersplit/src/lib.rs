//! layersplit/1 — flat-image → rig-ready layer split with occlusion completion.
//!
//! An artefact set is a directory holding:
//! - `layersplit.json`, the manifest (format tag `layersplit/1`),
//! - one full-canvas RGBA PNG per taxonomy layer (alpha = completed mask:
//!   visible art plus the art completed under occluding parts),
//! - one full-canvas grayscale PNG per layer under `masks/` holding that
//!   layer's *visible* mask (the pixels the layer owns in the flat image),
//! - the input image the split was made from (its alpha channel, thresholded
//!   at [`ALPHA_THRESHOLD`], is the silhouette of record when the manifest's
//!   `silhouette_source` is `input_alpha`; otherwise the union of the visible
//!   masks is the silhouette and `silhouette_px` must equal its size).
//!
//! [`validate`] proves the partition: taxonomy and z-order exact, every file
//! present with a matching SHA-256, every canvas equal to the manifest
//! canvas, visible masks pairwise disjoint, visible ⊆ completed per layer,
//! recorded pixel counts exact, and the union of the visible masks equal to
//! the silhouette.
//!
//! [`audit`] is the exposure audit: each movable part (and the head group,
//! translated together) is displaced over its rated set; a pixel of the
//! part's original visible footprint counts as exposed when, after the move,
//! no layer's completed mask covers it (the moving layers' completed masks
//! are translated with the part, all others stay). Pixels outside the
//! silhouette never count. The audit passes iff every exposure count at or
//! below the part's rated displacement is zero.
//!
//! All public entry points reload the artefact set from disk; nothing here
//! trusts in-memory state produced by a splitter run.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The format tag every manifest must carry.
pub const FORMAT: &str = "layersplit/1";
/// Alpha at or above this value counts as silhouette / painted.
pub const ALPHA_THRESHOLD: u8 = 128;
/// Mask PNG luminance at or above this value counts as visible.
pub const MASK_THRESHOLD: u8 = 128;

/// Layer taxonomy, back → front. Index in this list is the layer's z.
pub const TAXONOMY: [&str; 13] = [
    "hair_back",
    "legs",
    "arm_l",
    "arm_r",
    "clothes",
    "face",
    "eye_l",
    "eye_r",
    "brow_l",
    "brow_r",
    "mouth",
    "hair_front",
    "accessory",
];

/// Members of the head group, translated together by the audit.
pub const HEAD_GROUP: [&str; 7] = [
    "face",
    "eye_l",
    "eye_r",
    "brow_l",
    "brow_r",
    "mouth",
    "hair_front",
];

/// Rated displacement (px) per movable audit subject.
fn rated_displacement(subject: &str) -> i32 {
    match subject {
        "arm_l" | "arm_r" | "accessory" => 24,
        "hair_front" | "head_group" => 16,
        _ => 0,
    }
}

/// Displacement set (dx, dy) for an audit subject, per the design:
/// arms and accessory sweep ±8/±16/±24 on x and +8/+16/+24 on y;
/// the head group and hair_front sweep ±8/±16 on x and +8/+16 on y.
fn displacements(subject: &str) -> Vec<(i32, i32)> {
    let steps: &[i32] = if rated_displacement(subject) >= 24 {
        &[8, 16, 24]
    } else {
        &[8, 16]
    };
    let mut out = Vec::with_capacity(steps.len() * 3);
    for &s in steps {
        out.push((s, 0));
        out.push((-s, 0));
        out.push((0, s));
    }
    out
}

/// Errors the validator / auditor can return. Every variant names the
/// artefact and the fact that failed, so a gate log is self-contained.
#[derive(Debug, thiserror::Error)]
pub enum LayersplitError {
    #[error("io error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("manifest parse error in {path}: {source}")]
    ManifestParse {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("format tag mismatch: expected {expected}, found {found}")]
    FormatTag { expected: String, found: String },
    #[error("taxonomy mismatch at z={z}: expected {expected}, found {found}")]
    Taxonomy { z: usize, expected: String, found: String },
    #[error("layer count mismatch: expected {expected}, found {found}")]
    LayerCount { expected: usize, found: usize },
    #[error("z-order mismatch for layer {name}: manifest z={found}, taxonomy z={expected}")]
    ZOrder {
        name: String,
        expected: usize,
        found: usize,
    },
    #[error("duplicate layer name {name}")]
    DuplicateLayer { name: String },
    #[error("sha256 mismatch for {file}: manifest {expected}, on disk {found}")]
    Sha256 {
        file: String,
        expected: String,
        found: String,
    },
    #[error("canvas mismatch for {file}: manifest canvas {expected_w}x{expected_h}, image is {found_w}x{found_h}")]
    Canvas {
        file: String,
        expected_w: u32,
        expected_h: u32,
        found_w: u32,
        found_h: u32,
    },
    #[error("image decode error for {file}: {message}")]
    ImageDecode { file: String, message: String },
    #[error("pixel count mismatch for layer {name} field {field}: manifest {expected}, measured {found}")]
    PixelCount {
        name: String,
        field: String,
        expected: u64,
        found: u64,
    },
    #[error("bbox mismatch for layer {name}: manifest {expected:?}, measured {found:?}")]
    Bbox {
        name: String,
        expected: Option<[u32; 4]>,
        found: Option<[u32; 4]>,
    },
    #[error("visible mask of layer {name} is not a subset of its completed mask at {count} px")]
    VisibleNotSubset { name: String, count: u64 },
    #[error("visible masks of layers {a} and {b} overlap at {count} px")]
    VisibleOverlap { a: String, b: String, count: u64 },
    #[error("visible-mask union ({union_px} px) does not equal the silhouette ({silhouette_px} px): {missing} silhouette px unowned, {extra} owned px outside the silhouette")]
    SilhouetteMismatch {
        union_px: u64,
        silhouette_px: u64,
        missing: u64,
        extra: u64,
    },
    #[error("silhouette_px mismatch: manifest {expected}, measured {found}")]
    SilhouetteCount { expected: u64, found: u64 },
    #[error("unsafe path in manifest: {file}")]
    UnsafePath { file: String },
}

fn io(path: &Path, source: std::io::Error) -> LayersplitError {
    LayersplitError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// One layer's manifest entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LayerEntry {
    pub name: String,
    pub z: usize,
    /// RGBA PNG, relative to the artefact dir. Alpha = completed mask.
    pub file: String,
    pub sha256: String,
    /// Grayscale PNG, relative to the artefact dir. White = visible mask.
    pub mask_file: String,
    pub mask_sha256: String,
    pub visible_px: u64,
    pub completed_px: u64,
    /// Bounding box [x, y, w, h] of the completed mask; null when empty.
    pub bbox: Option<[u32; 4]>,
}

/// The input image record.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InputInfo {
    pub file: String,
    pub sha256: String,
    pub width: u32,
    pub height: u32,
}

/// The layersplit/1 manifest.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub format: String,
    pub input: InputInfo,
    pub canvas: Canvas,
    /// `input_alpha` when the silhouette is the input's alpha channel;
    /// `visible_union` when the silhouette is defined as the union of the
    /// visible masks (ISNet route: the segmenter's mask is baked into the
    /// stored input's alpha channel too, so this is a provenance label —
    /// in both cases the stored input's alpha is the silhouette checked).
    pub silhouette_source: String,
    pub silhouette_px: u64,
    /// `cascade` or `prior`.
    pub face_source: String,
    /// Named constants of the splitter, echoed by the driver.
    pub constants: serde_json::Value,
    /// Model artefacts used (segmentation model, cascade) with hashes and
    /// gate verdicts, as recorded by the driver.
    pub artefacts: serde_json::Value,
    pub layers: Vec<LayerEntry>,
    /// Exposure-audit result block, filled by the audit bin. Absent until run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audit: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Canvas {
    pub width: u32,
    pub height: u32,
}

/// A loaded artefact set: manifest plus per-layer masks, all read from disk.
pub struct LoadedSet {
    pub manifest: Manifest,
    pub dir: PathBuf,
    /// Completed mask per layer, row-major, len = width*height.
    pub completed: Vec<Vec<bool>>,
    /// Visible mask per layer, row-major.
    pub visible: Vec<Vec<bool>>,
    /// Silhouette mask, row-major.
    pub silhouette: Vec<bool>,
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn check_rel_path(rel: &str) -> Result<(), LayersplitError> {
    let p = Path::new(rel);
    if p.is_absolute()
        || p.components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(LayersplitError::UnsafePath {
            file: rel.to_string(),
        });
    }
    Ok(())
}

fn read_file(dir: &Path, rel: &str) -> Result<Vec<u8>, LayersplitError> {
    check_rel_path(rel)?;
    let path = dir.join(rel);
    std::fs::read(&path).map_err(|e| io(&path, e))
}

fn load_manifest(dir: &Path) -> Result<Manifest, LayersplitError> {
    let path = dir.join("layersplit.json");
    let bytes = std::fs::read(&path).map_err(|e| io(&path, e))?;
    serde_json::from_slice(&bytes).map_err(|e| LayersplitError::ManifestParse {
        path: path.clone(),
        source: e,
    })
}

/// Load an artefact set from disk, verifying file hashes and canvases.
/// Does not run the partition checks; [`validate`] does.
pub fn load(dir: &Path) -> Result<LoadedSet, LayersplitError> {
    let manifest = load_manifest(dir)?;
    if manifest.format != FORMAT {
        return Err(LayersplitError::FormatTag {
            expected: FORMAT.to_string(),
            found: manifest.format.clone(),
        });
    }
    if manifest.layers.len() != TAXONOMY.len() {
        return Err(LayersplitError::LayerCount {
            expected: TAXONOMY.len(),
            found: manifest.layers.len(),
        });
    }
    let w = manifest.canvas.width;
    let h = manifest.canvas.height;
    let n_px = (w as usize)
        .checked_mul(h as usize)
        .expect("canvas dimensions bounded by PNG decode limits");

    // Input image: hash + canvas + silhouette from its alpha channel.
    let input_bytes = read_file(dir, &manifest.input.file)?;
    let input_hash = sha256_hex(&input_bytes);
    if input_hash != manifest.input.sha256 {
        return Err(LayersplitError::Sha256 {
            file: manifest.input.file.clone(),
            expected: manifest.input.sha256.clone(),
            found: input_hash,
        });
    }
    let input_img = image::load_from_memory(&input_bytes).map_err(|e| {
        LayersplitError::ImageDecode {
            file: manifest.input.file.clone(),
            message: e.to_string(),
        }
    })?;
    if input_img.width() != w || input_img.height() != h {
        return Err(LayersplitError::Canvas {
            file: manifest.input.file.clone(),
            expected_w: w,
            expected_h: h,
            found_w: input_img.width(),
            found_h: input_img.height(),
        });
    }
    let input_rgba = input_img.to_rgba8();
    let mut silhouette = vec![false; n_px];
    for (i, px) in input_rgba.pixels().enumerate() {
        silhouette[i] = px[3] >= ALPHA_THRESHOLD;
    }

    let mut completed = Vec::with_capacity(TAXONOMY.len());
    let mut visible = Vec::with_capacity(TAXONOMY.len());
    for (z, entry) in manifest.layers.iter().enumerate() {
        let expected_name = TAXONOMY[z];
        if entry.name != expected_name {
            return Err(LayersplitError::Taxonomy {
                z,
                expected: expected_name.to_string(),
                found: entry.name.clone(),
            });
        }
        if entry.z != z {
            return Err(LayersplitError::ZOrder {
                name: entry.name.clone(),
                expected: z,
                found: entry.z,
            });
        }
        let layer_bytes = read_file(dir, &entry.file)?;
        let layer_hash = sha256_hex(&layer_bytes);
        if layer_hash != entry.sha256 {
            return Err(LayersplitError::Sha256 {
                file: entry.file.clone(),
                expected: entry.sha256.clone(),
                found: layer_hash,
            });
        }
        let layer_img = image::load_from_memory(&layer_bytes).map_err(|e| {
            LayersplitError::ImageDecode {
                file: entry.file.clone(),
                message: e.to_string(),
            }
        })?;
        if layer_img.width() != w || layer_img.height() != h {
            return Err(LayersplitError::Canvas {
                file: entry.file.clone(),
                expected_w: w,
                expected_h: h,
                found_w: layer_img.width(),
                found_h: layer_img.height(),
            });
        }
        let rgba = layer_img.to_rgba8();
        let mut cmask = vec![false; n_px];
        for (i, px) in rgba.pixels().enumerate() {
            cmask[i] = px[3] >= ALPHA_THRESHOLD;
        }
        completed.push(cmask);

        let mask_bytes = read_file(dir, &entry.mask_file)?;
        let mask_hash = sha256_hex(&mask_bytes);
        if mask_hash != entry.mask_sha256 {
            return Err(LayersplitError::Sha256 {
                file: entry.mask_file.clone(),
                expected: entry.mask_sha256.clone(),
                found: mask_hash,
            });
        }
        let mask_img = image::load_from_memory(&mask_bytes).map_err(|e| {
            LayersplitError::ImageDecode {
                file: entry.mask_file.clone(),
                message: e.to_string(),
            }
        })?;
        if mask_img.width() != w || mask_img.height() != h {
            return Err(LayersplitError::Canvas {
                file: entry.mask_file.clone(),
                expected_w: w,
                expected_h: h,
                found_w: mask_img.width(),
                found_h: mask_img.height(),
            });
        }
        let luma = mask_img.to_luma8();
        let mut vmask = vec![false; n_px];
        for (i, px) in luma.pixels().enumerate() {
            vmask[i] = px[0] >= MASK_THRESHOLD;
        }
        visible.push(vmask);
    }

    Ok(LoadedSet {
        manifest,
        dir: dir.to_path_buf(),
        completed,
        visible,
        silhouette,
    })
}

fn count(mask: &[bool]) -> u64 {
    mask.iter().filter(|&&b| b).count() as u64
}

fn bbox_of(mask: &[bool], w: u32, h: u32) -> Option<[u32; 4]> {
    let (mut min_x, mut min_y) = (u32::MAX, u32::MAX);
    let (mut max_x, mut max_y) = (0u32, 0u32);
    let mut any = false;
    for y in 0..h {
        for x in 0..w {
            if mask[(y * w + x) as usize] {
                any = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    if any {
        Some([min_x, min_y, max_x - min_x + 1, max_y - min_y + 1])
    } else {
        None
    }
}

/// The partition validator. Reloads the set from disk and checks, in order:
/// format tag, taxonomy, z-order, file presence, SHA-256 of every file,
/// canvases, per-layer counts and bboxes, visible ⊆ completed, visible
/// masks pairwise disjoint, visible union == silhouette, silhouette count.
pub fn validate(dir: &Path) -> Result<Manifest, LayersplitError> {
    let set = load(dir)?;
    let m = &set.manifest;
    let w = m.canvas.width;
    let h = m.canvas.height;
    let n_px = set.silhouette.len();

    let mut seen = std::collections::HashSet::new();
    for entry in &m.layers {
        if !seen.insert(entry.name.clone()) {
            return Err(LayersplitError::DuplicateLayer {
                name: entry.name.clone(),
            });
        }
    }

    for (z, entry) in m.layers.iter().enumerate() {
        let v = count(&set.visible[z]);
        if v != entry.visible_px {
            return Err(LayersplitError::PixelCount {
                name: entry.name.clone(),
                field: "visible_px".to_string(),
                expected: entry.visible_px,
                found: v,
            });
        }
        let c = count(&set.completed[z]);
        if c != entry.completed_px {
            return Err(LayersplitError::PixelCount {
                name: entry.name.clone(),
                field: "completed_px".to_string(),
                expected: entry.completed_px,
                found: c,
            });
        }
        let bb = bbox_of(&set.completed[z], w, h);
        if bb != entry.bbox {
            return Err(LayersplitError::Bbox {
                name: entry.name.clone(),
                expected: entry.bbox,
                found: bb,
            });
        }
        let not_subset = set.visible[z]
            .iter()
            .zip(set.completed[z].iter())
            .filter(|pair| *pair.0 && !*pair.1)
            .count() as u64;
        if not_subset > 0 {
            return Err(LayersplitError::VisibleNotSubset {
                name: entry.name.clone(),
                count: not_subset,
            });
        }
    }

    for a in 0..TAXONOMY.len() {
        for b in (a + 1)..TAXONOMY.len() {
            let overlap = set.visible[a]
                .iter()
                .zip(set.visible[b].iter())
                .filter(|pair| *pair.0 && *pair.1)
                .count() as u64;
            if overlap > 0 {
                return Err(LayersplitError::VisibleOverlap {
                    a: TAXONOMY[a].to_string(),
                    b: TAXONOMY[b].to_string(),
                    count: overlap,
                });
            }
        }
    }

    let mut union = vec![false; n_px];
    for v in &set.visible {
        for (u, &x) in union.iter_mut().zip(v.iter()) {
            *u |= x;
        }
    }
    let union_px = count(&union);
    let silhouette_px = count(&set.silhouette);
    if silhouette_px != m.silhouette_px {
        return Err(LayersplitError::SilhouetteCount {
            expected: m.silhouette_px,
            found: silhouette_px,
        });
    }
    let missing = set
        .silhouette
        .iter()
        .zip(union.iter())
        .filter(|pair| *pair.0 && !*pair.1)
        .count() as u64;
    let extra = union
        .iter()
        .zip(set.silhouette.iter())
        .filter(|pair| *pair.0 && !*pair.1)
        .count() as u64;
    if missing > 0 || extra > 0 {
        return Err(LayersplitError::SilhouetteMismatch {
            union_px,
            silhouette_px,
            missing,
            extra,
        });
    }

    Ok(set.manifest)
}

/// One displacement's exposure count for one audit subject.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DisplacementResult {
    pub dx: i32,
    pub dy: i32,
    pub exposed_px: u64,
}

/// One audit subject's results.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubjectResult {
    /// Layer name, or `head_group`.
    pub subject: String,
    pub members: Vec<String>,
    pub rated_px: i32,
    pub displacements: Vec<DisplacementResult>,
    /// Worst (largest) exposure at or below the rated displacement.
    pub worst_exposed_px: u64,
    pub pass: bool,
}

/// The full exposure-audit report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditReport {
    pub subjects: Vec<SubjectResult>,
    pub pass: bool,
}

fn audit_subjects() -> Vec<(String, Vec<String>)> {
    let mut subjects: Vec<(String, Vec<String>)> = Vec::new();
    for name in ["arm_l", "arm_r", "hair_front", "accessory"] {
        subjects.push((name.to_string(), vec![name.to_string()]));
    }
    subjects.push((
        "head_group".to_string(),
        HEAD_GROUP.iter().map(|s| s.to_string()).collect(),
    ));
    subjects
}

/// Run the exposure audit on a set reloaded from disk.
///
/// For each subject and displacement: the subject's layers' completed masks
/// are translated by (dx, dy); every other layer's completed mask stays.
/// A pixel of the subject's original visible footprint is exposed when it
/// lies inside the silhouette and no post-move completed mask covers it.
pub fn audit(dir: &Path) -> Result<AuditReport, LayersplitError> {
    let set = load(dir)?;
    let m = &set.manifest;
    let w = m.canvas.width as i32;
    let h = m.canvas.height as i32;
    let n_px = set.silhouette.len();
    let index_of: BTreeMap<&str, usize> = TAXONOMY
        .iter()
        .enumerate()
        .map(|(i, n)| (*n, i))
        .collect();

    let mut subject_results = Vec::new();
    let mut all_pass = true;
    for (subject, members) in audit_subjects() {
        let rated = rated_displacement(&subject);
        let member_idx: Vec<usize> = members.iter().map(|n| index_of[n.as_str()]).collect();
        let is_member = |z: usize| member_idx.contains(&z);

        // Original visible footprint of the subject.
        let mut footprint = vec![false; n_px];
        for &z in &member_idx {
            for (f, &v) in footprint.iter_mut().zip(set.visible[z].iter()) {
                *f |= v;
            }
        }

        let mut results = Vec::new();
        let mut worst = 0u64;
        let mut subject_pass = true;
        for (dx, dy) in displacements(&subject) {
            // Post-move coverage: static completed masks of non-members,
            // plus members' completed masks translated by (dx, dy).
            let mut covered = vec![false; n_px];
            for z in 0..TAXONOMY.len() {
                if is_member(z) {
                    continue;
                }
                for (c, &x) in covered.iter_mut().zip(set.completed[z].iter()) {
                    *c |= x;
                }
            }
            for &z in &member_idx {
                for y in 0..h {
                    for x in 0..w {
                        let sx = x - dx;
                        let sy = y - dy;
                        if sx < 0 || sy < 0 || sx >= w || sy >= h {
                            continue;
                        }
                        if set.completed[z][(sy * w + sx) as usize] {
                            covered[(y * w + x) as usize] = true;
                        }
                    }
                }
            }
            let mut exposed = 0u64;
            for i in 0..n_px {
                if footprint[i] && set.silhouette[i] && !covered[i] {
                    exposed += 1;
                }
            }
            if dx.abs().max(dy.abs()) <= rated {
                worst = worst.max(exposed);
                if exposed > 0 {
                    subject_pass = false;
                }
            }
            results.push(DisplacementResult {
                dx,
                dy,
                exposed_px: exposed,
            });
        }
        all_pass &= subject_pass;
        subject_results.push(SubjectResult {
            subject,
            members,
            rated_px: rated,
            displacements: results,
            worst_exposed_px: worst,
            pass: subject_pass,
        });
    }

    Ok(AuditReport {
        subjects: subject_results,
        pass: all_pass,
    })
}

/// Serialize an audit report as the manifest's `audit` block value.
pub fn audit_block(report: &AuditReport) -> serde_json::Value {
    serde_json::to_value(report).expect("audit report serializes")
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn taxonomy_is_the_design_order() {
        assert_eq!(TAXONOMY.len(), 13);
        assert_eq!(TAXONOMY[0], "hair_back");
        assert_eq!(TAXONOMY[12], "accessory");
        assert_eq!(HEAD_GROUP.len(), 7);
    }

    #[test]
    fn displacement_sets_match_the_design() {
        let arms = displacements("arm_l");
        assert_eq!(arms.len(), 9);
        assert!(arms.contains(&(24, 0)));
        assert!(arms.contains(&(-24, 0)));
        assert!(arms.contains(&(0, 24)));
        assert!(!arms.contains(&(0, -8)));
        let head = displacements("head_group");
        assert_eq!(head.len(), 6);
        assert!(head.contains(&(16, 0)));
        assert!(!head.contains(&(24, 0)));
    }

    #[test]
    fn rated_displacements_match_the_design() {
        assert_eq!(rated_displacement("arm_l"), 24);
        assert_eq!(rated_displacement("arm_r"), 24);
        assert_eq!(rated_displacement("accessory"), 24);
        assert_eq!(rated_displacement("hair_front"), 16);
        assert_eq!(rated_displacement("head_group"), 16);
    }
}
