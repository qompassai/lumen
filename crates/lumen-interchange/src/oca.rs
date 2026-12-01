//! The OCA exporter: a scene's layers projected into
//! the Open Cel Animation format.
//!
//! Format of record: the OCA specification, RxLaboratory
//! (oca.rxlab.guide), version 1.3.0. An OCA export is a
//! folder `<name>.oca` holding one JSON document of the
//! same name and the layers' frame media in subfolders.
//! The exporter produces the file set in memory —
//! `(path, bytes)` pairs relative to the export root —
//! and [`OcaExport::write_to`] materialises it; callers
//! that need another sink (an archive, a stream) take the
//! pairs directly.
//!
//! The scene input is this crate's own mirror of the
//! estate's layer data — vector levels by value (the
//! `lumen-vector` document), paint layers by their PNG
//! media plus the paint document's layer properties
//! (name, opacity, blend mode, visibility, alpha lock).
//! The mirror is deliberate: this crate is a self-contained
//! shared-core crate, and the paint document lives in a
//! different tree; depending on it would couple the two
//! engines the independence ruling keeps apart. The CLI
//! builds the input from a manifest document; library
//! callers build it from their own documents.
//!
//! The mapping (root object fields per the spec):
//!
//! - Layers are written bottom-to-top, the spec's order:
//!   the input lists them in that same order.
//! - `frameRate` = the scene rate as a float; `startTime`
//!   and `endTime` (exclusive) = the scene range.
//! - A layer's frames carry `frameNumber` (document
//!   frame) and `duration`; media live at
//!   `<scene>/<layer>/<layer>_<frame:05>.<ext>`.
//! - Vector levels travel as `vectorlayer` SVG media
//!   (see `svg`); paint frames as `paintlayer` PNG media.
//! - Blend modes map by name: the estate's Normal /
//!   Multiply / Overlay are OCA's `normal` / `multiply`
//!   / `overlay` identifiers exactly. Opacity (0–255 in
//!   the paint document) becomes the spec's 0–1 float.
//! - `position` is the layer centre; `label` −1 (the
//!   spec's "no label"); `colorDepth` `U8`; layers are
//!   `animated` exactly when they carry more than one
//!   frame.
//!
//! What does not map, and is reported:
//!
//! - **Alpha lock.** The paint document's per-layer
//!   alpha lock has no OCA property (OCA's `inheritAlpha`
//!   is the different, parent-alpha mechanism, and is
//!   written false). Reported per layer that sets it.
//! - **Palette indirection** and **width profiles** on
//!   vector levels: see `svg`. Reported per distinct
//!   level.
//! - **Fit scaling.** The estate renderer scales a level
//!   to fit the frame; OCA positions media at native
//!   size and never scales. A level whose canvas differs
//!   from the scene size is reported, with both sizes.
//!
//! Every bundle also carries the estate meta file
//! (`lumen_meta.json` at the bundle root, format
//! `lumen-interchange-oca-meta/1`): the document's
//! SHA-256, the exporter and its version, the format
//! versions, and the loss report's name. It is
//! deterministic — twin exports carry identical meta —
//! and [`read_oca_meta`] verifies it against the
//! bundle's own document before surfacing it.
//!
//! Refusals (fail-closed): duplicate layer names (the
//! spec requires uniqueness — paths and identity ride on
//! them; one refusal names every collision group with
//! its layer indices), a layer mixing vector and paint
//! frames (one refusal names every mixed layer with the
//! frame ranges of each kind), frames
//! overlapping or leaving the scene range, an empty
//! layer, a frame outside the range, and media whose
//! declared size disagrees with its bytes.
//!
//! The census behind those refusals is also the
//! crate's document validation: [`validate_scene`]
//! runs it on its own, so a scene's defects surface
//! at authoring time rather than export time. The
//! export still censuses for itself — validation is
//! the early surface, never a substitute check the
//! export trusts.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Map, Value};

use lumen_vector::VectorLevel;
use lumen_vector::canonical::{fmt_f64, sha256_hex, to_canonical_json};

use crate::report::LossReport;
use crate::svg::{ProfileStats, level_to_svg};
use crate::{InterchangeError, InterchangeResult};

/// The OCA version this exporter writes (spec 1.3.0).
pub const OCA_VERSION: &str = "1.3.0";

/// A layer's blend mode, mirroring the paint document's
/// three modes. OCA's identifiers for these three are
/// the same names in lowercase.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OcaBlend {
    /// Normal compositing.
    Normal,
    /// Multiply.
    Multiply,
    /// Overlay.
    Overlay,
}

impl OcaBlend {
    /// The OCA blending-mode identifier.
    pub fn identifier(self) -> &'static str {
        match self {
            OcaBlend::Normal => "normal",
            OcaBlend::Multiply => "multiply",
            OcaBlend::Overlay => "overlay",
        }
    }

    /// Parses the paint document's serialization
    /// (`"Normal"` / `"Multiply"` / `"Overlay"`).
    pub fn from_paint_name(name: &str) -> InterchangeResult<OcaBlend> {
        match name {
            "Normal" => Ok(OcaBlend::Normal),
            "Multiply" => Ok(OcaBlend::Multiply),
            "Overlay" => Ok(OcaBlend::Overlay),
            other => Err(InterchangeError::new(
                "INT-OCA-BLEND",
                format!("blend mode {other:?} is not one of the paint document's three"),
            )),
        }
    }
}

