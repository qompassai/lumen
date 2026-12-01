//! lumen-exr — the shared-core float mastering output
//! (OpenToonz adaptation walk Item 14, Owner ruling
//! 2026-12-01: a standalone EXR/float mastering output,
//! commissioned ahead of and independently of the composite
//! programme; INVENTORY §2.14 with the §2.5 requirement it
//! folds in — linear-space evaluation, float intermediates,
//! EXR or equivalent float sequence out for mastering).
//!
//! # What this crate is
//!
//! An OpenEXR image-sequence writer (and read-back verifier)
//! for the shared render path. It consumes **float frames**:
//! linear-light, non-premultiplied f32 RGBA, the same frame
//! shape `lumen-composite` evaluates in (when the composite
//! graph is present, its output frames feed this writer
//! directly) and the shape `lumen-render`'s new float entry
//! point produces from its premultiplied f32 buffer without
//! quantization. There is no forked renderer here and no
//! 8-bit step anywhere in the mastering path: no quantization
//! to RGBA8, no gamma/transfer-function bake — values are
//! written as half-float or f32 samples, exactly as given.
//!
//! # Independence
//!
//! This crate depends on no engine crate (only the pure-Rust
//! `exr` crate and `sha2`). Lumen and torogao each bundle and
//! consume it on their own; neither engine is a runtime
//! dependency of the other (Owner ruling, 2026-12-01).
//!
//! # The determinism contract (normative)
//!
//! A fixed frame + fixed metadata + fixed settings produce
//! **byte-identical EXR bytes** on every run, because:
//!
//! 1. The writer runs sequentially (the `exr` crate's
//!    parallel path is disabled, and rayon is not even a
//!    dependency).
//! 2. All mastering metadata rides in **one** custom header
//!    attribute (`lumenMastering`, a single text value in a
//!    canonical field order). The `exr` crate stores custom
//!    attributes in a hash map whose iteration order is
//!    arbitrary; with exactly one custom attribute there is
//!    no order to vary. Every other header field is a
//!    standard attribute the crate writes in a fixed order.
//! 3. No timestamp, hostname, user, or environment value is
//!    written anywhere in the header. The only attributes
//!    present are the EXR-required ones plus `lumenMastering`.
//! 4. Compression is lossless-only (ZIP16 or PIZ; uncompressed
//!    is also available). No lossy compression exists in the
//!    mastering path.
//!
//! # Value contract
//!
//! Finite values are preserved, never clamped: values above
//! 1.0 and below 0.0 round-trip as given (at f32 depth,
//! bit-exactly; at half depth, to half precision — half's
//! range tops out at 65504, and a value beyond it is a typed
//! refusal at write time, not a silent infinity). NaN and
//! infinities are refused at frame construction: they have
//! no mastering meaning and would defeat numeric read-back
//! verification.

#![forbid(unsafe_code)]

use std::fmt;
use std::path::{Path, PathBuf};

use exr::meta::attribute::{AttributeValue, Text};
use exr::prelude::{
    Compression, Encoding, FlatSamples, Image, Layer, LayerAttributes, ReadChannels, ReadLayers,
    SpecificChannels, WritableImage, f16, read,
};
use sha2::{Digest, Sha256};

/// Maximum frame width or height, in pixels.
pub const FRAME_SIDE_MAX: u32 = 8192;
/// Maximum frame area, in pixels.
pub const FRAME_PIXELS_MAX: usize = 67_108_864;

/// The single custom header attribute carrying all mastering
/// metadata (determinism contract, rule 2).
pub const METADATA_ATTRIBUTE: &str = "lumenMastering";
/// The metadata format stamp written at the head of the
/// attribute value.
pub const METADATA_FORMAT: &str = "lumen-exr-mastering/1";

/// A typed refusal: a stable code plus a human message, in
/// the lumen-engine style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExrError {
    code: &'static str,
    message: String,
}

impl ExrError {
    /// Builds a refusal with a stable code.
    pub fn new(code: &'static str, message: impl Into<String>) -> ExrError {
        ExrError {
            code,
            message: message.into(),
        }
    }

    /// The stable machine-readable code.
    pub fn code(&self) -> &'static str {
        self.code
    }

    /// The human-readable explanation.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for ExrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ExrError {}

