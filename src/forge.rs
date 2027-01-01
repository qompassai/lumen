//! Sprite-forge faces (2026-12-30, Qompass leg): the shared
//! face functions behind the `forge` CLI group and the
//! `sprite_*` / `palette_*` / `qa_*` MCP tools. One face per
//! operation, both surfaces — the dual-usability rule. The
//! mechanisms themselves live in the modules that own them:
//! `animation` (matte, grid recovery, registration, loop
//! selection, hi-bit finish), `palette` (interop, LUT,
//! variants, k-means, colour lock), `qa` (sheet QC, edit
//! locality), and `export` (Godot SpriteFrames).
//!
//! Contract summary:
//! - All paths are project-relative and pass the usual root
//!   bound (`resolve_sprite_path` / `resolve_write_path`).
//! - Inputs are bounded like every other sprite read; outputs
//!   are written atomically by the doc helpers.
//! - Every face fails closed with a typed `LumenError`.

use std::path::Path;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::LumenError;
use crate::animation;
use crate::doc::{load_png_rgba, save_png};
use crate::export;
use crate::palette;
use crate::qa;

/// A saved PNG as the forge faces report it (the doc
/// module's `ImageSaved` carries no JsonSchema).
#[derive(Debug, Serialize, JsonSchema)]
pub struct SavedImage {
    pub path: String,
    pub width: u32,
    pub height: u32,
}

impl From<crate::doc::ImageSaved> for SavedImage {
    fn from(s: crate::doc::ImageSaved) -> Self {
        SavedImage {
            path: s.path,
            width: s.width,
            height: s.height,
        }
    }
}

fn parse_hex_color(s: &str) -> Result<[u8; 3], LumenError> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(LumenError::BadParam(format!("colour {s:?} is not RRGGBB")));
    }
    let v = u32::from_str_radix(s, 16).map_err(|e| LumenError::BadParam(e.to_string()))?;
    Ok([
        ((v >> 16) & 0xFF) as u8,
        ((v >> 8) & 0xFF) as u8,
        (v & 0xFF) as u8,
    ])
}

fn parse_palette_hex(colors: &[String]) -> Result<Vec<[u8; 4]>, LumenError> {
    colors
        .iter()
        .map(|s| {
            let c = parse_hex_color(s)?;
            Ok([c[0], c[1], c[2], 255])
        })
        .collect()
}

fn load_frames(root: &Path, inputs: &[String]) -> Result<Vec<image::RgbaImage>, LumenError> {
    if inputs.is_empty() || inputs.len() > 1024 {
        return Err(LumenError::BadParam(format!(
            "frame list holds {} entries, outside 1..=1024",
            inputs.len()
        )));
    }
    inputs.iter().map(|p| load_png_rgba(root, p)).collect()
}

fn save_frames(
    root: &Path,
    frames: &[image::RgbaImage],
    output_dir: &str,
) -> Result<Vec<String>, LumenError> {
    let mut paths = Vec::with_capacity(frames.len());
    for (i, frame) in frames.iter().enumerate() {
        let saved = save_png(root, frame, &format!("{output_dir}/frame_{i:03}.png"))?;
        paths.push(saved.path);
    }
    Ok(paths)
}

// --- M03 matte --------------------------------------------------------------