/// One frame's media: a vector level (projected to SVG)
/// or PNG bytes with their pixel size.
#[derive(Debug, Clone, PartialEq)]
pub enum OcaMedia {
    /// A vector level, projected to SVG at export.
    Vector(VectorLevel),
    /// PNG media bytes and their pixel dimensions.
    Png {
        /// The PNG file's bytes.
        bytes: Vec<u8>,
        /// Pixel width.
        width: u32,
        /// Pixel height.
        height: u32,
    },
}

impl OcaMedia {
    /// The media file's extension, without the dot.
    pub fn extension(&self) -> &'static str {
        match self {
            OcaMedia::Vector(_) => "svg",
            OcaMedia::Png { .. } => "png",
        }
    }

    /// The media's pixel size (a vector level's canvas,
    /// rounded to whole pixels).
    pub fn pixel_size(&self) -> (u32, u32) {
        match self {
            OcaMedia::Vector(level) => (
                level.canvas[0].round() as u32,
                level.canvas[1].round() as u32,
            ),
            OcaMedia::Png { width, height, .. } => (*width, *height),
        }
    }
}

/// One exposed frame of a layer: media shown from
/// `start` for `duration` frames.
#[derive(Debug, Clone, PartialEq)]
pub struct OcaFrame {
    /// First frame of the exposure (document frame).
    pub start: i64,
    /// Length of the exposure, in frames (≥ 1).
    pub duration: i64,
    /// The frame's media.
    pub media: OcaMedia,
}

/// One layer of the scene input, in bottom-to-top order
/// in [`OcaScene::layers`].
#[derive(Debug, Clone, PartialEq)]
pub struct OcaLayer {
    /// Layer name — unique in the scene (spec rule).
    pub name: String,
    /// Opacity, 0–1.
    pub opacity: f64,
    /// Blend mode.
    pub blend: OcaBlend,
    /// Visibility.
    pub visible: bool,
    /// The paint document's alpha lock. OCA has no
    /// equivalent; reported as loss when set.
    pub lock_alpha: bool,
    /// Exposed frames, in frame order.
    pub frames: Vec<OcaFrame>,
}

/// The scene to export: header fields plus layers.
#[derive(Debug, Clone, PartialEq)]
pub struct OcaScene {
    /// Scene name; becomes the `.oca` folder name
    /// (sanitised to filename-safe characters, and the
    /// sanitising is reported when it changes the name).
    pub name: String,
    /// Canvas width in pixels.
    pub width: u32,
    /// Canvas height in pixels.
    pub height: u32,
    /// Frame-rate numerator.
    pub rate_num: u64,
    /// Frame-rate denominator.
    pub rate_den: u64,
    /// First frame of the scene range.
    pub range_start: i64,
    /// Last frame of the scene range (inclusive).
    pub range_end: i64,
    /// Background colour, RGBA, each channel 0–1.
    pub background: [f64; 4],
    /// Layers, bottom-to-top.
    pub layers: Vec<OcaLayer>,
}

/// A finished OCA export: the folder name, the file set
/// as `(path, bytes)` pairs relative to the export root,
/// and the loss report.
#[derive(Debug)]
pub struct OcaExport {
    /// The `.oca` folder's name.
    pub folder_name: String,
    /// Files in deterministic (sorted-path) order.
    pub files: Vec<(String, Vec<u8>)>,
    /// What did not map.
    pub report: LossReport,
}

impl OcaExport {
    /// Writes the file set under `root`, creating
    /// `root/<folder>`. Refuses when the folder already
    /// exists — an export never silently overwrites.
    pub fn write_to(&self, root: &Path) -> InterchangeResult<()> {
        let folder = root.join(&self.folder_name);
        if folder.exists() {
            return Err(InterchangeError::new(
                "INT-OCA-EXISTS",
                format!("export folder {} already exists", folder.display()),
            ));
        }
        for (relative, bytes) in &self.files {
            let target = root.join(relative);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|e| {
                    InterchangeError::new(
                        "INT-OCA-IO",
                        format!("creating {}: {e}", parent.display()),
                    )
                })?;
            }
            std::fs::write(&target, bytes).map_err(|e| {
                InterchangeError::new("INT-OCA-IO", format!("writing {}: {e}", target.display()))
            })?;
        }
        Ok(())
    }
}

