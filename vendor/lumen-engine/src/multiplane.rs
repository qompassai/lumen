//! The `lumen-multiplane/1` 2D multiplane stack: validator,
//! freeze pipeline, and deterministic parallax resolver (M7
//! mechanism, clean-room from the OpenToonz stage-schematic
//! conventions — specification of record:
//! `opentoonz-adaptation-20261201/INVENTORY.md` section 2.6,
//! Owner ruling 2026-12-01 06:06 PT).
//!
//! A multiplane scene is a canonical JSON document: a set of
//! named **pegbars** (shared registration anchor sets), one
//! animatable **camera** carrying physical settings (field
//! size in millimetres, rasterisation density in DPI), and an
//! ordered stack of 2D **layers** (back to front), each
//! registered to a pegbar, carrying a parallax factor and a
//! keyframed pegbar-style transform (position / rotation /
//! scale / shear). Per-title plate staging (the Route E
//! five-band law among others) is expressed through this one
//! construct instead of being re-derived per title.
//!
//! Resolution is a pure function of (document, frame): the
//! camera translation reaches a layer attenuated by the
//! layer's parallax factor about its pegbar origin, so a
//! layer's screen placement is `centre_px + F * k *
//! R(-cam_rot) * (peg_offset + pos - factor * (cam_centre -
//! peg_origin) + M * q)` for a plate-local point `q`, where
//! `M` is the layer's own
//! rotation/shear/scale matrix, `k = zoom * dpi / 25.4` is
//! pixels per millimetre, and `F` flips stage y-up to screen
//! y-down. A factor of zero locks the layer to the frame,
//! one is the reference plane, and above one moves faster
//! than the camera (near foreground).
//!
//! Dual usability (Owner doctrine 2026-12-01): the document
//! is the one contract for both surfaces. Through code it is
//! exact, validated, freezable, and resolved
//! deterministically; by hand it is plain canonical JSON
//! whose every field is a named, unit-carrying parameter,
//! and [`staging_sheet`] renders the same model as a
//! human-legible staging sheet. No parameter exists in one
//! surface that is hidden in the other.
//!
//! Checks run in specification order and stop at the first
//! failure. Nothing is repaired, dropped, or clamped by the
//! validator; invalid input is a typed [`MpError`] carrying
//! the `LMN-MP-*` code vocabulary.

use std::fmt;

use serde_json::Value;

use crate::canonical::{fmt_f64, sha256_hex, to_canonical_json};

/// The format stamp. This constant is the one match site
/// for the token; every comparison goes through it.
pub const MULTIPLANE_FORMAT: &str = "lumen-multiplane/1";

/// Maximum document size, in bytes (16 MiB) — the format
/// law's table, shared with the clip format.
pub const DOCUMENT_BYTES_MAX: usize = 16_777_216;
/// Maximum name length, in bytes.
pub const NAME_BYTES_MAX: usize = 128;
/// Maximum asset identifier length, in bytes.
pub const ASSET_BYTES_MAX: usize = 1_024;
/// Maximum pegbars in one scene.
pub const PEGBARS_MAX: usize = 16;
/// Maximum registration anchors in one pegbar.
pub const ANCHORS_PER_PEGBAR_MAX: usize = 64;
/// Maximum layers in one stack.
pub const LAYERS_MAX: usize = 64;
/// Maximum keys in one camera or layer track.
pub const KEYS_PER_TRACK_MAX: usize = 36_000;
/// Maximum span of a scene's frame range, in frames.
pub const RANGE_SPAN_MAX: i64 = 36_000;
/// Maximum parallax factor (0 locks a layer to the frame).
pub const PARALLAX_MAX: f64 = 8.0;
/// Maximum rasterisation density, in DPI.
pub const DPI_MAX: f64 = 4_800.0;
/// Maximum absolute value of any numeric component.
pub const VALUE_MAGNITUDE_MAX: f64 = 1e6;
/// Millimetres per inch — the DPI conversion constant.
const MM_PER_INCH: f64 = 25.4;

/// A typed refusal from the multiplane validator or
/// resolver: a stable `LMN-MP-` code plus a human message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MpError {
    code: &'static str,
    message: String,
}

impl MpError {
    fn new(code: &'static str, message: impl Into<String>) -> MpError {
        MpError {
            code,
            message: message.into(),
        }
    }

    /// The stable machine-readable code (for example
    /// `LMN-MP-PEGBAR-UNKNOWN`).
    pub fn code(&self) -> &'static str {
        self.code
    }

    /// The human-readable explanation.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for MpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for MpError {}

/// The result type every multiplane operation returns.
pub type MpResult<T> = Result<T, MpError>;

/// A 2D point or offset, in millimetres, stage space
/// (x right, y up), relative to the owning pegbar origin
/// unless the field says otherwise.
pub type Vec2 = [f64; 2];

/// One named registration anchor of a pegbar.
#[derive(Debug, Clone, PartialEq)]
pub struct Anchor {
    /// Anchor name, unique within its pegbar.
    pub name: String,
    /// Anchor point, in pegbar space.
    pub point: Vec2,
}

/// A pegbar: the shared registration a scene's plates
/// align to — the digital descendant of peg holes.
#[derive(Debug, Clone, PartialEq)]
pub struct Pegbar {
    /// Pegbar name, unique within the scene.
    pub name: String,
    /// The pegbar origin, in stage space.
    pub origin: Vec2,
    /// Named registration anchors, in document order.
    pub anchors: Vec<Anchor>,
}

/// One camera key. The key's `interp` governs the segment
/// the key opens.
#[derive(Debug, Clone, PartialEq)]
pub struct CameraKey {
    /// Integer frame inside the scene range.
    pub frame: i64,
    /// Camera centre, in stage space.
    pub centre: Vec2,
    /// Zoom factor; must be positive.
    pub zoom: f64,
    /// Camera rotation, in degrees.
    pub rotation_deg: f64,
    /// Interpolation of the segment this key opens:
    /// `step` or `linear`.
    pub interp: String,
}

/// The scene camera: an animatable scene object whose
/// physical settings are data.
#[derive(Debug, Clone, PartialEq)]
pub struct Camera {
    /// Physical field width, in millimetres.
    pub field_width_mm: f64,
    /// Physical field height, in millimetres.
    pub field_height_mm: f64,
    /// Rasterisation density, in dots per inch. The output
    /// raster is `field_mm / 25.4 * dpi` pixels per side.
    pub dpi: f64,
    /// Camera keys at strictly increasing frames.
    pub keys: Vec<CameraKey>,
}

impl Camera {
    /// Output raster width, in pixels, from the physical
    /// settings.
    pub fn width_px(&self) -> u32 {
        (self.field_width_mm / MM_PER_INCH * self.dpi).round() as u32
    }