/// The result type every mastering operation returns.
pub type ExrResult<T> = Result<T, ExrError>;

fn malformed(message: impl Into<String>) -> ExrError {
    ExrError::new("LMN-EXR-001", message.into())
}

fn io_failed(message: impl Into<String>) -> ExrError {
    ExrError::new("LMN-EXR-005", message.into())
}

/// The sample depth of the mastering path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FloatDepth {
    /// 16-bit half float (the mastering minimum).
    Half,
    /// 32-bit float (bit-exact for f32 frame values).
    Float32,
}

impl FloatDepth {
    /// The canonical name used in metadata and the CLI.
    pub fn name(&self) -> &'static str {
        match self {
            FloatDepth::Half => "half",
            FloatDepth::Float32 => "float",
        }
    }

    /// Parses a canonical depth name.
    pub fn parse(name: &str) -> ExrResult<FloatDepth> {
        match name {
            "half" => Ok(FloatDepth::Half),
            "float" => Ok(FloatDepth::Float32),
            other => Err(malformed(format!(
                "float depth {other:?} is not one of: half, float"
            ))),
        }
    }
}

/// The compression of the mastering path. Lossless only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MasterCompression {
    /// ZIP over 16-line blocks (the default).
    Zip,
    /// PIZ wavelet (lossless).
    Piz,
    /// No compression.
    None,
}

impl MasterCompression {
    /// The canonical name used in metadata and the CLI.
    pub fn name(&self) -> &'static str {
        match self {
            MasterCompression::Zip => "zip",
            MasterCompression::Piz => "piz",
            MasterCompression::None => "none",
        }
    }

    /// Parses a canonical compression name.
    pub fn parse(name: &str) -> ExrResult<MasterCompression> {
        match name {
            "zip" => Ok(MasterCompression::Zip),
            "piz" => Ok(MasterCompression::Piz),
            "none" => Ok(MasterCompression::None),
            other => Err(malformed(format!(
                "compression {other:?} is not one of: zip, piz, none"
            ))),
        }
    }

    fn to_exr(self) -> Compression {
        match self {
            MasterCompression::Zip => Compression::ZIP16,
            MasterCompression::Piz => Compression::PIZ,
            MasterCompression::None => Compression::Uncompressed,
        }
    }
}

/// Every named parameter of the mastering path, as plain
/// data — the same struct is the code surface (exact values,
/// constructed in code) and the render-configuration surface
/// (the engines' render config builds this struct by hand;
/// the `lumen-exr` CLI takes the same parameters as flags).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MasteringSettings {
    /// Sample depth.
    pub depth: FloatDepth,
    /// Compression (lossless only).
    pub compression: MasterCompression,
}

impl Default for MasteringSettings {
    fn default() -> Self {
        MasteringSettings {
            depth: FloatDepth::Half,
            compression: MasterCompression::Zip,
        }
    }
}

/// Per-frame mastering metadata, written into the EXR header
/// as the single `lumenMastering` attribute.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameMetadata {
    /// The frame's number in its sequence.
    pub frame_number: u32,
    /// The scene/clip identity (a name or id; restricted to
    /// `[A-Za-z0-9._-]` so it is safe as a file-name stem and
    /// inside the metadata string).
    pub scene_id: String,
    /// The artefact's freeze hash: 64 lowercase hex chars
    /// (a SHA-256 hex digest).
    pub freeze_hash: String,
}

impl FrameMetadata {
    /// Validates and builds frame metadata.
    pub fn new(
        frame_number: u32,
        scene_id: impl Into<String>,
        freeze_hash: impl Into<String>,
    ) -> ExrResult<FrameMetadata> {
        let scene_id = scene_id.into();
        let freeze_hash = freeze_hash.into();
        if scene_id.is_empty()
            || !scene_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        {
            return Err(malformed(format!(
                "scene id {scene_id:?} must be non-empty [A-Za-z0-9._-]"
            )));
        }
        if freeze_hash.len() != 64
            || !freeze_hash
                .chars()
                .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
        {
            return Err(malformed(format!(
                "freeze hash {freeze_hash:?} must be 64 lowercase hex chars"
            )));
        }
        Ok(FrameMetadata {
            frame_number,
            scene_id,
            freeze_hash,
        })
    }