/// Exports a scene to OCA: the JSON document plus one
/// media file per exposed frame, with the loss report.
pub fn export_oca(scene: &OcaScene) -> InterchangeResult<OcaExport> {
    census_scene(scene)?;
    let mut report = LossReport::new();

    let folder_base = sanitize(&scene.name);
    if folder_base != scene.name {
        report.add(
            "oca",
            "scene-name-sanitized",
            format!(
                "scene name {:?} is written as folder name {:?}",
                scene.name, folder_base
            ),
            1,
        );
    }
    let folder_name = format!("{folder_base}.oca");

    // Media files, deduplicated by content where the
    // format lets identical frames share one file: each
    // frame entry names its own path, so files are per
    // (layer, frame); identical vector levels still
    // project once for the loss census.
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut seen_levels: Vec<(String, Vec<ProfileStats>, u64)> = Vec::new(); // (hash, profile stats, count)
    let mut layer_values: Vec<Value> = Vec::with_capacity(scene.layers.len());

    for (layer_index, layer) in scene.layers.iter().enumerate() {
        if layer.lock_alpha {
            report.add(
                "oca",
                "lock-alpha",
                format!(
                    "layer {:?} locks alpha; OCA has no alpha-lock property",
                    layer.name
                ),
                1,
            );
        }
        let layer_dir = sanitize(&layer.name);
        let kind = layer_kind(layer)?;
        let mut frame_values: Vec<Value> = Vec::with_capacity(layer.frames.len());
        for frame in &layer.frames {
            let (width, height) = frame.media.pixel_size();
            let file_name = format!(
                "{}/{}/{}_{:05}.{}",
                folder_base,
                layer_dir,
                layer_dir,
                frame.start,
                frame.media.extension()
            );
            let bytes = match &frame.media {
                OcaMedia::Vector(level) => {
                    let projection = level_to_svg(level);
                    let hash = level.document_hash();
                    match seen_levels.iter_mut().find(|(h, _, _)| *h == hash) {
                        Some(slot) => slot.2 += 1,
                        None => seen_levels.push((hash, projection.profile_stats.clone(), 1)),
                    }
                    projection.text.into_bytes()
                }
                OcaMedia::Png { bytes, .. } => bytes.clone(),
            };
            files.insert(format!("{folder_name}/{file_name}"), bytes);

            let mut frame_object = Map::new();
            frame_object.insert("duration".to_string(), Value::from(frame.duration));
            frame_object.insert("fileName".to_string(), Value::String(file_name));
            frame_object.insert("frameNumber".to_string(), Value::from(frame.start));
            frame_object.insert("height".to_string(), Value::from(height));
            frame_object.insert("meta".to_string(), Value::Object(Map::new()));
            frame_object.insert(
                "name".to_string(),
                Value::String(format!("{}_{:05}", layer_dir, frame.start)),
            );
            frame_object.insert("opacity".to_string(), json_f64(1.0));
            frame_object.insert(
                "position".to_string(),
                Value::Array(vec![
                    json_f64(width as f64 / 2.0),
                    json_f64(height as f64 / 2.0),
                ]),
            );
            frame_object.insert("width".to_string(), Value::from(width));
            frame_values.push(Value::Object(frame_object));
            report.record_mapped("oca.frame", 1);
        }

        let (layer_type, file_type) = match kind {
            LayerKind::Vector => ("vectorlayer", "svg"),
            LayerKind::Paint => ("paintlayer", "png"),
        };
        let mut layer_object = Map::new();
        layer_object.insert("animated".to_string(), Value::Bool(layer.frames.len() > 1));
        layer_object.insert(
            "blendingMode".to_string(),
            Value::String(layer.blend.identifier().to_string()),
        );
        layer_object.insert("childLayers".to_string(), Value::Array(Vec::new()));
        layer_object.insert("fileType".to_string(), Value::String(file_type.to_string()));
        layer_object.insert("frames".to_string(), Value::Array(frame_values));
        layer_object.insert("height".to_string(), Value::from(scene.height));
        layer_object.insert("id".to_string(), Value::from(layer_index as u64));
        layer_object.insert("inheritAlpha".to_string(), Value::Bool(false));
        layer_object.insert("label".to_string(), Value::from(-1_i64));
        layer_object.insert("meta".to_string(), Value::Object(Map::new()));
        layer_object.insert("name".to_string(), Value::String(layer.name.clone()));
        layer_object.insert("opacity".to_string(), json_f64(layer.opacity));
        layer_object.insert("passThrough".to_string(), Value::Bool(false));
        layer_object.insert(
            "position".to_string(),
            Value::Array(vec![
                json_f64(scene.width as f64 / 2.0),
                json_f64(scene.height as f64 / 2.0),
            ]),
        );
        layer_object.insert("reference".to_string(), Value::Bool(false));
        layer_object.insert("type".to_string(), Value::String(layer_type.to_string()));
        layer_object.insert("visible".to_string(), Value::Bool(layer.visible));
        layer_object.insert("width".to_string(), Value::from(scene.width));
        layer_values.push(Value::Object(layer_object));
        report.record_mapped("oca.layer", 1);
    }

    // Vector-level losses, once per distinct level.
    for (hash, profile_stats, _count) in &seen_levels {
        report.add(
            "oca",
            "palette-style-indirection",
            format!(
                "vector level {hash}: strokes carry resolved colours in SVG; \
                 recolouring by style edit does not cross"
            ),
            1,
        );
        if !profile_stats.is_empty() {
            // Each flattened stroke's profile is
            // quantified — min, mean, max — so the peak
            // width's overstatement is numerically
            // visible (Owner ruling 2026-12-01, Item
            // 14B walk #5).
            let quantified: Vec<String> = profile_stats
                .iter()
                .map(|stats| {
                    format!(
                        "stroke {}: min {}, mean {}, max {}",
                        stats.stroke,
                        fmt_f64(stats.min),
                        fmt_f64(stats.mean),
                        fmt_f64(stats.max)
                    )
                })
                .collect();
            report.add(
                "oca",
                "stroke-width-profile",
                format!(
                    "vector level {hash}: {} stroke(s) had a per-anchor \
                     width profile, flattened to the peak width in SVG — {}",
                    profile_stats.len(),
                    quantified.join("; ")
                ),
                profile_stats.len() as u64,
            );
        }
    }
    // Fit and rounding losses, once per distinct level.
    let mut fit_seen: Vec<String> = Vec::new();
    for layer in &scene.layers {
        for frame in &layer.frames {
            if let OcaMedia::Vector(level) = &frame.media {
                let hash = level.document_hash();
                if fit_seen.contains(&hash) {
                    continue;
                }
                fit_seen.push(hash);
                let (w, h) = frame.media.pixel_size();
                if w != scene.width || h != scene.height {
                    report.add(
                        "oca",
                        "vector-level-fit-scaling",
                        format!(
                            "level {:?} canvas {}x{} differs from the scene {}x{}: \
                             the estate renderer fit-scales it, OCA places media \
                             at native size",
                            level.name, w, h, scene.width, scene.height
                        ),
                        1,
                    );
                }
                if (level.canvas[0] - level.canvas[0].round()).abs() > 1e-9
                    || (level.canvas[1] - level.canvas[1].round()).abs() > 1e-9
                {
                    report.add(
                        "oca",
                        "vector-level-canvas-rounded",
                        format!(
                            "level {:?} canvas {:?} is not whole pixels; \
                             OCA media sizes are whole pixels",
                            level.name, level.canvas
                        ),
                        1,
                    );
                }
            }
        }
    }

    let mut root = Map::new();
    root.insert(
        "backgroundColor".to_string(),
        Value::Array(scene.background.iter().map(|c| json_f64(*c)).collect()),
    );
    root.insert("colorDepth".to_string(), Value::String("U8".to_string()));
    root.insert("endTime".to_string(), Value::from(scene.range_end + 1));
    root.insert(
        "frameRate".to_string(),
        json_f64(scene.rate_num as f64 / scene.rate_den as f64),
    );
    root.insert("height".to_string(), Value::from(scene.height));
    root.insert("layers".to_string(), Value::Array(layer_values));
    root.insert("name".to_string(), Value::String(scene.name.clone()));
    root.insert(
        "ocaVersion".to_string(),
        Value::String(OCA_VERSION.to_string()),
    );
    root.insert("startTime".to_string(), Value::from(scene.range_start));
    root.insert("width".to_string(), Value::from(scene.width));

    let json_text = format!("{}\n", to_canonical_json(&Value::Object(root)));
    let document_bytes = json_text.into_bytes();
    files.insert(
        format!("{folder_name}/{folder_base}.oca"),
        document_bytes.clone(),
    );
    // The estate meta file, inside the bundle (Owner
    // ruling 2026-12-01, Item 14B walk #8): minimal —
    // the document's hash, the exporter, the format
    // versions, and the loss report's name — under an
    // estate-prefixed name external tools ignore. It is
    // derived only from the export itself, so twin
    // exports carry byte-identical meta.
    let meta = OcaMeta {
        document_sha256: sha256_hex(&document_bytes),
        exporter: format!("lumen-interchange {}", env!("CARGO_PKG_VERSION")),
        oca_version: OCA_VERSION.to_string(),
        loss_report: format!("{folder_name}.loss.json"),
    };
    files.insert(
        format!("{folder_name}/{OCA_META_FILE_NAME}"),
        meta.to_file_bytes(),
    );

    Ok(OcaExport {
        folder_name,
        files: files.into_iter().collect(),
        report,
    })
}