    /// Output raster height, in pixels, from the physical
    /// settings.
    pub fn height_px(&self) -> u32 {
        (self.field_height_mm / MM_PER_INCH * self.dpi).round() as u32
    }
}

/// One layer key: the pegbar-style transform of the
/// layer's peg point. The key's `interp` governs the
/// segment the key opens.
#[derive(Debug, Clone, PartialEq)]
pub struct LayerKey {
    /// Integer frame inside the scene range.
    pub frame: i64,
    /// Peg-point position, in pegbar space.
    pub position: Vec2,
    /// Rotation, in degrees, about the peg point.
    pub rotation_deg: f64,
    /// Scale factors (x, y); neither may be zero.
    pub scale: Vec2,
    /// Shear factors: `x' = x + shear[0] * y`,
    /// `y' = shear[1] * x + y`, applied before rotation.
    pub shear: Vec2,
    /// Interpolation of the segment this key opens:
    /// `step` or `linear`.
    pub interp: String,
}

/// One layer of the stack. Layers are listed back to
/// front; the list index is the Z order.
#[derive(Debug, Clone, PartialEq)]
pub struct Layer {
    /// Layer name, unique within the scene.
    pub name: String,
    /// Plate asset identifier (path or content id).
    pub asset: String,
    /// The pegbar this layer registers to. Must name a
    /// declared pegbar.
    pub pegbar: String,
    /// Registration offset from the pegbar origin, in
    /// pegbar space.
    pub peg_offset: Vec2,
    /// Parallax factor: the share of camera translation
    /// the layer answers to. 0 locks it to the frame,
    /// 1 is the reference plane, above 1 is near
    /// foreground.
    pub parallax: f64,
    /// Transform keys at strictly increasing frames.
    pub keys: Vec<LayerKey>,
}

/// A validated multiplane scene in typed form.
#[derive(Debug, Clone, PartialEq)]
pub struct Multiplane {
    /// The scene's name.
    pub name: String,
    /// Frame-rate numerator.
    pub rate_num: u64,
    /// Frame-rate denominator.
    pub rate_den: u64,
    /// First frame of the scene range.
    pub range_start: i64,
    /// Last frame of the scene range.
    pub range_end: i64,
    /// Declared pegbars, in document order.
    pub pegbars: Vec<Pegbar>,
    /// The scene camera.
    pub camera: Camera,
    /// The layer stack, back to front.
    pub layers: Vec<Layer>,
    /// The freeze hash recorded by the document, when
    /// frozen.
    pub freeze_sha256: Option<String>,
    /// The freeze hash computed over the canonical form.
    pub computed_sha256: String,
}

/// What a successful validation established about the
/// document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MultiplaneReport {
    /// The scene's name.
    pub name: String,
    /// Frame-rate numerator.
    pub rate_num: u64,
    /// Frame-rate denominator.
    pub rate_den: u64,
    /// First frame of the scene range.
    pub range_start: i64,
    /// Last frame of the scene range.
    pub range_end: i64,
    /// Declared pegbar count.
    pub pegbars: usize,
    /// Layer count.
    pub layers: usize,
    /// Total key count across the camera and layer tracks.
    pub keys: usize,
    /// The freeze hash recorded by the document, when
    /// frozen.
    pub freeze_sha256: Option<String>,
    /// The freeze hash computed over the canonical form.
    pub computed_sha256: String,
}

/// One layer's resolved placement at a frame: an affine
/// map from plate-local millimetres (relative to the
/// layer's peg point) to screen pixels, in the form
/// `screen_x = a*x + b*y + e`, `screen_y = c*x + d*y + f`.
#[derive(Debug, Clone, PartialEq)]
pub struct Placement {
    /// The layer's name.
    pub name: String,
    /// Z order: the layer's index in the stack (0 is the
    /// back).
    pub z: usize,
    /// The affine coefficients `[a, b, c, d, e, f]`.
    pub affine: [f64; 6],
}

impl Placement {
    /// Applies the placement to a plate-local point,
    /// yielding screen pixels.
    pub fn apply(&self, point: Vec2) -> Vec2 {
        let [a, b, c, d, e, f] = self.affine;
        [
            a * point[0] + b * point[1] + e,
            c * point[0] + d * point[1] + f,
        ]
    }
}

/// A whole scene resolved at one frame.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedFrame {
    /// The frame that was resolved.
    pub frame: i64,
    /// Output raster width, in pixels.
    pub width_px: u32,
    /// Output raster height, in pixels.
    pub height_px: u32,
    /// Placements in stack order (back to front).
    pub placements: Vec<Placement>,
}

/// The canonical byte form of a multiplane document: the
/// canonical JSON writer over the document with its
/// freeze block removed. The freeze hash covers exactly
/// these bytes.
pub fn canonical_bytes(doc: &Value) -> String {
    let mut stripped = doc.clone();
    if let Some(object) = stripped.as_object_mut() {
        object.remove("freeze");
    }
    to_canonical_json(&stripped)
}

/// The freeze hash of a document: lowercase hex SHA-256
/// of its canonical bytes.
pub fn freeze_hash(doc: &Value) -> String {
    sha256_hex(canonical_bytes(doc).as_bytes())
}

/// Freezes a working document: validates it and returns
/// the document with its freeze block inserted. The
/// input is not mutated.
pub fn freeze_scene(doc: &Value) -> MpResult<Value> {
    let root = doc
        .as_object()
        .ok_or_else(|| MpError::new("LMN-MP-NOT-OBJECT", "the document root is not an object"))?;
    if root.contains_key("freeze") {
        return Err(MpError::new(
            "LMN-MP-ALREADY-FROZEN",
            "the document already carries a freeze block; edit a thawed copy",
        ));
    }
    validate_document(doc)?;
    let mut frozen_doc = doc.clone();
    let hash = freeze_hash(&frozen_doc);
    let freeze = serde_json::json!({"sha256": hash});
    frozen_doc
        .as_object_mut()
        .expect("root checked above")
        .insert("freeze".to_string(), freeze);
    Ok(frozen_doc)
}

/// Validates a multiplane document from its bytes and
/// returns the typed model.
pub fn parse_scene(bytes: &[u8]) -> MpResult<Multiplane> {
    let doc = read_document(bytes)?;
    validate_document(&doc)
}

/// Validates a multiplane document from its bytes.
pub fn validate_scene(bytes: &[u8]) -> MpResult<MultiplaneReport> {
    let doc = read_document(bytes)?;
    let scene = validate_document(&doc)?;
    Ok(report_of(&scene))
}