    /// The canonical metadata string (the header attribute
    /// value): fixed field order, single line.
    fn to_attribute_value(&self, settings: &MasteringSettings) -> String {
        format!(
            "{METADATA_FORMAT} frame={} scene={} freeze={} depth={} compression={}",
            self.frame_number,
            self.scene_id,
            self.freeze_hash,
            settings.depth.name(),
            settings.compression.name(),
        )
    }

    /// Parses the canonical metadata string back.
    fn from_attribute_value(value: &str) -> ExrResult<(FrameMetadata, MasteringSettings)> {
        let mut fields = value.split(' ');
        let stamp = fields.next().unwrap_or("");
        if stamp != METADATA_FORMAT {
            return Err(malformed(format!(
                "metadata stamp {stamp:?} is not {METADATA_FORMAT:?}"
            )));
        }
        let mut frame = None;
        let mut scene = None;
        let mut freeze = None;
        let mut depth = None;
        let mut compression = None;
        for field in fields {
            let (key, val) = field
                .split_once('=')
                .ok_or_else(|| malformed(format!("metadata field {field:?} has no '='")))?;
            match key {
                "frame" => {
                    frame =
                        Some(val.parse::<u32>().map_err(|_| {
                            malformed(format!("metadata frame {val:?} is not a u32"))
                        })?)
                }
                "scene" => scene = Some(val.to_string()),
                "freeze" => freeze = Some(val.to_string()),
                "depth" => depth = Some(FloatDepth::parse(val)?),
                "compression" => compression = Some(MasterCompression::parse(val)?),
                other => {
                    return Err(malformed(format!(
                        "metadata field {other:?} is not part of {METADATA_FORMAT}"
                    )));
                }
            }
        }
        let metadata = FrameMetadata::new(
            frame.ok_or_else(|| malformed("metadata has no frame field"))?,
            scene.ok_or_else(|| malformed("metadata has no scene field"))?,
            freeze.ok_or_else(|| malformed("metadata has no freeze field"))?,
        )?;
        let settings = MasteringSettings {
            depth: depth.ok_or_else(|| malformed("metadata has no depth field"))?,
            compression: compression
                .ok_or_else(|| malformed("metadata has no compression field"))?,
        };
        Ok((metadata, settings))
    }
}

/// One float frame: linear-light, non-premultiplied f32
/// RGBA, row-major. The mastering input shape — identical in
/// layout to `lumen-composite`'s frame, so composite output
/// feeds the writer without conversion machinery.
#[derive(Debug, Clone, PartialEq)]
pub struct FloatFrame {
    width: u32,
    height: u32,
    pixels: Vec<[f32; 4]>,
}

impl FloatFrame {
    /// Builds a frame from row-major pixels. Non-finite
    /// components are a typed refusal (value contract).
    pub fn new(width: u32, height: u32, pixels: Vec<[f32; 4]>) -> ExrResult<FloatFrame> {
        if width == 0 || height == 0 || width > FRAME_SIDE_MAX || height > FRAME_SIDE_MAX {
            return Err(malformed(format!(
                "frame side {width}x{height} is outside 1..={FRAME_SIDE_MAX}"
            )));
        }
        let count = (width as usize) * (height as usize);
        if count > FRAME_PIXELS_MAX || pixels.len() != count {
            return Err(malformed(format!(
                "pixel count {} does not match frame dimensions {width}x{height} (or exceeds the area cap)",
                pixels.len()
            )));
        }
        if let Some((index, _)) = pixels
            .iter()
            .enumerate()
            .find(|(_, px)| px.iter().any(|v| !v.is_finite()))
        {
            return Err(ExrError::new(
                "LMN-EXR-002",
                format!(
                    "pixel {index} carries a non-finite component; NaN and infinities are refused in the mastering path"
                ),
            ));
        }
        Ok(FloatFrame {
            width,
            height,
            pixels,
        })
    }

    /// A frame filled with one colour.
    pub fn filled(width: u32, height: u32, colour: [f32; 4]) -> ExrResult<FloatFrame> {
        let count = (width as usize) * (height as usize);
        FloatFrame::new(width, height, vec![colour; count])
    }