/// The bundle meta file's name, at the bundle root:
/// estate-prefixed (`lumen_`) so external OCA tools
/// ignore it safely.
pub const OCA_META_FILE_NAME: &str = "lumen_meta.json";
/// The bundle meta format tag.
pub const OCA_META_FORMAT: &str = "lumen-interchange-oca-meta/1";

/// The estate meta document inside an OCA bundle
/// (format `lumen-interchange-oca-meta/1`): the minimal
/// provenance an estate reader needs — which document
/// this bundle carries (by hash), who exported it, the
/// format versions in play, and where the loss report
/// lives (beside the bundle folder, as the CLI writes
/// it). Deterministic: no timestamps, no host data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OcaMeta {
    /// SHA-256 of the bundle's own `.oca` document
    /// bytes, lowercase hex — the pairing a reader
    /// verifies before trusting the meta.
    pub document_sha256: String,
    /// The exporter and its version
    /// (`lumen-interchange <version>`).
    pub exporter: String,
    /// The OCA format version the bundle speaks.
    pub oca_version: String,
    /// The loss report's file name, written beside the
    /// bundle folder.
    pub loss_report: String,
}

impl OcaMeta {
    /// The meta as canonical JSON.
    pub fn to_json(&self) -> String {
        let mut formats = Map::new();
        formats.insert(
            "loss_report".to_string(),
            Value::String("lumen-interchange-loss/1".to_string()),
        );
        formats.insert(
            "meta".to_string(),
            Value::String(OCA_META_FORMAT.to_string()),
        );
        formats.insert("oca".to_string(), Value::String(self.oca_version.clone()));
        let mut root = Map::new();
        root.insert(
            "document_sha256".to_string(),
            Value::String(self.document_sha256.clone()),
        );
        root.insert("exporter".to_string(), Value::String(self.exporter.clone()));
        root.insert(
            "format".to_string(),
            Value::String(OCA_META_FORMAT.to_string()),
        );
        root.insert("formats".to_string(), Value::Object(formats));
        root.insert(
            "loss_report".to_string(),
            Value::String(self.loss_report.clone()),
        );
        to_canonical_json(&Value::Object(root))
    }

    /// The meta's file bytes (canonical JSON, one
    /// trailing newline — the bundle document's own
    /// convention).
    pub fn to_file_bytes(&self) -> Vec<u8> {
        format!("{}\n", self.to_json()).into_bytes()
    }
}