fn read_document(bytes: &[u8]) -> MpResult<Value> {
    if bytes.len() > DOCUMENT_BYTES_MAX {
        return Err(MpError::new(
            "LMN-MP-TOO-LARGE",
            format!(
                "document is {} bytes, over the {DOCUMENT_BYTES_MAX} byte limit",
                bytes.len()
            ),
        ));
    }
    serde_json::from_slice(bytes)
        .map_err(|error| MpError::new("LMN-MP-NOT-JSON", format!("document is not JSON: {error}")))
}

fn report_of(scene: &Multiplane) -> MultiplaneReport {
    MultiplaneReport {
        name: scene.name.clone(),
        rate_num: scene.rate_num,
        rate_den: scene.rate_den,
        range_start: scene.range_start,
        range_end: scene.range_end,
        pegbars: scene.pegbars.len(),
        layers: scene.layers.len(),
        keys: scene.camera.keys.len()
            + scene
                .layers
                .iter()
                .map(|layer| layer.keys.len())
                .sum::<usize>(),
        freeze_sha256: scene.freeze_sha256.clone(),
        computed_sha256: scene.computed_sha256.clone(),
    }
}

// ---------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------

/// Validates an already-parsed document and builds the
/// typed model. Checks run in specification order and
/// stop at the first failure.
pub fn validate_document(doc: &Value) -> MpResult<Multiplane> {
    let root = doc
        .as_object()
        .ok_or_else(|| MpError::new("LMN-MP-NOT-OBJECT", "the document root is not an object"))?;
    check_fields(
        root,
        &[
            "format", "name", "rate", "range", "pegbars", "camera", "layers", "freeze",
        ],
        "document",
    )?;
    match root.get("format").and_then(Value::as_str) {
        Some(token) if token == MULTIPLANE_FORMAT => {}
        Some(token) => {
            return Err(MpError::new(
                "LMN-MP-FORMAT",
                format!("format stamp is {token:?}, not {MULTIPLANE_FORMAT:?}"),
            ));
        }
        None => {
            return Err(MpError::new(
                "LMN-MP-FORMAT",
                "the format field is missing or not a string",
            ));
        }
    }
    let name = required_string(root, "name", "document")?;
    let (rate_num, rate_den) = validate_rate(root)?;
    let (range_start, range_end) = validate_range(root)?;
    let pegbars = validate_pegbars(root)?;
    let camera = validate_camera(root, range_start, range_end)?;
    let layers = validate_layers(root, &pegbars, range_start, range_end)?;
    let computed_sha256 = freeze_hash(doc);
    let freeze_sha256 = validate_freeze(root, &computed_sha256)?;
    Ok(Multiplane {
        name,
        rate_num,
        rate_den,
        range_start,
        range_end,
        pegbars,
        camera,
        layers,
        freeze_sha256,
        computed_sha256,
    })
}

fn validate_rate(root: &serde_json::Map<String, Value>) -> MpResult<(u64, u64)> {
    let rate = required_object(root, "rate", "document")?;
    check_fields(rate, &["num", "den"], "rate")?;
    Ok((
        required_positive_u64(rate, "num", "rate")?,
        required_positive_u64(rate, "den", "rate")?,
    ))
}

fn validate_range(root: &serde_json::Map<String, Value>) -> MpResult<(i64, i64)> {
    let range = required_object(root, "range", "document")?;
    check_fields(range, &["start", "end"], "range")?;
    let start = required_frame(range, "start", "range")?;
    let end = required_frame(range, "end", "range")?;
    if end < start {
        return Err(MpError::new(
            "LMN-MP-RANGE",
            format!("range end {end} precedes range start {start}"),
        ));
    }
    if end - start > RANGE_SPAN_MAX {
        return Err(MpError::new(
            "LMN-MP-RANGE",
            format!(
                "range spans {} frames, over the {RANGE_SPAN_MAX} frame limit",
                end - start
            ),
        ));
    }
    Ok((start, end))
}

fn validate_pegbars(root: &serde_json::Map<String, Value>) -> MpResult<Vec<Pegbar>> {
    let items = required_array(root, "pegbars", "document")?;
    if items.is_empty() || items.len() > PEGBARS_MAX {
        return Err(MpError::new(
            "LMN-MP-PEGBAR-COUNT",
            format!(
                "scene declares {} pegbars; the count must be 1..={PEGBARS_MAX}",
                items.len()
            ),
        ));
    }
    let mut pegbars: Vec<Pegbar> = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let what = format!("pegbar {index}");
        let object = item
            .as_object()
            .ok_or_else(|| MpError::new("LMN-MP-FIELD-TYPE", format!("{what} is not an object")))?;
        check_fields(object, &["name", "origin", "anchors"], &what)?;
        let name = required_string(object, "name", &what)?;
        if pegbars.iter().any(|pegbar| pegbar.name == name) {
            return Err(MpError::new(
                "LMN-MP-PEGBAR-DUP",
                format!("pegbar name {name:?} is declared twice"),
            ));
        }
        let origin = required_vec2(object, "origin", &what)?;
        let anchor_items = required_array(object, "anchors", &what)?;
        if anchor_items.len() > ANCHORS_PER_PEGBAR_MAX {
            return Err(MpError::new(
                "LMN-MP-ANCHOR-COUNT",
                format!(
                    "{what} declares {} anchors, over the {ANCHORS_PER_PEGBAR_MAX} limit",
                    anchor_items.len()
                ),
            ));
        }
        let mut anchors: Vec<Anchor> = Vec::with_capacity(anchor_items.len());
        for (anchor_index, anchor_item) in anchor_items.iter().enumerate() {
            let anchor_what = format!("{what} anchor {anchor_index}");
            let anchor_object = anchor_item.as_object().ok_or_else(|| {
                MpError::new(
                    "LMN-MP-FIELD-TYPE",
                    format!("{anchor_what} is not an object"),
                )
            })?;
            check_fields(anchor_object, &["name", "point"], &anchor_what)?;
            let anchor_name = required_string(anchor_object, "name", &anchor_what)?;
            if anchors.iter().any(|anchor| anchor.name == anchor_name) {
                return Err(MpError::new(
                    "LMN-MP-ANCHOR-DUP",
                    format!("{what} anchor name {anchor_name:?} is declared twice"),
                ));
            }
            let point = required_vec2(anchor_object, "point", &anchor_what)?;
            anchors.push(Anchor {
                name: anchor_name,
                point,
            });
        }
        pegbars.push(Pegbar {
            name,
            origin,
            anchors,
        });
    }
    Ok(pegbars)
}