    /// Frame width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Frame height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The row-major pixels.
    pub fn pixels(&self) -> &[[f32; 4]] {
        &self.pixels
    }

    /// One pixel by `(x, y)`; callers keep coordinates in range.
    pub fn pixel(&self, x: u32, y: u32) -> [f32; 4] {
        self.pixels[(y as usize) * (self.width as usize) + (x as usize)]
    }
}

/// Lowercase hex SHA-256 of a byte string.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

/// Writes one float frame to EXR bytes under the given
/// metadata and settings (determinism contract above).
pub fn write_frame(
    frame: &FloatFrame,
    metadata: &FrameMetadata,
    settings: &MasteringSettings,
) -> ExrResult<Vec<u8>> {
    if settings.depth == FloatDepth::Half {
        // Half tops out at 65504; beyond it f16 conversion
        // would silently produce infinity. Refuse instead.
        if let Some((index, _)) = frame
            .pixels
            .iter()
            .enumerate()
            .find(|(_, px)| px.iter().any(|v| v.abs() > 65504.0))
        {
            return Err(ExrError::new(
                "LMN-EXR-003",
                format!(
                    "pixel {index} exceeds the half-float range (65504) at depth=half; use depth=float"
                ),
            ));
        }
    }
    let encoding = Encoding {
        compression: settings.compression.to_exr(),
        ..Encoding::default()
    };
    let size = (frame.width as usize, frame.height as usize);
    let pixels = &frame.pixels;
    let width = frame.width as usize;
    // The two depths produce differently-typed channel
    // closures, so each arm encodes its own image through
    // this macro (a match over the two image types cannot
    // unify them).
    macro_rules! encode {
        ($channels:expr) => {{
            let layer = Layer::new(size, LayerAttributes::default(), encoding, $channels);
            let mut image = Image::from_layer(layer);
            image.attributes.other.insert(
                Text::from(METADATA_ATTRIBUTE),
                AttributeValue::Text(Text::from(metadata.to_attribute_value(settings).as_str())),
            );
            let mut bytes: Vec<u8> = Vec::new();
            image
                .write()
                .non_parallel()
                .to_buffered(std::io::Cursor::new(&mut bytes))
                .map_err(|error| io_failed(format!("EXR write failed: {error}")))?;
            bytes
        }};
    }
    let bytes = match settings.depth {
        FloatDepth::Half => encode!(SpecificChannels::rgba(|pos: exr::prelude::Vec2<usize>| {
            let px = pixels[pos.y() * width + pos.x()];
            (
                f16::from_f32(px[0]),
                f16::from_f32(px[1]),
                f16::from_f32(px[2]),
                f16::from_f32(px[3]),
            )
        })),
        FloatDepth::Float32 => encode!(SpecificChannels::rgba(|pos: exr::prelude::Vec2<usize>| {
            let px = pixels[pos.y() * width + pos.x()];
            (px[0], px[1], px[2], px[3])
        })),
    };
    Ok(bytes)
}

/// One frame of a written sequence: its number, file name,
/// and the SHA-256 of the file's bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SequenceEntry {
    /// The frame's number.
    pub frame_number: u32,
    /// The file's name inside the sequence directory.
    pub file_name: String,
    /// Lowercase hex SHA-256 of the file's bytes.
    pub sha256: String,
}

/// The file name a frame gets inside a sequence directory:
/// `<scene>.<frame:06>.exr`.
pub fn sequence_file_name(metadata: &FrameMetadata) -> String {
    format!("{}.{:06}.exr", metadata.scene_id, metadata.frame_number)
}