fn meta_shape_error(message: impl Into<String>) -> InterchangeError {
    InterchangeError::new("INT-OCA-META", message)
}

/// Parses and validates a bundle meta document. Shape
/// problems refuse as `INT-OCA-META`.
pub fn parse_oca_meta(text: &str) -> InterchangeResult<OcaMeta> {
    let doc: Value = serde_json::from_str(text)
        .map_err(|e| meta_shape_error(format!("bundle meta is not JSON: {e}")))?;
    let root = doc
        .as_object()
        .ok_or_else(|| meta_shape_error("bundle meta is not an object"))?;
    match root.get("format").and_then(Value::as_str) {
        Some(OCA_META_FORMAT) => {}
        other => {
            return Err(meta_shape_error(format!(
                "bundle meta format is {other:?}, not {OCA_META_FORMAT}"
            )));
        }
    }
    let field = |name: &str| -> InterchangeResult<String> {
        root.get(name)
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| meta_shape_error(format!("bundle meta {name} is missing")))
    };
    let document_sha256 = field("document_sha256")?;
    if document_sha256.len() != 64
        || !document_sha256
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(meta_shape_error(
            "bundle meta document_sha256 is not a lowercase hex SHA-256",
        ));
    }
    let oca_version = root
        .get("formats")
        .and_then(Value::as_object)
        .and_then(|formats| formats.get("oca"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| meta_shape_error("bundle meta formats.oca is missing"))?;
    Ok(OcaMeta {
        document_sha256,
        exporter: field("exporter")?,
        oca_version,
        loss_report: field("loss_report")?,
    })
}