fn validate_camera(
    root: &serde_json::Map<String, Value>,
    range_start: i64,
    range_end: i64,
) -> MpResult<Camera> {
    let camera = required_object(root, "camera", "document")?;
    check_fields(
        camera,
        &["field_width_mm", "field_height_mm", "dpi", "keys"],
        "camera",
    )?;
    let field_width_mm = required_positive_f64(camera, "field_width_mm", "camera")?;
    let field_height_mm = required_positive_f64(camera, "field_height_mm", "camera")?;
    let dpi = required_positive_f64(camera, "dpi", "camera")?;
    if dpi > DPI_MAX {
        return Err(MpError::new(
            "LMN-MP-CAMERA",
            format!("camera dpi {dpi} is over the {DPI_MAX} limit"),
        ));
    }
    let key_items = required_array(camera, "keys", "camera")?;
    let mut keys: Vec<CameraKey> = Vec::with_capacity(key_items.len());
    for (index, item) in key_items.iter().enumerate() {
        let what = format!("camera key {index}");
        let object = item
            .as_object()
            .ok_or_else(|| MpError::new("LMN-MP-FIELD-TYPE", format!("{what} is not an object")))?;
        check_fields(
            object,
            &["frame", "centre", "zoom", "rotation_deg", "interp"],
            &what,
        )?;
        let frame = required_frame(object, "frame", &what)?;
        check_key_frame(frame, range_start, range_end, &what)?;
        if let Some(previous) = keys.last() {
            check_key_order(previous.frame, frame, &what)?;
        }
        let zoom = required_positive_f64(object, "zoom", &what)?;
        keys.push(CameraKey {
            frame,
            centre: required_vec2(object, "centre", &what)?,
            zoom,
            rotation_deg: required_f64(object, "rotation_deg", &what)?,
            interp: optional_interp(object, &what)?,
        });
    }
    if keys.is_empty() {
        return Err(MpError::new(
            "LMN-MP-KEYS-EMPTY",
            "the camera track carries no keys",
        ));
    }
    Ok(Camera {
        field_width_mm,
        field_height_mm,
        dpi,
        keys,
    })
}

fn validate_layers(
    root: &serde_json::Map<String, Value>,
    pegbars: &[Pegbar],
    range_start: i64,
    range_end: i64,
) -> MpResult<Vec<Layer>> {
    let items = required_array(root, "layers", "document")?;
    if items.is_empty() || items.len() > LAYERS_MAX {
        return Err(MpError::new(
            "LMN-MP-LAYER-COUNT",
            format!(
                "scene declares {} layers; the count must be 1..={LAYERS_MAX}",
                items.len()
            ),
        ));
    }
    let mut layers: Vec<Layer> = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let what = format!("layer {index}");
        let object = item
            .as_object()
            .ok_or_else(|| MpError::new("LMN-MP-FIELD-TYPE", format!("{what} is not an object")))?;
        check_fields(
            object,
            &["name", "asset", "pegbar", "peg_offset", "parallax", "keys"],
            &what,
        )?;
        let name = required_string(object, "name", &what)?;
        if layers.iter().any(|layer| layer.name == name) {
            return Err(MpError::new(
                "LMN-MP-LAYER-DUP",
                format!("layer name {name:?} is declared twice"),
            ));
        }
        let asset = required_string_limited(object, "asset", &what, ASSET_BYTES_MAX)?;
        let pegbar = required_string(object, "pegbar", &what)?;
        if !pegbars.iter().any(|declared| declared.name == pegbar) {
            return Err(MpError::new(
                "LMN-MP-PEGBAR-UNKNOWN",
                format!("{what} ({name:?}) registers to undeclared pegbar {pegbar:?}"),
            ));
        }
        let parallax = required_f64(object, "parallax", &what)?;
        if !(0.0..=PARALLAX_MAX).contains(&parallax) {
            return Err(MpError::new(
                "LMN-MP-PARALLAX",
                format!("{what} parallax {parallax} is outside 0.0..={PARALLAX_MAX}"),
            ));
        }
        let key_items = required_array(object, "keys", &what)?;
        let mut keys: Vec<LayerKey> = Vec::with_capacity(key_items.len());
        for (key_index, key_item) in key_items.iter().enumerate() {
            let key_what = format!("{what} key {key_index}");
            let key_object = key_item.as_object().ok_or_else(|| {
                MpError::new("LMN-MP-FIELD-TYPE", format!("{key_what} is not an object"))
            })?;
            check_fields(
                key_object,
                &[
                    "frame",
                    "position",
                    "rotation_deg",
                    "scale",
                    "shear",
                    "interp",
                ],
                &key_what,
            )?;
            let frame = required_frame(key_object, "frame", &key_what)?;
            check_key_frame(frame, range_start, range_end, &key_what)?;
            if let Some(previous) = keys.last() {
                check_key_order(previous.frame, frame, &key_what)?;
            }
            let scale = required_vec2(key_object, "scale", &key_what)?;
            if scale[0] == 0.0 || scale[1] == 0.0 {
                return Err(MpError::new(
                    "LMN-MP-VALUE",
                    format!("{key_what} scale components must be non-zero"),
                ));
            }
            keys.push(LayerKey {
                frame,
                position: required_vec2(key_object, "position", &key_what)?,
                rotation_deg: required_f64(key_object, "rotation_deg", &key_what)?,
                scale,
                shear: required_vec2(key_object, "shear", &key_what)?,
                interp: optional_interp(key_object, &key_what)?,
            });
        }
        if keys.is_empty() {
            return Err(MpError::new(
                "LMN-MP-KEYS-EMPTY",
                format!("{what} ({name:?}) carries no keys"),
            ));
        }
        layers.push(Layer {
            name,
            asset,
            pegbar,
            peg_offset: required_vec2(object, "peg_offset", &what)?,
            parallax,
            keys,
        });
    }
    Ok(layers)
}

fn validate_freeze(
    root: &serde_json::Map<String, Value>,
    computed_sha256: &str,
) -> MpResult<Option<String>> {
    let Some(freeze_value) = root.get("freeze") else {
        return Ok(None);
    };
    let freeze = freeze_value
        .as_object()
        .ok_or_else(|| MpError::new("LMN-MP-FIELD-TYPE", "the freeze block is not an object"))?;
    check_fields(freeze, &["sha256"], "freeze")?;
    let recorded = required_string(freeze, "sha256", "freeze")?;
    if recorded != computed_sha256 {
        return Err(MpError::new(
            "LMN-MP-FREEZE-MISMATCH",
            format!("freeze hash {recorded} does not match the computed hash {computed_sha256}"),
        ));
    }
    Ok(Some(recorded))
}

fn check_key_frame(frame: i64, range_start: i64, range_end: i64, what: &str) -> MpResult<()> {
    if frame < range_start || frame > range_end {
        return Err(MpError::new(
            "LMN-MP-KEY-FRAME",
            format!("{what} frame {frame} is outside the range {range_start}..={range_end}"),
        ));
    }
    Ok(())
}