/// Writes a whole sequence into `dir` (created if absent),
/// one EXR per frame, and returns the per-frame manifest in
/// frame-number order. Duplicate frame numbers are refused
/// before anything is written.
pub fn write_sequence(
    frames: &[(FloatFrame, FrameMetadata)],
    dir: &Path,
    settings: &MasteringSettings,
) -> ExrResult<Vec<SequenceEntry>> {
    let mut numbers: Vec<u32> = frames.iter().map(|(_, m)| m.frame_number).collect();
    numbers.sort_unstable();
    if numbers.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(malformed(
            "sequence carries a duplicate frame number; refusing before writing anything",
        ));
    }
    std::fs::create_dir_all(dir)
        .map_err(|error| io_failed(format!("sequence dir {}: {error}", dir.display())))?;
    let mut ordered: Vec<&(FloatFrame, FrameMetadata)> = frames.iter().collect();
    ordered.sort_by_key(|(_, m)| m.frame_number);
    let mut entries = Vec::with_capacity(ordered.len());
    for (frame, metadata) in ordered {
        let bytes = write_frame(frame, metadata, settings)?;
        let file_name = sequence_file_name(metadata);
        let path: PathBuf = dir.join(&file_name);
        std::fs::write(&path, &bytes)
            .map_err(|error| io_failed(format!("sequence frame {}: {error}", path.display())))?;
        entries.push(SequenceEntry {
            frame_number: metadata.frame_number,
            file_name,
            sha256: sha256_hex(&bytes),
        });
    }
    Ok(entries)
}

/// A frame read back from EXR bytes, with its mastering
/// metadata and the settings it was written under.
#[derive(Debug, Clone, PartialEq)]
pub struct ReadBack {
    /// The decoded float frame (all samples as f32).
    pub frame: FloatFrame,
    /// The frame's mastering metadata.
    pub metadata: FrameMetadata,
    /// The settings recorded in the header.
    pub settings: MasteringSettings,
}

/// Reads EXR bytes back: the numeric verification path.
/// Channels are matched by name (R, G, B, A); the mastering
/// metadata attribute must be present and well-formed.
pub fn read_frame(bytes: &[u8]) -> ExrResult<ReadBack> {
    let image = read()
        .no_deep_data()
        .largest_resolution_level()
        .all_channels()
        .first_valid_layer()
        .all_attributes()
        .from_buffered(std::io::Cursor::new(bytes.to_vec()))
        .map_err(|error| io_failed(format!("EXR read failed: {error}")))?;
    // On read, the `exr` crate files a custom attribute
    // under the image attributes or the layer attributes
    // depending on its classification; the mastering
    // attribute is accepted from either.
    let attribute = image
        .attributes
        .other
        .get(&Text::from(METADATA_ATTRIBUTE))
        .or_else(|| {
            image
                .layer_data
                .attributes
                .other
                .get(&Text::from(METADATA_ATTRIBUTE))
        })
        .ok_or_else(|| malformed(format!("no {METADATA_ATTRIBUTE} attribute in the header")))?;
    let text = match attribute {
        AttributeValue::Text(text) => text.to_string(),
        other => {
            return Err(malformed(format!(
                "{METADATA_ATTRIBUTE} attribute is a {}, not text",
                String::from_utf8_lossy(other.kind_name())
            )));
        }
    };
    let (metadata, settings) = FrameMetadata::from_attribute_value(&text)?;
    let layer = &image.layer_data;
    let (width, height) = (layer.size.x(), layer.size.y());
    let count = width * height;
    let mut columns: [Option<Vec<f32>>; 4] = [None, None, None, None];
    for channel in &layer.channel_data.list {
        let slot = match channel.name.to_string().as_str() {
            "R" => 0,
            "G" => 1,
            "B" => 2,
            "A" => 3,
            _ => continue,
        };
        let values: Vec<f32> = match &channel.sample_data {
            FlatSamples::F16(samples) => samples.iter().map(|v| v.to_f32()).collect(),
            FlatSamples::F32(samples) => samples.clone(),
            FlatSamples::U32(samples) => samples.iter().map(|v| *v as f32).collect(),
        };
        if values.len() != count {
            return Err(io_failed(format!(
                "channel {} holds {} samples for a {width}x{height} frame",
                channel.name,
                values.len()
            )));
        }
        columns[slot] = Some(values);
    }
    let [r, g, b, a] = columns.map(|slot| -> ExrResult<Vec<f32>> {
        slot.ok_or_else(|| malformed("frame is missing one of the R, G, B, A channels"))
    });
    let (r, g, b, a) = (r?, g?, b?, a?);
    let mut pixels = Vec::with_capacity(count);
    for index in 0..count {
        pixels.push([r[index], g[index], b[index], a[index]]);
    }
    let frame = FloatFrame::new(width as u32, height as u32, pixels)?;
    Ok(ReadBack {
        frame,
        metadata,
        settings,
    })
}