/// The reader path for an OCA bundle's file set: when
/// the estate meta file is present, its fields are
/// surfaced — after verifying its `document_sha256`
/// against the bundle's own document bytes. A mismatch
/// refuses as `INT-OCA-META-MISMATCH` (the same posture
/// as the XDTS sidecar pairing: a meta that does not
/// belong to this document is never trusted). When the
/// meta is absent — a bundle from another exporter, or
/// an older estate export — the read succeeds with
/// `None`: today's behaviour, unchanged.
pub fn read_oca_meta(files: &[(String, Vec<u8>)]) -> InterchangeResult<Option<OcaMeta>> {
    let Some((_, meta_bytes)) = files
        .iter()
        .find(|(path, _)| path.ends_with(OCA_META_FILE_NAME))
    else {
        return Ok(None);
    };
    let meta_text = String::from_utf8(meta_bytes.clone())
        .map_err(|_| meta_shape_error("bundle meta is not UTF-8"))?;
    let meta = parse_oca_meta(&meta_text)?;
    let document = files
        .iter()
        .find(|(path, _)| path.ends_with(".oca"))
        .ok_or_else(|| meta_shape_error("bundle carries a meta but no .oca document"))?;
    let actual = sha256_hex(&document.1);
    if meta.document_sha256 != actual {
        return Err(InterchangeError::new(
            "INT-OCA-META-MISMATCH",
            format!(
                "bundle meta is bound to document sha256 {} but the bundle's \
                 document hashes to {actual}; the meta belongs to a \
                 different document",
                meta.document_sha256
            ),
        ));
    }
    Ok(Some(meta))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LayerKind {
    Vector,
    Paint,
}

fn layer_kind(layer: &OcaLayer) -> InterchangeResult<LayerKind> {
    let mut kind: Option<LayerKind> = None;
    for frame in &layer.frames {
        let frame_kind = match frame.media {
            OcaMedia::Vector(_) => LayerKind::Vector,
            OcaMedia::Png { .. } => LayerKind::Paint,
        };
        match kind {
            None => kind = Some(frame_kind),
            Some(existing) if existing != frame_kind => {
                return Err(InterchangeError::new(
                    "INT-OCA-MIXED-MEDIA",
                    format!(
                        "layer {:?} mixes vector and paint frames; an OCA layer \
                         carries one media kind",
                        layer.name
                    ),
                ));
            }
            _ => {}
        }
    }
    kind.ok_or_else(|| {
        InterchangeError::new(
            "INT-OCA-EMPTY-LAYER",
            format!("layer {:?} carries no frames", layer.name),
        )
    })
}

/// The mixed-media census: one refusal naming every
/// layer that mixes media kinds, with the frame ranges
/// each kind covers in that layer — never a
/// fail-on-first that hides the other mixed layers
/// (Owner ruling 2026-12-01, Item 14B walk #4: the
/// refusal is kept, and it must name the split).
fn census_media_kinds(scene: &OcaScene) -> InterchangeResult<()> {
    let mut mixed: Vec<String> = Vec::new();
    for layer in &scene.layers {
        let mut vector_ranges: Vec<String> = Vec::new();
        let mut paint_ranges: Vec<String> = Vec::new();
        for frame in &layer.frames {
            let range = format!("{}..={}", frame.start, frame.start + frame.duration - 1);
            match frame.media {
                OcaMedia::Vector(_) => vector_ranges.push(range),
                OcaMedia::Png { .. } => paint_ranges.push(range),
            }
        }
        if !vector_ranges.is_empty() && !paint_ranges.is_empty() {
            mixed.push(format!(
                "{:?} (vector frames {}; paint frames {})",
                layer.name,
                vector_ranges.join(", "),
                paint_ranges.join(", ")
            ));
        }
    }
    if mixed.is_empty() {
        Ok(())
    } else {
        Err(InterchangeError::new(
            "INT-OCA-MIXED-MEDIA",
            format!(
                "layers mix media kinds: {}; an OCA layer carries one media kind",
                mixed.join("; ")
            ),
        ))
    }
}

/// Validates a scene document without exporting it:
/// the scene census — names unique, media kinds pure
/// per layer, frames ordered, non-overlapping, inside
/// the range, sizes sane — run on its own, so a
/// document's defects surface at authoring time
/// rather than at export time (Owner ruling
/// 2026-12-01, Item 14B walk #3 follow-on: duplicate
/// layer names belong in upstream document
/// validation). The CLI's `validate-oca` command is
/// this check over a manifest document. The export
/// runs the same census itself, so a document that
/// passes here cannot fail there on a census rule,
/// and a document edited between the two is
/// re-checked there.
pub fn validate_scene(scene: &OcaScene) -> InterchangeResult<()> {
    census_scene(scene)
}

/// The scene census: names unique, frames ordered,
/// non-overlapping, inside the range, sizes sane.
fn census_scene(scene: &OcaScene) -> InterchangeResult<()> {
    if scene.name.is_empty() {
        return Err(InterchangeError::new(
            "INT-OCA-SHAPE",
            "scene name is empty",
        ));
    }
    if scene.width == 0 || scene.height == 0 {
        return Err(InterchangeError::new(
            "INT-OCA-SHAPE",
            "scene canvas is empty",
        ));
    }
    if scene.rate_num == 0 || scene.rate_den == 0 {
        return Err(InterchangeError::new(
            "INT-OCA-SHAPE",
            "scene rate is not positive",
        ));
    }
    if scene.range_start < 0 || scene.range_end < scene.range_start {
        return Err(InterchangeError::new(
            "INT-OCA-RANGE",
            format!(
                "scene range {}..={} is empty or negative",
                scene.range_start, scene.range_end
            ),
        ));
    }
    for channel in scene.background {
        if !(0.0..=1.0).contains(&channel) {
            return Err(InterchangeError::new(
                "INT-OCA-SHAPE",
                "background colour channel leaves 0..=1",
            ));
        }
    }
    // Duplicate layer names: one refusal naming every
    // collision group — each duplicated name with the
    // indices of all layers carrying it — never a
    // fail-on-first that hides the other collisions
    // (Owner ruling 2026-12-01, Item 14B walk #3: the
    // refusal is kept, and it must enumerate).
    let mut name_groups: Vec<(&str, Vec<usize>)> = Vec::new();
    for (index, layer) in scene.layers.iter().enumerate() {
        match name_groups.iter_mut().find(|(name, _)| *name == layer.name) {
            Some((_, indices)) => indices.push(index),
            None => name_groups.push((layer.name.as_str(), vec![index])),
        }
    }
    let collisions: Vec<String> = name_groups
        .iter()
        .filter(|(_, indices)| indices.len() > 1)
        .map(|(name, indices)| {
            let listed: Vec<String> = indices.iter().map(usize::to_string).collect();
            format!("{name:?} on layers {}", listed.join(", "))
        })
        .collect();
    if !collisions.is_empty() {
        return Err(InterchangeError::new(
            "INT-OCA-DUP-LAYER",
            format!(
                "layer names are not unique: {}; OCA layer names must be unique",
                collisions.join("; ")
            ),
        ));
    }
    census_media_kinds(scene)?;
    for layer in &scene.layers {
        if layer.name.is_empty() {
            return Err(InterchangeError::new(
                "INT-OCA-SHAPE",
                "a layer name is empty",
            ));
        }
        if !(0.0..=1.0).contains(&layer.opacity) {
            return Err(InterchangeError::new(
                "INT-OCA-SHAPE",
                format!("layer {:?} opacity leaves 0..=1", layer.name),
            ));
        }
        if layer.frames.is_empty() {
            return Err(InterchangeError::new(
                "INT-OCA-EMPTY-LAYER",
                format!("layer {:?} carries no frames", layer.name),
            ));
        }
        let mut covered_through: Option<i64> = None;
        for frame in &layer.frames {
            if frame.duration < 1 {
                return Err(InterchangeError::new(
                    "INT-OCA-SHAPE",
                    format!(
                        "layer {:?} frame at {} has duration {}",
                        layer.name, frame.start, frame.duration
                    ),
                ));
            }
            let frame_end = frame.start + frame.duration - 1;
            if frame.start < scene.range_start || frame_end > scene.range_end {
                return Err(InterchangeError::new(
                    "INT-OCA-RANGE",
                    format!(
                        "layer {:?} frame {}..={} leaves the scene range {}..={}",
                        layer.name, frame.start, frame_end, scene.range_start, scene.range_end
                    ),
                ));
            }
            if let Some(previous_end) = covered_through
                && frame.start <= previous_end
            {
                return Err(InterchangeError::new(
                    "INT-OCA-OVERLAP",
                    format!(
                        "layer {:?} frame at {} overlaps the frame covering \
                         through {}",
                        layer.name, frame.start, previous_end
                    ),
                ));
            }
            covered_through = Some(frame_end);
            if let OcaMedia::Png {
                bytes,
                width,
                height,
            } = &frame.media
            {
                match png_dimensions(bytes) {
                    Some((w, h)) if w == *width && h == *height => {}
                    Some((w, h)) => {
                        return Err(InterchangeError::new(
                            "INT-OCA-MEDIA",
                            format!(
                                "layer {:?} frame at {} declares {}x{} but its PNG \
                                 is {}x{}",
                                layer.name, frame.start, width, height, w, h
                            ),
                        ));
                    }
                    None => {
                        return Err(InterchangeError::new(
                            "INT-OCA-MEDIA",
                            format!(
                                "layer {:?} frame at {} is not a PNG",
                                layer.name, frame.start
                            ),
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

/// Reads a PNG's pixel dimensions from its IHDR header,
/// or `None` when the bytes are not a PNG.
pub fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    const SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
    if bytes.len() < 24 || bytes[..8] != SIGNATURE || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    Some((width, height))
}

/// Filename-safe form of a name: ASCII letters, digits,
/// `.`, `_`, `-` kept; everything else becomes `_`.
pub fn sanitize(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn json_f64(value: f64) -> Value {
    serde_json::Number::from_f64(value)
        .map(Value::Number)
        .unwrap_or(Value::Null)
}

/// Builds a scene from an OCA export manifest document
/// (format `lumen-interchange-oca/1`) — the CLI's input
/// form. Media are named by path; `read_media` resolves a
/// path to bytes (the CLI reads the filesystem; tests can
/// substitute). Vector media paths name `lumen-vector`
/// level JSON documents; paint paths name PNG files.
pub fn scene_from_manifest(
    doc: &Value,
    read_media: &mut dyn FnMut(&str) -> InterchangeResult<Vec<u8>>,
) -> InterchangeResult<OcaScene> {
    let root = doc
        .as_object()
        .ok_or_else(|| InterchangeError::new("INT-OCA-MANIFEST", "manifest is not an object"))?;
    if root.get("format").and_then(Value::as_str) != Some("lumen-interchange-oca/1") {
        return Err(InterchangeError::new(
            "INT-OCA-MANIFEST",
            "manifest format is not lumen-interchange-oca/1",
        ));
    }
    let text = |object: &Map<String, Value>, field: &str| -> InterchangeResult<String> {
        object
            .get(field)
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| {
                InterchangeError::new(
                    "INT-OCA-MANIFEST",
                    format!("manifest field {field} is missing or not a string"),
                )
            })
    };
    let u32_field = |object: &Map<String, Value>, field: &str| -> InterchangeResult<u32> {
        object
            .get(field)
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| {
                InterchangeError::new(
                    "INT-OCA-MANIFEST",
                    format!("manifest field {field} is missing or not a u32"),
                )
            })
    };
    let u64_field = |object: &Map<String, Value>, field: &str| -> InterchangeResult<u64> {
        object.get(field).and_then(Value::as_u64).ok_or_else(|| {
            InterchangeError::new(
                "INT-OCA-MANIFEST",
                format!("manifest field {field} is missing or not a u64"),
            )
        })
    };
    let i64_field = |object: &Map<String, Value>, field: &str| -> InterchangeResult<i64> {
        object.get(field).and_then(Value::as_i64).ok_or_else(|| {
            InterchangeError::new(
                "INT-OCA-MANIFEST",
                format!("manifest field {field} is missing or not an i64"),
            )
        })
    };

    let rate = root
        .get("rate")
        .and_then(Value::as_object)
        .ok_or_else(|| InterchangeError::new("INT-OCA-MANIFEST", "manifest rate is missing"))?;
    let background = match root.get("background") {
        None => [0.0, 0.0, 0.0, 0.0],
        Some(Value::Array(items)) if items.len() == 4 => {
            let mut channels = [0.0; 4];
            for (slot, item) in channels.iter_mut().zip(items) {
                *slot = item.as_f64().ok_or_else(|| {
                    InterchangeError::new(
                        "INT-OCA-MANIFEST",
                        "manifest background channel is not a number",
                    )
                })?;
            }
            channels
        }
        Some(_) => {
            return Err(InterchangeError::new(
                "INT-OCA-MANIFEST",
                "manifest background is not four channels",
            ));
        }
    };

    let raw_layers = root
        .get("layers")
        .and_then(Value::as_array)
        .ok_or_else(|| InterchangeError::new("INT-OCA-MANIFEST", "manifest layers missing"))?;
    let mut layers = Vec::with_capacity(raw_layers.len());
    for raw_layer in raw_layers {
        let layer_object = raw_layer.as_object().ok_or_else(|| {
            InterchangeError::new("INT-OCA-MANIFEST", "a manifest layer is not an object")
        })?;
        let opacity_u8 = layer_object
            .get("opacity")
            .and_then(Value::as_u64)
            .and_then(|v| u8::try_from(v).ok())
            .ok_or_else(|| {
                InterchangeError::new(
                    "INT-OCA-MANIFEST",
                    "manifest layer opacity is missing or not a u8 (the paint scale)",
                )
            })?;
        let blend = OcaBlend::from_paint_name(&text(layer_object, "blend")?)?;
        let visible = layer_object
            .get("visible")
            .and_then(Value::as_bool)
            .ok_or_else(|| {
                InterchangeError::new("INT-OCA-MANIFEST", "manifest layer visible missing")
            })?;
        let lock_alpha = layer_object
            .get("lock_alpha")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let raw_frames = layer_object
            .get("frames")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                InterchangeError::new("INT-OCA-MANIFEST", "manifest layer frames missing")
            })?;
        let mut frames = Vec::with_capacity(raw_frames.len());
        for raw_frame in raw_frames {
            let frame_object = raw_frame.as_object().ok_or_else(|| {
                InterchangeError::new("INT-OCA-MANIFEST", "a manifest frame is not an object")
            })?;
            let kind = text(frame_object, "kind")?;
            let path = text(frame_object, "media")?;
            let bytes = read_media(&path)?;
            let media = match kind.as_str() {
                "vector" => {
                    let level_text = String::from_utf8(bytes).map_err(|_| {
                        InterchangeError::new(
                            "INT-OCA-MEDIA",
                            format!("vector media {path:?} is not UTF-8 JSON"),
                        )
                    })?;
                    let level = VectorLevel::parse(&level_text).map_err(|e| {
                        InterchangeError::new(
                            "INT-OCA-MEDIA",
                            format!("vector media {path:?}: {e}"),
                        )
                    })?;
                    OcaMedia::Vector(level)
                }
                "png" => {
                    let (width, height) = png_dimensions(&bytes).ok_or_else(|| {
                        InterchangeError::new(
                            "INT-OCA-MEDIA",
                            format!("paint media {path:?} is not a PNG"),
                        )
                    })?;
                    OcaMedia::Png {
                        bytes,
                        width,
                        height,
                    }
                }
                other => {
                    return Err(InterchangeError::new(
                        "INT-OCA-MANIFEST",
                        format!("manifest frame kind {other:?} is not \"vector\" or \"png\""),
                    ));
                }
            };
            frames.push(OcaFrame {
                start: i64_field(frame_object, "start")?,
                duration: i64_field(frame_object, "duration")?,
                media,
            });
        }
        layers.push(OcaLayer {
            name: text(layer_object, "name")?,
            opacity: f64::from(opacity_u8) / 255.0,
            blend,
            visible,
            lock_alpha,
            frames,
        });
    }

    let scene = OcaScene {
        name: text(root, "name")?,
        width: u32_field(root, "width")?,
        height: u32_field(root, "height")?,
        rate_num: u64_field(rate, "num")?,
        rate_den: u64_field(rate, "den")?,
        range_start: i64_field(root, "range_start")?,
        range_end: i64_field(root, "range_end")?,
        background,
        layers,
    };
    census_scene(&scene)?;
    Ok(scene)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiny_png(width: u32, height: u32) -> Vec<u8> {
        // A structurally valid PNG header is all the
        // exporter reads; the trial uses real renders.
        let mut bytes = vec![137, 80, 78, 71, 13, 10, 26, 10];
        bytes.extend_from_slice(&13_u32.to_be_bytes());
        bytes.extend_from_slice(b"IHDR");
        bytes.extend_from_slice(&width.to_be_bytes());
        bytes.extend_from_slice(&height.to_be_bytes());
        bytes.extend_from_slice(&[8, 6, 0, 0, 0]);
        bytes.extend_from_slice(&[0, 0, 0, 0]);
        bytes
    }

    fn scene() -> OcaScene {
        OcaScene {
            name: "shot".to_string(),
            width: 64,
            height: 64,
            rate_num: 24,
            rate_den: 1,
            range_start: 0,
            range_end: 23,
            background: [0.0, 0.0, 0.0, 0.0],
            layers: vec![OcaLayer {
                name: "base".to_string(),
                opacity: 1.0,
                blend: OcaBlend::Normal,
                visible: true,
                lock_alpha: false,
                frames: vec![OcaFrame {
                    start: 0,
                    duration: 24,
                    media: OcaMedia::Png {
                        bytes: tiny_png(64, 64),
                        width: 64,
                        height: 64,
                    },
                }],
            }],
        }
    }

    #[test]
    fn export_writes_the_document_and_media() {
        let export = export_oca(&scene()).expect("exports");
        assert_eq!(export.folder_name, "shot.oca");
        assert!(export.report.is_lossless());
        let paths: Vec<&str> = export.files.iter().map(|(p, _)| p.as_str()).collect();
        assert!(paths.contains(&"shot.oca/shot.oca"));
        assert!(paths.contains(&"shot.oca/shot/base/base_00000.png"));
        let json_bytes = &export
            .files
            .iter()
            .find(|(p, _)| p == "shot.oca/shot.oca")
            .expect("document")
            .1;
        let doc: Value = serde_json::from_slice(json_bytes).expect("json");
        assert_eq!(doc["ocaVersion"], Value::from("1.3.0"));
        assert_eq!(doc["endTime"], Value::from(24_i64));
        assert_eq!(
            doc["layers"][0]["frames"][0]["duration"],
            Value::from(24_i64)
        );
    }

    #[test]
    fn duplicate_layer_names_are_refused() {
        let mut bad = scene();
        bad.layers.push(bad.layers[0].clone());
        let error = export_oca(&bad).expect_err("duplicate names");
        assert_eq!(error.code, "INT-OCA-DUP-LAYER");
    }

    #[test]
    fn overlapping_frames_are_refused() {
        let mut bad = scene();
        bad.layers[0].frames.push(OcaFrame {
            start: 12,
            duration: 4,
            media: OcaMedia::Png {
                bytes: tiny_png(64, 64),
                width: 64,
                height: 64,
            },
        });
        let error = export_oca(&bad).expect_err("overlap");
        assert_eq!(error.code, "INT-OCA-OVERLAP");
    }
}