fn check_key_order(previous: i64, frame: i64, what: &str) -> MpResult<()> {
    if frame <= previous {
        return Err(MpError::new(
            "LMN-MP-KEY-ORDER",
            format!("{what} frame {frame} does not follow frame {previous}"),
        ));
    }
    Ok(())
}

/// The interpolation vocabulary, complete. A key's mode
/// governs the segment the key opens; the final key's
/// mode is never used for sampling.
fn optional_interp(object: &serde_json::Map<String, Value>, what: &str) -> MpResult<String> {
    match object.get("interp") {
        None => Ok("linear".to_string()),
        Some(Value::String(mode)) if mode == "step" || mode == "linear" => Ok(mode.clone()),
        Some(Value::String(mode)) => Err(MpError::new(
            "LMN-MP-INTERP",
            format!("{what} interp {mode:?} is not \"step\" or \"linear\""),
        )),
        Some(_) => Err(MpError::new(
            "LMN-MP-FIELD-TYPE",
            format!("{what} field \"interp\" is not a string"),
        )),
    }
}

// ---------------------------------------------------------------------
// Field helpers
// ---------------------------------------------------------------------

/// Refuses any field outside the closed set for an
/// object level.
fn check_fields(
    object: &serde_json::Map<String, Value>,
    allowed: &[&str],
    what: &str,
) -> MpResult<()> {
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(MpError::new(
                "LMN-MP-UNKNOWN-FIELD",
                format!("{what} carries unknown field {key:?}"),
            ));
        }
    }
    Ok(())
}

fn required_object<'a>(
    parent: &'a serde_json::Map<String, Value>,
    field: &str,
    what: &str,
) -> MpResult<&'a serde_json::Map<String, Value>> {
    match parent.get(field) {
        Some(Value::Object(object)) => Ok(object),
        Some(_) => Err(MpError::new(
            "LMN-MP-FIELD-TYPE",
            format!("{what} field {field:?} is not an object"),
        )),
        None => Err(MpError::new(
            "LMN-MP-MISSING-FIELD",
            format!("{what} is missing required field {field:?}"),
        )),
    }
}

fn required_array<'a>(
    parent: &'a serde_json::Map<String, Value>,
    field: &str,
    what: &str,
) -> MpResult<&'a Vec<Value>> {
    match parent.get(field) {
        Some(Value::Array(items)) => Ok(items),
        Some(_) => Err(MpError::new(
            "LMN-MP-FIELD-TYPE",
            format!("{what} field {field:?} is not an array"),
        )),
        None => Err(MpError::new(
            "LMN-MP-MISSING-FIELD",
            format!("{what} is missing required field {field:?}"),
        )),
    }
}

fn required_string(
    parent: &serde_json::Map<String, Value>,
    field: &str,
    what: &str,
) -> MpResult<String> {
    required_string_limited(parent, field, what, NAME_BYTES_MAX)
}

fn required_string_limited(
    parent: &serde_json::Map<String, Value>,
    field: &str,
    what: &str,
    limit: usize,
) -> MpResult<String> {
    match parent.get(field) {
        Some(Value::String(text)) if !text.is_empty() && text.len() <= limit => Ok(text.clone()),
        Some(Value::String(text)) if text.is_empty() => Err(MpError::new(
            "LMN-MP-FIELD-TYPE",
            format!("{what} field {field:?} is empty"),
        )),
        Some(Value::String(text)) => Err(MpError::new(
            "LMN-MP-FIELD-TOO-LONG",
            format!(
                "{what} field {field:?} is {} bytes, over the {limit} limit",
                text.len()
            ),
        )),
        Some(_) => Err(MpError::new(
            "LMN-MP-FIELD-TYPE",
            format!("{what} field {field:?} is not a string"),
        )),
        None => Err(MpError::new(
            "LMN-MP-MISSING-FIELD",
            format!("{what} is missing required field {field:?}"),
        )),
    }
}

fn required_positive_u64(
    parent: &serde_json::Map<String, Value>,
    field: &str,
    what: &str,
) -> MpResult<u64> {
    match parent.get(field) {
        Some(value) => match value.as_u64() {
            Some(v) if v > 0 => Ok(v),
            _ => Err(MpError::new(
                "LMN-MP-RATE",
                format!("{what} field {field:?} is not a positive integer"),
            )),
        },
        None => Err(MpError::new(
            "LMN-MP-MISSING-FIELD",
            format!("{what} is missing required field {field:?}"),
        )),
    }
}

fn required_frame(
    parent: &serde_json::Map<String, Value>,
    field: &str,
    what: &str,
) -> MpResult<i64> {
    match parent.get(field) {
        Some(value) => value.as_i64().ok_or_else(|| {
            MpError::new(
                "LMN-MP-FIELD-TYPE",
                format!("{what} field {field:?} is not an integer frame"),
            )
        }),
        None => Err(MpError::new(
            "LMN-MP-MISSING-FIELD",
            format!("{what} is missing required field {field:?}"),
        )),
    }
}

/// A finite number within the format's magnitude cap.
fn required_f64(parent: &serde_json::Map<String, Value>, field: &str, what: &str) -> MpResult<f64> {
    match parent.get(field) {
        Some(value) => match value.as_f64() {
            Some(v) if v.is_finite() && v.abs() <= VALUE_MAGNITUDE_MAX => Ok(v),
            _ => Err(MpError::new(
                "LMN-MP-VALUE",
                format!(
                    "{what} field {field:?} is not a finite number within ±{VALUE_MAGNITUDE_MAX}"
                ),
            )),
        },
        None => Err(MpError::new(
            "LMN-MP-MISSING-FIELD",
            format!("{what} is missing required field {field:?}"),
        )),
    }
}

fn required_positive_f64(
    parent: &serde_json::Map<String, Value>,
    field: &str,
    what: &str,
) -> MpResult<f64> {
    let value = required_f64(parent, field, what)?;
    if value <= 0.0 {
        return Err(MpError::new(
            "LMN-MP-VALUE",
            format!("{what} field {field:?} must be positive, got {value}"),
        ));
    }
    Ok(value)
}