#[derive(Debug, Deserialize, JsonSchema)]
pub struct MatteRequest {
    pub input: String,
    pub output: String,
    /// Key colour as RRGGBB; estimated from the border when
    /// omitted.
    pub key: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct MatteResult {
    pub saved: SavedImage,
    pub report: animation::MatteReport,
}

pub fn matte_face(root: &Path, req: MatteRequest) -> Result<MatteResult, LumenError> {
    let img = load_png_rgba(root, &req.input)?;
    let key = req.key.as_deref().map(parse_hex_color).transpose()?;
    let (out, report) = animation::matte_soft(&img, key);
    let saved = save_png(root, &out, &req.output)?.into();
    Ok(MatteResult { saved, report })
}

// --- M04 grid recovery ------------------------------------------------------

#[derive(Debug, Deserialize, JsonSchema)]
pub struct GridRecoverRequest {
    pub input: String,
    pub output: String,
    /// Optional locked palette (RRGGBB entries).
    pub palette: Option<Vec<String>>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct GridRecoverResult {
    pub saved: SavedImage,
    pub report: animation::GridReport,
}

pub fn grid_recover_face(
    root: &Path,
    req: GridRecoverRequest,
) -> Result<GridRecoverResult, LumenError> {
    let img = load_png_rgba(root, &req.input)?;
    let palette = req.palette.as_deref().map(parse_palette_hex).transpose()?;
    let (out, report) = animation::recover_pixel_grid(&img, palette.as_deref())?;
    let saved = save_png(root, &out, &req.output)?.into();
    Ok(GridRecoverResult { saved, report })
}

// --- M05 hi-bit finish ------------------------------------------------------

#[derive(Debug, Deserialize, JsonSchema)]
pub struct HibitRequest {
    pub input: String,
    pub output: String,
    /// Shade-map output path.
    pub shade_output: String,
    /// Colour budget for the derived palette.
    pub colors: u32,
    /// Mode-downsample factor.
    pub factor: u32,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct HibitResult {
    pub saved: SavedImage,
    pub shade_saved: SavedImage,
    /// The derived palette as RRGGBBAA hex strings.
    pub palette: Vec<String>,
    pub report: animation::HibitResult,
}

pub fn hibit_face(root: &Path, req: HibitRequest) -> Result<HibitResult, LumenError> {
    let img = load_png_rgba(root, &req.input)?;
    let (out, shade, palette, report) = animation::hibit_finish(&img, req.colors, req.factor)?;
    let saved = save_png(root, &out, &req.output)?.into();
    let shade_saved = save_png(root, &shade, &req.shade_output)?.into();
    Ok(HibitResult {
        saved,
        shade_saved,
        palette: palette.iter().map(|c| palette::color_hex(*c)).collect(),
        report,
    })
}

// --- M06 palette convert ----------------------------------------------------

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PaletteConvertRequest {
    /// Input palette file (project-relative text file).
    pub input: String,
    /// Input format: gpl | jasc | hex.
    pub input_format: String,
    /// Output path (project-relative).
    pub output: String,
    /// Output format: gpl | jasc | hex.
    pub output_format: String,
    /// Palette name for formats that carry one.
    pub name: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PaletteConvertResult {
    pub path: String,
    pub colors: usize,
}

/// Resolve a project-relative text input (palette files are
/// not PNGs, so `resolve_sprite_path` does not apply): the
/// same root bound, for text extensions only.
fn resolve_text_path(root: &Path, user_path: &str) -> Result<std::path::PathBuf, LumenError> {
    let root = root
        .canonicalize()
        .map_err(|e| LumenError::PathRejected(format!("project root not accessible: {e}")))?;
    if Path::new(user_path).is_absolute() {
        return Err(LumenError::PathRejected(
            "absolute paths are not accepted; use a project-relative path".to_string(),
        ));
    }
    let canonical = root.join(user_path).canonicalize().map_err(|_| {
        LumenError::PathRejected("file does not exist inside the project".to_string())
    })?;
    if !canonical.starts_with(&root) {
        return Err(LumenError::PathRejected(
            "path escapes the project root".to_string(),
        ));
    }
    match canonical.extension().and_then(|e| e.to_str()) {
        Some(ext)
            if ["gpl", "pal", "hex", "txt"]
                .iter()
                .any(|a| ext.eq_ignore_ascii_case(a)) =>
        {
            Ok(canonical)
        }
        _ => Err(LumenError::PathRejected(
            "only .gpl/.pal/.hex/.txt palette files are accepted".to_string(),
        )),
    }
}

pub fn palette_convert_face(
    root: &Path,
    req: PaletteConvertRequest,
) -> Result<PaletteConvertResult, LumenError> {
    let in_path = resolve_text_path(root, &req.input)?;
    let text = std::fs::read_to_string(&in_path).map_err(LumenError::from)?;
    if text.len() > 1_048_576 {
        return Err(LumenError::BadParam("palette file over 1 MiB".to_string()));
    }
    let colors = palette::parse_palette_text(&text, &req.input_format)?;
    let rendered = palette::format_palette_text(
        &colors,
        &req.output_format,
        req.name.as_deref().unwrap_or("lumen palette"),
    )?;
    let out_path = crate::resolve_write_path(&req.output, root, &["gpl", "pal", "hex", "txt"])?;
    std::fs::write(&out_path, rendered).map_err(LumenError::from)?;
    Ok(PaletteConvertResult {
        path: out_path.display().to_string(),
        colors: colors.len(),
    })
}

// --- M07 colour lock ----------------------------------------------------------

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PaletteLockRequest {
    /// Master still (project-relative PNG).
    pub master: String,
    /// Frame PNG paths to lock.
    pub inputs: Vec<String>,
    /// Output directory for the locked frames.
    pub output_dir: String,
    /// Horizontal bands to lock per. Defaults to 4.
    pub bands: Option<u32>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PaletteLockResult {
    pub saved: Vec<String>,
    /// Worst (largest) per-frame mean ΔE before / after across
    /// the set, plus the set mean.
    pub mean_before: f32,
    pub mean_after: f32,
}

pub fn palette_lock_face(
    root: &Path,
    req: PaletteLockRequest,
) -> Result<PaletteLockResult, LumenError> {
    let master = load_png_rgba(root, &req.master)?;
    let frames = load_frames(root, &req.inputs)?;
    let bands = req.bands.unwrap_or(4);
    let mut saved = Vec::with_capacity(frames.len());
    let (mut sum_b, mut sum_a) = (0.0f32, 0.0f32);
    for (i, frame) in frames.iter().enumerate() {
        let (locked, report) = palette::lock_to_master(&master, frame, bands)?;
        sum_b += report.mean_before;
        sum_a += report.mean_after;
        let s = save_png(
            root,
            &locked,
            &format!("{}/frame_{i:03}.png", req.output_dir),
        )?;
        saved.push(s.path);
    }
    let n = frames.len().max(1) as f32;
    Ok(PaletteLockResult {
        saved,
        mean_before: sum_b / n,
        mean_after: sum_a / n,
    })
}

// --- M08 clip registration ----------------------------------------------------

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RegisterClipRequest {
    /// Frame PNG paths, in clip order.
    pub inputs: Vec<String>,
    /// Crop origin (x, y) of each frame in the shared source
    /// space, index-aligned with `inputs`.
    pub origins: Vec<[i32; 2]>,
    /// Target anchor (x, y) in output space; frame 1's anchor
    /// stays put when omitted.
    pub target_anchor: Option<[u32; 2]>,
    pub output_dir: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RegisterClipResult {
    pub saved: Vec<String>,
    pub transform: animation::ClipTransform,
}

pub fn register_clip_face(
    root: &Path,
    req: RegisterClipRequest,
) -> Result<RegisterClipResult, LumenError> {
    if req.inputs.len() != req.origins.len() {
        return Err(LumenError::BadParam(format!(
            "origins ({}) must align with inputs ({})",
            req.origins.len(),
            req.inputs.len()
        )));
    }
    let frames = load_frames(root, &req.inputs)?;
    let paired: Vec<_> = frames
        .into_iter()
        .zip(req.origins.iter())
        .map(|(f, o)| (f, (o[0], o[1])))
        .collect();
    let target = req.target_anchor.map(|a| (a[0], a[1]));
    let (out, transform) = animation::register_clip(&paired, target)?;
    let saved = save_frames(root, &out, &req.output_dir)?;
    Ok(RegisterClipResult { saved, transform })
}

// --- M18 loop selection -------------------------------------------------------

#[derive(Debug, Deserialize, JsonSchema)]
pub struct LoopSelectRequest {
    pub inputs: Vec<String>,
    /// walk | idle | hover | attack | generic.
    pub class: String,
}

pub fn loop_select_face(
    root: &Path,
    req: LoopSelectRequest,
) -> Result<animation::LoopSelection, LumenError> {
    let frames = load_frames(root, &req.inputs)?;
    animation::select_loop(&frames, &req.class)
}

// --- M11 sheet QC -------------------------------------------------------------

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SheetQcRequest {
    pub input: String,
    pub cell_width: u32,
    pub cell_height: u32,
}

pub fn sheet_qc_face(root: &Path, req: SheetQcRequest) -> Result<qa::SheetQcReport, LumenError> {
    let sheet = load_png_rgba(root, &req.input)?;
    qa::sheet_generation_qc(&sheet, req.cell_width, req.cell_height)
}

// --- M35 edit locality --------------------------------------------------------

#[derive(Debug, Deserialize, JsonSchema)]
pub struct EditLocalityRequest {
    pub base: String,
    pub variant: String,
    pub mask: String,
}

pub fn edit_locality_face(
    root: &Path,
    req: EditLocalityRequest,
) -> Result<qa::LocalityReport, LumenError> {
    let base = load_png_rgba(root, &req.base)?;
    let variant = load_png_rgba(root, &req.variant)?;
    let mask = load_png_rgba(root, &req.mask)?;
    qa::edit_locality(&base, &variant, &mask)
}

// --- M33 SpriteFrames ---------------------------------------------------------

pub fn spriteframes_face(
    root: &Path,
    req: export::ExportGodotSpriteFramesRequest,
) -> Result<crate::doc::DocSaved, LumenError> {
    export::write_godot_spriteframes(root, &req)
}