fn required_vec2(
    parent: &serde_json::Map<String, Value>,
    field: &str,
    what: &str,
) -> MpResult<Vec2> {
    match parent.get(field) {
        Some(Value::Array(items)) if items.len() == 2 => {
            let mut out = [0.0_f64; 2];
            for (slot, item) in out.iter_mut().zip(items.iter()) {
                match item.as_f64() {
                    Some(v) if v.is_finite() && v.abs() <= VALUE_MAGNITUDE_MAX => *slot = v,
                    _ => {
                        return Err(MpError::new(
                            "LMN-MP-VALUE",
                            format!(
                                "{what} field {field:?} carries a component that is not a \
                                 finite number within ±{VALUE_MAGNITUDE_MAX}"
                            ),
                        ));
                    }
                }
            }
            Ok(out)
        }
        Some(Value::Array(items)) => Err(MpError::new(
            "LMN-MP-FIELD-TYPE",
            format!(
                "{what} field {field:?} has {} components, not 2",
                items.len()
            ),
        )),
        Some(_) => Err(MpError::new(
            "LMN-MP-FIELD-TYPE",
            format!("{what} field {field:?} is not a two-component array"),
        )),
        None => Err(MpError::new(
            "LMN-MP-MISSING-FIELD",
            format!("{what} is missing required field {field:?}"),
        )),
    }
}

// ---------------------------------------------------------------------
// Resolution
// ---------------------------------------------------------------------

/// Resolves the scene at one frame into per-layer screen
/// placements. A pure function of (scene, frame): the
/// same inputs always yield the same placements, bit for
/// bit. The frame must lie inside the scene range.
pub fn resolve(scene: &Multiplane, frame: i64) -> MpResult<ResolvedFrame> {
    if frame < scene.range_start || frame > scene.range_end {
        return Err(MpError::new(
            "LMN-MP-FRAME-RANGE",
            format!(
                "frame {frame} is outside the scene range {}..={}",
                scene.range_start, scene.range_end
            ),
        ));
    }
    let camera = &scene.camera;
    let (cam_centre, cam_zoom, cam_rotation_deg) = sample_camera(&camera.keys, frame);
    let cam_rad = cam_rotation_deg.to_radians();
    let (cam_cos, cam_sin) = (cam_rad.cos(), cam_rad.sin());
    // Pixels per millimetre at zoom 1, and the output
    // raster's centre.
    let px_per_mm = camera.dpi / MM_PER_INCH;
    let width_px = camera.width_px();
    let height_px = camera.height_px();
    let centre_px = [f64::from(width_px) / 2.0, f64::from(height_px) / 2.0];
    let mut placements: Vec<Placement> = Vec::with_capacity(scene.layers.len());
    for (z, layer) in scene.layers.iter().enumerate() {
        let pegbar = scene
            .pegbars
            .iter()
            .find(|declared| declared.name == layer.pegbar)
            .expect("validation established the pegbar reference");
        let (position, rotation_deg, scale, shear) = sample_layer(&layer.keys, frame);
        // Layer matrix M = R(rot) * Shear * Scale, applied
        // to plate-local points.
        let rad = rotation_deg.to_radians();
        let (cos_l, sin_l) = (rad.cos(), rad.sin());
        let sh_s00 = scale[0];
        let sh_s01 = shear[0] * scale[1];
        let sh_s10 = shear[1] * scale[0];
        let sh_s11 = scale[1];
        let m00 = cos_l * sh_s00 - sin_l * sh_s10;
        let m01 = cos_l * sh_s01 - sin_l * sh_s11;
        let m10 = sin_l * sh_s00 + cos_l * sh_s10;
        let m11 = sin_l * sh_s01 + cos_l * sh_s11;
        // Screen linear part: F * k * R(-cam_rot) * M,
        // where F flips y and k folds zoom into px/mm.
        let k = cam_zoom * px_per_mm;
        let a00 = k * (cam_cos * m00 + cam_sin * m10);
        let a01 = k * (cam_cos * m01 + cam_sin * m11);
        let a10 = k * (-cam_sin * m00 + cam_cos * m10);
        let a11 = k * (-cam_sin * m01 + cam_cos * m11);
        // Translation: the peg point's stage position with
        // the camera centre attenuated by the parallax
        // factor about the pegbar origin.
        let rel = [
            layer.peg_offset[0] + position[0] - layer.parallax * (cam_centre[0] - pegbar.origin[0]),
            layer.peg_offset[1] + position[1] - layer.parallax * (cam_centre[1] - pegbar.origin[1]),
        ];
        let u = [
            cam_cos * rel[0] + cam_sin * rel[1],
            -cam_sin * rel[0] + cam_cos * rel[1],
        ];
        placements.push(Placement {
            name: layer.name.clone(),
            z,
            affine: [
                a00,
                a01,
                -a10,
                -a11,
                centre_px[0] + k * u[0],
                centre_px[1] - k * u[1],
            ],
        });
    }
    Ok(ResolvedFrame {
        frame,
        width_px,
        height_px,
        placements,
    })
}

/// Finds the sampling span of a key track at a frame:
/// the opening key's index and the linear factor towards
/// the next key (0 when the frame is clamped at an end).
fn track_span(frames: &[i64], frame: i64) -> (usize, f64) {
    debug_assert!(!frames.is_empty());
    if frame <= frames[0] {
        return (0, 0.0);
    }
    let last = frames.len() - 1;
    if frame >= frames[last] {
        return (last, 0.0);
    }
    let mut index = 0;
    while frames[index + 1] <= frame {
        index += 1;
    }
    let span = (frames[index + 1] - frames[index]) as f64;
    (index, (frame - frames[index]) as f64 / span)
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// Samples one track component set under the opening
/// key's interpolation mode.
fn sample_component<T>(
    keys: &[T],
    frames: &[i64],
    frame: i64,
    interp_of: impl Fn(&T) -> &str,
    value_of: impl Fn(&T) -> Vec<f64>,
    width: usize,
) -> Vec<f64> {
    let (index, t) = track_span(frames, frame);
    let from = value_of(&keys[index]);
    if index + 1 >= keys.len() || interp_of(&keys[index]) == "step" || t == 0.0 {
        return from;
    }
    let to = value_of(&keys[index + 1]);
    debug_assert_eq!(from.len(), width);
    debug_assert_eq!(to.len(), width);
    from.iter()
        .zip(to.iter())
        .map(|(a, b)| lerp(*a, *b, t))
        .collect()
}

fn sample_camera(keys: &[CameraKey], frame: i64) -> (Vec2, f64, f64) {
    let frames: Vec<i64> = keys.iter().map(|key| key.frame).collect();
    let values = sample_component(
        keys,
        &frames,
        frame,
        |key| key.interp.as_str(),
        |key| vec![key.centre[0], key.centre[1], key.zoom, key.rotation_deg],
        4,
    );
    ([values[0], values[1]], values[2], values[3])
}

fn sample_layer(keys: &[LayerKey], frame: i64) -> (Vec2, f64, Vec2, Vec2) {
    let frames: Vec<i64> = keys.iter().map(|key| key.frame).collect();
    let values = sample_component(
        keys,
        &frames,
        frame,
        |key| key.interp.as_str(),
        |key| {
            vec![
                key.position[0],
                key.position[1],
                key.rotation_deg,
                key.scale[0],
                key.scale[1],
                key.shear[0],
                key.shear[1],
            ]
        },
        7,
    );
    (
        [values[0], values[1]],
        values[2],
        [values[3], values[4]],
        [values[5], values[6]],
    )
}

// ---------------------------------------------------------------------
// Staging sheet (the hand surface)
// ---------------------------------------------------------------------

/// Renders the scene as a human-legible staging sheet:
/// every parameter of the construct in plain tables, in
/// the same terms the document carries. This is the hand
/// surface's read side — a human staging or checking a
/// scene by hand works from exactly these values.
pub fn staging_sheet(scene: &Multiplane) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "MULTIPLANE STAGING SHEET — {} ({MULTIPLANE_FORMAT})\n",
        scene.name
    ));
    out.push_str(&format!(
        "rate {}/{} · range {}..={} · field {} x {} mm @ {} dpi -> {} x {} px\n",
        scene.rate_num,
        scene.rate_den,
        scene.range_start,
        scene.range_end,
        sheet_num(scene.camera.field_width_mm),
        sheet_num(scene.camera.field_height_mm),
        sheet_num(scene.camera.dpi),
        scene.camera.width_px(),
        scene.camera.height_px(),
    ));
    out.push_str("pegbars:\n");
    for pegbar in &scene.pegbars {
        out.push_str(&format!(
            "  {}  origin ({}, {})",
            pegbar.name,
            sheet_num(pegbar.origin[0]),
            sheet_num(pegbar.origin[1]),
        ));
        if pegbar.anchors.is_empty() {
            out.push_str("  anchors: none\n");
        } else {
            let anchors: Vec<String> = pegbar
                .anchors
                .iter()
                .map(|anchor| {
                    format!(
                        "{}({}, {})",
                        anchor.name,
                        sheet_num(anchor.point[0]),
                        sheet_num(anchor.point[1])
                    )
                })
                .collect();
            out.push_str(&format!("  anchors: {}\n", anchors.join(" ")));
        }
    }
    out.push_str("camera keys:\n");
    for key in &scene.camera.keys {
        out.push_str(&format!(
            "  f{}  centre ({}, {})  zoom {}  rotation {} deg  [{}]\n",
            key.frame,
            sheet_num(key.centre[0]),
            sheet_num(key.centre[1]),
            sheet_num(key.zoom),
            sheet_num(key.rotation_deg),
            key.interp,
        ));
    }
    out.push_str("layers (back to front):\n");
    for (z, layer) in scene.layers.iter().enumerate() {
        out.push_str(&format!(
            "  {} {}  pegbar {}  offset ({}, {})  parallax {}  asset {}\n",
            z,
            layer.name,
            layer.pegbar,
            sheet_num(layer.peg_offset[0]),
            sheet_num(layer.peg_offset[1]),
            sheet_num(layer.parallax),
            layer.asset,
        ));
        for key in &layer.keys {
            out.push_str(&format!(
                "      f{}  pos ({}, {})  rotation {} deg  scale ({}, {})  shear ({}, {})  [{}]\n",
                key.frame,
                sheet_num(key.position[0]),
                sheet_num(key.position[1]),
                sheet_num(key.rotation_deg),
                sheet_num(key.scale[0]),
                sheet_num(key.scale[1]),
                sheet_num(key.shear[0]),
                sheet_num(key.shear[1]),
                key.interp,
            ));
        }
    }
    out
}

/// Sheet number formatting: integers print bare, other
/// values print in the canonical float form.
fn sheet_num(value: f64) -> String {
    if value == value.trunc() && value.abs() < 1e15 {
        format!("{}", value as i64)
    } else {
        fmt_f64(value)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        freeze_scene, parse_scene, resolve, staging_sheet, validate_document, validate_scene,
    };
    use serde_json::{Value, json};

    /// A small valid scene: 960x540 px output at
    /// dpi 25.4 (exactly 1 px per mm), a 40 mm camera pan
    /// over frames 0..=10, and two layers at parallax
    /// 0.5 and 1.0.
    fn sample_doc() -> Value {
        json!({
            "format": "lumen-multiplane/1",
            "name": "sample-stack",
            "rate": {"num": 12, "den": 1},
            "range": {"start": 0, "end": 10},
            "pegbars": [{
                "name": "main",
                "origin": [0.0, 0.0],
                "anchors": [
                    {"name": "c", "point": [0.0, 0.0]},
                    {"name": "tl", "point": [-480.0, 270.0]}
                ]
            }],
            "camera": {
                "field_width_mm": 960.0,
                "field_height_mm": 540.0,
                "dpi": 25.4,
                "keys": [
                    {"frame": 0, "centre": [0.0, 0.0], "zoom": 1.0,
                     "rotation_deg": 0.0, "interp": "linear"},
                    {"frame": 10, "centre": [40.0, 0.0], "zoom": 1.0,
                     "rotation_deg": 0.0, "interp": "step"}
                ]
            },
            "layers": [
                {
                    "name": "far", "asset": "plates/far.png", "pegbar": "main",
                    "peg_offset": [0.0, 0.0], "parallax": 0.5,
                    "keys": [{"frame": 0, "position": [0.0, 0.0],
                              "rotation_deg": 0.0, "scale": [1.0, 1.0],
                              "shear": [0.0, 0.0], "interp": "step"}]
                },
                {
                    "name": "stage", "asset": "plates/stage.png", "pegbar": "main",
                    "peg_offset": [0.0, 0.0], "parallax": 1.0,
                    "keys": [{"frame": 0, "position": [0.0, 0.0],
                              "rotation_deg": 0.0, "scale": [1.0, 1.0],
                              "shear": [0.0, 0.0], "interp": "step"}]
                }
            ]
        })
    }

    #[test]
    fn valid_document_parses_and_reports() {
        let doc = sample_doc();
        let report =
            validate_scene(&serde_json::to_vec(&doc).expect("serializes")).expect("valid document");
        assert_eq!(report.name, "sample-stack");
        assert_eq!(report.pegbars, 1);
        assert_eq!(report.layers, 2);
        assert_eq!(report.keys, 4);
        assert_eq!(report.freeze_sha256, None);
        let scene = validate_document(&doc).expect("valid document");
        assert_eq!(scene.camera.width_px(), 960);
        assert_eq!(scene.camera.height_px(), 540);
    }

    #[test]
    fn unknown_pegbar_is_the_planted_control_and_refuses() {
        let mut doc = sample_doc();
        doc["layers"][0]["pegbar"] = json!("nope");
        let error = validate_document(&doc).expect_err("unknown pegbar must refuse");
        assert_eq!(error.code(), "LMN-MP-PEGBAR-UNKNOWN");
    }

    #[test]
    fn closed_field_sets_and_vocabularies_refuse() {
        let mut doc = sample_doc();
        doc["layers"][0]["surprise"] = json!(1);
        assert_eq!(
            validate_document(&doc).expect_err("unknown field").code(),
            "LMN-MP-UNKNOWN-FIELD"
        );

        let mut doc = sample_doc();
        doc["layers"][0]["keys"][0]["interp"] = json!("cubic");
        assert_eq!(
            validate_document(&doc).expect_err("bad interp").code(),
            "LMN-MP-INTERP"
        );

        let mut doc = sample_doc();
        doc["layers"][1]["name"] = json!("far");
        assert_eq!(
            validate_document(&doc).expect_err("dup layer").code(),
            "LMN-MP-LAYER-DUP"
        );

        let mut doc = sample_doc();
        doc["layers"][0]["parallax"] = json!(9.0);
        assert_eq!(
            validate_document(&doc).expect_err("parallax cap").code(),
            "LMN-MP-PARALLAX"
        );
    }

    #[test]
    fn freeze_round_trips_and_tampering_refuses() {
        let doc = sample_doc();
        let frozen = freeze_scene(&doc).expect("freezes");
        let scene = validate_document(&frozen).expect("frozen document validates");
        assert_eq!(
            scene.freeze_sha256.as_deref(),
            Some(scene.computed_sha256.as_str())
        );
        assert_eq!(
            freeze_scene(&frozen).expect_err("refreeze").code(),
            "LMN-MP-ALREADY-FROZEN"
        );

        let mut tampered = frozen.clone();
        tampered["layers"][0]["parallax"] = json!(0.25);
        assert_eq!(
            validate_document(&tampered)
                .expect_err("tampered freeze")
                .code(),
            "LMN-MP-FREEZE-MISMATCH"
        );
    }

    #[test]
    fn twin_freeze_is_byte_identical() {
        let doc = sample_doc();
        let first = freeze_scene(&doc).expect("freezes");
        let second = freeze_scene(&doc).expect("freezes again");
        assert_eq!(
            super::canonical_bytes(&first),
            super::canonical_bytes(&second)
        );
        assert_eq!(super::freeze_hash(&first), super::freeze_hash(&second));
        // Resolving a reparsed frozen document yields the
        // same placements, bit for bit.
        let bytes = serde_json::to_vec(&first).expect("serializes");
        let scene_a = parse_scene(&bytes).expect("parses");
        let scene_b = parse_scene(&bytes).expect("parses again");
        assert_eq!(
            resolve(&scene_a, 7).expect("resolves"),
            resolve(&scene_b, 7).expect("resolves")
        );
    }

    #[test]
    fn parallax_pair_resolves_to_the_computed_offsets() {
        // Planted control: at dpi 25.4 the scale is exactly
        // 1 px/mm; a 40 mm pan must shift the parallax-1.0
        // layer by exactly -40 px and the parallax-0.5
        // layer by exactly -20 px.
        let scene = validate_document(&sample_doc()).expect("valid");
        let at_start = resolve(&scene, 0).expect("resolves");
        let at_end = resolve(&scene, 10).expect("resolves");
        let shift = |frame: &super::ResolvedFrame, z: usize| {
            frame.placements[z].affine[4] - at_start.placements[z].affine[4]
        };
        assert_eq!(shift(&at_end, 0), -20.0);
        assert_eq!(shift(&at_end, 1), -40.0);
        // The peg point of the reference layer lands on the
        // raster centre at frame 0.
        assert_eq!(at_start.placements[1].apply([0.0, 0.0]), [480.0, 270.0]);
    }

    #[test]
    fn step_and_linear_sampling_differ_as_documented() {
        let mut doc = sample_doc();
        doc["layers"][1]["keys"] = json!([
            {"frame": 0, "position": [0.0, 0.0], "rotation_deg": 0.0,
             "scale": [1.0, 1.0], "shear": [0.0, 0.0], "interp": "linear"},
            {"frame": 10, "position": [100.0, 0.0], "rotation_deg": 0.0,
             "scale": [1.0, 1.0], "shear": [0.0, 0.0], "interp": "step"}
        ]);
        let scene = validate_document(&doc).expect("valid");
        let mid = resolve(&scene, 5).expect("resolves");
        // Linear layer track: +50 mm at the midpoint; the
        // camera is at 20 mm there, parallax 1.0, so the
        // peg point sits 30 mm right of centre.
        assert_eq!(mid.placements[1].apply([0.0, 0.0]), [510.0, 270.0]);

        doc["layers"][1]["keys"][0]["interp"] = json!("step");
        let scene = validate_document(&doc).expect("valid");
        let mid = resolve(&scene, 5).expect("resolves");
        // Step: the layer holds position 0; the camera at
        // 20 mm puts the peg point 20 mm left of centre.
        assert_eq!(mid.placements[1].apply([0.0, 0.0]), [460.0, 270.0]);
    }

    #[test]
    fn camera_rotation_maps_points_as_computed() {
        let mut doc = sample_doc();
        doc["camera"]["keys"] = json!([
            {"frame": 0, "centre": [0.0, 0.0], "zoom": 1.0,
             "rotation_deg": 90.0, "interp": "step"}
        ]);
        let scene = validate_document(&doc).expect("valid");
        let frame = resolve(&scene, 0).expect("resolves");
        // A point 10 mm along the plate's +x axis maps, under
        // a 90-degree camera rotation, to 10 px below centre
        // (screen y down). Trig tolerance: 1e-9 px.
        let point = frame.placements[1].apply([10.0, 0.0]);
        assert!((point[0] - 480.0).abs() < 1e-9, "x: {point:?}");
        assert!((point[1] - 280.0).abs() < 1e-9, "y: {point:?}");
    }

    #[test]
    fn resolve_outside_the_range_refuses() {
        let scene = validate_document(&sample_doc()).expect("valid");
        assert_eq!(
            resolve(&scene, 11).expect_err("out of range").code(),
            "LMN-MP-FRAME-RANGE"
        );
    }

    #[test]
    fn staging_sheet_names_every_parameter() {
        let scene = validate_document(&sample_doc()).expect("valid");
        let sheet = staging_sheet(&scene);
        for needle in [
            "sample-stack",
            "main",
            "far",
            "stage",
            "parallax 0.5",
            "parallax 1",
            "960 x 540 px",
            "plates/far.png",
        ] {
            assert!(sheet.contains(needle), "sheet missing {needle:?}:\n{sheet}");
        }
    }
}
